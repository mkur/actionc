//! Facts for one acyclic walk. The driver owns the body at its stable index
//! and visits it once. Nothing here outlives that walk or authorizes a late edit.
use super::*;
use crate::mir6502::analysis::known_callees::MirCalleeEntryFact;
use crate::mir6502::materialize::branch_storage;
use crate::mir6502::runtime_contracts::error;
use std::sync::Arc;

struct Ready {
    index: usize,
    children: BTreeSet<RoutineId>,
    plan: branch_storage::Plan,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Mask([u64; 4]);
impl Mask {
    fn insert(&mut self, byte: u8) {
        self.0[usize::from(byte / 64)] |= 1u64 << (byte % 64);
    }
    fn from_bytes(bytes: impl Iterator<Item = u8>) -> Self {
        let mut result = Self::default();
        for b in bytes {
            result.insert(b);
        }
        result
    }
}

// Coverage belongs to each query. A saved scratch byte may still be read
// during the invocation even when its incoming value survives every return.
#[derive(Debug, Default, PartialEq, Eq)]
struct Footprint {
    inputs: Option<Mask>,
    during: Option<Mask>,
    changed: Option<Mask>,
    stack: Option<i8>,
}

pub(in crate::mir6502) struct Published {
    origin: u16,
    fuse_branches: bool,
    checked_handlers: bool,
    pub(in crate::mir6502) exits: Summaries,
    pub(in crate::mir6502) entries: BTreeMap<RoutineId, Option<Arc<MirCalleeEntryFact>>>,
    footprints: BTreeMap<RoutineId, Footprint>,
    waiting: BTreeMap<RoutineId, Ready>,
}

impl Published {
    pub(in crate::mir6502) fn new(p: &MirProgram, origin: u16, fuse_branches: bool) -> Self {
        Self {
            origin,
            fuse_branches,
            checked_handlers: false,
            exits: Summaries::scheduled(p, origin),
            entries: Default::default(),
            footprints: Default::default(),
            waiting: Default::default(),
        }
    }
    pub(in crate::mir6502) fn publish(
        &mut self,
        p: &MirProgram,
        index: usize,
        trace: &Trace,
    ) -> usize {
        let remaining = self.queue(p, index, trace);
        self.require(p, p.routines[index].id, trace);
        remaining.local
    }

    /// Keep spill reservations current while delaying the memory summary
    /// until a caller needs it. Shared table producers may lower in between.
    pub(in crate::mir6502) fn queue(
        &mut self,
        p: &MirProgram,
        index: usize,
        trace: &Trace,
    ) -> branch_storage::SpillBudget {
        let r = &p.routines[index];
        // A missing child includes self recursion and unfinished SCCs.
        // Leave the entire chain opaque to residence queries.
        let mut children = BTreeSet::new();
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            // A site can prove its own continuation during placement. The
            // raw dispatcher body alone cannot certify this routine to its
            // callers, e.g. it misses InputC's CIO workspace and callback.
            if let Some(runtime) = error::context_runtime(op) {
                if !self.checked_handlers {
                    if let Some(id) = error::installed_handler(p, runtime, self.origin) {
                        self.require(p, id, trace);
                    }
                    self.exits.resolve_source_handlers(p);
                    self.checked_handlers = true;
                }
                if self.exits.handlers().continuation(r.id, op).is_none() {
                    trace.count("callee_first_open_dependencies", 1);
                    return branch_storage::SpillBudget::full(r);
                }
            }
            if let MirOp::Call { target: MirCallTarget::Routine(id), .. } = op {
                children.insert(*id);
            }
        }
        if children
            .iter()
            .any(|id| !self.waiting.contains_key(id) && !self.footprints.contains_key(id))
        {
            trace.count("callee_first_open_dependencies", 1);
            return branch_storage::SpillBudget::full(r);
        }
        // Decide spill capacity immediately. A synthetic machine-entry view
        // may shift instruction indices and cannot release installed slots.
        let plan = branch_storage::plan(r, self.fuse_branches);
        let remaining = if plan.spills.local < r.frame.spills.len()
            && r.blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(op, MirOp::MachineBlock { .. }))
        {
            branch_storage::SpillBudget::full(r)
        } else {
            plan.spills
        };
        assert!(
            self.waiting
                .insert(
                    r.id,
                    Ready {
                        index,
                        children,
                        plan
                    }
                )
                .is_none()
        );
        remaining
    }

    /// Publish the reachable bodies in postorder, including intermediates
    /// without storage candidates. Only previously queued children are legal.
    pub(in crate::mir6502) fn require(&mut self, p: &MirProgram, id: RoutineId, trace: &Trace) {
        let Some(root) = self.waiting.get(&id) else {
            return;
        };
        if root.children.is_empty() {
            let ready = self.waiting.remove(&id).unwrap();
            self.publish_ready(p, ready, trace);
            return;
        }
        let mut work = vec![(id, false)];
        while let Some((id, exit)) = work.pop() {
            if exit {
                let ready = self.waiting.remove(&id).unwrap();
                self.publish_ready(p, ready, trace);
            } else if let Some(body) = self.waiting.get(&id) {
                work.push((id, true));
                work.extend(body.children.iter().rev().map(|&child| (child, false)));
            }
        }
    }

    pub(in crate::mir6502) fn finish(&mut self, p: &MirProgram, trace: &Trace) {
        while let Some(&id) = self.waiting.keys().next() {
            self.require(p, id, trace);
        }
    }

    fn publish_ready(&mut self, p: &MirProgram, ready: Ready, trace: &Trace) {
        let Ready {
            index,
            children,
            plan,
        } = ready;
        let r = &p.routines[index];
        let pending = self.exits.pending.get(&r.id).copied().unwrap_or_default();
        self.exits
            .publish_scheduled(p, r, self.fuse_branches, trace, &plan);
        // Native buffer reviews walk the installed bodies again at the
        // caller's site. Keep their comparison writes on the same plan.
        if !plan.flags.is_empty() {
            self.exits.pending_flags.insert(r.id, plan.flags);
        }
        let entry = MirAcyclicEntryAnalysis::scheduled(
            p, r, self.origin, pending, self.exits.handlers().clone(), &self.entries,
        );
        let inputs = entry.as_ref().map(|e| Mask::from_bytes(e.observed_zp()));
        let fixed = self.exits.fixed_storage();
        let exit = self.exits.get(r.id).unwrap();
        let changed = matches!(exit.writes(), MirKnownMemoryWrites::Exact(_)).then(|| {
            Mask::from_bytes((0..=255).filter(|&b| {
                !exit
                    .writes()
                    .preserves_private_fixed_byte(MirFixedZpSlot(b), fixed)
            }))
        });
        let mut during = changed.filter(|_| {
            matches!(exit.reads(), MirKnownMemoryReads::Exact(_))
                && !r.effects.opaque
                && !r.frame.contains_source_asm
                && r.blocks.iter().all(|b| {
                    !matches!(
                        b.terminator,
                        MirTerminator::Unreachable | MirTerminator::Exit
                    )
                })
        });
        if let Some(mask) = &mut during {
            for b in 0..=255 {
                if exit.reads().may_read_caller_private_byte(b, fixed) {
                    mask.insert(b as u8);
                }
            }
            for slot in &r.frame.fixed_zero_page {
                mask.insert(slot.0);
            }
            for a in &r.frame.zero_page_allocations {
                for n in 0..a.size {
                    mask.insert(a.start.0.wrapping_add(n as u8));
                }
            }
        }
        for child in children {
            during = during
                .zip(self.footprints[&child].during)
                .map(|(mut a, b)| {
                    for (left, right) in a.0.iter_mut().zip(b.0) {
                        *left |= right;
                    }
                    a
                });
        }
        let stack = if !r.effects.opaque
            && !r.frame.contains_source_asm
            && !r.blocks.iter().flat_map(|b| &b.ops).any(|op| {
                matches!(
                    op,
                    MirOp::Call { .. } | MirOp::RuntimeHelper { .. } | MirOp::MachineBlock { .. }
                )
            }) {
            r.effects.stack_depth_delta
        } else {
            None
        };
        let f = Footprint {
            inputs,
            during,
            changed,
            stack,
        };
        trace.count("callee_first_publications", 1);
        trace.event("compiled-interface", || {
            serde_json::json!({"routine":r.id.0,"inputs":inputs.map(|m|m.0),
            "during":during.map(|m|m.0),"changed":changed.map(|m|m.0),"stack":stack})
        });
        assert!(self.footprints.insert(r.id, f).is_none());
        self.entries.insert(r.id, entry);
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_callee_first_separate_footprints() {
    use crate::mir6502 as mir;
    let input = mir::selection::transaction_tests::source(
        "BYTE x=$68 PROC PutByte() x=3 RETURN PROC Main() PutByte() RETURN",
    );
    let mut p = mir::materialize_program_with_origin_and_runtime(
        mir::lower_program(&input).unwrap(),
        &Default::default(),
        0x3000,
        crate::runtime::Runtime::Standalone,
    )
    .unwrap();
    let mut facts = Published::new(&p, 0x3000, true);
    let id = p.routines[0].id;
    p.routines[0]
        .frame
        .fixed_zero_page
        .push(MirFixedZpSlot(0xe4));
    facts.publish(&p, 0, &Trace::disabled());
    let f = &facts.footprints[&id];
    assert_eq!(f.changed, Some(Mask::from_bytes([0x68].into_iter())));
    assert_eq!(f.during, Some(Mask::from_bytes([0x68, 0xe4].into_iter())));
    let fresh = Summaries::analyze_for_source_homes(&p, 0x3000);
    assert_eq!(facts.exits.get(id), fresh.get(id));
}

#[cfg(test)]
impl Published {
    pub(in crate::mir6502) fn check(&self, p: &MirProgram) {
        // Recompute from independently bound code. No pending facts enter
        // the reference analysis.
        let mut resolved = p.clone();
        crate::mir6502::runtime::resolve_helpers(&mut resolved, crate::runtime::Runtime::Standalone).unwrap();
        let p = &resolved;
        let fresh = Summaries::analyze_for_source_homes(p, self.origin);
        // Independently select the eligible branches on a disposable body.
        // Only normal-return writes should use the result of that selection.
        let mut selected = p.clone();
        for r in &mut selected.routines {
            crate::mir6502::materialize::branch_storage::select_reference(r, self.fuse_branches);
        }
        let writes = Summaries::analyze_for_source_homes(&selected, self.origin);
        let mut entries = MirAcyclicEntryAnalysis::at_origin(p, self.origin)
            .with_handlers(fresh.handlers().clone());
        for (&id, fact) in &self.entries {
            if let Some(f) = fact {
                let other = entries
                    .analyze(id)
                    .unwrap_or_else(|| panic!("missing fresh entry {id:?}"));
                assert_eq!(other.inputs, f.inputs, "{id:?}");
                assert!(
                    other.observed_zp().eq(f.observed_zp()),
                    "changed observations {id:?}"
                );
            }
            let a = self.exits.get(id).unwrap();
            let b = fresh.get(id).unwrap();
            if !matches!(a.writes(), MirKnownMemoryWrites::Unknown) {
                assert_eq!(a.writes(), writes.get(id).unwrap().writes(), "exit writes {id:?}");
            }
            if !matches!(a.reads(), MirKnownMemoryReads::Unknown) {
                assert_eq!(a.reads(), b.reads(), "exit reads {id:?}");
            }
            for reg in [MirReg::X, MirReg::Y] {
                assert!(
                    !a.preserves_register(reg) || b.preserves_register(reg),
                    "preservation {id:?}"
                );
            }
        }
    }
}
