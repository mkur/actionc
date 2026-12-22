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

use crate::mir6502::trace::Trace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::mir6502) enum Consumer {
    CaptureOnly,
    PointerReads,
    NamedHomes,
}

/// Only these consumers have separate proofs for call lifetimes. Global
/// alias queries (e.g. spill pruning) still use the raw machine inventory.
#[derive(Default)]
pub(in crate::mir6502) struct Observations {
    pub capture_body: Option<RoutineId>,
    pub unknown_capture: bool,
    // Capture reads are nested prefixes starting at $A0. The first three
    // bytes are defined from registers before the indexed copy.
    pub capture_bytes: u16,
    work: BTreeSet<RoutineId>,
}

impl Observations {
    pub(in crate::mir6502) fn collect(p: &MirProgram, consumer: Consumer, trace: &Trace) -> Self {
        let mut result = Self::default();
        let declared = p
            .runtime_helpers
            .iter()
            .find(|h| h.helper == MirRuntimeHelper::SArgs);
        if declared.is_none() && (consumer != Consumer::NamedHomes || p.machine_blocks.is_empty())
        {
            return result;
        }
        let entries = Entries::collect(p);
        if let Some(helper) = declared {
            let selected = selected_helper(p, MirRuntimeHelper::SArgs).is_some();
            let mut covered = BTreeSet::new();
            if let MirRuntimeHelperTarget::Routine(id) = helper.target {
                covered.insert(id);
                entries.close(&mut covered);
            }
            result.unknown_capture = !selected
                || entries.captures.is_empty()
                || matches!(helper.target, MirRuntimeHelperTarget::Routine(id) if !covered.contains(&id));
            for site in &entries.captures {
                let capture = sargs_capture(p, site.owner, site.op);
                if let Some(summary) = capture {
                    result.capture_bytes = result.capture_bytes.max(summary.inputs.len() as u16);
                } else {
                    result.unknown_capture = true;
                }
                trace.event("runtime-observation", || {
                    serde_json::json!({
                        "consumer":format!("{consumer:?}"),"operation":"SArgs",
                        "routine":site.owner.name,"site":format!("{:?}",site.site),
                        "target":format!("{:?}",helper.target),"input_bytes":result.capture_bytes,
                        "covered":!result.unknown_capture,
                    })
                });
            }
            if !result.unknown_capture {
                result.capture_body = covered.pop_first();
            }
        }
        if consumer == Consumer::NamedHomes {
            result.work = entries.named_work(p, trace);
        }
        result
    }

    /// This discharges literal ABI operands in a reviewed machine block.
    /// Direct source accesses and all projected buffers remain independent.
    pub(in crate::mir6502) fn invocation_byte(
        &self,
        owner: RoutineId,
        base: u16,
        size: u16,
    ) -> bool {
        size != 0
            && base >= 0xa0
            && u32::from(base) + u32::from(size) <= 0xa4
            && self.work.contains(&owner)
    }
}

impl Entries<'_> {
    fn named_work(&self, p: &MirProgram, trace: &Trace) -> BTreeSet<RoutineId> {
        let mut work = BTreeSet::new();
        let mut rejected = BTreeSet::new();
        for usage in &self.calls {
            let MirOp::Call {
                target: MirCallTarget::Routine(id),
                ..
            } = usage.op
            else {
                continue;
            };
            let Some(binding) = library::current_binding(p, usage.op) else {
                continue;
            };
            let blocks = matches!(
                binding.kind,
                Some(
                    MirLibraryRoutine::MoveBlock
                        | MirLibraryRoutine::SetBlock
                        | MirLibraryRoutine::Zero
                )
            ) && library_invocation(p, usage.op).is_some();
            if blocks {
                work.insert(*id);
                // Zero loads the fill byte and falls directly into SetBlock.
                if binding.kind == Some(MirLibraryRoutine::Zero) {
                    if let Some(body) = &binding.implementation {
                        for &(from, to) in &body.adjacent_entries {
                            if from == *id {
                                work.insert(to);
                            }
                        }
                    }
                }
            } else {
                rejected.insert(*id);
            }
            trace.event("runtime-observation", || {
                serde_json::json!({
                    "consumer":"NamedHomes","operation":binding.interface.name,
                    "routine":usage.owner.name,"site":format!("{:?}",usage.site),
                    "target":id.0,"reviewed_work":blocks,"bytes":[160,163]
                })
            });
        }
        work.retain(|id| !rejected.contains(id));
        self.close(&mut work);
        work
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
    #[test]
    fn provider_projection_scopes_scratch_to_the_reviewed_consumer() {
        let source = "
    PROC Main() MoveBlock($A0,$702,5) RETURN";
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let p = super::super::tests::program(source, runtime);
            let entries = Entries::collect(&p);
            let op = entries.calls[0].op;
            let summary = library_invocation(&p, op).unwrap();
            assert_eq!(summary.buffers.len(), 2);
            let homes = Observations::collect(&p, Consumer::NamedHomes, &Trace::disabled());
            let scratch = Observations::collect(&p, Consumer::PointerReads, &Trace::disabled());
            if let MirOp::Call {
                target: MirCallTarget::Routine(id),
                ..
            } = op
            {
                assert!(homes.invocation_byte(*id, 0xa0, 2));
                assert!(!homes.invocation_byte(*id, 0xa3, 2));
                assert!(!scratch.invocation_byte(*id, 0xa0, 2));
                let mut changed = p.clone();
                let body = library::current_binding(&p, op)
                    .unwrap()
                    .implementation
                    .as_ref()
                    .unwrap();
                let first = body.machines[0].id;
                changed
                    .machine_blocks
                    .iter_mut()
                    .find(|m| m.id == first)
                    .unwrap()
                    .items
                    .push(MirMachineItem::Byte(0xea));
                let stale =
                    Observations::collect(&changed, Consumer::NamedHomes, &Trace::disabled());
                assert!(!stale.invocation_byte(*id, 0xa0, 2));
            } else {
                assert!(homes.work.is_empty());
            }
        }
    }

    #[test]
    fn provider_capture_requires_all_sites_and_preserves_every_abi_lane() {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            for n in [5, 8, 12, 13, 14, 96] {
                let args = (0..n)
                    .map(|i| format!("arg{i}"))
                    .collect::<Vec<_>>()
                    .join(",");
                let source = format!(
                    "PROC Small(BYTE a,b,c,d,e) RETURN PROC Big(BYTE {args}) RETURN PROC Main() RETURN"
                );
                let mut p = super::super::tests::program(&source, runtime);
                let read = |p: &MirProgram| {
                    Observations::collect(p, Consumer::PointerReads, &Trace::disabled())
                };
                let obs = read(&p);
                assert!(!obs.unknown_capture, "{runtime:?} {n}");
                assert_eq!(obs.capture_bytes, n);
                assert_eq!(obs.capture_body.is_some(), runtime == Runtime::Standalone);
                let r = p.routines.iter_mut().find(|r| r.name == "Small").unwrap();
                for op in r.blocks.iter_mut().flat_map(|b| &mut b.ops) {
                    if let MirOp::SArgsCapture { byte_count, .. } = op {
                        *byte_count = 4;
                    }
                }
                let obs = read(&p);
                assert!(obs.unknown_capture);
                assert_eq!(obs.capture_body, None);
            }
        }
    }
}
