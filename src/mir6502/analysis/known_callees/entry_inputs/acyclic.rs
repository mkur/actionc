//! Actual native entry composition with certified machine leaves, scoped to one program.
use super::*;

pub(in crate::mir6502) struct MirAcyclicEntryAnalysis<'a> {
    program: &'a MirProgram,
    origin: Option<u16>,
    handlers: Arc<HandlerContexts>,
    pending: Pending,
    routines: BTreeMap<RoutineId, &'a MirRoutine>,
    entries: BTreeMap<RoutineId, Option<Arc<MirCalleeEntryFact>>>,
    visiting: BTreeSet<RoutineId>,
    failures: BTreeMap<RoutineId, (RoutineId, Option<MirSite>, &'static str)>,
}

impl<'a> MirAcyclicEntryAnalysis<'a> {
    pub fn new(program: &'a MirProgram) -> Self {
        Self {
            program,
            origin: None,
            handlers: Default::default(),
            pending: Pending::default(),
            routines: program.routines.iter().map(|r| (r.id, r)).collect(),
            entries: BTreeMap::new(),
            visiting: BTreeSet::new(),
            failures: BTreeMap::new(),
        }
    }

    pub fn at_origin(program: &'a MirProgram, origin: u16) -> Self {
        Self { origin: Some(origin), ..Self::new(program) }
    }

    pub fn with_handlers(mut self, handlers: Arc<HandlerContexts>) -> Self {
        self.handlers = handlers;
        self
    }

    /// Compose one completed routine using the same entry rules as the
    /// independent DFS. Direct children must already have an answer, even
    /// when that answer is unknown. Never descend into an unfinished body.
    pub(in crate::mir6502) fn scheduled(
        program: &'a MirProgram,
        routine: &'a MirRoutine,
        origin: u16,
        pending: Pending,
        handlers: Arc<HandlerContexts>,
        children: &BTreeMap<RoutineId, Option<Arc<MirCalleeEntryFact>>>,
    ) -> Option<Arc<MirCalleeEntryFact>> {
        let mut routines = BTreeMap::from([(routine.id, routine)]);
        let mut entries = BTreeMap::new();
        for op in routine.blocks.iter().flat_map(|b| &b.ops) {
            if let MirOp::Call { target: MirCallTarget::Routine(id), .. } = op {
                entries.insert(*id, children.get(id)?.clone());
                routines.insert(*id, program.routines.iter().find(|r| r.id == *id)?);
            }
        }
        Self {
            program, origin: Some(origin), handlers, pending, routines, entries,
            visiting: Default::default(), failures: Default::default(),
        }.compose(routine.id)
    }

    pub fn analyze(&mut self, target: RoutineId) -> Option<Arc<MirCalleeEntryFact>> {
        if let Some(entry) = self.entries.get(&target) { return entry.clone(); }
        if !self.visiting.insert(target) {
            self.failures.insert(target, (target, None, "recursive native call dependency"));
            return None;
        }
        let result = self.compose(target);
        if result.is_none() {
            self.failures.entry(target).or_insert((target, None, "uncertified native entry"));
        }
        self.visiting.remove(&target);
        self.entries.insert(target, result.clone());
        result
    }

    pub fn failure(&self, target: RoutineId) -> Option<(RoutineId, Option<MirSite>, &'static str)> {
        self.failures.get(&target).copied()
    }

    pub fn cached(&self, target: RoutineId) -> Option<&MirCalleeEntryFact> {
        self.entries.get(&target)?.as_deref()
    }

    fn compose(&mut self, target: RoutineId) -> Option<Arc<MirCalleeEntryFact>> {
        let routine = *self.routines.get(&target)?;
        if !matches!(routine.abi, MirRoutineAbi::Action | MirRoutineAbi::ActionObservable) {
            return None;
        }
        let ordinary_globals_above_zp = self.origin.is_some_and(|origin| origin >= 0x100);
        let literal_capture = ordinary_globals_above_zp
            && super::super::literal_entry_capture(self.program, routine).is_some();
        let reviewed = |op| ordinary_globals_above_zp
            && block_reviews::reviewed_call_block_at(self.program, routine, op).is_some();
        if !literal_capture
            && let Some(site) = routine.blocks.iter().find_map(|b| b.ops.iter().position(|op|
            matches!(op, MirOp::MachineBlock { .. }) && !reviewed(op)).map(|op_index|
                MirSite::Op { block: b.id, op_index }))
        {
            // The leaf contributes only its matched caller obligations. Its own
            // implementation matcher certifies that the complete body is covered.
            let fact = MirCalleeEntryFact::analyze_with_dependencies(self.program, target,
                MirCalleeEntryStage::ActualEntry, Some(BTreeMap::new()), self.origin, &self.handlers, self.pending).map(Arc::new);
            if fact.is_none() {
                self.failures.insert(target, (target, Some(site), "uncertified machine leaf entry"));
            }
            return fact;
        }
        let mut targets = BTreeSet::new();
        for (site, op) in routine.blocks.iter().flat_map(|b| b.ops.iter().enumerate()
            .map(|(op_index, op)| (MirSite::Op { block: b.id, op_index }, op))) {
            match op {
                _ if entry_invocation(self.program, routine, op, self.origin, &self.handlers, self.pending).is_some() => {},
                MirOp::MachineBlock { .. } if literal_capture || reviewed(op) => {},
                MirOp::Call { target: MirCallTarget::Routine(id), args, .. } => {
                    let callee = self.routines.get(id)?;
                    if let Err(reason) = crate::mir6502::abi::canonical_call_lanes(callee, args)
                        .and_then(|_| crate::mir6502::abi::validate_direct_call_result(callee, op)) {
                        self.failures.insert(target, (target, Some(site), reason));
                        return None;
                    }
                    targets.insert(*id);
                }
                MirOp::Call { .. } | MirOp::RuntimeHelper { .. } | MirOp::MachineBlock { .. }
                    | MirOp::SArgsCapture { .. } | MirOp::Barrier { .. } => {
                        self.failures.insert(target, (target, Some(site), "unsupported native call closure operation"));
                        return None;
                    },
                _ => {},
            }
        }
        let mut dependencies = BTreeMap::new();
        for id in targets {
            let Some(fact) = self.analyze(id) else {
                if let Some(failure) = self.failure(id) { self.failures.insert(target, failure); }
                return None;
            };
            dependencies.insert(id, fact);
        }
        MirCalleeEntryFact::analyze_with_dependencies(self.program, target,
            MirCalleeEntryStage::ActualEntry, Some(dependencies), self.origin, &self.handlers, self.pending).map(Arc::new)
    }
}

/// Find candidate slots supplied on every reachable normal return, using the
/// caller's transfer domain (physical definitions or available ABI values).
pub(super) fn slots_defined_on_all_returns(
    routine: &MirRoutine, cfg: &MirCfg,
    transfers: &BTreeMap<crate::mir6502::ir::MirBlockId, MirHomeBlockTransfers>,
    slots: &BTreeSet<u8>,
) -> BTreeSet<u8> {
    if slots.is_empty() || !routine.blocks.iter().any(|b|
        cfg.reachable().contains(&b.id) && matches!(b.terminator, MirTerminator::Return))
    {
        return BTreeSet::new();
    }
    let mut definitions = transfers.clone();
    for block in &routine.blocks {
        let transfers = definitions.get_mut(&block.id).unwrap();
        for op in &mut transfers.ops { op.reads.clear(); }
        transfers.terminator.reads.clear();
        if matches!(block.terminator, MirTerminator::Return) {
            transfers.terminator.reads.extend(slots.iter().map(|s|
                MirHomeByte::FixedZeroPage(MirFixedZpSlot(*s))));
        }
    }
    let proof = MirHomeLiveness::analyze_transfers(routine, cfg, definitions);
    let Some(live) = cfg.entry().and_then(|entry| proof.live_in(entry)) else { return BTreeSet::new(); };
    slots.iter().copied().filter(|s| !live.contains(MirHomeByte::FixedZeroPage(MirFixedZpSlot(*s)))).collect()
}

#[cfg(test)]
mod tests;
