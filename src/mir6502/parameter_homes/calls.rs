//! Candidate-local call facts for resident storage. The borrowed program fixes
//! the representation; construction never imports another candidate's summaries.
use super::*;
use crate::mir6502::analysis::known_callees::{
    MirAcyclicEntryAnalysis, MirCalleeEntryFact, MirKnownCalleeSummaries, MirKnownMemoryWrites,
};
use crate::mir6502::analysis::sites::MirSite;
use std::collections::BTreeMap;
use crate::mir6502::runtime_contracts::error::{self, ErrorVector};

pub(in crate::mir6502) struct ResidenceCalls<'a> {
    program: &'a MirProgram,
    known: std::borrow::Cow<'a, MirKnownCalleeSummaries>,
    entries: BTreeMap<RoutineId, Option<Arc<MirCalleeEntryFact>>>,
    reviewed_fingerprints: BTreeMap<RoutineId, Option<u64>>,
    published: Option<&'a crate::mir6502::selection::interface::compiled::Published>,
    acyclic: Option<MirAcyclicEntryAnalysis<'a>>,
    error_vectors: std::collections::HashMap<crate::runtime::Runtime, Option<ErrorVector>>,
    origin: Option<u16>,
    stage: MirCalleeEntryStage,
}

impl<'a> ResidenceCalls<'a> {
    pub fn new(program: &'a MirProgram, stage: MirCalleeEntryStage) -> Self {
        Self::with_entries(program, stage, None)
    }

    fn with_entries(program: &'a MirProgram, stage: MirCalleeEntryStage, origin: Option<u16>) -> Self {
        let known = if let Some(origin) = origin {
            MirKnownCalleeSummaries::analyze_for_source_homes(program, origin)
        } else {
            MirKnownCalleeSummaries::analyze_for_residence(program)
        };
        Self::with_facts(program, stage, origin, std::borrow::Cow::Owned(known))
    }

    fn with_facts(program: &'a MirProgram, stage: MirCalleeEntryStage, origin: Option<u16>,
        known: std::borrow::Cow<'a, MirKnownCalleeSummaries>) -> Self {
        let acyclic = origin.map(|origin| MirAcyclicEntryAnalysis::at_origin(program, origin)
            .with_handlers(known.handlers().clone()));
        Self {
            program,
            known,
            entries: BTreeMap::new(),
            error_vectors: Default::default(),
            reviewed_fingerprints: BTreeMap::new(),
            published: None,
            acyclic,
            origin,
            stage,
        }
    }

    pub(super) fn compiled(
        program: &'a MirProgram,
        published: &'a crate::mir6502::selection::interface::compiled::Published,
        origin: u16,
    ) -> Self {
        // with_facts builds a DFS index only for full-program analyses.
        let mut calls = Self::with_facts(program, MirCalleeEntryStage::ActualEntry, None,
            std::borrow::Cow::Borrowed(&published.exits));
        calls.origin = Some(origin);
        calls.published = Some(published);
        calls
    }

    /// Explicit opt-in for source-home discovery and validation of supplied
    /// bindings. Spill discovery and planned handoff retain the leaf contract.
    #[cfg(test)]
    pub fn with_acyclic(program: &'a MirProgram, stage: MirCalleeEntryStage) -> Self {
        Self::at_origin(program, stage, 0)
    }

    #[cfg_attr(test, track_caller)]
    pub fn at_origin(program: &'a MirProgram, stage: MirCalleeEntryStage, origin: u16) -> Self {
        #[cfg(test)]
        crate::mir6502::analysis::known_callees::census::homes::record(program, origin, stage);
        Self::with_entries(program, stage, Some(origin))
    }

    /// Fixed operand bytes are reserved even when the source value dies at the
    /// block. Symbolic cells are pinned by address control and rechecked at layout.
    pub(super) fn block_operand_bytes(&self, routine: &MirRoutine, op: &MirOp) -> Option<BTreeSet<u8>> {
        let MirOp::MachineBlock { id, effects } = op else { return None };
        if !effects.opaque || !routine.frame.block_reviews.contains_key(id) { return None; }
        let machine = self.program.machine_blocks.iter().find(|m| m.id == *id)?;
        let obs = crate::mir6502::analysis::known_callees::reviewed_block(routine, machine)?;
        let mut fixed = BTreeSet::new();
        for access in obs.direct.reads.iter().chain(&obs.direct.writes) {
            if matches!(access.address.base, MirMem::Local { .. }) { continue; }
            for range in access.resolve(self.program, routine.id, None)? {
                let base = crate::mir6502::analysis::known_callees::fixed_storage_address(self.program, &range.base)?;
                fixed.extend((0..range.bytes).filter_map(|n| u8::try_from(base.wrapping_add(n)).ok()));
            }
        }
        Some(fixed)
    }

    fn pending(&self, id: RoutineId) -> crate::mir6502::runtime_contracts::Pending {
        self.known.pending.get(&id).copied().unwrap_or_default()
    }

    pub fn sargs_capture(&self, routine: &MirRoutine, op: &MirOp) -> Option<crate::mir6502::runtime_contracts::CaptureSummary> {
        if !self.program.routines.iter().any(|r| std::ptr::eq(r, routine)) { return None; }
        crate::mir6502::runtime_contracts::sargs_capture(self.program, routine, op)
    }

    pub(super) fn plan_writer_homes(&mut self, selected: &MirRoutine, planned: &MirRoutine) {
        self.known.to_mut().plan_writer_homes(self.program, selected, planned);
    }

    fn entry(&mut self, target: RoutineId) -> Option<Arc<MirCalleeEntryFact>> {
        if let Some(facts) = self.published {
            return facts.entries.get(&target)?.clone();
        }
        if let Some(analysis) = &mut self.acyclic { return analysis.analyze(target); }
        self.entries.entry(target).or_insert_with(||
            MirCalleeEntryFact::analyze(self.program, target, self.stage).map(Arc::new)).clone()
    }

    /// A transitive summary can point into a deeper callee. Keep its site
    /// separate from the caller's retained or expanded operation.
    pub(super) fn write_blocker(&self, call: &MirOp) -> Option<(RoutineId, MirSite, &'static str)> {
        let MirOp::Call { target, .. } = call else { return None };
        self.known.for_target(target)?.write_blocker
    }

    /// Diagnostics read already established facts; tracing does not run analysis.
    pub fn entry_description(&self, call: &MirOp) -> Option<String> {
        use crate::mir6502::runtime_contracts::library;
        let runtime = error::entry(self.program, call).map(|(_, rt)| rt)
            .or_else(|| library::cio_runtime(self.program, call));
        if let Some(runtime) = runtime {
            let proof = self.error_vectors.get(&runtime).and_then(Option::as_ref);
            let handler = match proof {
                _ if error::fixed_default_call(call) => "default error vector exits".to_owned(),
                Some(proof) if proof.handler.is_none() => "inherited error vector, terminal with an exiting launch handler".to_owned(),
                Some(proof) => {
                    let id = proof.handler?;
                    let name = &self.program.routines.iter().find(|r| r.id == id)?.name;
                    if let Some((reads, writes)) = error::exact_accesses(&self.known, id) {
                        let zp = |cells: &[MirMem]| -> Option<BTreeSet<u8>> {
                            let origin = self.origin?;
                            let mut bytes = BTreeSet::new();
                            for mem in cells {
                                bytes.extend(error::handler_zp_byte(&self.known, mem, origin).ok()?);
                            }
                            Some(bytes)
                        };
                        match (zp(reads), zp(writes)) {
                            (Some(r), Some(w)) => format!("handler {name}, ZP reads {r:02X?}, writes {w:02X?}"),
                            _ => format!("handler {name}, unresolved physical footprint"),
                        }
                    } else { format!("handler {name}, unbounded ZP effects") }
                }
                None => "unresolved error vector".to_owned(),
            };
            if let Some(transfer) = library::reviewed_cio_transfer(self.program, call) {
                use crate::callee6502::sys_cio::CioBuffer;
                let formatter = match transfer.buffer {
                    CioBuffer::IntegerOutput { uses_fpp: true, .. } => "CToStr formatter workspace, ",
                    CioBuffer::IntegerOutput { uses_fpp: false, .. } => "integer CARD formatter workspace, ",
                    _ => "",
                };
                return Some(format!("reviewed SYS CIO transfer {transfer:?}, CIO preserves application ZP, {formatter}{handler}"));
            }
            if let Some(boundary) = library::graphics_cio_boundary(self.program, call) {
                return Some(format!("reviewed graphics wrapper, CIO boundary {boundary}, {handler}"));
            }
            return Some(handler);
        }
        if let Some([ifp, fasc]) = crate::mir6502::runtime_contracts::library::reviewed_decimal_routine(self.program, call)
            .and_then(|routine| routine.fpp_services())
        {
            return Some(format!("reviewed SYS formatter with IFP ${ifp:04X} and FASC ${fasc:04X}, destination proof required"));
        }
        let MirOp::Call { target: MirCallTarget::Routine(target), .. } = call else { return None; };
        if let Some(current) = self.reviewed_fingerprints.get(target) {
            return Some(match current {
                Some(hash) => format!("{} current fingerprint {hash:016x}", if self.program.routines.iter().any(|r| r.id == *target && r.frame.callee_review.is_some()) { "reviewed-6502" } else { "abi-inputs-only" }),
                None => "body outside abi-inputs-only review scope".into(),
            });
        }
        if let Some(analysis) = &self.acyclic {
            if let Some((id, site, reason)) = analysis.failure(*target) {
                let name = self.program.routines.iter().find(|r| r.id == id).map(|r| r.name.as_str());
                return Some(format!("{name:?} ({id:?}) at {site:?}: {reason}"));
            }
            if let Some((id, site, reason)) = self.write_blocker(call) {
                let name = self.program.routines.iter().find(|r| r.id == id).map(|r| r.name.as_str());
                return Some(format!("{name:?} ({id:?}) at {site:?}: {reason}"));
            }
            return analysis.cached(*target).map(|f| format!("{}: {:?}", f.source.name, f.inputs));
        }
        self.entries.get(target)?.as_ref().map(|f| format!("{}: {:?}", f.source.name, f.inputs))
    }

    fn selected_error_handler(&mut self, caller: &MirRoutine, runtime: crate::runtime::Runtime)
        -> Result<Option<RoutineId>, &'static str> {
        let origin = self.origin.ok_or("unknown handler image origin")?;
        let proof = self.error_vectors.entry(runtime).or_insert_with(||
            ErrorVector::analyze(self.program, runtime, origin, Some(&self.known)));
        proof.as_ref().filter(|p| p.reachable.contains(&caller.id)).map(|p| p.handler)
            .ok_or("unresolved installed error handler")
    }

    fn callback_accesses(&mut self, caller: &MirRoutine, handler: RoutineId, supplied: &[MirParamLane], returns: bool)
        -> Result<(BTreeSet<u8>, Vec<MirMem>), &'static str> {
        if handler == caller.id { return Err("recursive error handler"); }
        let fact = self.entry(handler).ok_or("unknown error handler inputs")?;
        handoff::register_inputs_supplied(&fact, supplied)?;
        let origin = self.origin.ok_or("unknown handler image origin")?;
        let (reads, writes) = error::exact_accesses(&self.known, handler).ok_or("unbounded error handler footprint")?;
        let mut inputs: BTreeSet<_> = fact.observed_zp().collect();
        for mem in reads { inputs.extend(error::handler_zp_byte(&self.known, mem, origin)?); }
        let writes = if returns { writes } else { &[] };
        for mem in writes { error::handler_zp_byte(&self.known, mem, origin)?; }
        Ok((inputs, writes.to_vec()))
    }

    fn handler_accesses(&mut self, caller: &MirRoutine, call: &MirOp)
        -> Result<(BTreeSet<u8>, MirKnownMemoryWrites), &'static str> {
        use crate::callee6502::sys_error::ErrorEntry;
        let (kind, runtime) = error::entry(self.program, call).ok_or("unreviewed error dispatcher")?;
        if error::fixed_default_call(call) {
            // A terminal reporter can observe ZP before exiting. There are no
            // writes on a path back to the caller.
            return Ok(((0..=u8::MAX).collect(), MirKnownMemoryWrites::Exact(vec![])));
        }
        let handler = self.selected_error_handler(caller, runtime)?.ok_or("unresolved installed error handler")?;
        let MirOp::Call { args, .. } = call else { return Err("unreviewed error dispatcher"); };
        let supplied = if kind == ErrorEntry::Error {
            let mut lanes = Vec::new();
            for arg in args {
                lanes.extend(super::super::abi::physical_lanes(&arg.home, arg.width).ok_or("invalid error argument")?);
            }
            lanes
        } else {
            [MirReg::A, MirReg::X, MirReg::Y].map(MirParamLane::Reg).to_vec()
        };
        let (mut inputs, mut writes) = self.callback_accesses(caller, handler, &supplied, kind != ErrorEntry::Panic)?;
        error::returning_dispatch(kind, runtime, &mut inputs, &mut writes);
        Ok((inputs, MirKnownMemoryWrites::Exact(writes)))
    }

    // ChkErr supplies the status registers to the handler on error. A stock
    // exiting handler contributes no writes on a path back to the caller.
    fn cio_handler_accesses(&mut self, caller: &MirRoutine, call: &MirOp)
        -> Result<(BTreeSet<u8>, Vec<MirMem>), &'static str> {
        let MirOp::Call { abi, .. } = call else { return Err("unreviewed CIO entry"); };
        let binding = abi.library.as_ref().ok_or("unreviewed CIO entry")?;
        if binding.error_vector == ErrorVectorContract::FixedDefault {
            return Ok((BTreeSet::new(), vec![]));
        }
        match self.selected_error_handler(caller, binding.runtime)? {
            Some(handler) => self.callback_accesses(caller, handler,
                &[MirReg::A, MirReg::X, MirReg::Y].map(MirParamLane::Reg), true),
            None if binding.error_vector == ErrorVectorContract::InitiallyExits => Ok((BTreeSet::new(), vec![])),
            None => Err("unknown returning launch error handler"),
        }
    }

    /// Validate the ordinary call boundary even when no resident value survives
    /// invocation. This grants no preservation or entry facts to other consumers.
    pub fn inputs(&mut self, call: &MirOp) -> Result<BTreeSet<u8>, &'static str> {
        self.check_inputs(call, false)
    }

    pub(super) fn inputs_at(
        &mut self, routine: &MirRoutine, site: MirSite, call: &MirOp,
    ) -> Result<BTreeSet<u8>, &'static str> {
        use crate::mir6502::runtime_contracts::library;
        if self.stage == MirCalleeEntryStage::ActualEntry {
            if error::entry(self.program, call).is_some() {
                return self.handler_accesses(routine, call).map(|(inputs, _)| inputs);
            }
            if library::has_cio_entry(self.program, call) {
                let mut handler_inputs = Vec::new();
                if library::reviewed_cio_transfer(self.program, call)
                    .and_then(|t| t.reviewed_return_workspace())
                    .is_some()
                    && let Ok((inputs, _)) = self.cio_handler_accesses(routine, call)
                {
                    handler_inputs.extend(inputs);
                }
                let entry = library::residence::cio_entry_with_handler(
                    self.program, call, &handler_inputs, false,
                ).ok_or("unreviewed SYS CIO entry")?;
                return Ok(entry.homes.reads.into_iter().filter_map(|home| match home {
                    crate::mir6502::analysis::effects::MirHomeByte::FixedZeroPage(slot) => Some(slot.0),
                    _ => None,
                }).collect());
            }
            let scheduled = self.published.map(|p| &p.exits);
            if library::invocation_with_homes(self.program, routine, site, call, self.origin, scheduled).is_some() {
                return Ok(BTreeSet::new());
            }
            if let Some(entry) = self.origin.and_then(|origin|
                library::residence::native_io_entry_at(self.program, routine, site, call, origin, scheduled)) {
                return Ok(entry.homes.reads.into_iter().filter_map(|home| match home {
                    crate::mir6502::analysis::effects::MirHomeByte::FixedZeroPage(slot) => Some(slot.0),
                    _ => None,
                }).collect());
            }
        }
        self.inputs(call)
    }

    fn check_inputs(&mut self, call: &MirOp, require_entry: bool) -> Result<BTreeSet<u8>, &'static str> {
        if self.stage != MirCalleeEntryStage::ActualEntry {
            return Err("residence inputs require expanded callee facts");
        }
        if MirAtariFppService::from_canonical_call(call).is_some()
            || crate::mir6502::runtime_contracts::library_invocation(self.program, call).is_some() {
            return Ok(BTreeSet::new());
        }
        if crate::mir6502::runtime_contracts::library::graphics_cio_boundary(self.program, call).is_some() {
            return Err("unreviewed graphics CIO continuation");
        }
        if crate::mir6502::runtime_contracts::library::reviewed_cio_transfer(self.program, call).is_some() {
            return Err("unreviewed SYS CIO continuation");
        }
        if crate::mir6502::runtime_contracts::library::requires_argument_proof(self.program, call) {
            return Err("unproven SYS call argument or footprint");
        }
        if matches!(call, MirOp::RuntimeHelper { .. }) {
            return crate::mir6502::runtime_contracts::helper_invocation(self.program, call)
                .map(|_| BTreeSet::new()).ok_or("unsupported residence helper contract");
        }
        let MirOp::Call { target: MirCallTarget::Routine(target), args, .. } = call else {
            return Err("unknown or indirect residence call");
        };
        let callee = self.program.routines.iter().find(|r| r.id == *target)
            .ok_or("missing residence callee")?;
        let machine = callee.blocks.iter().flat_map(|b| &b.ops)
            .any(|op| matches!(op, MirOp::MachineBlock { .. }));
        if !matches!(callee.abi, MirRoutineAbi::Action | MirRoutineAbi::ActionObservable)
            || (machine && self.origin.is_none())
            || callee.blocks.iter().flat_map(|b| &b.ops)
            .any(|op| matches!(op, MirOp::Barrier { .. }) || (matches!(op, MirOp::SArgsCapture { .. }) && self.pending(callee.id).capture(self.program, callee, op).is_none())) {
            return Err("unsupported residence callee");
        }
        if self.origin.is_none() && callee.abi == MirRoutineAbi::ActionObservable
            && callee.blocks.iter().flat_map(|b| &b.ops).any(|op| matches!(op, MirOp::Call { .. })) {
            return Err("nonleaf observable residence entry");
        }
        let outgoing = super::super::abi::canonical_call_lanes(callee, args)?;
        super::super::abi::validate_direct_call_result(callee, call)?;
        let observable = callee.abi == MirRoutineAbi::ActionObservable;
        match self.entry(*target) {
            // Even a dead caller value may overwrite a physical byte the
            // callee observes through a buffer or uses as an implicit input.
            Some(entry) if self.origin.is_some() => {
                handoff::register_inputs_supplied(&entry, &outgoing)?;
                return Ok(handoff::extra_observed_bytes(&entry, &outgoing).collect());
            }
            Some(entry) => handoff::inputs_supplied(&entry, &outgoing)?,
            None if callee.frame.callee_review.is_some() => {
                let review = callee.frame.callee_review.as_ref().unwrap();
                self.reviewed_fingerprints.entry(*target).or_insert_with(||
                    crate::mir6502::analysis::known_callees::body_fingerprint(self.program, callee, review.version()));
                return Err("missing reviewed assembly entry guarantee");
            }
            None if callee.frame.abi_inputs_only_review.is_some() => {
                self.reviewed_fingerprints.entry(*target).or_insert_with(||
                    crate::mir6502::analysis::known_callees::abi_inputs_review_fingerprint(self.program, callee));
                return Err("unknown residence callee entry");
            }
            // Observable and machine entries require an actual certificate,
            // including at dead boundaries. The absence of MIR call edges cannot
            // exclude hidden calls or implicit inputs in a machine payload.
            None if require_entry || observable || machine =>
                return Err("unknown residence callee entry"),
            None => {},
        }
        Ok(BTreeSet::new())
    }

    pub fn fixed_storage(&self) -> Arc<crate::mir6502::analysis::known_callees::MirFixedStorage> {
        self.known.fixed_storage().clone()
    }

    #[cfg(test)]
    pub fn writes(&mut self, call: &MirOp) -> Result<MirKnownMemoryWrites, &'static str> {
        self.writes_at(call, None)
    }

    /// A resident value crosses both outgoing argument setup and invocation.
    /// Use the same physical footprint when selecting and verifying a home.
    pub fn home_writes_at(&mut self, routine: &MirRoutine, site: MirSite, call: &MirOp)
        -> Result<MirKnownMemoryWrites, &'static str> {
        let mut writes = self.writes_at(call, Some((routine, site)))?;
        if let MirOp::Call { args, .. } = call {
            for arg in args {
                let lanes = super::super::abi::physical_lanes(&arg.home, arg.width)
                    .ok_or("unsupported outgoing argument lanes")?;
                for lane in lanes {
                    if let MirParamLane::ZeroPage(slot) = lane {
                        writes.record(MirMem::FixedZeroPage(slot));
                    }
                }
            }
        }
        Ok(writes)
    }

    fn writes_at(&mut self, call: &MirOp,
        site: Option<(&MirRoutine, crate::mir6502::analysis::sites::MirSite)>,
    ) -> Result<MirKnownMemoryWrites, &'static str> {
        if self.stage != MirCalleeEntryStage::ActualEntry {
            return Err("residence writes require expanded callee facts");
        }
        if error::entry(self.program, call).is_some() {
            let (caller, _) = site.ok_or("missing error call site")?;
            return self.handler_accesses(caller, call).map(|(_, writes)| writes);
        }
        use crate::mir6502::runtime_contracts::library;
        if let Some(writes) = library::residence::fixed_writes(self.program, call, self.origin) {
            return Ok(writes);
        }
        if let Some(transfer) = library::reviewed_cio_transfer(self.program, call)
            && let Some(workspace) = transfer.reviewed_return_workspace()
        {
            let (caller, _) = site.ok_or("missing CIO call site")?;
            if workspace.iter().any(|&(_, end)| self.origin.is_none_or(|origin| end >= origin)) {
                return Err("SYS wrapper workspace may overlap the image");
            }
            let (_, fixed) = self.cio_handler_accesses(caller, call)?;
            return library::residence::cio_writes(&transfer, workspace, self.origin, fixed)
                .ok_or("SYS wrapper workspace may overlap the image");
        }
        if let Some((routine, site)) = site
            && let Some(writes) = library::residence::writes_at(
                self.program, routine, site, call, self.origin, &self.known,
            )
        {
            return Ok(writes);
        }
        if library::has_cio_entry(self.program, call) {
            return Err(if error::fixed_default_call(call) {
                "unreviewed SYS wrapper return footprint"
            } else {
                "unbounded SYS wrapper or error handler writes"
            });
        }
        if MirAtariFppService::from_canonical_call(call).is_some() {
            return Ok(MirKnownMemoryWrites::Exact(MirAtariFppService::workspace()
                .map(|byte| MirMem::FixedZeroPage(MirFixedZpSlot(byte))).collect()));
        }
        let library = match site {
            Some((routine, site)) => crate::mir6502::runtime_contracts::library::library_invocation_at(self.program, routine, site, call, self.origin),
            None => crate::mir6502::runtime_contracts::library_invocation(self.program, call),
        };
        if let Some(s) = library {
            let values = site.and_then(|(routine, site)| {
                Some((crate::mir6502::runtime_contracts::buffers::argument_values(self.program, routine)?, site))
            });
            return Ok(s.normal_writes(self.program, call, values.as_ref().map(|(v, site)| (v, *site))));
        }
        if matches!(call, MirOp::RuntimeHelper { .. }) {
            return crate::mir6502::runtime_contracts::helper_invocation(self.program, call)
                .map(|s| MirKnownMemoryWrites::Exact(s.writes)).ok_or("unsupported residence helper contract");
        }
        let MirOp::Call {
            target: MirCallTarget::Routine(target),
            ..
        } = call
        else {
            return Err("unknown or indirect residence call");
        };
        let callee = self
            .program
            .routines
            .iter()
            .find(|r| r.id == *target)
            .ok_or("missing residence callee")?;
        if !matches!(callee.abi, MirRoutineAbi::Action | MirRoutineAbi::ActionObservable)
            || callee.blocks.iter().flat_map(|b| &b.ops).any(|op| {
                matches!(
                    op,
                    MirOp::Barrier { .. }
                ) || (matches!(op, MirOp::RuntimeHelper { .. }) && self.pending(callee.id).invocation(self.program, callee, op).is_none()) || (matches!(op, MirOp::SArgsCapture { .. }) && self.pending(callee.id).capture(self.program, callee, op).is_none()) || (self.origin.is_none() && matches!(op, MirOp::Call { .. } | MirOp::MachineBlock { .. }))
            })
        {
            return Err("unsupported residence callee");
        }
        let implicit_inputs = self.check_inputs(call, true)?;
        if site.is_none() && !implicit_inputs.is_empty() {
            return Err("extra-entry-fixed-byte");
        }
        let summary = self.known.get(*target).ok_or("missing residence callee summary")?;
        // A typed temporary can still denote a reviewed buffer here.
        // Argument staging can erase that provenance. Limit this proof to
        // operands that survive conversion to the physical call lanes.
        if self.published.is_some()
            && summary.reviewed_facts().is_some_and(|f| f.buffers.iter().any(|b| b.write))
            && let MirOp::Call { args, .. } = call
            && args.iter().any(|a| !matches!(a.value, MirValue::ConstU8(_) | MirValue::ConstU16(_)
                | MirValue::StaticAddr(_) | MirValue::GlobalAddr(_)))
        {
            return Err("buffer argument depends on unlowered staging");
        }
        let contextual_indexed = matches!(summary.writes(), MirKnownMemoryWrites::Unknown)
            && self.known.has_indexed_cell_writes(call);
        let projected;
        let writes = if self.origin.is_some() && (summary.needs_write_arguments() || contextual_indexed) {
            let (routine, site) = site.ok_or("missing residence write call site")?;
            // Discovery also visits retained calls, where the guard and
            // argument staging may still be unexpanded. Match a unique call
            // in the routine, or in a preserved block when the target repeats.
            // Final verification independently proves the expanded sites.
            let (routine, site, call) = if contextual_indexed
                && let Some(actual) = self.program.routines.iter().find(|r| r.id == routine.id)
                && !std::ptr::eq(actual, routine)
            {
                let pair = |block| {
                    unique_call(routine, *target, block).zip(unique_call(actual, *target, block))
                };
                let (_, (site, call)) = pair(None)
                    .or_else(|| match site {
                        MirSite::Op { block, .. } => pair(Some(block)),
                        _ => None,
                    })
                    .filter(|((original_site, original), _)| {
                        *original_site == site && std::ptr::eq(*original, call)
                    })
                    .ok_or("unresolved indexed write call site")?;
                (actual, site, call)
            } else { (routine, site, call) };
            let values = crate::mir6502::runtime_contracts::buffers::argument_values(self.program, routine)
                .ok_or("unresolved residence pointer argument")?;
            projected = self.known.try_writes_at_site(self.program, routine, call, &values, site)?;
            &projected
        } else { summary.writes() };
        if writes.has_formal_writes() {
            return Err("unresolved forwarded residence write argument");
        }
        if matches!(writes, MirKnownMemoryWrites::Unknown) {
            if summary.reviewed_facts().is_some_and(|facts| facts.writes.is_none()) {
                return Err("reviewed callee lacks a bounded write footprint");
            }
            return Err(summary.write_blocker.map_or("unknown residence callee writes", |(_, _, why)| why));
        }
        let mut footprint = writes.clone();
        for byte in implicit_inputs {
            footprint.record(MirMem::FixedZeroPage(MirFixedZpSlot(byte)));
        }
        Ok(footprint)
    }
}

pub(super) fn unique_call(
    routine: &MirRoutine,
    target: RoutineId,
    within: Option<MirBlockId>,
) -> Option<(MirSite, &MirOp)> {
    let mut sites = routine.blocks.iter()
        .filter(|block| within.is_none_or(|id| block.id == id))
        .flat_map(|block| {
            block.ops.iter().enumerate().filter_map(move |(op_index, op)| {
                matches!(op, MirOp::Call { target: MirCallTarget::Routine(id), .. } if *id == target)
                    .then_some((MirSite::Op { block: block.id, op_index }, op))
            })
        });
    let call = sites.next()?;
    sites.next().is_none().then_some(call)
}

#[cfg(test)]
mod assembly_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn chain_program(observable: bool, inline_middle: bool, dead: bool) -> MirProgram {
        let source = format!("BYTE FUNC Touch(BYTE x) RETURN(x+1) BYTE FUNC Middle{}(BYTE x) RETURN(Touch(x)) CARD FUNC Hold(CARD keep) Middle(7) {} RETURN(keep)",
            if observable { "=*" } else { "" }, if dead { "keep=8" } else { "" });
        let ast = crate::parser::parse(&crate::lexer::tokenize(&source).unwrap()).unwrap();
        let model = crate::semantic::analyze(&ast).unwrap();
        let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
        let mut p = crate::mir6502::lower_program(&nir).unwrap();
        for (r, slot) in p.routines.iter_mut().zip([0xe8, 0xea, 0xe4]) {
            if r.name == "Middle" && (observable || inline_middle) { continue; }
            let MirStorageBase::Param(param) = r.frame.params[0].base else { panic!() };
            r.frame.parameter_homes = Some(vec![MirParamBinding {
                param, home: MirParamHome::ZeroPage(MirFixedZpSlot(slot)) }]);
            r.frame.fixed_zero_page.extend((0..r.frame.params[0].storage_size)
                .map(|i| MirFixedZpSlot(slot + i as u8)));
        }
        crate::mir6502::materialize_program(p, &crate::mir6502::Mir6502Config::default()).unwrap()
    }

    fn verify_chain(p: &MirProgram) -> Vec<MirDiagnostic> {
        let hold = p.routines.iter().find(|r| r.name == "Hold").unwrap();
        verify_lifetimes(hold, Some(&mut ResidenceCalls::with_acyclic(p, MirCalleeEntryStage::ActualEntry)))
    }

    #[test]
    fn acyclic_residence_checks_descendant_lanes_and_keeps_leaf_scope_explicit() {
        for (observable, inline) in [(false, false), (false, true), (true, true)] {
            let p = chain_program(observable, inline, false);
            assert!(verify_chain(&p).is_empty());
            let call = p.routines.iter().find(|r| r.name == "Hold").unwrap()
                .blocks.iter().flat_map(|b| &b.ops).find(|o| matches!(o, MirOp::Call { .. })).unwrap();
            assert!(ResidenceCalls::new(&p, MirCalleeEntryStage::ActualEntry).writes(call).is_err());
            assert!(ResidenceCalls::with_acyclic(&p, MirCalleeEntryStage::ActualEntry).writes(call).is_ok());
            for byte in [0xe4, 0xe5] {
                for absolute in [false, true] {
                    let mut bad = p.clone();
                    let mut op = store(byte);
                    if absolute {
                        let MirOp::Store { dst, .. } = &mut op else { unreachable!() };
                        *dst = MirAddr::Direct(MirMem::Absolute(u16::from(byte)));
                    }
                    bad.routines[0].blocks[0].ops.insert(0, op);
                    assert!(!verify_chain(&bad).is_empty(), "{observable} {inline} {byte:x} {absolute}");
                }
            }
            // Resolve the grandchild's symbolic object in its own frame.
            let mut moved = p.clone();
            let MirStorageBase::Param(param) = moved.routines[0].frame.params[0].base else { panic!() };
            moved.routines[0].frame.parameter_homes.as_mut().unwrap()[0].home =
                MirParamHome::ZeroPage(MirFixedZpSlot(0xe5));
            moved.routines[0].blocks[0].ops.insert(0, MirOp::Store {
                dst: MirAddr::Direct(MirMem::Param { id: param, offset: 0 }),
                src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte });
            assert!(!verify_chain(&moved).is_empty());
        }
    }

    #[test]
    fn native_boundary_reserves_only_the_callees_extra_input_bytes() {
        for (dead, extra, allowed) in [(true, 0xe6, true), (true, 0xe5, false), (false, 0xe6, true), (false, 0xe5, false)] {
            let mut p = chain_program(false, true, dead);
            let middle = p.routines.iter_mut().find(|r| r.name == "Middle").unwrap();
            middle.blocks[0].ops.insert(0, MirOp::Load {
                dst: MirDef::Reg(MirReg::Y),
                src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(extra))),
                width: MirWidth::Byte,
            });
            let diagnostics = verify_chain(&p);
            assert_eq!(diagnostics.is_empty(), allowed, "dead={dead} extra={extra:x} {diagnostics:?}");
        }
    }

    #[test]
    fn acyclic_residence_retains_ordinary_dead_boundary_fallback() {
        for observable in [false, true] {
            for dead in [false, true] {
                let mut p = chain_program(observable, true, dead);
                p.routines[0].effects.opaque = true;
                assert_eq!(verify_chain(&p).is_empty(), dead && !observable);
            }
        }
    }

    fn program() -> MirProgram {
        let ast = crate::parser::parse(&crate::lexer::tokenize(
            "BYTE FUNC Touch(BYTE x) RETURN(x+1) CARD FUNC Hold(CARD keep) Touch(7) RETURN(keep)"
        ).unwrap()).unwrap();
        let model = crate::semantic::analyze(&ast).unwrap();
        let n = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
        let mut p = crate::mir6502::lower_program(&n).unwrap();
        for (r, byte) in p.routines.iter_mut().zip([0xe8, 0xe4]) {
            let MirStorageBase::Param(param) = r.frame.params[0].base else {
                panic!()
            };
            r.frame.parameter_homes = Some(vec![MirParamBinding {
                param,
                home: MirParamHome::ZeroPage(MirFixedZpSlot(byte)),
            }]);
            r.frame.fixed_zero_page.extend(
                (0..r.frame.params[0].storage_size).map(|i| MirFixedZpSlot(byte + i as u8)),
            );
        }
        crate::mir6502::materialize_program(p, &crate::mir6502::Mir6502Config::default()).unwrap()
    }
    fn verify(p: &MirProgram) -> Vec<MirDiagnostic> {
        let r = p.routines.iter().find(|r| r.name == "Hold").unwrap();
        verify_lifetimes(
            r,
            Some(&mut ResidenceCalls::new(
                p,
                MirCalleeEntryStage::ActualEntry,
            )),
        )
    }
    fn store(byte: u8) -> MirOp {
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(byte))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }
    }
    #[test]
    fn caller_lifetime_rechecks_fixed_global_alias_backing_after_rebinding() {
        use crate::mir6502::ir::{MirGlobal, MirGlobalBacking};
        use crate::nir::SymbolId;
        let mut p = program();
        p.globals = vec![MirGlobal { id: SymbolId(90), name: "state".into(), kind: "word".into(),
            width: Some(MirWidth::Word), storage_size: 2, backing: MirGlobalBacking::Absolute(0x600), init: None },
            MirGlobal { id: SymbolId(91), name: "alias".into(), kind: "byte".into(),
            width: Some(MirWidth::Byte), storage_size: 1,
            backing: MirGlobalBacking::Alias { target: SymbolId(90), offset: 1 }, init: None }];
        p.routines[0].blocks[0].ops.insert(0, MirOp::Store {
            dst: MirAddr::Direct(MirMem::Global { id: SymbolId(91), offset: 0 }),
            src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte });
        assert!(verify(&p).is_empty());
        let routines = p.routines.clone();
        for address in [0xe3, 0xe4] {
            p.globals[0].backing = MirGlobalBacking::Absolute(address);
            assert!(!verify(&p).is_empty(), "alias reaches {:02x}", address + 1);
            assert_eq!(p.routines, routines);
        }
        p.globals[0].backing = MirGlobalBacking::Absolute(0x700);
        assert!(verify(&p).is_empty());
    }

    #[test]
    fn caller_lifetime_uses_current_callee_writes_and_absolute_aliases() {
        for abi in [MirRoutineAbi::Action, MirRoutineAbi::ActionObservable] {
            check_callee_writes(abi);
        }
    }
    fn check_callee_writes(abi: MirRoutineAbi) {
        let mut p = program();
        p.routines[0].abi = abi;
        assert!(verify(&p).is_empty());
        for slot in [0xe4, 0xe5] {
            for absolute in [false, true] {
                let mut bad = p.clone();
                let mut write = store(slot);
                if absolute {
                    let MirOp::Store { dst, .. } = &mut write else {
                        unreachable!()
                    };
                    *dst = MirAddr::Direct(MirMem::Absolute(slot as u16));
                }
                bad.routines[0].blocks[0].ops.insert(0, write);
                assert!(
                    !verify(&bad).is_empty(),
                    "slot={slot:x} absolute={absolute}"
                );
            }
        }
        let mut moved = p.clone();
        moved.routines[0].frame.parameter_homes.as_mut().unwrap()[0].home =
            MirParamHome::ZeroPage(MirFixedZpSlot(0xe5));
        let param = moved.routines[0].frame.parameter_homes.as_ref().unwrap()[0].param;
        // A symbolic callee capture must follow the changed binding.
        moved.routines[0].blocks[0].ops.insert(
            0,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::Param {
                    id: param,
                    offset: 0,
                }),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        );
        assert!(!verify(&moved).is_empty());
        let mut virtual_write = p.clone();
        virtual_write.routines[0].blocks[0].ops.insert(
            0,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(99))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        );
        assert!(!verify(&virtual_write).is_empty());
        virtual_write.routines[0]
            .frame
            .zero_page_allocations
            .push(MirZpAllocation {
                slot: MirZpSlot(99),
                start: MirFixedZpSlot(0xe9),
                size: 1,
            });
        assert!(verify(&virtual_write).is_empty());
        virtual_write.routines[0]
            .frame
            .zero_page_allocations
            .last_mut()
            .unwrap()
            .start = MirFixedZpSlot(0xe4);
        assert!(!verify(&virtual_write).is_empty());
    }
    #[test]
    fn setup_clobbers_and_extra_callee_inputs_are_not_preservation() {
        for abi in [MirRoutineAbi::Action, MirRoutineAbi::ActionObservable] {
            check_setup_and_inputs(abi);
        }
    }
    fn check_setup_and_inputs(abi: MirRoutineAbi) {
        let mut p = program();
        p.routines[0].abi = abi;
        let mut setup = p.clone();
        let r = &mut setup.routines[1];
        let (block, index) = r
            .blocks
            .iter()
            .enumerate()
            .find_map(|(b, block)| {
                block
                    .ops
                    .iter()
                    .position(|o| matches!(o, MirOp::Call { .. }))
                    .map(|i| (b, i))
            })
            .unwrap();
        r.blocks[block].ops.insert(index, store(0xe4));
        assert!(!verify(&setup).is_empty());
        let mut extra = p.clone();
        extra.routines[0].blocks[0].ops.insert(
            0,
            MirOp::Load {
                dst: MirDef::Reg(MirReg::Y),
                src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xe6))),
                width: MirWidth::Byte,
            },
        );
        assert!(!verify(&extra).is_empty());
        let mut unknown = p.clone();
        let MirOp::Call { target, .. } = &mut unknown.routines[1].blocks[block].ops[index] else {
            panic!()
        };
        *target = MirCallTarget::Routine(RoutineId(999));
        assert!(!verify(&unknown).is_empty());
    }

    #[test]
    fn native_current_location_calls_require_complete_inputs_at_every_boundary() {
        let mut p = program();
        p.routines[0].abi = MirRoutineAbi::ActionObservable;
        let call = p.routines[1].blocks.iter().flat_map(|b| &b.ops)
            .find(|o| matches!(o, MirOp::Call { .. })).unwrap().clone();
        let mut facts = ResidenceCalls::new(&p, MirCalleeEntryStage::ActualEntry);
        assert!(facts.inputs(&call).is_ok());
        assert!(facts.writes(&call).is_ok());
        // A cached target fact does not validate the next site's arguments.
        let mut bad_call = call.clone();
        let MirOp::Call { args, .. } = &mut bad_call else { panic!() };
        args.clear();
        assert_eq!(facts.inputs(&bad_call), Err("mismatched residence arguments"));
        assert!(facts.writes(&bad_call).is_err());
        for variant in 0..4 {
            let mut bad = p.clone();
            match variant {
                0 => bad.routines[0].frame.direct_parameter_abi = None,
                1 => bad.routines[0].blocks[0].ops.push(call.clone()),
                2 => bad.routines[0].blocks[0].ops.push(MirOp::Barrier { effects: Default::default() }),
                _ => bad.routines[0].effects.opaque = true,
            }
            let mut facts = ResidenceCalls::new(&bad, MirCalleeEntryStage::ActualEntry);
            assert!(facts.inputs(&call).is_err(), "dead boundary {variant}");
            assert!(facts.writes(&call).is_err(), "live boundary {variant}");
        }
    }
}

mod bound;
pub(in crate::mir6502) use bound::BoundHomes;
