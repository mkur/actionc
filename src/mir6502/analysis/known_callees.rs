use std::collections::{BTreeMap, BTreeSet};

pub(in crate::mir6502) mod census;
#[cfg(test)]
pub(in crate::mir6502) mod oracle;
mod incremental;
mod bounded_memory;
mod fixed_storage;
mod native_writes;
pub(in crate::mir6502) use native_writes::{FormalWrite, native_numeric_observations, native_numeric_observations_with_layout};
mod contracts;
pub(in crate::mir6502) use contracts::MirCalleeContractChange;
pub(in crate::mir6502) use fixed_storage::MirFixedStorage;
use std::sync::Arc;
mod observations;
mod block_reviews;
mod patched_layout;
pub(in crate::mir6502) use patched_layout::fingerprint as patched_block_fingerprint;
pub(in crate::mir6502) use block_reviews::{block_fingerprint, reviewed_block};
pub(in crate::mir6502) use observations::{fixed_storage_address, machine_storage_observations};
mod entry_inputs;
mod reviewed_inputs;
mod reviewed_buffers;
pub(in crate::mir6502) use reviewed_buffers::{
    ReviewedBuffers, numeric_buffer_observations, visit_reviewed_buffers,
};
pub(in crate::mir6502) use reviewed_inputs::{abi_inputs_review_fingerprint, body_fingerprint, reviewed_contract};
pub(in crate::mir6502) use entry_inputs::{MirAcyclicEntryAnalysis, MirCalleeEntryFact, MirCalleeEntryStage};
pub(in crate::mir6502) use bounded_memory::BoundedMachine;

use crate::analysis::dataflow::{DataflowDirection, DataflowProblem, solve_dataflow};
use crate::codegen::AddressingMode;
use crate::mir6502::analysis::cfg::MirCfg;
use crate::mir6502::analysis::effects::{MirHomeByte, classify_op};
use crate::mir6502::analysis::machine_values::{MirMachineValue, MirMachineValueAvailability};
use crate::mir6502::analysis::sites::MirSite;
use crate::mir6502::ir::{
    MirAddr, MirArgHome, MirCallTarget, MirCondDest, MirDef, MirFixedZpSlot, MirGlobalBacking, MirMachineAtom, MirMachineBlock,
    MirMachineByteSelector, MirMachineItem, MirMem, MirMemoryEffect, MirMemoryRegion,
    MirMemoryRegionKind, MirOp,
    MirProgram, MirReg, MirRegisterSet, MirRoutine, MirStorageBase, MirTerminator, MirValue, MirWidth, RoutineId,
};

/// Prove incoming flags dead before any observation, including a nested call.
/// Routine effects alone do not summarize scalar wrappers' transitive inputs.
fn scalar_entry_ignores_flags(routine: &MirRoutine) -> bool {
    super::entry_flags::MirKnownCalleeEntryFlags::analyze(routine)
        .unobserved(super::effects::MirFlagSet::all())
}

/// Conservative memory-write summary for a known direct callee.
///
/// `Exact` contains byte identities covering the data/home writes made by the
/// routine and its summarized callees. Implicit CPU stack traffic belongs to
/// the existing stack/ABI contract; explicit stack-address writes still count.
/// Any indirect, opaque, recursive, unresolved, or otherwise unsupported write
/// makes the summary `Unknown`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) enum MirKnownMemoryWrites {
    Exact(Vec<MirMem>),
    /// Indirect destinations plus direct/scratch writes. Caller-dependent
    /// pointees require a separate private-object proof. A reviewed complete
    /// numeric bound alone can prove disjointness for any fixed ZP byte.
    Pointee { fixed: Vec<MirMem>, numeric: Vec<(u16, u16)>, formals: BTreeSet<FormalWrite>, ordinary: bool, caller_dependent: bool,
        /// Intersection of normal-return ZP guarantees from opaque calls. Other
        /// memory is unknown. Explicit writes in the enclosing routine still apply.
        opaque_preserves: Option<BTreeSet<u8>> },
    #[default]
    Unknown,
}

impl MirKnownMemoryWrites {
    pub(in crate::mir6502) fn preserves_fixed_byte(&self, slot: MirFixedZpSlot, fixed: &MirFixedStorage) -> bool {
        match self {
            Self::Unknown | Self::Pointee { ordinary: true, .. } | Self::Pointee { caller_dependent: true, .. } => false,
            _ => self.preserves_private_fixed_byte(slot, fixed),
        }
    }

    /// A caller-private byte also has the ObjectAddressControl disjointness proof.
    pub(in crate::mir6502) fn preserves_private_fixed_byte(&self, slot: MirFixedZpSlot, fixed: &MirFixedStorage) -> bool {
        let writes = match self {
            Self::Exact(writes) => writes,
            Self::Pointee { fixed: writes, numeric, formals, opaque_preserves, .. } => {
                if opaque_preserves.as_ref().is_some_and(|bytes| !bytes.contains(&slot.0)) { return false; }
                if !formals.is_empty() || numeric.iter().any(|(start, size)| u16::from(slot.0).wrapping_sub(*start) < *size) {
                    return false;
                }
                writes
            }
            Self::Unknown => return false,
        };
        writes.iter().all(|write| !footprint_may_access_caller_byte(write, u16::from(slot.0), fixed))
    }

    pub(in crate::mir6502) fn preserves_fixed_pair(&self, lo: MirFixedZpSlot, fixed: &MirFixedStorage) -> bool {
        let Some(hi) = lo.0.checked_add(1) else { return false; };
        self.preserves_fixed_byte(lo, fixed) && self.preserves_fixed_byte(MirFixedZpSlot(hi), fixed)
    }

    pub(in crate::mir6502) fn may_write_mem(&self, mem: &MirMem, fixed: &MirFixedStorage) -> bool {
        match self {
            Self::Exact(writes) => writes.iter().any(|write| footprint_may_alias(write, mem, fixed)),
            Self::Pointee { .. } | Self::Unknown => true,
        }
    }

    pub(in crate::mir6502) fn may_write_caller_private_byte(&self, address: u16, fixed: &MirFixedStorage) -> bool {
        match self {
            Self::Exact(writes) => writes.iter().any(|write| footprint_may_access_caller_byte(write, address, fixed)),
            Self::Pointee { .. } | Self::Unknown => true,
        }
    }

    pub(in crate::mir6502) fn has_formal_writes(&self) -> bool {
        matches!(self, Self::Pointee { formals, .. } if !formals.is_empty())
    }

    fn exact() -> Self {
        Self::Exact(Vec::new())
    }

    pub(in crate::mir6502) fn record(&mut self, mem: MirMem) {
        let writes = match self {
            Self::Exact(writes) | Self::Pointee { fixed: writes, .. } => writes,
            Self::Unknown => return,
        };
        if !writes.contains(&mem) {
            writes.push(mem);
        }
    }

    fn merge(&mut self, other: &Self) {
        let other = match other {
            Self::Exact(other) => other,
            Self::Pointee { fixed, numeric, formals, caller_dependent, ordinary, opaque_preserves } => {
                if let Self::Exact(bytes) = self {
                    *self = Self::Pointee { fixed: std::mem::take(bytes), numeric: Vec::new(), formals: BTreeSet::new(), ordinary: false, caller_dependent: false, opaque_preserves: None };
                }
                if let Self::Pointee { numeric: ranges, caller_dependent: dep, ordinary: native, formals: pending, opaque_preserves: common, .. } = self {
                    if let Some(bytes) = opaque_preserves {
                        match common {
                            Some(previous) => previous.retain(|byte| bytes.contains(byte)),
                            None => *common = Some(bytes.clone()),
                        }
                    }
                    pending.extend(formals);
                    *native |= ordinary;
                    *dep |= caller_dependent;
                    for range in numeric { if !ranges.contains(range) { ranges.push(*range); } }
                }
                fixed
            },
            Self::Unknown => { *self = Self::Unknown; return; },
        };
        for mem in other {
            self.record(mem.clone());
        }
    }

    fn make_unknown(&mut self) {
        *self = Self::Unknown;
    }
}

// Keep the existing logical private-storage contracts separate from the fixed
// backing repair. A global always requires address evidence; unresolved backing
// cannot inherit a private-name exclusion. Wider owner/layout precision is deferred.
fn footprint_may_alias(left: &MirMem, right: &MirMem, fixed: &MirFixedStorage) -> bool {
    if matches!(left, MirMem::Global { .. }) || matches!(right, MirMem::Global { .. })
        || (fixed.address(left).is_some() && fixed.address(right).is_some())
    {
        return fixed.may_overlap(left, right);
    }
    left == right
}

fn footprint_may_access_caller_byte(mem: &MirMem, address: u16, fixed: &MirFixedStorage) -> bool {
    match mem {
        MirMem::Absolute(_) | MirMem::FixedZeroPage(_) | MirMem::Global { .. } | MirMem::ZeroPage(_) =>
            match u8::try_from(address) {
                Ok(slot) => fixed.may_overlap_zp(mem, MirFixedZpSlot(slot)),
                Err(_) => fixed.may_overlap(mem, &MirMem::Absolute(address)),
            },
        // Existing named callee-private/ordinary storage exclusion. Never
        // resolve these ownerless identities through the caller's frame.
        MirMem::Local { .. } | MirMem::Param { .. } | MirMem::Spill { .. } | MirMem::Static { .. } => false,
    }
}

/// Conservative memory-read summary for a known direct callee.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) enum MirKnownMemoryReads {
    Exact(Vec<MirMem>),
    #[default]
    Unknown,
}

impl MirKnownMemoryReads {
    pub(in crate::mir6502) fn may_read_caller_private_byte(&self, address: u16, fixed: &MirFixedStorage) -> bool {
        match self {
            Self::Exact(reads) => reads.iter().any(|read| footprint_may_access_caller_byte(read, address, fixed)),
            Self::Unknown => true,
        }
    }

    fn exact() -> Self {
        Self::Exact(Vec::new())
    }

    fn record(&mut self, mem: MirMem) {
        let Self::Exact(reads) = self else {
            return;
        };
        if !reads.contains(&mem) {
            reads.push(mem);
        }
    }

    fn merge(&mut self, other: &Self) {
        let Self::Exact(other) = other else {
            *self = Self::Unknown;
            return;
        };
        for mem in other {
            self.record(mem.clone());
        }
    }

    fn make_unknown(&mut self) {
        *self = Self::Unknown;
    }
}

/// Machine state proven on every reachable return from a known routine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirKnownCalleeExitSummary {
    accumulator: Option<MirMachineValue>,
    /// Exact byte provenance that establishes both Z and N on every reachable
    /// return. `None` means either unknown or inconsistent across exits.
    zn: Option<MirMachineValue>,
    /// Normal-return guarantees. Full-invocation reads and writes remain separate.
    reviewed: Option<crate::callee6502::CallFacts<crate::nir::SymbolId>>,
    /// Registers whose incoming values survive every reachable return.
    ///
    /// The first consumers use X/Y. Keeping this as a machine register set
    /// leaves room for later A/flags/SP contracts without changing NIR.
    preserves: MirRegisterSet,
    reads: MirKnownMemoryReads,
    writes: MirKnownMemoryWrites,
    pub(in crate::mir6502) write_blocker: Option<(RoutineId, MirSite, &'static str)>,
}

impl MirKnownCalleeExitSummary {
    /// Facts that can be expressed in the common direct-call contract.
    /// Unrepresentable frame-private or indirect accesses keep their direction unknown.
    #[cfg(test)]
    pub(in crate::mir6502) fn call_facts(&self) -> crate::callee6502::CallFacts<crate::nir::SymbolId> {
        if let Some(facts) = &self.reviewed { return facts.clone(); }
        let ranges = |bytes: &[MirMem]| bytes.iter().map(|mem| {
            let (global, offset) = match *mem {
                MirMem::Global { id, offset } => (Some(id), offset),
                MirMem::Absolute(address) => (None, address),
                MirMem::FixedZeroPage(slot) => (None, slot.0.into()),
                _ => return None,
            };
            Some(crate::callee6502::DataRange { global, start: offset, end: offset })
        }).collect::<Option<Vec<_>>>();
        crate::callee6502::CallFacts {
            reads: match &self.reads { MirKnownMemoryReads::Exact(bytes) => ranges(bytes), _ => None },
            writes: match &self.writes { MirKnownMemoryWrites::Exact(bytes) => ranges(bytes), _ => None },
            returns_a_equals_a0: matches!(self.accumulator(), Some(MirMachineValue::DirectMem(MirMem::FixedZeroPage(MirFixedZpSlot(0xa0))))),
            preserves_regs: crate::ast::AnnotationRegisterSet { a: self.preserves.a, x: self.preserves.x, y: self.preserves.y },
            ..Default::default()
        }
    }

    pub(in crate::mir6502) fn reviewed_facts(&self) -> Option<&crate::callee6502::CallFacts<crate::nir::SymbolId>> {
        self.reviewed.as_ref()
    }

    pub(in crate::mir6502) fn accumulator(&self) -> Option<&MirMachineValue> {
        self.accumulator.as_ref()
    }

    pub(in crate::mir6502) fn zn(&self) -> Option<&MirMachineValue> {
        self.zn.as_ref()
    }

    pub(in crate::mir6502) fn writes(&self) -> &MirKnownMemoryWrites {
        &self.writes
    }

    pub(in crate::mir6502) fn needs_write_arguments(&self) -> bool {
        self.writes.has_formal_writes() || self.reviewed.as_ref().is_some_and(|f| f.buffers.iter().any(|b| b.write))
    }

    pub(in crate::mir6502) fn reads(&self) -> &MirKnownMemoryReads {
        &self.reads
    }

    pub(in crate::mir6502) fn preserves_register(&self, register: MirReg) -> bool {
        match register {
            MirReg::A => self.preserves.a,
            MirReg::X => self.preserves.x,
            MirReg::Y => self.preserves.y,
        }
    }

    pub(in crate::mir6502) fn preserves_fixed_pair(&self, lo: MirFixedZpSlot, fixed: &MirFixedStorage) -> bool {
        let preserved = |byte| self.reviewed.as_ref().is_some_and(|f|
            f.preserves_zp.iter().any(|r| (r.start..=r.end).contains(&byte)));
        lo.0.checked_add(1).is_some_and(|hi| preserved(lo.0) && preserved(hi))
            || self.writes.preserves_fixed_pair(lo, fixed)
    }
}

/// Program-wide summaries for direct MIR routine calls.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirKnownCalleeSummaries {
    // Populated only during one bottom-up walk. Pointer origins and
    // normal writes must use the same validated capture as entry analysis.
    pub(in crate::mir6502) pending: BTreeMap<RoutineId, crate::mir6502::runtime_contracts::Pending>,
    pub(in crate::mir6502) pending_flags: BTreeMap<RoutineId, BTreeSet<MirSite>>,
    plain_rewrite: bool,
    mutable_return_flags: bool,
    native_pointer_writes: bool,
    fixed_storage: Arc<MirFixedStorage>,
    handlers: Arc<crate::mir6502::runtime_contracts::error::HandlerContexts>,
    routines: BTreeMap<RoutineId, MirKnownCalleeExitSummary>,
    direct_call_targets: BTreeSet<RoutineId>,
    indexed_cell_writers: BTreeSet<RoutineId>,
    scalar_entries_ignoring_flags: BTreeSet<RoutineId>,
    entry_flags: BTreeMap<RoutineId, super::entry_flags::MirCalleeEntryFlagFact>,
}

impl MirKnownCalleeSummaries {
    pub(in crate::mir6502) fn handlers(&self) -> &Arc<crate::mir6502::runtime_contracts::error::HandlerContexts> {
        &self.handlers
    }

    pub(in crate::mir6502) fn resolve_source_handlers(&mut self, program: &MirProgram) -> bool {
        let Some(origin) = self.source_home_origin() else { return false };
        let handlers = crate::mir6502::runtime_contracts::error::HandlerContexts::analyze(
            program, origin, self,
        );
        if handlers.is_empty() { return false; }
        self.handlers = Arc::new(handlers);
        true
    }

    pub(in crate::mir6502) fn has_indexed_cell_writes(&self, call: &MirOp) -> bool {
        matches!(call, MirOp::Call { target: MirCallTarget::Routine(id), .. }
            if self.indexed_cell_writers.contains(id))
    }
    pub(in crate::mir6502) fn fixed_storage(&self) -> &Arc<MirFixedStorage> {
        &self.fixed_storage
    }

    fn source_home_origin(&self) -> Option<u16> {
        (self.native_pointer_writes && self.fixed_storage.image_above_zp())
            .then(|| self.fixed_storage.origin())
    }

    #[track_caller]
    pub(in crate::mir6502) fn analyze(program: &MirProgram) -> Self {
        Self::analyze_exit_facts(program, true, None, None)
    }

    /// Local rewrites do not yet preserve an interprocedural N/Z exit contract.
    /// Keep exact flags from immutable machine routines, but do not publish a
    /// mutable MIR routine's incidental return flags to another routine.
    #[track_caller]
    pub(in crate::mir6502) fn analyze_for_rewriting(program: &MirProgram) -> Self {
        Self::analyze_exit_facts(program, false, None, None)
    }

    /// Successful-return footprints are scoped to residence validation. Generic
    /// rewriting retains all invocation observations, including terminal paths.
    #[track_caller]
    pub(in crate::mir6502) fn analyze_for_residence(program: &MirProgram) -> Self {
        Self::analyze_exit_facts(program, false, Some(program), None)
    }

    #[track_caller]
    // A scheduled request starts without any optimistic entry or exit.
    // The global declarations are immutable across all frame assignments.
    pub(in crate::mir6502) fn scheduled(program: &MirProgram, origin: u16) -> Self {
        Self {
            native_pointer_writes: true,
            fixed_storage: Arc::new(MirFixedStorage::at_origin(program, origin)),
            direct_call_targets: program.routines.iter().flat_map(|r| &r.blocks)
                .flat_map(|b| &b.ops).filter_map(|op| match op {
                    MirOp::Call { target: MirCallTarget::Routine(id), .. } => Some(*id),
                    _ => None,
                }).collect(),
            ..Default::default()
        }
    }

    pub(in crate::mir6502) fn publish_scheduled(
        &mut self, p: &MirProgram, r: &MirRoutine, fuse_branches: bool, trace: &crate::mir6502::trace::Trace,
        installed: &crate::mir6502::materialize::branch_storage::Plan,
    ) {
        if scalar_entry_ignores_flags(r) {
            self.scalar_entries_ignoring_flags.insert(r.id);
        }
        let exit = summarize_machine_routine(r, p, true).unwrap_or_else(|| {
            let capture = self.source_home_origin().and_then(|_| literal_capture_view(p, r));
            let body = capture.as_ref().unwrap_or(r);
            // The synthetic capture can shift operation indices in its entry block.
            let projected = capture.as_ref().map(|view| {
                crate::mir6502::materialize::branch_storage::plan(view, fuse_branches)
            });
            let plan = projected.as_ref().unwrap_or(installed);
            if trace.enabled() {
                for site in &plan.flags {
                    trace.event("scheduled-branch-flags", || {
                        serde_json::json!({"routine": r.id.0, "name": r.name, "site": format!("{site:?}")})
                    });
                }
            }
            let mut s = summarize_with_branch_sites(body, self, Some(p), p, &plan.flags);
            // Report the site in the installed body, including in callers.
            if let Some(view) = capture.as_ref()
                && let Some((id, MirSite::Op { block, op_index }, _)) = &mut s.write_blocker
                && *id == r.id && *block == r.blocks[0].id
            {
                let extra = view.blocks[0].ops.len() - r.blocks[0].ops.len();
                *op_index = op_index.saturating_sub(extra);
            }
            s.zn = None;
            s
        });
        assert!(self.routines.insert(r.id, exit).is_none());
    }

    pub(in crate::mir6502) fn analyze_for_source_homes(program: &MirProgram, origin: u16) -> Self {
        Self::analyze_exit_facts(program, false, Some(program), Some(origin))
    }

    fn initialize_exit_facts(program: &MirProgram, mutable_return_flags: bool, source_home_origin: Option<u16>)
        -> (Self, BTreeMap<RoutineId, MirKnownCalleeExitSummary>, BTreeMap<RoutineId, MirRoutine>) {
        let direct_call_targets = program
            .routines
            .iter()
            .flat_map(|routine| &routine.blocks)
            .flat_map(|block| &block.ops)
            .filter_map(|op| match op {
                MirOp::Call {
                    target: MirCallTarget::Routine(routine),
                    ..
                } => Some(*routine),
                _ => None,
            })
            .collect();
        let machine_summaries = program
            .routines
            .iter()
            .filter_map(|routine| {
                summarize_machine_routine(routine, program, source_home_origin.is_some()).map(|summary| (routine.id, summary))
            })
            .collect::<BTreeMap<_, _>>();
        let capture_views: BTreeMap<_, _> = if source_home_origin.is_some_and(|origin| origin >= 0x100) {
            program.routines.iter().filter_map(|routine| {
                literal_capture_view(program, routine).map(|view| (routine.id, view))
            }).collect()
        } else {
            BTreeMap::new()
        };
        let summaries = Self {
            pending: Default::default(),
            pending_flags: Default::default(),
            plain_rewrite: !mutable_return_flags && source_home_origin.is_none(),
            mutable_return_flags,
            native_pointer_writes: source_home_origin.is_some(),
            indexed_cell_writers: if source_home_origin.is_some() {
                native_writes::indexed_cell_writers(program)
            } else { BTreeSet::new() },
            fixed_storage: Arc::new(MirFixedStorage::at_origin(program, source_home_origin.unwrap_or(0))),
            handlers: Default::default(),
            entry_flags: BTreeMap::new(),
            scalar_entries_ignoring_flags: program
                .routines
                .iter()
                .filter(|r| scalar_entry_ignores_flags(r))
                .map(|r| r.id)
                .collect(),
            routines: program
                .routines
                .iter()
                .map(|routine| {
                    (
                        routine.id,
                        machine_summaries
                            .get(&routine.id)
                            .cloned()
                            .unwrap_or_default(),
                    )
                })
                .collect(),
            direct_call_targets,
        };

        (summaries, machine_summaries, capture_views)
    }

    #[track_caller]
    fn analyze_exit_facts(program: &MirProgram, mutable_return_flags: bool, normal: Option<&MirProgram>, source_home_origin: Option<u16>) -> Self {
        let (mut summaries, machine_summaries, capture_views) =
            Self::initialize_exit_facts(program, mutable_return_flags, source_home_origin);
        summaries.plain_rewrite &= normal.is_none();
        let mut work = census::Work { requests: 1, builds: 1, ..Default::default() };
        summaries.solve_exit_facts(program, normal, &machine_summaries, &capture_views, &mut work);
        if summaries.resolve_source_handlers(program) {
            summaries.solve_exit_facts(program, normal, &machine_summaries, &capture_views, &mut work);
        }
        census::record(if mutable_return_flags { "immutable" } else if source_home_origin.is_some() {
            "source-homes"
        } else if normal.is_some() { "residence" } else { "rewrite" }, work);
        #[cfg(test)]
        census::independent(|trial| {
            let fresh=Self::analyze_exit_facts(program,mutable_return_flags,normal,source_home_origin);
            oracle::check(trial,&summaries,&fresh);
        });
        summaries
    }

    fn solve_exit_facts(
        &mut self,
        program: &MirProgram,
        normal: Option<&MirProgram>,
        machine_summaries: &BTreeMap<RoutineId, MirKnownCalleeExitSummary>,
        capture_views: &BTreeMap<RoutineId, MirRoutine>,
        work: &mut census::Work,
    ) {
        // A solve has fixed bodies, machine summaries, handler contexts and
        // entry views. Build dependencies anew on the second handler solve.
        // Include all direct calls even if a blocker currently hides one.
        let incremental = (normal.is_none() && !self.mutable_return_flags)
            || self.native_pointer_writes;
        let mut callers = BTreeMap::<RoutineId, Vec<usize>>::new();
        let mut pending = vec![true; program.routines.len()];
        let mut revisit = Vec::new();
        if incremental {
            for (index, routine) in program.routines.iter().enumerate() {
                if machine_summaries.contains_key(&routine.id) {
                    continue;
                }
                let view = capture_views.get(&routine.id).unwrap_or(routine);
                for op in view.blocks.iter().flat_map(|b| &b.ops) {
                    if let MirOp::Call { target: MirCallTarget::Routine(id), .. } = op {
                        // Indexed-cell projection may walk through a callee
                        // into descendant bodies and consult their summaries.
                        if self.has_indexed_cell_writes(op) {
                            revisit.push(index);
                            break;
                        }
                        callers.entry(*id).or_default().push(index);
                    }
                }
            }
        }

        // Publish a whole round at once, including self and mutually recursive
        // edges. A routine whose inputs did not change retains its last exit.
        let mut changes = Vec::new();
        for _ in 0..=program.routines.len() {
            work.rounds += 1;
            for (index, routine) in program.routines.iter().enumerate() {
                if !pending[index] || machine_summaries.contains_key(&routine.id) {
                    continue;
                }
                let view = capture_views.get(&routine.id).unwrap_or(routine);
                #[cfg(test)]
                if !census::diagnostic() { census::VISITS.set(census::VISITS.get()+1); }
                work.visits += 1;
                let mut summary = summarize_mir_routine(view, self, normal, program);
                if !self.mutable_return_flags {
                    summary.zn = None;
                }
                if self.routines.get(&routine.id) != Some(&summary) {
                    changes.push((routine.id, summary));
                }
            }
            if changes.is_empty() {
                break;
            }
            if incremental {
                pending.fill(false);
                for &index in &revisit {
                    pending[index] = true;
                }
            }
            for (id, summary) in changes.drain(..) {
                self.routines.insert(id, summary);
                if let Some(users) = callers.get(&id) {
                    for &index in users {
                        pending[index] = true;
                    }
                }
            }
        }
    }

    /// Opt-in facts for the immutable bodies supplied by the selector. Other
    /// summary clients pay no additional entry-analysis cost.
    pub(in crate::mir6502) fn with_precise_entry_flags(
        mut self, program: &MirProgram, targets: &BTreeSet<RoutineId>,
    ) -> Self {
        self.entry_flags.clear();
        for r in program.routines.iter().filter(|r| targets.contains(&r.id)) {
            self.entry_flags.insert(r.id, super::entry_flags::MirCalleeEntryFlagFact {
                source: std::sync::Arc::new(r.clone()),
                summary: super::entry_flags::MirKnownCalleeEntryFlags::analyze(r),
            });
        }
        #[cfg(test)]
        census::independent(|trial| {
            let fresh = Self::default().with_precise_entry_flags(program, targets);
            for &id in targets {
                assert_eq!(self.entry_flag_fact(id), fresh.entry_flag_fact(id),
                    "analysis {trial}, routine {id:?}: entry flags");
            }
            assert_eq!(self.entry_flags.len(), fresh.entry_flags.len(), "analysis {trial}: extra flags");
        });
        self
    }
    pub(in crate::mir6502) fn entry_flag_fact(&self, id: RoutineId) -> Option<&super::entry_flags::MirCalleeEntryFlagFact> {
        self.entry_flags.get(&id)
    }
    pub(in crate::mir6502) fn entry_inputs_preserved_by(&self, proposed: &MirProgram, exits: &Self) -> bool {
        if !self.scalar_entries_ignoring_flags.is_subset(&exits.scalar_entries_ignoring_flags) { return false; }
        let nz = super::effects::MirFlagSet { n: true, z: true, ..super::effects::MirFlagSet::default() };
        self.entry_flags.iter().all(|(id, fact)| !fact.summary.unobserved(nz) || proposed.routines.iter()
            .find(|r| r.id == *id).is_some_and(|r| super::entry_flags::MirKnownCalleeEntryFlags::analyze(r).unobserved(nz)))
    }

    pub(in crate::mir6502) fn scalar_entry_ignores_flags(&self, routine: RoutineId) -> bool {
        self.scalar_entries_ignoring_flags.contains(&routine)
    }

    /// Bottom-up discovery has already chosen this callee's prospective homes.
    /// Re-evaluate an unresolved native writer with those bindings. The final
    /// expanded lifetime verifier builds fresh summaries from emitted candidates.
    pub(in crate::mir6502) fn plan_writer_homes(&mut self, program: &MirProgram,
        selected: &MirRoutine, planned: &MirRoutine) {
        if !self.native_pointer_writes || selected.frame.contains_source_asm
            || !matches!(self.get(selected.id).map(|s| s.writes()), Some(MirKnownMemoryWrites::Unknown))
            || !selected.blocks.iter().flat_map(|b| &b.ops).any(super::effects::writes_ordinary_pointee) {
            return;
        }
        let mut routine = selected.clone();
        routine.frame.parameter_homes.clone_from(&planned.frame.parameter_homes);
        routine.frame.local_homes.clone_from(&planned.frame.local_homes);
        let writes = summarize_mir_routine(&routine, self, Some(program), program).writes;
        if writes.has_formal_writes() {
            self.routines.get_mut(&selected.id).expect("existing summary").writes = writes;
        }
    }

    pub(in crate::mir6502) fn get(&self, routine: RoutineId) -> Option<&MirKnownCalleeExitSummary> {
        self.routines.get(&routine)
    }

    pub(in crate::mir6502) fn for_target(
        &self,
        target: &MirCallTarget,
    ) -> Option<&MirKnownCalleeExitSummary> {
        let MirCallTarget::Routine(routine) = target else {
            return None;
        };
        self.get(*routine)
    }

    pub(in crate::mir6502) fn accumulator_summary_is_observable(&self, routine: RoutineId) -> bool {
        self.direct_call_targets.contains(&routine)
            && self
                .get(routine)
                .and_then(MirKnownCalleeExitSummary::accumulator)
                .is_some()
    }
}

fn closed_storage_loop(routine: &MirRoutine, cfg: &MirCfg, program: &MirProgram) -> bool {
    if cfg.entry().is_none() || !cfg.exits().is_empty() { return false; }
    routine.blocks.iter().filter(|b| cfg.reachable().contains(&b.id)).all(|b| b.ops.iter().all(|op| match op {
        MirOp::LoadImm { .. } | MirOp::Move { .. } => true,
        MirOp::Load { src: MirAddr::Direct(mem), .. } | MirOp::Store { dst: MirAddr::Direct(mem), .. } => match mem {
            MirMem::Local { .. } | MirMem::Param { .. } | MirMem::Spill { .. } => true,
            MirMem::Global { id, .. } => program.globals.iter().any(|g| g.id == *id && matches!(g.backing, MirGlobalBacking::Ordinary { .. })),
            _ => false,
        },
        _ => false,
    }))
}

fn summarize_mir_routine(
    routine: &MirRoutine,
    callees: &MirKnownCalleeSummaries,
    normal: Option<&MirProgram>,
    program: &MirProgram,
) -> MirKnownCalleeExitSummary {
    summarize_with_branch_sites(routine, callees, normal, program, &BTreeSet::new())
}

fn summarize_with_branch_sites(
    routine: &MirRoutine,
    callees: &MirKnownCalleeSummaries,
    normal: Option<&MirProgram>,
    program: &MirProgram,
    flags: &BTreeSet<MirSite>,
) -> MirKnownCalleeExitSummary {
    let Ok(cfg) = MirCfg::from_routine(routine) else {
        return MirKnownCalleeExitSummary::default();
    };
    // Writes in a terminal native loop remain visible to general observation
    // consumers. Only a caller waiting for a normal return can discard them.
    if normal.is_some() && closed_storage_loop(routine, &cfg, program) {
        return MirKnownCalleeExitSummary { writes: MirKnownMemoryWrites::exact(), ..Default::default() };
    }
    let values = MirMachineValueAvailability::analyze_with_known_callees(routine, &cfg, callees);
    let preservation = analyze_register_preservation(routine, &cfg, callees, program);
    let mut accumulator = None;
    let mut zn = None;
    let mut preserves = MirRegisterSet {
        x: true,
        y: true,
        ..MirRegisterSet::default()
    };
    let mut saw_return = false;
    for block in &routine.blocks {
        let Some((accumulator_value, zn_value)) = values.reachable_return_values(block) else {
            continue;
        };
        let Some(preserved_at_return) = preservation.get(&block.id) else {
            return MirKnownCalleeExitSummary::default();
        };
        preserves.x &= preserved_at_return.x;
        preserves.y &= preserved_at_return.y;
        if !saw_return {
            accumulator = accumulator_value;
            zn = zn_value;
            saw_return = true;
        } else {
            if accumulator != accumulator_value {
                accumulator = None;
            }
            if zn != zn_value {
                zn = None;
            }
        }
    }

    let (writes, write_blocker) = summarize_routine_writes(routine, callees, normal, program, &values, flags);
    MirKnownCalleeExitSummary {
        reviewed: None,
        accumulator: saw_return
            .then_some(accumulator)
            .flatten()
            .and_then(caller_visible_exit_value),
        zn: saw_return
            .then_some(zn)
            .flatten()
            .and_then(caller_visible_exit_value),
        preserves: if saw_return {
            preserves
        } else {
            MirRegisterSet::default()
        },
        reads: summarize_routine_reads(routine, callees, program),
        writes,
        write_blocker,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct MirRegisterPreservationState {
    reachable: bool,
    x: bool,
    y: bool,
}

impl MirRegisterPreservationState {
    fn entry() -> Self {
        Self {
            reachable: true,
            x: true,
            y: true,
        }
    }

    fn meet_with(&mut self, other: &Self) {
        if !other.reachable {
            return;
        }
        if !self.reachable {
            *self = *other;
            return;
        }
        self.x &= other.x;
        self.y &= other.y;
    }
}

struct MirRegisterPreservationProblem<'a> {
    routine: &'a MirRoutine,
    entry: Option<crate::mir6502::ir::MirBlockId>,
    callees: &'a MirKnownCalleeSummaries,
    program: &'a MirProgram,
}

impl DataflowProblem<MirCfg> for MirRegisterPreservationProblem<'_> {
    type State = MirRegisterPreservationState;

    fn direction(&self) -> DataflowDirection {
        DataflowDirection::Forward
    }

    fn bottom(&self) -> Self::State {
        Self::State::default()
    }

    fn boundary(&self, node: crate::mir6502::ir::MirBlockId) -> Option<Self::State> {
        (Some(node) == self.entry).then(MirRegisterPreservationState::entry)
    }

    fn join(&self, into: &mut Self::State, other: &Self::State) {
        into.meet_with(other);
    }

    fn transfer(&self, node: crate::mir6502::ir::MirBlockId, input: &Self::State) -> Self::State {
        if !input.reachable {
            return *input;
        }
        let Some(block) = self.routine.blocks.iter().find(|block| block.id == node) else {
            return *input;
        };
        let mut output = *input;
        for op in &block.ops {
            if self.callees.native_pointer_writes
                && let Some(review) = block_reviews::reviewed_block_at(self.program, self.routine, op)
            {
                output.x &= !review.clobbers.x;
                output.y &= !review.clobbers.y;
                continue;
            }
            let effects = classify_op(op);
            let known = match op {
                MirOp::Call { target, .. } => self.callees.for_target(target),
                _ => None,
            };
            if effects.may_clobber_reg_compat(MirReg::X)
                && !known.is_some_and(|summary| summary.preserves_register(MirReg::X))
            {
                output.x = false;
            }
            if effects.may_clobber_reg_compat(MirReg::Y)
                && !known.is_some_and(|summary| summary.preserves_register(MirReg::Y))
            {
                output.y = false;
            }
        }
        output
    }
}

fn analyze_register_preservation(
    routine: &MirRoutine,
    cfg: &MirCfg,
    callees: &MirKnownCalleeSummaries,
    program: &MirProgram,
) -> BTreeMap<crate::mir6502::ir::MirBlockId, MirRegisterPreservationState> {
    let result = solve_dataflow(
        cfg,
        &MirRegisterPreservationProblem {
            routine,
            entry: cfg.entry(),
            callees,
            program,
        },
    );
    routine
        .blocks
        .iter()
        .filter_map(|block| {
            result
                .out_state(block.id)
                .copied()
                .map(|state| (block.id, state))
        })
        .collect()
}

fn caller_visible_exit_value(value: MirMachineValue) -> Option<MirMachineValue> {
    match value {
        value @ MirMachineValue::ConstU8(_) => Some(value),
        value @ MirMachineValue::DirectMem(
            MirMem::Absolute(_)
            | MirMem::Static { .. }
            | MirMem::Global { .. }
            | MirMem::FixedZeroPage(_),
        ) => Some(value),
        MirMachineValue::DirectMem(
            MirMem::Local { .. }
            | MirMem::Param { .. }
            | MirMem::Spill { .. }
            | MirMem::ZeroPage(_),
        )
        | MirMachineValue::IndexedMem { .. } => None,
    }
}

fn summarize_routine_reads(
    routine: &MirRoutine,
    callees: &MirKnownCalleeSummaries,
    program: &MirProgram,
) -> MirKnownMemoryReads {
    let mut reads = MirKnownMemoryReads::exact();
    for block in &routine.blocks {
        for (op_index, op) in block.ops.iter().enumerate() {
            if callees.native_pointer_writes
                && let Some(review) = block_reviews::reviewed_block_at(program, routine, op)
            {
                let Some(mut ranges) = block_reviews::direct_ranges(program, routine, &review.direct.reads)
                else { return MirKnownMemoryReads::Unknown; };
                if review.buffers[0].is_some() {
                    let site = MirSite::Op { block: block.id, op_index };
                    let Some(range) = native_writes::reviewed_buffer_range(program, routine, callees, site, &review, 0)
                    else { return MirKnownMemoryReads::Unknown; };
                    ranges.push(range);
                }
                for range in ranges {
                    for byte in 0..range.bytes {
                        reads.record(block_reviews::range_byte(program, &range, byte));
                    }
                }
            } else {
                summarize_op_reads(op, routine, callees, &mut reads);
            }
            if matches!(reads, MirKnownMemoryReads::Unknown) {
                return reads;
            }
        }
        // Memory-valued branches/edges still need expansion before their
        // reads can be included in this operation-based footprint.
        let exit = super::effects::classify_terminator(&block.terminator);
        if !exit.memory.reads.is_empty() {
            return MirKnownMemoryReads::Unknown;
        }
    }
    reads
}

fn summarize_op_reads(
    op: &MirOp,
    routine: &MirRoutine,
    callees: &MirKnownCalleeSummaries,
    reads: &mut MirKnownMemoryReads,
) {
    match op {
        MirOp::Call {
            target, effects, ..
        } => {
            if let Some(summary) = callees.for_target(target) {
                reads.merge(summary.reads());
            } else {
                summarize_structured_reads(&effects.memory_reads, effects.opaque, reads);
            }
            return;
        }
        MirOp::RuntimeHelper { effects, .. } | MirOp::SArgsCapture { effects, .. } => {
            summarize_structured_reads(&effects.memory_reads, effects.opaque, reads);
            return;
        }
        MirOp::MachineBlock { .. } | MirOp::Barrier { .. } => {
            reads.make_unknown();
            return;
        }
        MirOp::WriteVolatileByte { .. } if !callees.native_pointer_writes => {
            reads.make_unknown();
            return;
        }
        _ => {}
    }

    let effects = classify_op(op);
    // This projection describes reads only. Unknown writes still invalidate
    // values, but do not erase complete operand/carrier reads. Newly precise
    // indirect stores require expanded value/address operands.
    if effects.memory.indirect_reads
        || effects.memory.opaque
        || effects.homes.unknown_reads
        || (effects.memory.indirect_writes
            && (!effects.logical.temp_uses.is_empty()
                // A raw word store can imply a second PointerCell source lane
                // that the byte-value effect query does not yet expose.
                || matches!(op, MirOp::Store { width: crate::mir6502::ir::MirWidth::Word, .. })))
    {
        reads.make_unknown();
        return;
    }
    summarize_structured_reads(&effects.memory.structured_reads, false, reads);
    if matches!(reads, MirKnownMemoryReads::Unknown) {
        return;
    }
    for range in effects.memory.direct_reads {
        for offset in 0..range.bytes {
            let Some(byte) = read_byte(routine, &range.base, offset) else {
                reads.make_unknown();
                return;
            };
            reads.record(byte);
        }
    }
    // Virtual pair operands share one MirMem identity; the pair effects retain
    // the two distinct allocation offsets. Never silently omit the high byte.
    for home in effects.addresses.pair_reads {
        let byte = match home {
            MirHomeByte::FixedZeroPage(slot) => Some(MirMem::FixedZeroPage(slot)),
            MirHomeByte::VirtualZeroPage { slot, offset } =>
                read_byte(routine, &MirMem::ZeroPage(slot), offset),
            MirHomeByte::Spill { id, offset } => Some(MirMem::Spill { id, offset }),
        };
        let Some(byte) = byte else {
            reads.make_unknown();
            return;
        };
        reads.record(byte);
    }
}

/// Expand one read lane without saturating an extent or losing a virtual offset.
fn read_byte(routine: &MirRoutine, base: &MirMem, delta: u16) -> Option<MirMem> {
    if let MirMem::ZeroPage(slot) = base {
        let allocation = routine.frame.zero_page_allocations.iter().find(|a| a.slot == *slot)?;
        if delta >= u16::from(allocation.size) { return None; }
        return Some(MirMem::FixedZeroPage(MirFixedZpSlot(
            allocation.start.0.checked_add(u8::try_from(delta).ok()?)?)));
    }
    let (offset, limit) = match base {
        MirMem::FixedZeroPage(slot) => (u16::from(slot.0), u16::from(u8::MAX)),
        MirMem::Absolute(address) => (*address, u16::MAX),
        MirMem::Global { offset, .. } | MirMem::Static { offset, .. }
        | MirMem::Param { offset, .. } | MirMem::Local { offset, .. }
        | MirMem::Spill { offset, .. } => (*offset, u16::MAX),
        MirMem::ZeroPage(_) => unreachable!(),
    };
    if offset.checked_add(delta)? > limit { return None; }
    let byte = offset_mem(base, delta);
    if routine.frame.has_object_binding(&byte) {
        resolve_routine_private_zero_page(routine, byte)
    } else {
        Some(byte)
    }
}

fn summarize_structured_reads(
    effect: &MirMemoryEffect,
    opaque: bool,
    reads: &mut MirKnownMemoryReads,
) {
    if opaque {
        reads.make_unknown();
        return;
    }
    match effect {
        MirMemoryEffect::None => {}
        MirMemoryEffect::Unknown | MirMemoryEffect::All => reads.make_unknown(),
        MirMemoryEffect::Regions(regions) => {
            for region in regions {
                let Some(bytes) = structured_region_bytes(region) else {
                    reads.make_unknown();
                    return;
                };
                for byte in bytes {
                    reads.record(byte);
                }
            }
        }
    }
}

/// Project a complete region into byte identities for both effect directions.
/// Check the last byte before expansion so an overflowing extent cannot silently
/// saturate into a smaller footprint. Empty supported regions contribute no bytes.
fn structured_region_bytes(region: &MirMemoryRegion) -> Option<impl Iterator<Item = MirMem>> {
    let last = region.offset.checked_add(region.size.saturating_sub(1))?;
    if region.kind == MirMemoryRegionKind::ZeroPage && last > u16::from(u8::MAX) {
        return None;
    }
    let offset = region.offset;
    let base = match region.kind {
        MirMemoryRegionKind::Global(id) => MirMem::Global { id, offset },
        MirMemoryRegionKind::Static(id) => MirMem::Static { id, offset },
        MirMemoryRegionKind::Local(id) => MirMem::Local { id, offset },
        MirMemoryRegionKind::Param(id) => MirMem::Param { id, offset },
        MirMemoryRegionKind::AbsoluteRange => MirMem::Absolute(offset),
        MirMemoryRegionKind::ZeroPage => {
            MirMem::FixedZeroPage(MirFixedZpSlot(u8::try_from(offset).ok()?))
        }
        MirMemoryRegionKind::Stack => return None,
    };
    Some((0..region.size).map(move |delta| offset_mem(&base, delta)))
}

fn summarize_routine_writes(
    routine: &MirRoutine,
    callees: &MirKnownCalleeSummaries,
    normal: Option<&MirProgram>,
    program: &MirProgram,
    values: &MirMachineValueAvailability,
    flags: &BTreeSet<MirSite>,
) -> (MirKnownMemoryWrites, Option<(RoutineId, MirSite, &'static str)>) {
    let mut writes = MirKnownMemoryWrites::exact();
    let pending = callees.pending.get(&routine.id).copied().unwrap_or_default();
    let incomplete = |site, detail| {
        (MirKnownMemoryWrites::Unknown, callees.native_pointer_writes.then_some((routine.id, site, detail)))
    };
    let mut indexed = native_writes::IndexedWrites::default();
    let formal_origins = std::cell::LazyCell::new(|| native_writes::formal_origins(
        program, routine, callees, native_writes::TracePurpose::Preservation, flags));
    let buffer_values = (normal.is_some() && routine.blocks.iter().flat_map(|b| &b.ops)
        .any(|op| crate::mir6502::runtime_contracts::library::may_write_buffer(op)
            || (callees.native_pointer_writes && matches!(op, MirOp::Call { target, .. }
                if callees.for_target(target).is_some_and(|child| child.needs_write_arguments())
                    || callees.has_indexed_cell_writes(op)))))
        .then(|| crate::mir6502::runtime_contracts::buffers::argument_values(program, routine)).flatten();
    let returning_blocks = (callees.native_pointer_writes && !routine.frame.block_reviews.is_empty())
        .then(|| {
            let cfg = MirCfg::from_routine(routine).ok()?;
            let mut pending: Vec<_> = routine.blocks.iter().filter_map(|b|
                (cfg.reachable().contains(&b.id) && matches!(b.terminator, MirTerminator::Return))
                    .then_some(b.id)).collect();
            let mut returning = BTreeSet::new();
            while let Some(block) = pending.pop() {
                if cfg.reachable().contains(&block) && returning.insert(block) {
                    pending.extend(cfg.predecessors(block));
                }
            }
            Some(returning)
        }).flatten();
    for block in &routine.blocks {
        if returning_blocks.as_ref().is_some_and(|blocks| !blocks.contains(&block.id)) {
            continue;
        }
        for (op_index, op) in block.ops.iter().enumerate() {
            if callees.native_pointer_writes
                && let Some(review) = block_reviews::reviewed_call_block_at(program, routine, op)
            {
                let site = MirSite::Op { block: block.id, op_index };
                let Some(block_writes) = native_writes::reviewed_block_writes(program, routine, callees, site, &review)
                else { return incomplete(site, "unresolved reviewed block writes"); };
                writes.merge(&block_writes);
            } else if let Some(invocation) = normal.and_then(|p| pending.invocation(p, routine, op))
                .or_else(|| crate::mir6502::runtime_contracts::library_invocation(program, op)) {
                if normal.is_none() && (invocation.sys_review.is_some() || invocation.buffers.iter().any(|b| b.write)) {
                    writes.make_unknown();
                } else {
                    writes.merge(&invocation.normal_writes(program, op, Some((buffer_values.as_ref().unwrap_or(values), MirSite::Op { block: block.id, op_index }))));
                }
            } else if let Some(contract_writes) = callees.source_home_origin().and_then(|origin|
                crate::mir6502::runtime_contracts::library::residence::writes_at(
                    program, routine, MirSite::Op { block: block.id, op_index }, op, Some(origin), callees,
                ).or_else(|| callees.forwarded_sys_ram_writes(
                    program, routine, MirSite::Op { block: block.id, op_index }, op, origin,
                )))
            {
                writes.merge(&contract_writes);
            } else if let MirOp::Call { target, .. } = op
                && callees.native_pointer_writes && let Some(child) = callees.for_target(target)
                && (child.needs_write_arguments() || (matches!(child.writes(), MirKnownMemoryWrites::Unknown)
                    && callees.has_indexed_cell_writes(op))) {
                writes.merge(&callees.writes_at_site(program, routine, op, buffer_values.as_ref().unwrap_or(values),
                    MirSite::Op { block: block.id, op_index }));
            } else if callees.native_pointer_writes && super::effects::writes_ordinary_pointee(op) {
                let site = MirSite::Op { block: block.id, op_index };
                let Some(store) = indexed.record(program, routine, callees, site, op)
                    .or_else(|| native_writes::store(program, routine, callees, values, site, op,
                        |site| formal_origins.destinations.get(&site).copied())) else {
                    return incomplete(site, "unbounded indirect write");
                };
                writes.merge(&store);
            } else {
                summarize_site_writes(op, MirSite::Op { block: block.id, op_index },
                    flags, routine, callees, &mut writes);
            }
            if matches!(writes, MirKnownMemoryWrites::Unknown) {
                let site = MirSite::Op { block: block.id, op_index };
                if let MirOp::Call { target, abi, .. } = op {
                    if abi.library.is_some() {
                        return incomplete(site, "unproven SYS normal-return footprint");
                    }
                    if let Some(blocker) = callees.for_target(target).and_then(|summary| summary.write_blocker) {
                        return (writes, Some(blocker));
                    }
                }
                return incomplete(site, "unbounded normal-return effects");
            }
        }
    }
    // Buffer arguments have been instantiated in this body. A parameterized
    // wrapper needs substitution at its caller before it may exclude that
    // caller's private objects (a caller could supply an explicit numeric base).
    // Keep the existing conservative boundary instead of losing that obligation.
    if normal.is_some() && !routine.frame.params.is_empty()
        && matches!(writes, MirKnownMemoryWrites::Pointee { caller_dependent: true, .. }) {
        (MirKnownMemoryWrites::Unknown, None)
    } else { (writes, None) }
}

/// The loop analysis and the exit summary must agree about which Boolean
/// stores can disappear. Keep operand effects and the original logical MIR.
fn summarize_site_writes(
    op: &MirOp,
    site: MirSite,
    flags: &BTreeSet<MirSite>,
    routine: &MirRoutine,
    callees: &MirKnownCalleeSummaries,
    writes: &mut MirKnownMemoryWrites,
) {
    let selected = scheduled_compare(op, site, flags);
    summarize_op_writes(selected.as_ref().unwrap_or(op), routine, callees, writes);
}

pub(in crate::mir6502) fn scheduled_compare(
    op: &MirOp, site: MirSite, flags: &BTreeSet<MirSite>,
) -> Option<MirOp> {
    if !matches!(op, MirOp::Compare { .. }) || !flags.contains(&site) { return None; }
    let mut selected = op.clone();
    let MirOp::Compare { dst, .. } = &mut selected else { unreachable!() };
    *dst = MirCondDest::Flags;
    Some(selected)
}

fn summarize_op_writes(
    op: &MirOp,
    routine: &MirRoutine,
    callees: &MirKnownCalleeSummaries,
    writes: &mut MirKnownMemoryWrites,
) {
    match op {
        MirOp::Call {
            target, effects, ..
        } => {
            if let Some(summary) = callees.for_target(target) {
                writes.merge(summary.writes());
            } else {
                summarize_structured_writes(&effects.memory_writes, effects.opaque, writes);
            }
            return;
        }
        MirOp::RuntimeHelper { effects, .. } | MirOp::SArgsCapture { effects, .. } => {
            summarize_structured_writes(&effects.memory_writes, effects.opaque, writes);
            return;
        }
        // Retain the ordering boundary for general value and memory
        // rewrites. Source-home analysis needs the physical write only.
        MirOp::WriteVolatileByte { .. } if !callees.native_pointer_writes => {
            writes.make_unknown();
            return;
        }
        MirOp::MachineBlock { .. }
        | MirOp::Barrier { .. }
        | MirOp::StoreIndirect { .. }
        | MirOp::CopyIndirectWord { .. }
        | MirOp::CopyDirectWordToIndirect { .. }
        | MirOp::IndirectByteCompound { .. }
        | MirOp::IndirectWordCompound { .. }
        | MirOp::UpdateIndexedMem { .. } => {
            writes.make_unknown();
            return;
        }
        _ => {}
    }

    let effects = classify_op(op);
    // Project the write direction only. Unknown pointee reads still constrain
    // observation/order, but cannot invalidate independently complete writes.
    // Logical temp definitions have not yet exposed their physical writes;
    // require expansion before publishing a caller-visible footprint.
    if effects.memory.indirect_writes
        || effects.memory.opaque
        || effects.memory.may_write_any
        || effects.homes.unknown_writes
        || !effects.logical.temp_defs.is_empty()
    {
        writes.make_unknown();
        return;
    }
    record_physical_writes(routine, effects, writes);
}

pub(in crate::mir6502) fn record_physical_writes(
    routine: &MirRoutine,
    effects: super::effects::MirOpEffectSummary,
    writes: &mut MirKnownMemoryWrites,
) {
    for range in effects.memory.direct_writes {
        for offset in 0..range.bytes {
            if let Some(byte) = resolve_routine_private_zero_page(
                routine,
                offset_mem(&range.base, offset),
            ) {
                writes.record(byte);
            } else {
                writes.make_unknown();
            }
        }
    }
    for home in effects.addresses.pair_writes {
        match home {
            MirHomeByte::FixedZeroPage(slot) => {
                writes.record(MirMem::FixedZeroPage(slot));
            }
            MirHomeByte::VirtualZeroPage { slot, offset } => {
                if let Some(byte) = resolve_routine_private_zero_page(routine, MirMem::ZeroPage(slot)) {
                    writes.record(offset_mem(&byte, offset));
                } else {
                    writes.make_unknown();
                }
            }
            MirHomeByte::Spill { .. } => {}
        }
    }
}

fn resolve_routine_private_zero_page(routine: &MirRoutine, mem: MirMem) -> Option<MirMem> {
    let bound = match mem {
        MirMem::Param { id, .. } => routine.frame.parameter_homes.is_some() && !routine.frame.inline_parameter(id),
        MirMem::Local { id, .. } => routine.frame.local_homes.is_some() && !routine.frame.inline_local(id),
        _ => false,
    };
    if bound {
        return match routine.frame.object_lane(&mem, 0)? {
            crate::mir6502::ir::MirParamLane::ZeroPage(slot) => Some(MirMem::FixedZeroPage(slot)),
            crate::mir6502::ir::MirParamLane::Reg(_) => None,
        };
    }
    let MirMem::ZeroPage(slot) = mem else {
        return Some(mem);
    };
    routine
        .frame
        .zero_page_allocations
        .iter()
        .find(|allocation| allocation.slot == slot && allocation.size == 1)
        .map(|allocation| {
            MirMem::FixedZeroPage(allocation.start)
        })
}

fn summarize_structured_writes(
    effect: &MirMemoryEffect,
    opaque: bool,
    writes: &mut MirKnownMemoryWrites,
) {
    if opaque {
        writes.make_unknown();
        return;
    }
    match effect {
        MirMemoryEffect::None => {}
        MirMemoryEffect::Unknown | MirMemoryEffect::All => writes.make_unknown(),
        MirMemoryEffect::Regions(regions) => {
            for region in regions {
                let Some(bytes) = structured_region_bytes(region) else {
                    writes.make_unknown();
                    return;
                };
                for byte in bytes {
                    writes.record(byte);
                }
            }
        }
    }
}

fn reviewed_bytes(ranges: Option<&[crate::callee6502::DataRange<crate::nir::SymbolId>]>) -> Option<Vec<MirMem>> {
    let mut bytes = Vec::new();
    for range in ranges? {
        // Exact byte summaries are deliberately small. Larger declarations stay
        // valid but this projection cannot profitably enumerate them.
        if bytes.len() + usize::from(range.end.checked_sub(range.start)?) + 1 > 256 { return None; }
        bytes.extend((range.start..=range.end).map(|offset| match range.global {
            Some(id) => MirMem::Global { id, offset },
            None if offset < 256 => MirMem::FixedZeroPage(MirFixedZpSlot(offset as u8)),
            None => MirMem::Absolute(offset),
        }));
    }
    Some(bytes)
}

fn reviewed_exit(program: &MirProgram, routine: &MirRoutine, source_homes: bool) -> MirKnownCalleeExitSummary {
    let Some(f) = reviewed_contract(program, routine) else { return MirKnownCalleeExitSummary::default() };
    MirKnownCalleeExitSummary {
        accumulator: f.returns_a_equals_a0.then_some(MirMachineValue::DirectMem(MirMem::FixedZeroPage(MirFixedZpSlot(0xa0)))),
        zn: None,
        preserves: MirRegisterSet { a: f.preserves_regs.a, x: f.preserves_regs.x, y: f.preserves_regs.y, ..Default::default() },
        reads: if f.buffers.iter().any(|b| !b.write) { MirKnownMemoryReads::Unknown }
            else { reviewed_bytes(f.reads.as_deref()).map(MirKnownMemoryReads::Exact).unwrap_or_default() },
        writes: if source_homes && f.writes.is_none() && !f.preserves_zp.is_empty() {
            MirKnownMemoryWrites::Pointee {
                fixed: vec![], numeric: vec![], formals: BTreeSet::new(), ordinary: false, caller_dependent: false,
                opaque_preserves: Some(f.preserves_zp.iter().flat_map(|r| r.start..=r.end).collect()),
            }
        } else if f.buffers.iter().any(|b| b.write) { MirKnownMemoryWrites::Unknown }
            else { reviewed_bytes(f.writes.as_deref()).and_then(|fixed| match f.indirect_writes {
                Some(r) => Some(MirKnownMemoryWrites::Pointee { fixed, numeric: vec![(r.start, r.end.checked_sub(r.start)?.checked_add(1)?)], formals: BTreeSet::new(), ordinary: false, caller_dependent: false, opaque_preserves: None }),
                None => Some(MirKnownMemoryWrites::Exact(fixed)),
            }).unwrap_or_default() },
        reviewed: Some(f.clone()),
        write_blocker: None,
    }
}

fn summarize_machine_routine(
    routine: &MirRoutine,
    program: &MirProgram,
    source_homes: bool,
) -> Option<MirKnownCalleeExitSummary> {
    if routine.frame.callee_review.is_some()
        || routine.frame.contains_source_asm && (!source_homes
            || !block_reviews::has_reviewed_body(program, routine))
    {
        return Some(reviewed_exit(program, routine, source_homes));
    }
    let [block] = routine.blocks.as_slice() else {
        return None;
    };
    let [MirOp::MachineBlock { id, .. }] = block.ops.as_slice() else {
        return None;
    };
    if !matches!(block.terminator, MirTerminator::Unreachable) {
        return None;
    }
    let machine = program
        .machine_blocks
        .iter()
        .find(|machine| machine.id == *id)?;
    summarize_bounded_machine_block(machine, routine, program)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MachineByte {
    value: Option<u8>,
    memory: Option<MirMem>,
}

fn summarize_bounded_machine_block(
    machine: &MirMachineBlock,
    routine: &MirRoutine,
    program: &MirProgram,
) -> Option<MirKnownCalleeExitSummary> {
    let bytes = flatten_machine_items(&machine.items, routine, program)?;
    let instruction_starts = machine_instruction_starts(&bytes)?;
    let mut index = 0usize;
    let mut accumulator = None;
    let mut zn = None;
    let mut zn_register = None;
    let mut has_forward_branch = false;
    let mut preserves = MirRegisterSet {
        x: true,
        y: true,
        ..MirRegisterSet::default()
    };
    let mut reads = MirKnownMemoryReads::exact();
    let mut writes = MirKnownMemoryWrites::exact();
    while index < bytes.len() {
        let opcode = bytes[index].value?;
        let (mnemonic, mode, len) = crate::codegen::decode_6502_opcode(opcode)?;
        if index + len > bytes.len() {
            return None;
        }
        let operands = &bytes[index + 1..index + len];
        summarize_machine_instruction_reads(mnemonic, mode, operands, &mut reads);
        match opcode {
            0x60 if index + len == bytes.len() => {
                return Some(MirKnownCalleeExitSummary {
                    reviewed: None,
                    // The effect walk deliberately visits both sides of a
                    // forward branch by linearizing their union. That is exact
                    // for reads, writes, and register preservation, but not
                    // for a path-sensitive final A or Z/N value.
                    accumulator: if has_forward_branch {
                        None
                    } else {
                        accumulator
                    },
                    zn: if has_forward_branch { None } else { zn },
                    preserves,
                    reads,
                    writes,
                    write_blocker: None,
                });
            }
            0x10 | 0x30 | 0x50 | 0x70 | 0x90 | 0xB0 | 0xD0 | 0xF0 => {
                let displacement = i8::from_ne_bytes([operands.first()?.value?]);
                let next = index.saturating_add(len);
                let target = isize::try_from(next)
                    .ok()?
                    .checked_add(isize::from(displacement))
                    .and_then(|target| usize::try_from(target).ok())?;
                // This bounded summary supports only structured forward
                // branches which rejoin before the single terminal RTS.
                // Linearizing both arms then safely over-approximates their
                // memory effects and index-register writes.
                if target <= next || target >= bytes.len() || !instruction_starts.contains(&target)
                {
                    return None;
                }
                has_forward_branch = true;
                accumulator = None;
                zn = None;
                zn_register = None;
            }
            0x00 | 0x60 | 0x40 | 0x4C | 0x6C => {
                return None;
            }
            0x20 => {
                accumulator = None;
                zn = None;
                zn_register = None;
                preserves.x = false;
                preserves.y = false;
                reads.make_unknown();
                let target = known_u16(operands);
                match target {
                    // Existing trusted OS-effect table: neither call writes
                    // zero page. CIOV writes only $0340-$03BF.
                    Some(0xF2F8) => {}
                    Some(0xE456) => {
                        for address in 0x0340..0x03C0 {
                            writes.record(MirMem::Absolute(address));
                        }
                    }
                    _ => writes.make_unknown(),
                }
            }
            0x85 => {
                let mem = machine_operand_mem(operands)?;
                record_machine_register_store(
                    &mut writes,
                    &mut accumulator,
                    &mut zn,
                    &mut zn_register,
                    MirReg::A,
                    mem,
                );
            }
            0x8D => {
                let mem = machine_operand_mem(operands)?;
                record_machine_register_store(
                    &mut writes,
                    &mut accumulator,
                    &mut zn,
                    &mut zn_register,
                    MirReg::A,
                    mem,
                );
            }
            0x81 | 0x91 | 0x95 | 0x99 | 0x9D => {
                invalidate_accumulator_after_unknown_write(&mut accumulator);
                invalidate_zn_after_unknown_write(&mut zn);
                writes.make_unknown();
            }
            0x84 | 0x86 => {
                record_machine_register_store(
                    &mut writes,
                    &mut accumulator,
                    &mut zn,
                    &mut zn_register,
                    if opcode == 0x84 { MirReg::Y } else { MirReg::X },
                    machine_operand_mem(operands)?,
                );
            }
            0x8C | 0x8E => {
                record_machine_register_store(
                    &mut writes,
                    &mut accumulator,
                    &mut zn,
                    &mut zn_register,
                    if opcode == 0x8C { MirReg::Y } else { MirReg::X },
                    machine_operand_mem(operands)?,
                );
            }
            0x94 | 0x96 => {
                invalidate_accumulator_after_unknown_write(&mut accumulator);
                invalidate_zn_after_unknown_write(&mut zn);
                writes.make_unknown();
            }
            0x06 | 0x26 | 0x46 | 0x66 | 0xC6 | 0xE6 => {
                let mem = machine_operand_mem(operands)?;
                record_machine_write(&mut writes, &mut accumulator, &mut zn, mem.clone());
                zn = Some(MirMachineValue::DirectMem(mem));
                zn_register = None;
            }
            0x0E | 0x2E | 0x4E | 0x6E | 0xCE | 0xEE => {
                let mem = machine_operand_mem(operands)?;
                record_machine_write(&mut writes, &mut accumulator, &mut zn, mem.clone());
                zn = Some(MirMachineValue::DirectMem(mem));
                zn_register = None;
            }
            0x16 | 0x1E | 0x36 | 0x3E | 0x56 | 0x5E | 0x76 | 0x7E | 0xD6 | 0xDE | 0xF6 | 0xFE => {
                invalidate_accumulator_after_unknown_write(&mut accumulator);
                invalidate_zn_after_unknown_write(&mut zn);
                zn = None;
                zn_register = None;
                writes.make_unknown();
            }
            0xA9 => {
                let value = MirMachineValue::ConstU8(operands.first()?.value?);
                accumulator = Some(value.clone());
                zn = Some(value);
                zn_register = Some(MirReg::A);
            }
            0xA5 => {
                let value = MirMachineValue::DirectMem(machine_operand_mem(operands)?);
                accumulator = Some(value.clone());
                zn = Some(value);
                zn_register = Some(MirReg::A);
            }
            0xAD => {
                let value = MirMachineValue::DirectMem(machine_operand_mem(operands)?);
                accumulator = Some(value.clone());
                zn = Some(value);
                zn_register = Some(MirReg::A);
            }
            0xA1 | 0xB1 | 0xB5 | 0xB9 | 0xBD => {
                accumulator = None;
                zn = None;
                zn_register = Some(MirReg::A);
            }
            0xA2 | 0xA0 => {
                if opcode == 0xA2 {
                    preserves.x = false;
                } else {
                    preserves.y = false;
                }
                zn = Some(MirMachineValue::ConstU8(operands.first()?.value?));
                zn_register = Some(if opcode == 0xA2 { MirReg::X } else { MirReg::Y });
            }
            0xA6 | 0xA4 => {
                if opcode == 0xA6 {
                    preserves.x = false;
                } else {
                    preserves.y = false;
                }
                zn = Some(MirMachineValue::DirectMem(machine_operand_mem(operands)?));
                zn_register = Some(if opcode == 0xA6 { MirReg::X } else { MirReg::Y });
            }
            0xAE | 0xAC => {
                if opcode == 0xAE {
                    preserves.x = false;
                } else {
                    preserves.y = false;
                }
                zn = Some(MirMachineValue::DirectMem(machine_operand_mem(operands)?));
                zn_register = Some(if opcode == 0xAE { MirReg::X } else { MirReg::Y });
            }
            0xB6 | 0xBE | 0xB4 | 0xBC => {
                if matches!(opcode, 0xB6 | 0xBE) {
                    preserves.x = false;
                } else {
                    preserves.y = false;
                }
                zn = None;
                zn_register = Some(if matches!(opcode, 0xB6 | 0xBE) {
                    MirReg::X
                } else {
                    MirReg::Y
                });
            }
            0xAA | 0xA8 => {
                if opcode == 0xAA {
                    preserves.x = false;
                } else {
                    preserves.y = false;
                }
                zn = accumulator.clone();
                zn_register = Some(if opcode == 0xAA { MirReg::X } else { MirReg::Y });
            }
            0x88 | 0xC8 => {
                preserves.y = false;
                zn = None;
                zn_register = Some(MirReg::Y);
            }
            0xCA | 0xE8 | 0xBA => {
                preserves.x = false;
                zn = None;
                zn_register = Some(MirReg::X);
            }
            opcode if opcode_changes_accumulator(opcode) => {
                accumulator = None;
                zn = None;
                zn_register = Some(MirReg::A);
            }
            opcode if opcode_changes_zn(opcode) => {
                zn = None;
                zn_register = None;
            }
            _ => {}
        }
        index += len;
    }
    None
}

fn machine_instruction_starts(bytes: &[MachineByte]) -> Option<BTreeSet<usize>> {
    let mut starts = BTreeSet::new();
    let mut index = 0usize;
    while index < bytes.len() {
        starts.insert(index);
        let opcode = bytes[index].value?;
        let (_, _, len) = crate::codegen::decode_6502_opcode(opcode)?;
        if len == 0 || index.saturating_add(len) > bytes.len() {
            return None;
        }
        index = index.saturating_add(len);
    }
    (index == bytes.len()).then_some(starts)
}

fn flatten_machine_items(
    items: &[MirMachineItem],
    routine: &MirRoutine,
    program: &MirProgram,
) -> Option<Vec<MachineByte>> {
    flatten_machine_items_with(items, |item, remaining, _| {
        expand_machine_operand(item, remaining, routine, program)
    })
}

/// Shared instruction/operand boundaries; consumers choose their operand facts.
fn flatten_machine_items_with(
    items: &[MirMachineItem],
    mut expand: impl FnMut(&MirMachineItem, usize, usize) -> Option<Vec<MachineByte>>,
) -> Option<Vec<MachineByte>> {
    let mut bytes = Vec::new();
    let mut item_index = 0usize;
    while item_index < items.len() {
        let MirMachineItem::Byte(opcode) = &items[item_index] else {
            return None;
        };
        let (_, _, instruction_len) = crate::codegen::decode_6502_opcode(*opcode)?;
        bytes.push(MachineByte {
            value: Some(*opcode),
            memory: None,
        });
        item_index += 1;

        let mut remaining = instruction_len.saturating_sub(1);
        while remaining > 0 {
            let item = items.get(item_index)?;
            let expanded = expand(item, remaining, bytes.len())?;
            if expanded.is_empty() || expanded.len() > remaining {
                return None;
            }
            remaining -= expanded.len();
            bytes.extend(expanded);
            item_index += 1;
        }
    }
    Some(bytes)
}

pub(in crate::mir6502) fn machine_block_byte_len(
    machine: &MirMachineBlock,
    _routine: &MirRoutine,
    _program: &MirProgram,
) -> Option<usize> {
    machine.items.iter().try_fold(0usize, |size, item| {
        let item_size = match item {
            MirMachineItem::Byte(_) | MirMachineItem::CharLiteral(_) => 1,
            MirMachineItem::Word(_) | MirMachineItem::Name(_) => 2,
            MirMachineItem::StringLiteral(value) => value.len(),
            MirMachineItem::AddressExpr { selector, .. } => {
                if selector.is_some() {
                    1
                } else {
                    2
                }
            }
            MirMachineItem::AddressByte { .. } => 1,
            MirMachineItem::Relocation { kind, .. } => match kind {
                crate::asm6502::InlineAsmRelocationKind::Absolute16 => 2,
                crate::asm6502::InlineAsmRelocationKind::Byte8
                | crate::asm6502::InlineAsmRelocationKind::Low8
                | crate::asm6502::InlineAsmRelocationKind::High8 => 1,
            },
        };
        size.checked_add(item_size)
    })
}

/// Return the number of bytes that must remain immediately before this block
/// for a backward relative branch whose target precedes the block itself.
pub(in crate::mir6502) fn machine_block_backward_prefix_bytes(
    machine: &MirMachineBlock,
    routine: &MirRoutine,
    program: &MirProgram,
) -> Option<usize> {
    let bytes = flatten_machine_items(&machine.items, routine, program)
        .or_else(|| flatten_literal_machine_items(&machine.items))?;
    let starts = machine_instruction_starts(&bytes)?;
    let mut required = 0usize;
    for start in starts {
        let opcode = bytes[start].value?;
        let (_, mode, len) = crate::codegen::decode_6502_opcode(opcode)?;
        if mode != AddressingMode::Relative || len != 2 {
            continue;
        }
        let displacement = bytes.get(start + 1)?.value? as i8 as isize;
        let target = start as isize + len as isize + displacement;
        if target < 0 {
            required = required.max((-target) as usize);
        }
    }
    Some(required)
}

fn flatten_literal_machine_items(items: &[MirMachineItem]) -> Option<Vec<MachineByte>> {
    let mut bytes = Vec::new();
    for item in items {
        match item {
            MirMachineItem::Byte(value) => bytes.push(MachineByte {
                value: Some(*value),
                memory: None,
            }),
            MirMachineItem::Word(value) => {
                bytes.push(MachineByte {
                    value: Some(*value as u8),
                    memory: None,
                });
                bytes.push(MachineByte {
                    value: Some((*value >> 8) as u8),
                    memory: None,
                });
            }
            _ => return None,
        }
    }
    Some(bytes)
}

/// Prove that the entire block falls through and only stores registers to
/// literal zero-page addresses. Relocations and indexed stores require a
/// separate address proof.
pub(in crate::mir6502) fn is_literal_zero_page_register_capture(machine: &MirMachineBlock) -> bool {
    literal_zero_page_register_stores(machine).is_some()
}

fn literal_zero_page_register_stores(machine: &MirMachineBlock) -> Option<Vec<(MirReg, u8)>> {
    let bytes = flatten_literal_machine_items(&machine.items)?;
    let stores = bytes.chunks_exact(2);
    if bytes.is_empty() || !stores.remainder().is_empty() {
        return None;
    }
    stores.map(|instruction| {
        let register = match instruction[0].value? {
            0x84 => MirReg::Y,
            0x85 => MirReg::A,
            0x86 => MirReg::X,
            _ => return None,
        };
        Some((register, instruction[1].value?))
    }).collect()
}

/// Decode a fallthrough literal capture at the entry to native MIR. Consumers
/// must establish an image above ZP before composing these writes.
fn literal_entry_capture(program: &MirProgram, routine: &MirRoutine) -> Option<Vec<(MirReg, u8)>> {
    if routine.effects.opaque || routine.frame.contains_source_asm || routine.frame.callee_review.is_some()
        || routine.frame.abi_inputs_only_review.is_some()
    {
        return None;
    }
    let entry = routine.blocks.first()?;
    let [MirOp::MachineBlock { id, .. }, rest @ ..] = entry.ops.as_slice() else {
        return None;
    };
    if routine.blocks.iter().any(|block| matches!(block.terminator, MirTerminator::Unreachable))
        || rest.iter().chain(routine.blocks[1..].iter().flat_map(|block| &block.ops))
            .any(|op| matches!(op, MirOp::MachineBlock { .. }))
    {
        return None;
    }
    let machine = program.machine_blocks.iter().find(|machine| machine.id == *id)?;
    literal_zero_page_register_stores(machine)
}

/// Use an analysis-only view. The executable keeps its machine bytes for
/// emission, explicit storage observations and entry-fact freshness.
fn literal_capture_view(program: &MirProgram, routine: &MirRoutine) -> Option<MirRoutine> {
    let stores = literal_entry_capture(program, routine)?;
    let mut view = routine.clone();
    view.blocks[0].ops.splice(..1, stores.into_iter().map(|(register, byte)| MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(byte))),
        src: MirValue::Def(MirDef::Reg(register)),
        width: MirWidth::Byte,
    }));
    Some(view)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::mir6502) enum MachineBlockFallthrough {
    Stops,
    FallsThrough,
    Conservative,
}

/// Classify whether execution can continue into the bytes immediately
/// following a structured machine block. Unknown final encodings require
/// conservative retention of the following layout item.
pub(in crate::mir6502) fn machine_block_fallthrough(
    machine: &MirMachineBlock,
) -> MachineBlockFallthrough {
    let Some(last) = machine.items.last() else {
        return MachineBlockFallthrough::FallsThrough;
    };
    if matches!(machine_item_last_byte(last), Some(0x60 | 0x40)) {
        return MachineBlockFallthrough::Stops;
    }
    let trailing_address = matches!(
        last,
        MirMachineItem::Name(_)
            | MirMachineItem::AddressExpr { selector: None, .. }
            | MirMachineItem::Relocation {
                kind: crate::asm6502::InlineAsmRelocationKind::Absolute16,
                ..
            }
    );
    if trailing_address
        && machine
            .items
            .get(machine.items.len().saturating_sub(2))
            .and_then(machine_item_last_byte)
            .is_some_and(|opcode| matches!(opcode, 0x4C | 0x6C))
    {
        return MachineBlockFallthrough::Stops;
    }
    if machine_item_last_byte(last).is_none() {
        MachineBlockFallthrough::Conservative
    } else {
        MachineBlockFallthrough::FallsThrough
    }
}

fn machine_item_last_byte(item: &MirMachineItem) -> Option<u8> {
    match item {
        MirMachineItem::Byte(value) => Some(*value),
        MirMachineItem::Word(value) => Some((value >> 8) as u8),
        MirMachineItem::CharLiteral(value) => u8::try_from(*value as u32).ok(),
        MirMachineItem::StringLiteral(_)
        | MirMachineItem::Name(_)
        | MirMachineItem::AddressExpr { .. }
        | MirMachineItem::AddressByte { .. }
        | MirMachineItem::Relocation { .. } => None,
    }
}

fn summarize_machine_instruction_reads(
    mnemonic: &str,
    mode: AddressingMode,
    operands: &[MachineByte],
    reads: &mut MirKnownMemoryReads,
) {
    let stores_only = matches!(mnemonic, "STA" | "STX" | "STY");
    let control_address = matches!(mnemonic, "JMP" | "JSR");
    match mode {
        AddressingMode::ZeroPage | AddressingMode::Absolute if !stores_only && !control_address => {
            if let Some(mem) = machine_operand_mem(operands) {
                reads.record(mem);
            } else {
                reads.make_unknown();
            }
        }
        AddressingMode::AbsoluteX | AddressingMode::AbsoluteY
            if !stores_only && !control_address =>
        {
            // A named base does not bound X/Y or describe the bytes reached.
            reads.make_unknown();
        }
        AddressingMode::ZeroPageX | AddressingMode::ZeroPageY
            if !stores_only && !control_address =>
        {
            reads.make_unknown();
        }
        AddressingMode::IndirectIndexedY => {
            if let Some(lo) = machine_operand_mem(operands) {
                reads.record(lo.clone());
                reads.record(offset_mem(&lo, 1));
            } else {
                reads.make_unknown();
            }
            if !stores_only {
                reads.make_unknown();
            }
        }
        AddressingMode::IndexedIndirectX | AddressingMode::Indirect => {
            reads.make_unknown();
        }
        AddressingMode::Implied
        | AddressingMode::Accumulator
        | AddressingMode::Immediate
        | AddressingMode::Relative
        | AddressingMode::ZeroPage
        | AddressingMode::ZeroPageX
        | AddressingMode::ZeroPageY
        | AddressingMode::Absolute
        | AddressingMode::AbsoluteX
        | AddressingMode::AbsoluteY => {}
    }
}

fn expand_machine_operand(
    item: &MirMachineItem,
    remaining: usize,
    routine: &MirRoutine,
    program: &MirProgram,
) -> Option<Vec<MachineByte>> {
    let unknown = |count: usize, memory: Option<MirMem>| {
        (0..count)
            .map(|index| MachineByte {
                value: None,
                memory: (index == 0).then(|| memory.clone()).flatten(),
            })
            .collect::<Vec<_>>()
    };
    match item {
        MirMachineItem::Byte(value) => Some(vec![MachineByte {
            value: Some(*value),
            memory: None,
        }]),
        MirMachineItem::Word(value) if remaining >= 2 => Some(vec![
            MachineByte {
                value: Some(*value as u8),
                memory: None,
            },
            MachineByte {
                value: Some((*value >> 8) as u8),
                memory: None,
            },
        ]),
        MirMachineItem::Word(_) => None,
        MirMachineItem::CharLiteral(_) => Some(unknown(1, None)),
        MirMachineItem::Name(name) => {
            let memory = resolve_machine_storage(name, 0, routine, program);
            Some(machine_address_bytes(memory, remaining))
        }
        MirMachineItem::AddressExpr {
            selector,
            atom,
            offset,
            ..
        } => {
            let memory = match atom {
                MirMachineAtom::Name(name) => {
                    resolve_machine_storage(name, *offset, routine, program)
                }
                MirMachineAtom::Number(value) => offset_address(*value, *offset).map(absolute_mem),
                MirMachineAtom::Current => None,
            };
            let numeric = match atom {
                MirMachineAtom::Number(value) => offset_address(*value, *offset),
                MirMachineAtom::Name(_) | MirMachineAtom::Current => {
                    memory.as_ref().and_then(resolved_absolute_address)
                }
            };
            match selector {
                Some(MirMachineByteSelector::Low) => Some(vec![MachineByte {
                    value: numeric.map(|value| value as u8),
                    memory: None,
                }]),
                Some(MirMachineByteSelector::High) => Some(vec![MachineByte {
                    value: numeric.map(|value| (value >> 8) as u8),
                    memory: None,
                }]),
                None => Some(machine_address_bytes(memory, remaining)),
            }
        }
        MirMachineItem::AddressByte { .. } => Some(unknown(1, None)),
        MirMachineItem::Relocation { kind, target, addend, requires_zero_page, .. } => {
            let width = match kind {
                crate::asm6502::InlineAsmRelocationKind::Absolute16 => 2,
                crate::asm6502::InlineAsmRelocationKind::Byte8
                | crate::asm6502::InlineAsmRelocationKind::Low8
                | crate::asm6502::InlineAsmRelocationKind::High8 => 1,
            };
            let memory = match target {
                crate::mir6502::ir::MirInlineAsmTarget::Memory(memory) => {
                    Some(offset_memory(memory.clone(), *addend)?)
                }
                crate::mir6502::ir::MirInlineAsmTarget::Absolute(address) => {
                    Some(absolute_mem(offset_address(*address, *addend)?))
                }
                crate::mir6502::ir::MirInlineAsmTarget::Routine(_)
                | crate::mir6502::ir::MirInlineAsmTarget::InlineOffset(_) => None,
            };
            let value = memory.as_ref().and_then(resolved_absolute_address);
            if value.is_some_and(|v| v > 255)
                && (*requires_zero_page || *kind == crate::asm6502::InlineAsmRelocationKind::Byte8)
            { return None; }
            // A selected byte is a numeric byte, not the full symbolic address.
            // A required-ZP operand can retain its identity: emission verifies
            // that no address bits are discarded. Other symbolic selectors
            // stay unresolved until layout and cannot certify a memory access.
            let memory = match kind {
                crate::asm6502::InlineAsmRelocationKind::High8 => None,
                crate::asm6502::InlineAsmRelocationKind::Low8 if !requires_zero_page => None,
                _ => memory,
            };
            if memory.as_ref().is_some_and(|m| !machine_memory_within_object(m, routine, program)) {
                return None;
            }
            Some(
                (0..width)
                    .map(|index| {
                        let shift = match kind {
                            crate::asm6502::InlineAsmRelocationKind::High8 => 8,
                            crate::asm6502::InlineAsmRelocationKind::Absolute16 => index * 8,
                            crate::asm6502::InlineAsmRelocationKind::Byte8
                            | crate::asm6502::InlineAsmRelocationKind::Low8 => 0,
                        };
                        MachineByte {
                            value: value.map(|value| (value >> shift) as u8),
                            memory: (index == 0).then(|| memory.clone()).flatten(),
                        }
                    })
                    .collect(),
            )
        }
        MirMachineItem::StringLiteral(_) => None,
    }
}

fn machine_address_bytes(memory: Option<MirMem>, width: usize) -> Vec<MachineByte> {
    let value = memory.as_ref().and_then(resolved_absolute_address);
    (0..width)
        .map(|index| MachineByte {
            value: value.map(|value| (value >> (index * 8)) as u8),
            memory: (index == 0).then(|| memory.clone()).flatten(),
        })
        .collect()
}

fn resolve_machine_storage(
    name: &str,
    offset: i32,
    routine: &MirRoutine,
    program: &MirProgram,
) -> Option<MirMem> {
    if let Some(slot) = routine
        .frame
        .params
        .iter()
        .chain(&routine.frame.locals)
        .find(|slot| slot.name.as_deref() == Some(name))
    {
        let memory = match slot.base {
            MirStorageBase::Param(id) | MirStorageBase::ParamAbiOnly(id) => {
                MirMem::Param { id, offset: 0 }
            }
            MirStorageBase::Local(id) | MirStorageBase::LocalAlias { id, .. } => {
                MirMem::Local { id, offset: 0 }
            }
            MirStorageBase::Spill(id) => MirMem::Spill { id, offset: 0 },
            MirStorageBase::Global(id) => MirMem::Global { id, offset: 0 },
            MirStorageBase::Static(id) => MirMem::Static { id, offset: 0 },
            MirStorageBase::Absolute(address) => absolute_mem(address),
        };
        return offset_memory(memory, i32::from(slot.offset).saturating_add(offset));
    }

    if let Some(global) = program.globals.iter().find(|global| global.name == name) {
        let memory = match global.backing {
            MirGlobalBacking::Ordinary { offset } => MirMem::Global {
                id: global.id,
                offset,
            },
            MirGlobalBacking::Absolute(address) => absolute_mem(address),
            MirGlobalBacking::Alias {
                target,
                offset: alias_offset,
            } => MirMem::Global {
                id: target,
                offset: alias_offset,
            },
        };
        return offset_memory(memory, offset);
    }

    program
        .statics
        .iter()
        .find(|static_data| static_data.name == name)
        .and_then(|static_data| {
            offset_memory(
                MirMem::Static {
                    id: static_data.id,
                    offset: 0,
                },
                offset,
            )
        })
}

fn offset_address(address: u16, offset: i32) -> Option<u16> {
    let value = i64::from(address).checked_add(i64::from(offset))?;
    u16::try_from(value).ok()
}

fn offset_memory(memory: MirMem, offset: i32) -> Option<MirMem> {
    Some(match memory {
        MirMem::Absolute(a) => absolute_mem(offset_address(a, offset)?),
        MirMem::FixedZeroPage(a) => absolute_mem(offset_address(u16::from(a.0), offset)?),
        MirMem::Global { id, offset: old } => MirMem::Global { id, offset: offset_address(old, offset)? },
        MirMem::Static { id, offset: old } => MirMem::Static { id, offset: offset_address(old, offset)? },
        MirMem::Param { id, offset: old } => MirMem::Param { id, offset: offset_address(old, offset)? },
        MirMem::Local { id, offset: old } => MirMem::Local { id, offset: offset_address(old, offset)? },
        MirMem::Spill { id, offset: old } => MirMem::Spill { id, offset: offset_address(old, offset)? },
        MirMem::ZeroPage(slot) if offset == 0 => MirMem::ZeroPage(slot),
        MirMem::ZeroPage(_) => return None,
    })
}

fn machine_memory_within_object(mem: &MirMem, routine: &MirRoutine, program: &MirProgram) -> bool {
    match mem {
        MirMem::Global { id, offset } => program.globals.iter()
            .any(|g| g.id == *id && *offset < g.storage_size),
        MirMem::Static { id, offset } => program.statics.iter()
            .any(|s| s.id == *id && usize::from(*offset) < s.image.bytes.len()),
        MirMem::Param { id, offset } => routine.frame.params.iter()
            .any(|s| matches!(s.base, MirStorageBase::Param(p) | MirStorageBase::ParamAbiOnly(p) if p == *id)
                && *offset < s.storage_size),
        MirMem::Local { id, offset } => routine.frame.locals.iter()
            .any(|s| matches!(s.base, MirStorageBase::Local(l) | MirStorageBase::LocalAlias { id: l, .. } if l == *id)
                && *offset < s.storage_size),
        MirMem::Spill { .. } => false,
        MirMem::Absolute(_) | MirMem::FixedZeroPage(_) | MirMem::ZeroPage(_) => true,
    }
}

fn resolved_absolute_address(memory: &MirMem) -> Option<u16> {
    match memory {
        MirMem::Absolute(address) => Some(*address),
        MirMem::FixedZeroPage(slot) => Some(u16::from(slot.0)),
        MirMem::Static { .. }
        | MirMem::Global { .. }
        | MirMem::Local { .. }
        | MirMem::Param { .. }
        | MirMem::Spill { .. }
        | MirMem::ZeroPage(_) => None,
    }
}

fn machine_operand_mem(operands: &[MachineByte]) -> Option<MirMem> {
    operands
        .first()
        .and_then(|operand| operand.memory.clone())
        .or_else(|| known_u16_or_u8(operands).map(absolute_mem))
}

fn record_machine_write(
    writes: &mut MirKnownMemoryWrites,
    accumulator: &mut Option<MirMachineValue>,
    zn: &mut Option<MirMachineValue>,
    mem: MirMem,
) {
    if accumulator
        .as_ref()
        .is_some_and(|value| value == &MirMachineValue::DirectMem(mem.clone()))
    {
        *accumulator = None;
    }
    if zn
        .as_ref()
        .is_some_and(|value| value == &MirMachineValue::DirectMem(mem.clone()))
    {
        *zn = None;
    }
    writes.record(mem);
}

fn record_machine_register_store(
    writes: &mut MirKnownMemoryWrites,
    accumulator: &mut Option<MirMachineValue>,
    zn: &mut Option<MirMachineValue>,
    zn_register: &mut Option<MirReg>,
    source: MirReg,
    mem: MirMem,
) {
    let source_established_zn = *zn_register == Some(source)
        || (source == MirReg::A
            && zn.as_ref().is_some_and(|value| Some(value) == accumulator.as_ref()));
    record_machine_write(writes, accumulator, zn, mem.clone());
    if source == MirReg::A {
        *accumulator = Some(MirMachineValue::DirectMem(mem.clone()));
    }
    if source_established_zn {
        *zn = Some(MirMachineValue::DirectMem(mem));
        *zn_register = Some(source);
    }
}

fn invalidate_accumulator_after_unknown_write(accumulator: &mut Option<MirMachineValue>) {
    if matches!(
        accumulator,
        Some(MirMachineValue::DirectMem(_) | MirMachineValue::IndexedMem { .. })
    ) {
        *accumulator = None;
    }
}

fn invalidate_zn_after_unknown_write(zn: &mut Option<MirMachineValue>) {
    if matches!(
        zn,
        Some(MirMachineValue::DirectMem(_) | MirMachineValue::IndexedMem { .. })
    ) {
        *zn = None;
    }
}

fn opcode_changes_accumulator(opcode: u8) -> bool {
    matches!(
        opcode,
        0x01 | 0x05
            | 0x09
            | 0x0A
            | 0x0D
            | 0x11
            | 0x15
            | 0x19
            | 0x1D
            | 0x21
            | 0x25
            | 0x29
            | 0x2A
            | 0x2D
            | 0x31
            | 0x35
            | 0x39
            | 0x3D
            | 0x41
            | 0x45
            | 0x49
            | 0x4A
            | 0x4D
            | 0x51
            | 0x55
            | 0x59
            | 0x5D
            | 0x61
            | 0x65
            | 0x68
            | 0x69
            | 0x6A
            | 0x6D
            | 0x71
            | 0x75
            | 0x79
            | 0x7D
            | 0x8A
            | 0x98
            | 0xA1
            | 0xA5
            | 0xA9
            | 0xAD
            | 0xB1
            | 0xB5
            | 0xB9
            | 0xBD
            | 0xE1
            | 0xE5
            | 0xE9
            | 0xED
            | 0xF1
            | 0xF5
            | 0xF9
            | 0xFD
    )
}

fn opcode_changes_zn(opcode: u8) -> bool {
    matches!(
        opcode,
        0x24 | 0x28
            | 0x2C
            | 0xC0
            | 0xC1
            | 0xC4
            | 0xC5
            | 0xC9
            | 0xCC
            | 0xCD
            | 0xD1
            | 0xD5
            | 0xD9
            | 0xDD
            | 0xE0
            | 0xE4
            | 0xEC
    )
}

fn known_u16(bytes: &[MachineByte]) -> Option<u16> {
    Some(u16::from(bytes.first()?.value?) | (u16::from(bytes.get(1)?.value?) << 8))
}

fn known_u16_or_u8(bytes: &[MachineByte]) -> Option<u16> {
    match bytes {
        [byte] => byte.value.map(u16::from),
        [_, _, ..] => known_u16(bytes),
        [] => None,
    }
}

fn absolute_mem(address: u16) -> MirMem {
    match u8::try_from(address) {
        Ok(slot) => MirMem::FixedZeroPage(MirFixedZpSlot(slot)),
        Err(_) => MirMem::Absolute(address),
    }
}

fn offset_mem(mem: &MirMem, offset: u16) -> MirMem {
    match mem {
        MirMem::Absolute(address) => MirMem::Absolute(address.saturating_add(offset)),
        MirMem::Static {
            id,
            offset: current,
        } => MirMem::Static {
            id: *id,
            offset: current.saturating_add(offset),
        },
        MirMem::Global {
            id,
            offset: current,
        } => MirMem::Global {
            id: *id,
            offset: current.saturating_add(offset),
        },
        MirMem::Local {
            id,
            offset: current,
        } => MirMem::Local {
            id: *id,
            offset: current.saturating_add(offset),
        },
        MirMem::Param {
            id,
            offset: current,
        } => MirMem::Param {
            id: *id,
            offset: current.saturating_add(offset),
        },
        MirMem::Spill {
            id,
            offset: current,
        } => MirMem::Spill {
            id: *id,
            offset: current.saturating_add(offset),
        },
        MirMem::ZeroPage(slot) => MirMem::ZeroPage(*slot),
        MirMem::FixedZeroPage(slot) => MirMem::FixedZeroPage(MirFixedZpSlot(
            slot.0
                .saturating_add(u8::try_from(offset).unwrap_or(u8::MAX)),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    mod contracts {
        include!("known_callees/contract_tests.rs");
    }
    mod directional_reads {
        include!("known_callees/directional_reads_tests.rs");
    }
    mod fixed_overlap {
        include!("known_callees/fixed_overlap_tests.rs");
    }
    mod fixed_observations {
        include!("known_callees/fixed_observations_tests.rs");
    }
    use crate::mir6502::ir::{
        MirAddr, MirBlock, MirBlockId, MirCallAbi, MirDef, MirEffects, MirFrame, MirGlobal,
        MirMachineBlockId, MirRegisterSet, MirRoutineAbi, MirValue, MirWidth, MirZpAllocation,
        MirZpSlot,
    };

    fn routine(id: u32, ops: Vec<MirOp>, terminator: MirTerminator) -> MirRoutine {
        MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id: RoutineId(id),
            name: format!("r{id}"),
            abi: MirRoutineAbi::Action,
            frame: MirFrame::default(),
            temps: Vec::new(),
            blocks: vec![MirBlock {
                id: MirBlockId(id),
                label: format!("b{id}"),
                params: Vec::new(),
                ops,
                terminator,
            }],
            effects: MirEffects::default(),
        }
    }

    #[test]
    fn pointer_offset_recipe_has_exact_writes_but_unknown_pointee_reads() {
        use crate::mir6502::ir::{MirAddressConsumer, MirBinaryOp, MirPointerPair};
        for op in [MirBinaryOp::Add, MirBinaryOp::Sub] {
            let p = program(vec![routine(0, vec![MirOp::OffsetPointerByIndirectByte {
                op, dst: MirMem::FixedZeroPage(MirFixedZpSlot(0xe2)),
                source: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: MirFixedZpSlot(0xe0) }),
                offset: 0,
            }], MirTerminator::Return)], vec![]);
            let facts = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
            let exit = facts.get(RoutineId(0)).unwrap();
            for slot in 0xe0..=0xe5 {
                assert_eq!(exit.writes().preserves_fixed_byte(MirFixedZpSlot(slot), facts.fixed_storage()), !matches!(slot, 0xe2 | 0xe3));
            }
            assert!(matches!(exit.reads(), MirKnownMemoryReads::Unknown));
        }
    }

    fn program(routines: Vec<MirRoutine>, machine_blocks: Vec<MirMachineBlock>) -> MirProgram {
        MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines,
            machine_blocks,
            runtime_helpers: Vec::new(),
        }
    }

    #[test]
    fn structured_region_summaries_preserve_identity_offset_and_extent() {
        use crate::mir6502::ir::MirMemoryRegion;
        use crate::nir::{LocalId, ParamId, SymbolId};
        for (kind, expected) in [
            (MirMemoryRegionKind::Global(SymbolId(7)), vec![
                MirMem::Global { id: SymbolId(7), offset: 3 },
                MirMem::Global { id: SymbolId(7), offset: 4 },
            ]),
            (MirMemoryRegionKind::Static(SymbolId(7)), vec![
                MirMem::Static { id: SymbolId(7), offset: 3 },
                MirMem::Static { id: SymbolId(7), offset: 4 },
            ]),
            (MirMemoryRegionKind::Local(LocalId(7)), vec![
                MirMem::Local { id: LocalId(7), offset: 3 },
                MirMem::Local { id: LocalId(7), offset: 4 },
            ]),
            (MirMemoryRegionKind::Param(ParamId(7)), vec![
                MirMem::Param { id: ParamId(7), offset: 3 },
                MirMem::Param { id: ParamId(7), offset: 4 },
            ]),
            (MirMemoryRegionKind::AbsoluteRange, vec![MirMem::Absolute(3), MirMem::Absolute(4)]),
            (MirMemoryRegionKind::ZeroPage, vec![absolute_mem(3), absolute_mem(4)]),
        ] {
            let effect = MirMemoryEffect::Regions(vec![MirMemoryRegion { kind, offset: 3, size: 2 }]);
            let mut reads = MirKnownMemoryReads::exact();
            let mut writes = MirKnownMemoryWrites::exact();
            summarize_structured_reads(&effect, false, &mut reads);
            summarize_structured_writes(&effect, false, &mut writes);
            assert_eq!(reads, MirKnownMemoryReads::Exact(expected.clone()), "{effect:?}");
            assert_eq!(writes, MirKnownMemoryWrites::Exact(expected.clone()), "{effect:?}");
            for byte in expected {
                assert!(writes.may_write_mem(&byte, &MirFixedStorage::default()), "{effect:?}: {byte:?}");
            }
        }
    }

    #[test]
    fn structured_region_summaries_check_complete_extent_without_saturation() {
        use crate::mir6502::ir::MirMemoryRegion;
        use crate::nir::{LocalId, ParamId, SymbolId};
        for (kind, last) in [
            (MirMemoryRegionKind::Global(SymbolId(0)), u16::MAX),
            (MirMemoryRegionKind::Static(SymbolId(0)), u16::MAX),
            (MirMemoryRegionKind::Local(LocalId(0)), u16::MAX),
            (MirMemoryRegionKind::Param(ParamId(0)), u16::MAX),
            (MirMemoryRegionKind::AbsoluteRange, u16::MAX),
            (MirMemoryRegionKind::ZeroPage, 255),
        ] {
            for (offset, size, exact) in [(last, 0, true), (last, 1, true),
                (last - 1, 2, true), (last, 2, false), (last - 1, 3, false)] {
                let effect = MirMemoryEffect::Regions(vec![
                    MirMemoryRegion { kind: MirMemoryRegionKind::AbsoluteRange, offset: 0x600, size: 1 },
                    MirMemoryRegion { kind: kind.clone(), offset, size },
                ]);
                let mut reads = MirKnownMemoryReads::exact();
                let mut writes = MirKnownMemoryWrites::exact();
                summarize_structured_reads(&effect, false, &mut reads);
                summarize_structured_writes(&effect, false, &mut writes);
                if exact {
                    let MirKnownMemoryReads::Exact(bytes) = reads else { panic!("{effect:?}") };
                    assert_eq!(bytes.len(), usize::from(size) + 1, "{effect:?}");
                    assert_eq!(writes, MirKnownMemoryWrites::Exact(bytes), "{effect:?}");
                } else {
                    assert_eq!(reads, MirKnownMemoryReads::Unknown, "{effect:?}");
                    assert_eq!(writes, MirKnownMemoryWrites::Unknown, "{effect:?}");
                }
            }
        }
        for (effect, opaque) in [
            (MirMemoryEffect::Regions(vec![MirMemoryRegion {
                kind: MirMemoryRegionKind::ZeroPage, offset: 256, size: 1,
            }]), false),
            (MirMemoryEffect::Regions(vec![MirMemoryRegion {
                kind: MirMemoryRegionKind::Stack, offset: 0, size: 1,
            }]), false),
            (MirMemoryEffect::Unknown, false),
            (MirMemoryEffect::All, false),
            (MirMemoryEffect::None, true),
        ] {
            let mut reads = MirKnownMemoryReads::exact();
            let mut writes = MirKnownMemoryWrites::exact();
            summarize_structured_reads(&effect, opaque, &mut reads);
            summarize_structured_writes(&effect, opaque, &mut writes);
            assert_eq!(reads, MirKnownMemoryReads::Unknown, "{effect:?}");
            assert_eq!(writes, MirKnownMemoryWrites::Unknown, "{effect:?}");
        }
    }

    #[test]
    fn callee_facts_directional_writes_cover_expanded_read_recipes() {
        use crate::mir6502::ir::{MirAddressConsumer, MirBinaryOp, MirPointerPair, MirCondDest, MirCompareOp, MirTempId};
        let source = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: MirFixedZpSlot(0xac) });
        let other = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: MirFixedZpSlot(0xae) });
        let load = MirOp::LoadIndirect { consumer: source, dst: MirDef::Reg(MirReg::A), offset: 1 };
        let compare = MirOp::CompareIndirectBytes { dst: MirCondDest::Flags, op: MirCompareOp::Eq,
            left: source, right: other, offset: 0, signed: false };
        let word_compare = MirOp::CompareIndirectWords { dst: MirCondDest::Flags, op: MirCompareOp::Lt,
            left: source, right: other, offset: 0, signed: false };
        for (op, expected) in [
            (load, vec![]), (compare, vec![]), (word_compare, vec![]),
            (MirOp::OffsetPointerByIndirectByte { op: MirBinaryOp::Add,
                dst: absolute_mem(0xe2), source, offset: 0 }, vec![0xe2, 0xe3]),
            (MirOp::OffsetPointerByIndirectBytePlusOne { dst: absolute_mem(0xe2), source, offset: 0 }, vec![0xe2, 0xe3]),
            (MirOp::CopyIndirectBytesToFixedZp { source, source_offset: 0,
                destinations: vec![MirFixedZpSlot(0xa0), MirFixedZpSlot(0xa1)] }, vec![0xa0, 0xa1]),
        ] {
            let mut p = program(vec![routine(0, vec![op.clone()], MirTerminator::Return)], vec![]);
            p.routines[0].frame.fixed_zero_page = [0xa0, 0xa1, 0xac, 0xad, 0xae, 0xaf, 0xe2, 0xe3]
                .into_iter().map(MirFixedZpSlot).collect();
            let e = classify_op(&op);
            assert!(e.memory.indirect_reads && e.memory.has_unknown_effects);
            for facts in [MirKnownCalleeSummaries::analyze(&p), MirKnownCalleeSummaries::analyze_for_rewriting(&p)] {
                let s = facts.get(RoutineId(0)).unwrap();
                assert_eq!(s.reads(), &MirKnownMemoryReads::Unknown, "{op:?}");
                assert_eq!(s.writes(), &MirKnownMemoryWrites::Exact(expected.iter().copied().map(absolute_mem).collect()), "{op:?}");
            }
            // Check the selected recipe, not just another projection of the
            // same effect fields. Account for data writes and the independent
            // balanced stack staging promised by these selected recipes.
            let origin = 0x3000;
            let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(origin);
            let emitted = crate::mir6502::emit::emit_program(&p, origin, &mut emitter).unwrap();
            let bytes = emitter.finish_with_relocations().unwrap().bytes;
            let mut offset = usize::from(emitted.routine_addresses[0].address - origin);
            let mut actual = BTreeSet::new();
            let mut stack_depth = 0i32;
            while offset < bytes.len() {
                let (name, mode, len) = crate::codegen::decode_6502_opcode(bytes[offset]).unwrap();
                assert!(!matches!(name, "JSR" | "BRK"), "hidden call: {op:?}");
                match name {
                    "PHA" | "PHP" => stack_depth += 1,
                    "PLA" | "PLP" => stack_depth -= 1,
                    _ => {},
                }
                assert!(stack_depth >= 0, "unexpected incoming stack read: {op:?}");
                if matches!(name, "STA" | "STX" | "STY" | "INC" | "DEC" | "ASL" | "LSR" | "ROL" | "ROR")
                    && mode != AddressingMode::Accumulator
                {
                    let address = match mode {
                        AddressingMode::ZeroPage => u16::from(bytes[offset + 1]),
                        AddressingMode::Absolute => u16::from_le_bytes([bytes[offset + 1], bytes[offset + 2]]),
                        _ => panic!("unbounded emitted write: {op:?}"),
                    };
                    actual.insert(address);
                }
                offset += len;
            }
            assert_eq!(stack_depth, 0, "unbalanced stack staging: {op:?}");
            assert_eq!(actual, expected.into_iter().collect(), "{op:?}");
        }
        let slot = MirZpSlot(0);
        let mut bound = routine(0, vec![
            MirOp::LoadIndirect { consumer: source, dst: MirDef::Reg(MirReg::A), offset: 0 },
            MirOp::Store { dst: MirAddr::Direct(MirMem::ZeroPage(slot)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte },
        ], MirTerminator::Return);
        bound.frame.virtual_zero_page.push(slot);
        bound.frame.zero_page_allocations.push(MirZpAllocation { slot, start: MirFixedZpSlot(0xe4), size: 1 });
        let p = program(vec![bound], vec![]);
        assert_eq!(MirKnownCalleeSummaries::analyze_for_rewriting(&p).get(RoutineId(0)).unwrap().writes(),
            &MirKnownMemoryWrites::Exact(vec![absolute_mem(0xe4)]));
        for op in [
            MirOp::LoadIndirect { consumer: source, dst: MirDef::VTemp(MirTempId(0)), offset: 0 },
            MirOp::CompareIndirectBytes { dst: MirCondDest::Temp(MirTempId(0)), op: MirCompareOp::Eq,
                left: source, right: other, offset: 0, signed: false },
            MirOp::StoreIndirect { consumer: source, src: MirValue::Def(MirDef::Reg(MirReg::A)), offset: 0 },
            MirOp::IndirectByteCompound { op: MirBinaryOp::Add, target: other, source, offset: 0 },
            MirOp::Barrier { effects: MirEffects::default() },
            MirOp::RuntimeHelper { factor: None, helper: crate::mir6502::ir::MirRuntimeHelper::SArgs,
                args: vec![], result: None, additional_results: vec![],
                effects: MirEffects { opaque: true, ..Default::default() } },
            MirOp::Store { dst: MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(99))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte },
        ] {
            let p = program(vec![routine(0, vec![op.clone()], MirTerminator::Return)], vec![]);
            assert_eq!(MirKnownCalleeSummaries::analyze_for_rewriting(&p).get(RoutineId(0)).unwrap().writes(),
                &MirKnownMemoryWrites::Unknown, "{op:?}");
        }
    }

    fn callee_facts_machine(items: Vec<MirMachineItem>) -> MirProgram {
        let id = MirMachineBlockId(0);
        program(vec![routine(0, vec![MirOp::MachineBlock {
            id, effects: MirEffects::default(),
        }], MirTerminator::Unreachable)], vec![MirMachineBlock { id, source_span: None, items }])
    }

    #[test]
    fn callee_facts_machine_memory_indexed_reads_and_typed_offsets() {
        use crate::mir6502::ir::{MirInlineAsmTarget as Target, MirStatic, MirDataImage};
        use crate::asm6502::InlineAsmRelocationKind as Kind;
        let relocation = |kind, target, addend, requires_zero_page| MirMachineItem::Relocation {
            symbol_use: None,
            kind, target, addend, requires_zero_page, span: crate::source::Span { start: 0, end: 0 },
        };
        let global = MirMem::Global { id: crate::nir::SymbolId(0), offset: 0 };
        let static_mem = MirMem::Static { id: crate::nir::SymbolId(1), offset: 0 };
        for mem in [global.clone(), static_mem.clone()] {
            for opcode in [0xbd, 0xb9] {
                let mut p = callee_facts_machine(vec![MirMachineItem::Byte(opcode),
                    relocation(Kind::Absolute16, Target::Memory(mem.clone()), 1, false),
                    MirMachineItem::Byte(0x85), MirMachineItem::Byte(0xa0), MirMachineItem::Byte(0x60)]);
                p.globals.push(MirGlobal { id: crate::nir::SymbolId(0), name: "table".into(), kind: "byte".into(),
                    width: Some(MirWidth::Byte), storage_size: 4, backing: MirGlobalBacking::Ordinary { offset: 0 }, init: None });
                p.statics.push(MirStatic { id: crate::nir::SymbolId(1), name: "constant".into(), ty: "byte".into(),
                    image: MirDataImage { bytes: vec![1,2,3,4], relocations: vec![] }, display: String::new(),
                    alignment: 1, mutable: false, section: "rodata".into() });
                let s = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
                let s = s.get(RoutineId(0)).unwrap();
                assert_eq!(s.reads(), &MirKnownMemoryReads::Unknown);
                assert!(s.reads().may_read_caller_private_byte(0x7001, &MirFixedStorage::default()));
                assert_eq!(s.writes(), &MirKnownMemoryWrites::Exact(vec![MirMem::FixedZeroPage(MirFixedZpSlot(0xa0))]));
                for addend in [1, 3, 4, -1] {
                    p.machine_blocks[0].items[0] = MirMachineItem::Byte(0xad);
                    p.machine_blocks[0].items[1] = relocation(Kind::Absolute16, Target::Memory(mem.clone()), addend, false);
                    let s = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
                    if (0..4).contains(&addend) {
                        assert_eq!(s.get(RoutineId(0)).unwrap().reads(), &MirKnownMemoryReads::Exact(vec![offset_mem(&mem, addend as u16)]));
                    } else { assert_eq!(s.get(RoutineId(0)).unwrap().reads(), &MirKnownMemoryReads::Unknown); }
                }
            }
        }
        for (base, addend, expected) in [(0x7080, 1, 0x7081), (0x7082, -1, 0x7081), (0xff, 1, 0x100)] {
            let p = callee_facts_machine(vec![MirMachineItem::Byte(0xad),
                relocation(Kind::Absolute16, Target::Absolute(base), addend, false), MirMachineItem::Byte(0x60)]);
            let s = MirKnownCalleeSummaries::analyze(&p);
            assert_eq!(s.get(RoutineId(0)).unwrap().reads(), &MirKnownMemoryReads::Exact(vec![absolute_mem(expected)]));
            assert!(s.get(RoutineId(0)).unwrap().reads().may_read_caller_private_byte(expected, s.fixed_storage()));
        }
        let p = callee_facts_machine(vec![]);
        for (kind, expected) in [(Kind::Low8, 0), (Kind::High8, 0x71)] {
            let operand = expand_machine_operand(&relocation(kind, Target::Absolute(0x70ff), 1, false), 1, &p.routines[0], &p).unwrap();
            assert_eq!(operand[0].value, Some(expected));
            assert_eq!(machine_operand_mem(&operand), Some(absolute_mem(u16::from(expected))));
        }
        for (base, delta) in [(0xffff, 1), (0, -1)] {
            assert!(expand_machine_operand(&relocation(Kind::Absolute16, Target::Absolute(base), delta, false), 2, &p.routines[0], &p).is_none());
        }
        assert!(expand_machine_operand(&relocation(Kind::Low8, Target::Absolute(0xff), 1, true), 1, &p.routines[0], &p).is_none());
        assert!(expand_machine_operand(&relocation(Kind::Byte8, Target::Absolute(0xff), 1, false), 1, &p.routines[0], &p).is_none());
        let selected = expand_machine_operand(&relocation(Kind::Low8, Target::Memory(global), 0, false), 1, &p.routines[0], &p).unwrap();
        assert!(machine_operand_mem(&selected).is_none());
        assert_eq!(offset_memory(MirMem::Global { id: crate::nir::SymbolId(0), offset: 2 }, -1),
            Some(MirMem::Global { id: crate::nir::SymbolId(0), offset: 1 }));
    }

    #[test]
    fn callee_facts_flags_stores_require_known_flag_provenance() {
        // Initial STA and STA after a call do not define N/Z. Loads and native
        // ALU results still establish flags even with unknown byte provenance.
        for (prefix, related) in [
            (vec![], false),
            (vec![0x20, 0x34, 0x12], false),
            (vec![0xa9, 0, 0xa2, 0x80], false),
            (vec![0xa9, 0], true),
            (vec![0x29, 0x7f], true),
            (vec![0xb1, 0xac], true),
        ] {
            let p = callee_facts_machine(prefix.iter().copied().chain([0x85, 0xa0, 0x60])
                .map(MirMachineItem::Byte).collect());
            for summaries in [MirKnownCalleeSummaries::analyze(&p), MirKnownCalleeSummaries::analyze_for_rewriting(&p)] {
                let s = summaries.get(RoutineId(0)).unwrap();
                let home = MirMachineValue::DirectMem(MirMem::FixedZeroPage(MirFixedZpSlot(0xa0)));
                assert_eq!(s.accumulator(), Some(&home), "{prefix:x?}");
                assert_eq!(s.zn() == Some(&home), related, "{prefix:x?}");
                if prefix.is_empty() { assert!(s.preserves.x && s.preserves.y); }
            }
        }
        for (load, store) in [(0xa2, 0x86), (0xa0, 0x84)] {
            let p = callee_facts_machine([load, 7, store, 0xa0, 0x60].into_iter().map(MirMachineItem::Byte).collect());
            assert_eq!(MirKnownCalleeSummaries::analyze_for_rewriting(&p).get(RoutineId(0)).unwrap().zn(),
                Some(&MirMachineValue::DirectMem(MirMem::FixedZeroPage(MirFixedZpSlot(0xa0)))));
        }
    }

    #[test]
    fn exact_zn_exit_fact_is_part_of_the_known_callee_contract() {
        let value = MirMachineValue::ConstU8(0);
        let summary = MirKnownCalleeExitSummary {
            reviewed: None,
            accumulator: None,
            zn: Some(value.clone()),
            preserves: MirRegisterSet::default(),
            reads: MirKnownMemoryReads::Unknown,
            writes: MirKnownMemoryWrites::Unknown,
            write_blocker: None,
        };
        assert_eq!(summary.zn(), Some(&value));
        assert_eq!(MirKnownCalleeExitSummary::default().zn(), None);
    }

    #[test]
    fn summarizes_registers_preserved_on_every_return_path() {
        let mut split = routine(0, Vec::new(), MirTerminator::Return);
        split.blocks = vec![
            MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Branch {
                    cond: crate::mir6502::ir::MirCond::FlagTest(
                        crate::mir6502::ir::MirFlagTest::ZSet,
                    ),
                    then_edge: crate::mir6502::ir::MirEdge::plain(MirBlockId(1)),
                    else_edge: crate::mir6502::ir::MirEdge::plain(MirBlockId(2)),
                },
            },
            MirBlock {
                id: MirBlockId(1),
                label: "clobber_x".to_string(),
                params: Vec::new(),
                ops: vec![MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::X),
                    value: 1,
                    width: MirWidth::Byte,
                }],
                terminator: MirTerminator::Return,
            },
            MirBlock {
                id: MirBlockId(2),
                label: "preserve".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Return,
            },
        ];

        let summaries = MirKnownCalleeSummaries::analyze(&program(vec![split], Vec::new()));
        let summary = summaries.get(RoutineId(0)).expect("routine summary");
        assert!(!summary.preserves_register(MirReg::X));
        assert!(summary.preserves_register(MirReg::Y));
    }

    #[test]
    fn propagates_register_preservation_through_known_direct_calls() {
        let callee = routine(
            1,
            vec![MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::X),
                value: 1,
                width: MirWidth::Byte,
            }],
            MirTerminator::Return,
        );
        let caller = routine(
            0,
            vec![MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Routine(callee.id),
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: Vec::new(),
                    result: None,
                    clobbers: MirRegisterSet {
                        a: true,
                        x: true,
                        y: true,
                        flags: true,
                        ..MirRegisterSet::default()
                    },
                    preserves: MirRegisterSet::default(),
                },
                args: Vec::new(),
                result: None,
                effects: MirEffects::default(),
            }],
            MirTerminator::Return,
        );

        let summaries =
            MirKnownCalleeSummaries::analyze(&program(vec![caller, callee], Vec::new()));
        let summary = summaries.get(RoutineId(0)).expect("caller summary");
        assert!(!summary.preserves_register(MirReg::X));
        assert!(summary.preserves_register(MirReg::Y));
    }

    #[test]
    fn machine_summary_tracks_index_register_writes() {
        let machine = MirMachineBlock {
            source_span: None,
            id: MirMachineBlockId(0),
            items: vec![
                MirMachineItem::Byte(0xA2),
                MirMachineItem::Byte(7),
                MirMachineItem::Byte(0x60),
            ],
        };
        let summaries = MirKnownCalleeSummaries::analyze(&program(
            vec![routine(
                0,
                vec![MirOp::MachineBlock {
                    id: machine.id,
                    effects: MirEffects::default(),
                }],
                MirTerminator::Unreachable,
            )],
            vec![machine],
        ));

        let summary = summaries.get(RoutineId(0)).expect("machine summary");
        assert!(!summary.preserves_register(MirReg::X));
        assert!(summary.preserves_register(MirReg::Y));
    }

    #[test]
    fn machine_summary_resolves_symbolic_fixed_zero_page_operands() {
        let machine = MirMachineBlock {
            source_span: None,
            id: MirMachineBlockId(0),
            items: vec![
                MirMachineItem::Byte(0xA6),
                MirMachineItem::Name("source".to_string()),
                MirMachineItem::Byte(0x85),
                MirMachineItem::Name("scratch".to_string()),
                MirMachineItem::Byte(0x60),
            ],
        };
        let mut input = program(
            vec![routine(
                0,
                vec![MirOp::MachineBlock {
                    id: machine.id,
                    effects: MirEffects::default(),
                }],
                MirTerminator::Unreachable,
            )],
            vec![machine],
        );
        input.globals = vec![
            MirGlobal {
                id: crate::nir::SymbolId(0),
                name: "source".to_string(),
                kind: "byte".to_string(),
                width: Some(MirWidth::Byte),
                storage_size: 1,
                backing: MirGlobalBacking::Absolute(0x00FE),
                init: None,
            },
            MirGlobal {
                id: crate::nir::SymbolId(1),
                name: "scratch".to_string(),
                kind: "byte".to_string(),
                width: Some(MirWidth::Byte),
                storage_size: 1,
                backing: MirGlobalBacking::Absolute(0x00E6),
                init: None,
            },
        ];

        let summaries = MirKnownCalleeSummaries::analyze(&input);
        let summary = summaries.get(RoutineId(0)).expect("machine summary");
        assert!(!summary.preserves_register(MirReg::X));
        assert!(summary.preserves_register(MirReg::Y));
        assert!(summary.preserves_fixed_pair(MirFixedZpSlot(0xAC), summaries.fixed_storage()));
        assert!(!summary.preserves_fixed_pair(MirFixedZpSlot(0xE6), summaries.fixed_storage()));
        assert!(!summary.reads().may_read_caller_private_byte(0x7000, summaries.fixed_storage()));
    }

    #[test]
    fn routine_summary_resolves_allocated_private_zero_page_writes() {
        let slot = MirZpSlot(0);
        let mut callee = routine(
            0,
            vec![MirOp::Store {
                dst: MirAddr::Direct(MirMem::ZeroPage(slot)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            }],
            MirTerminator::Return,
        );
        callee.frame.virtual_zero_page.push(slot);
        callee.frame.zero_page_allocations.push(MirZpAllocation {
            slot,
            start: MirFixedZpSlot(0xE0),
            size: 1,
        });

        let summaries = MirKnownCalleeSummaries::analyze(&program(vec![callee], Vec::new()));
        let summary = summaries.get(RoutineId(0)).expect("routine summary");

        assert!(!summary.preserves_fixed_pair(MirFixedZpSlot(0xE0), summaries.fixed_storage()));
        assert!(summary.preserves_fixed_pair(MirFixedZpSlot(0xE2), summaries.fixed_storage()));
    }

    #[test]
    fn machine_summary_unions_forward_branch_effects_and_preservation() {
        let machine = MirMachineBlock {
            source_span: None,
            id: MirMachineBlockId(0),
            items: vec![
                MirMachineItem::Byte(0xA6),
                MirMachineItem::Byte(0x58),
                MirMachineItem::Byte(0xA9),
                MirMachineItem::Byte(1),
                MirMachineItem::Byte(0x85),
                MirMachineItem::Byte(0xE6),
                MirMachineItem::Byte(0x90),
                MirMachineItem::Byte(2),
                MirMachineItem::Byte(0xE6),
                MirMachineItem::Byte(0xE7),
                MirMachineItem::Byte(0x60),
            ],
        };
        let summaries = MirKnownCalleeSummaries::analyze(&program(
            vec![routine(
                0,
                vec![MirOp::MachineBlock {
                    id: machine.id,
                    effects: MirEffects::default(),
                }],
                MirTerminator::Unreachable,
            )],
            vec![machine],
        ));

        let summary = summaries.get(RoutineId(0)).expect("machine summary");
        assert!(!summary.preserves_register(MirReg::X));
        assert!(summary.preserves_register(MirReg::Y));
        assert!(
            summary
                .writes()
                .may_write_mem(&MirMem::FixedZeroPage(MirFixedZpSlot(0xE6)), summaries.fixed_storage())
        );
        assert!(
            summary
                .writes()
                .may_write_mem(&MirMem::FixedZeroPage(MirFixedZpSlot(0xE7)), summaries.fixed_storage())
        );
        assert_eq!(summary.accumulator(), None);
        assert_eq!(summary.zn(), None);
    }

    #[test]
    fn machine_summary_rejects_backward_branch_effect_walks() {
        let machine = MirMachineBlock {
            source_span: None,
            id: MirMachineBlockId(0),
            items: vec![
                MirMachineItem::Byte(0xD0),
                MirMachineItem::Byte(0xFE),
                MirMachineItem::Byte(0x60),
            ],
        };
        let summaries = MirKnownCalleeSummaries::analyze(&program(
            vec![routine(
                0,
                vec![MirOp::MachineBlock {
                    id: machine.id,
                    effects: MirEffects::default(),
                }],
                MirTerminator::Unreachable,
            )],
            vec![machine],
        ));

        let summary = summaries.get(RoutineId(0)).expect("default summary");
        assert!(!summary.preserves_register(MirReg::X));
        assert!(!summary.preserves_register(MirReg::Y));
        assert!(matches!(summary.reads(), MirKnownMemoryReads::Unknown));
        assert!(matches!(summary.writes(), MirKnownMemoryWrites::Unknown));
    }

    #[test]
    fn summarizes_accumulator_stored_to_return_slot() {
        let return_slot = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
        let summaries = MirKnownCalleeSummaries::analyze(&program(
            vec![routine(
                0,
                vec![
                    MirOp::LoadImm {
                        dst: MirDef::Reg(crate::mir6502::ir::MirReg::A),
                        value: 7,
                        width: MirWidth::Byte,
                    },
                    MirOp::Store {
                        dst: MirAddr::Direct(return_slot.clone()),
                        src: MirValue::Def(MirDef::Reg(crate::mir6502::ir::MirReg::A)),
                        width: MirWidth::Byte,
                    },
                ],
                MirTerminator::Return,
            )],
            Vec::new(),
        ));
        assert_eq!(
            summaries
                .get(RoutineId(0))
                .and_then(|summary| summary.accumulator()),
            Some(&MirMachineValue::DirectMem(return_slot))
        );
        assert_eq!(
            summaries.get(RoutineId(0)).and_then(|summary| summary.zn()),
            Some(&MirMachineValue::DirectMem(MirMem::FixedZeroPage(
                MirFixedZpSlot(0xA0)
            )))
        );
    }

    #[test]
    fn does_not_export_callee_private_accumulator_provenance() {
        let local = MirMem::Local {
            id: crate::nir::LocalId(0),
            offset: 0,
        };
        let summaries = MirKnownCalleeSummaries::analyze(&program(
            vec![routine(
                0,
                vec![MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(local),
                    width: MirWidth::Byte,
                }],
                MirTerminator::Return,
            )],
            Vec::new(),
        ));

        let summary = summaries.get(RoutineId(0)).expect("routine summary");
        assert_eq!(summary.accumulator(), None);
        assert_eq!(summary.zn(), None);
    }

    #[test]
    fn summarizes_supported_machine_return_without_routine_name_special_case() {
        let machine = MirMachineBlock {
            source_span: None,
            id: MirMachineBlockId(0),
            items: vec![
                MirMachineItem::Byte(0x20),
                MirMachineItem::Word(0xF2F8),
                MirMachineItem::Byte(0x85),
                MirMachineItem::Byte(0xA0),
                MirMachineItem::Byte(0x60),
            ],
        };
        let summaries = MirKnownCalleeSummaries::analyze(&program(
            vec![routine(
                0,
                vec![MirOp::MachineBlock {
                    id: machine.id,
                    effects: MirEffects {
                        opaque: true,
                        ..MirEffects::default()
                    },
                }],
                MirTerminator::Unreachable,
            )],
            vec![machine],
        ));
        let summary = summaries.get(RoutineId(0)).expect("machine summary");
        assert_eq!(
            summary.accumulator(),
            Some(&MirMachineValue::DirectMem(MirMem::FixedZeroPage(
                MirFixedZpSlot(0xA0)
            )))
        );
        assert!(summary.preserves_fixed_pair(MirFixedZpSlot(0xAC), summaries.fixed_storage()));
    }

    #[test]
    fn summarizes_machine_indirect_result_stored_to_return_slot() {
        let machine = MirMachineBlock {
            source_span: None,
            id: MirMachineBlockId(0),
            items: vec![
                MirMachineItem::Byte(0x85),
                MirMachineItem::Byte(0xA0),
                MirMachineItem::Byte(0x86),
                MirMachineItem::Byte(0xA1),
                MirMachineItem::Byte(0xA0),
                MirMachineItem::Byte(0x00),
                MirMachineItem::Byte(0xB1),
                MirMachineItem::Byte(0xA0),
                MirMachineItem::Byte(0x85),
                MirMachineItem::Byte(0xA0),
                MirMachineItem::Byte(0x60),
            ],
        };
        let summaries = MirKnownCalleeSummaries::analyze(&program(
            vec![routine(
                0,
                vec![MirOp::MachineBlock {
                    id: machine.id,
                    effects: MirEffects::default(),
                }],
                MirTerminator::Unreachable,
            )],
            vec![machine],
        ));
        let return_slot = MirMachineValue::DirectMem(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0)));
        let summary = summaries.get(RoutineId(0)).expect("machine summary");
        assert_eq!(summary.accumulator(), Some(&return_slot));
        assert_eq!(summary.zn(), Some(&return_slot));
    }

    #[test]
    fn unsupported_machine_call_keeps_write_summary_unknown() {
        let machine = MirMachineBlock {
            source_span: None,
            id: MirMachineBlockId(0),
            items: vec![
                MirMachineItem::Byte(0x20),
                MirMachineItem::Word(0x1234),
                MirMachineItem::Byte(0x85),
                MirMachineItem::Byte(0xA0),
                MirMachineItem::Byte(0x60),
            ],
        };
        let summaries = MirKnownCalleeSummaries::analyze(&program(
            vec![routine(
                0,
                vec![MirOp::MachineBlock {
                    id: machine.id,
                    effects: MirEffects::default(),
                }],
                MirTerminator::Unreachable,
            )],
            vec![machine],
        ));
        let summary = summaries.get(RoutineId(0)).expect("machine summary");
        assert_eq!(
            summary.accumulator(),
            Some(&MirMachineValue::DirectMem(MirMem::FixedZeroPage(
                MirFixedZpSlot(0xA0)
            )))
        );
        assert!(!summary.preserves_fixed_pair(MirFixedZpSlot(0xAC), summaries.fixed_storage()));
    }

    #[test]
    fn later_machine_write_invalidates_accumulator_memory_equality() {
        let machine = MirMachineBlock {
            source_span: None,
            id: MirMachineBlockId(0),
            items: vec![
                MirMachineItem::Byte(0xA9),
                MirMachineItem::Byte(7),
                MirMachineItem::Byte(0x85),
                MirMachineItem::Byte(0xA0),
                MirMachineItem::Byte(0xA2),
                MirMachineItem::Byte(9),
                MirMachineItem::Byte(0x86),
                MirMachineItem::Byte(0xA0),
                MirMachineItem::Byte(0x60),
            ],
        };
        let summaries = MirKnownCalleeSummaries::analyze(&program(
            vec![routine(
                0,
                vec![MirOp::MachineBlock {
                    id: machine.id,
                    effects: MirEffects::default(),
                }],
                MirTerminator::Unreachable,
            )],
            vec![machine],
        ));
        assert_eq!(
            summaries
                .get(RoutineId(0))
                .and_then(|summary| summary.accumulator()),
            None
        );
        assert_eq!(
            summaries.get(RoutineId(0)).and_then(|summary| summary.zn()),
            Some(&MirMachineValue::DirectMem(MirMem::FixedZeroPage(
                MirFixedZpSlot(0xA0)
            )))
        );
    }

    #[test]
    fn propagates_exit_accumulator_through_an_acyclic_direct_call() {
        let return_slot = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
        let callee = routine(
            1,
            vec![
                MirOp::LoadImm {
                    dst: MirDef::Reg(crate::mir6502::ir::MirReg::A),
                    value: 9,
                    width: MirWidth::Byte,
                },
                MirOp::Store {
                    dst: MirAddr::Direct(return_slot.clone()),
                    src: MirValue::Def(MirDef::Reg(crate::mir6502::ir::MirReg::A)),
                    width: MirWidth::Byte,
                },
            ],
            MirTerminator::Return,
        );
        let caller = routine(
            0,
            vec![MirOp::Call {
                additional_results: Vec::new(),
                target: MirCallTarget::Routine(callee.id),
                abi: MirCallAbi {
                    library: None,
                    additional_results: Vec::new(),
                    params: Vec::new(),
                    result: None,
                    clobbers: MirRegisterSet {
                        a: true,
                        ..MirRegisterSet::default()
                    },
                    preserves: MirRegisterSet::default(),
                },
                args: Vec::new(),
                result: None,
                effects: MirEffects::default(),
            }],
            MirTerminator::Return,
        );
        let summaries =
            MirKnownCalleeSummaries::analyze(&program(vec![caller, callee], Vec::new()));
        assert_eq!(
            summaries
                .get(RoutineId(0))
                .and_then(|summary| summary.accumulator()),
            Some(&MirMachineValue::DirectMem(return_slot))
        );
    }

    #[test]
    fn unreachable_return_contributes_no_exit_value_or_preservation() {
        let mut r = routine(0, vec![], MirTerminator::Jump(
            crate::mir6502::ir::MirEdge::plain(MirBlockId(0)),
        ));
        r.blocks.push(MirBlock {
            id: MirBlockId(1),
            label: "dead".into(),
            params: vec![],
            ops: vec![MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 42,
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Return,
        });
        let summaries = MirKnownCalleeSummaries::analyze(&program(vec![r], vec![]));
        let summary = summaries.get(RoutineId(0)).unwrap();
        assert_eq!(summary.accumulator, None);
        assert_eq!(summary.zn, None);
        assert_eq!(summary.preserves, MirRegisterSet::default());
    }

    #[test]
    fn disagreeing_return_paths_do_not_claim_an_accumulator_value() {
        let mut split = routine(0, Vec::new(), MirTerminator::Return);
        split.blocks = vec![
            MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Branch {
                    cond: crate::mir6502::ir::MirCond::FlagTest(
                        crate::mir6502::ir::MirFlagTest::ZSet,
                    ),
                    then_edge: crate::mir6502::ir::MirEdge::plain(MirBlockId(1)),
                    else_edge: crate::mir6502::ir::MirEdge::plain(MirBlockId(2)),
                },
            },
            MirBlock {
                id: MirBlockId(1),
                label: "one".to_string(),
                params: Vec::new(),
                ops: vec![MirOp::LoadImm {
                    dst: MirDef::Reg(crate::mir6502::ir::MirReg::A),
                    value: 1,
                    width: MirWidth::Byte,
                }],
                terminator: MirTerminator::Return,
            },
            MirBlock {
                id: MirBlockId(2),
                label: "two".to_string(),
                params: Vec::new(),
                ops: vec![MirOp::LoadImm {
                    dst: MirDef::Reg(crate::mir6502::ir::MirReg::A),
                    value: 2,
                    width: MirWidth::Byte,
                }],
                terminator: MirTerminator::Return,
            },
        ];
        let summaries = MirKnownCalleeSummaries::analyze(&program(vec![split], Vec::new()));
        assert_eq!(
            summaries
                .get(RoutineId(0))
                .and_then(|summary| summary.accumulator()),
            None
        );
        assert_eq!(
            summaries.get(RoutineId(0)).and_then(|summary| summary.zn()),
            None
        );
    }

    #[test]
    fn matching_return_paths_claim_an_exact_zn_value() {
        let mut split = routine(0, Vec::new(), MirTerminator::Return);
        split.blocks = vec![
            MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops: Vec::new(),
                terminator: MirTerminator::Branch {
                    cond: crate::mir6502::ir::MirCond::FlagTest(
                        crate::mir6502::ir::MirFlagTest::ZSet,
                    ),
                    then_edge: crate::mir6502::ir::MirEdge::plain(MirBlockId(1)),
                    else_edge: crate::mir6502::ir::MirEdge::plain(MirBlockId(2)),
                },
            },
            MirBlock {
                id: MirBlockId(1),
                label: "one".to_string(),
                params: Vec::new(),
                ops: vec![MirOp::LoadImm {
                    dst: MirDef::Reg(crate::mir6502::ir::MirReg::A),
                    value: 7,
                    width: MirWidth::Byte,
                }],
                terminator: MirTerminator::Return,
            },
            MirBlock {
                id: MirBlockId(2),
                label: "two".to_string(),
                params: Vec::new(),
                ops: vec![MirOp::LoadImm {
                    dst: MirDef::Reg(crate::mir6502::ir::MirReg::A),
                    value: 7,
                    width: MirWidth::Byte,
                }],
                terminator: MirTerminator::Return,
            },
        ];
        let summaries = MirKnownCalleeSummaries::analyze(&program(vec![split], Vec::new()));
        assert_eq!(
            summaries.get(RoutineId(0)).and_then(|summary| summary.zn()),
            Some(&MirMachineValue::ConstU8(7))
        );
    }

    #[test]
    fn routine_private_zn_provenance_is_not_exposed_to_callers() {
        let local = MirMem::Local {
            id: crate::nir::LocalId(0),
            offset: 0,
        };
        let summaries = MirKnownCalleeSummaries::analyze(&program(
            vec![routine(
                0,
                vec![MirOp::Load {
                    dst: MirDef::Reg(crate::mir6502::ir::MirReg::A),
                    src: MirAddr::Direct(local),
                    width: MirWidth::Byte,
                }],
                MirTerminator::Return,
            )],
            Vec::new(),
        ));
        assert_eq!(
            summaries.get(RoutineId(0)).and_then(|summary| summary.zn()),
            None
        );
    }

    #[test]
    fn summarizes_unknown_indirect_byte_after_it_is_stored_to_a_public_home() {
        let return_slot = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
        let summaries = MirKnownCalleeSummaries::analyze(&program(
            vec![routine(
                0,
                vec![
                    MirOp::LoadIndirect {
                        consumer: crate::mir6502::ir::MirAddressConsumer::IndirectIndexedY(
                            crate::mir6502::ir::MirPointerPair::Fixed {
                                lo: MirFixedZpSlot(0xAC),
                            },
                        ),
                        dst: MirDef::Reg(crate::mir6502::ir::MirReg::A),
                        offset: 0,
                    },
                    MirOp::Store {
                        dst: MirAddr::Direct(return_slot.clone()),
                        src: MirValue::Def(MirDef::Reg(crate::mir6502::ir::MirReg::A)),
                        width: MirWidth::Byte,
                    },
                ],
                MirTerminator::Return,
            )],
            Vec::new(),
        ));
        assert_eq!(
            summaries.get(RoutineId(0)).and_then(|summary| summary.zn()),
            Some(&MirMachineValue::DirectMem(return_slot))
        );
    }
}
