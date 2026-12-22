//! Which entrances to linked machine code are accounted for by a binding?
//! The closures witness identity. Consumers still have to cover the accesses.
use super::*;
use crate::mir6502::{
    analysis::{
        known_callees::{MachineBlockFallthrough, machine_block_fallthrough},
        sites::MirSite,
    },
    standalone::{
        visit_data_image_routines, visit_global_init_routines, visit_op_routines,
        visit_storage_init_routines, visit_terminator_routines,
    },
};
use std::collections::BTreeMap;

pub(super) struct Use<'a> {
    pub owner: &'a MirRoutine,
    pub site: MirSite,
    pub op: &'a MirOp,
}

pub(super) struct Entries<'a> {
    pub captures: Vec<Use<'a>>,
    pub calls: Vec<Use<'a>>,
    // A reference to a routine as data can bypass every known ABI call.
    escaped: BTreeSet<RoutineId>,
    // Machine references and fallthrough from outside the covered bodies.
    edges: BTreeSet<(RoutineId, RoutineId)>,
}

impl<'a> Entries<'a> {
    pub(super) fn collect(p: &'a MirProgram) -> Self {
        let mut escaped = BTreeSet::new();
        let mut edges = BTreeSet::new();
        let mut captures = Vec::new();
        let mut calls = Vec::new();
        for data in &p.statics {
            visit_data_image_routines(&data.image, &mut escaped);
        }
        for init in p.globals.iter().filter_map(|g| g.init.as_ref()) {
            visit_global_init_routines(init, &mut escaped);
        }
        let machines: BTreeMap<_, _> = p.machine_blocks.iter().map(|m| (m.id, m)).collect();
        for (i, owner) in p.routines.iter().enumerate() {
            for init in owner
                .frame
                .locals
                .iter()
                .chain(&owner.frame.params)
                .filter_map(|s| s.init.as_ref())
            {
                visit_storage_init_routines(init, &mut escaped);
            }
            for b in &owner.blocks {
                visit_terminator_routines(&b.terminator, &mut escaped);
                for (op_index, op) in b.ops.iter().enumerate() {
                    visit_op_routines(op, &mut escaped);
                    let usage = Use {
                        owner,
                        site: MirSite::Op {
                            block: b.id,
                            op_index,
                        },
                        op,
                    };
                    match op {
                        MirOp::SArgsCapture { .. } => captures.push(usage),
                        MirOp::Call { target, abi, .. } => {
                            if abi.library.is_some() && library::current_binding(p, op).is_some() {
                                calls.push(usage);
                            } else if let MirCallTarget::Routine(target) = target {
                                escaped.insert(*target);
                            }
                        }
                        MirOp::MachineBlock { id, .. } => {
                            if let Some(machine) = machines.get(id) {
                                for item in &machine.items {
                                    if let MirMachineItem::Relocation {
                                        target: MirInlineAsmTarget::Routine(target),
                                        ..
                                    } = item
                                    {
                                        edges.insert((owner.id, *target));
                                    }
                                }
                            }
                        }
                        _ => (),
                    }
                }
            }
            if let Some(next) = p.routines.get(i + 1)
                && let Some(last) = owner.blocks.last()
                && matches!(last.terminator, MirTerminator::Unreachable)
                && (last.ops.is_empty()
                    || matches!(last.ops.last(), Some(MirOp::MachineBlock{id,..})
                       if machines.get(id).is_none_or(|m| machine_block_fallthrough(m)!=MachineBlockFallthrough::Stops)))
            {
                edges.insert((owner.id, next.id));
            }
        }
        for helper in &p.runtime_helpers {
            if let MirRuntimeHelperTarget::Routine(id) = helper.target
                && helper.helper != MirRuntimeHelper::SArgs
            {
                escaped.insert(id);
            }
        }
        Self {
            captures,
            calls,
            escaped,
            edges,
        }
    }

    /// Propagate an uncovered entry through shared tails, including cycles.
    pub(super) fn close(&self, covered: &mut BTreeSet<RoutineId>) {
        covered.retain(|id| !self.escaped.contains(id));
        loop {
            let count = covered.len();
            for &(from, to) in &self.edges {
                if !covered.contains(&from) {
                    covered.remove(&to);
                }
            }
            if covered.len() == count {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Runtime;

    #[test]
    fn provider_entries_distinguish_covered_calls_from_other_entrances() {
        let mut p = super::super::tests::program(
            "PROC Capture(BYTE a,b,c,d,e) RETURN PROC Main() Capture(1,2,3,4,5) RETURN",
            Runtime::Standalone,
        );
        let MirRuntimeHelperTarget::Routine(id) =
            selected_helper(&p, MirRuntimeHelper::SArgs).unwrap().target
        else {
            panic!()
        };
        let mut entries = Entries::collect(&p);
        assert_eq!(entries.captures.len(), 1);
        let used = &entries.captures[0];
        assert!(matches!(used.site, MirSite::Op { .. }));
        assert!(sargs_capture(&p, used.owner, used.op).is_some());
        let mut covered = BTreeSet::from([id]);
        entries.close(&mut covered);
        assert!(covered.contains(&id));
        let other = p.routines.iter().find(|r| r.id != id).unwrap().id;
        entries.edges.insert((other, id));
        entries.close(&mut covered);
        assert!(covered.is_empty());
        p.runtime_helpers
            .iter_mut()
            .find(|d| d.helper == MirRuntimeHelper::SArgs)
            .unwrap()
            .binding = None;
        assert!(selected_helper(&p, MirRuntimeHelper::SArgs).is_none());
    }

    #[test]
    fn provider_entries_keep_distinct_interfaces_at_one_rom_address() {
        let p = super::super::tests::program(
            "BYTE b=$800 CARD w=$801 PROC Main() b=Peek($602) w=PeekC($602) RETURN",
            Runtime::ActionCart,
        );
        let uses = Entries::collect(&p);
        let results: Vec<_> = uses
            .calls
            .iter()
            .map(|u| {
                library::current_binding(&p, u.op)
                    .unwrap()
                    .interface
                    .direct_result_abi
                    .clone()
            })
            .collect();
        assert_eq!(results.len(), 2);
        assert_ne!(results[0], results[1]);
    }
}
