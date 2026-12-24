//! Which entrances to linked machine code are accounted for by a binding?
//! The closures witness identity. Consumers still have to cover the accesses.
use super::*;
use crate::mir6502::{
    analysis::{
        known_callees::{
            MachineBlockFallthrough, machine_block_backward_prefix_bytes, machine_block_fallthrough,
        },
        sites::MirSite,
    },
    standalone::{
        preceding_runtime_bytes, visit_data_image_routines, visit_global_init_routines,
        visit_op_routines, visit_storage_init_routines, visit_terminator_routines,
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
        Self::collect_except(p, &BTreeSet::new())
    }

    fn collect_except(p: &'a MirProgram, helpers: &BTreeSet<RoutineId>) -> Self {
        Self::scan(p, helpers, None)
    }

    fn scan(
        p: &'a MirProgram,
        helpers: &BTreeSet<RoutineId>,
        mut callers: Option<&mut BTreeMap<RoutineId, Vec<RoutineId>>>,
    ) -> Self {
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
                                if abi.library.is_none() && let Some(map) = &mut callers {
                                    map.entry(*target).or_default().push(owner.id);
                                } else {
                                    escaped.insert(*target);
                                }
                            }
                        }
                        MirOp::MachineBlock { id, .. } => {
                            if let Some(machine) = machines.get(id) {
                                // A short branch crossing an entry boundary has no
                                // relocation. Use the same prefix as the linker.
                                if owner.blocks.len() == 1
                                    && let Some(n) =
                                        machine_block_backward_prefix_bytes(machine, owner, p)
                                    && n > 0
                                {
                                    for target in preceding_runtime_bytes(p, &machines, owner.id, n)
                                    {
                                        edges.insert((owner.id, target));
                                    }
                                }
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
                && helper.helper != MirRuntimeHelper::SArgs && !helpers.contains(&id)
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

/// Entries that may be reached without a direct native ABI call.
#[cfg(test)]
pub(in crate::mir6502) fn alternate_entries(p: &MirProgram) -> BTreeSet<RoutineId> {
    let entries = Entries::scan(p, &BTreeSet::new(), Some(&mut BTreeMap::new()));
    let mut alternate = entries.escaped;
    alternate.extend(entries.edges.into_iter().map(|(_, target)| target));
    alternate
}

/// Direct native calls are known edges for this query. The provider
/// closure above still treats them as uncovered entrances.
pub(in crate::mir6502) fn native_callers(
    p: &MirProgram,
    providers: &BTreeSet<RoutineId>,
) -> Option<BTreeMap<RoutineId, Vec<RoutineId>>> {
    let mut callers = BTreeMap::new();
    let entries = Entries::scan(p, providers, Some(&mut callers));
    if !entries.escaped.is_empty()
        || entries.edges.iter().any(|(from, to)| !providers.contains(from) || !providers.contains(to))
    {
        return None;
    }
    Some(callers)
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
    work: BTreeMap<u8, BTreeSet<RoutineId>>,
}

impl Observations {
    pub(in crate::mir6502) fn collect(p: &MirProgram, consumer: Consumer, trace: &Trace) -> Self {
        let mut result = Self::default();
        let declared = p
            .runtime_helpers
            .iter()
            .find(|h| h.helper == MirRuntimeHelper::SArgs);
        if declared.is_none() {
            if consumer == Consumer::PointerReads {
                // Incomplete or not-yet-resolved MIR has no selected body
                // whose reads can substitute for the missing declaration.
                for r in &p.routines {
                    for op in r.blocks.iter().flat_map(|b| &b.ops) {
                        if let MirOp::SArgsCapture { .. } = op {
                            if let Some(capture) = sargs_capture(p, r, op) {
                                result.capture_bytes = result.capture_bytes.max(capture.inputs.len() as u16);
                            } else {
                                result.unknown_capture = true;
                            }
                        }
                    }
                }
            }
            if consumer != Consumer::NamedHomes || p.machine_blocks.is_empty() {
                return result;
            }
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
            && (base..base + size).all(|a| {
                self.work
                    .get(&(a as u8))
                    .is_some_and(|ids| ids.contains(&owner))
            })
    }
}

impl Entries<'_> {
    fn named_work(&self, p: &MirProgram, trace: &Trace) -> BTreeMap<u8, BTreeSet<RoutineId>> {
        // Keep separate closures per lane. A second user of a shared tail
        // must independently account for the same byte, even if its own
        // workspace covers some of the other lanes.
        let mut work = BTreeMap::<u8, BTreeSet<RoutineId>>::new();
        let mut rejected = BTreeMap::<u8, BTreeSet<RoutineId>>::new();
        for usage in &self.calls {
            let MirOp::Call {
                target: MirCallTarget::Routine(id),
                abi,
                ..
            } = usage.op
            else {
                continue;
            };
            // Entries::collect has already checked freshness, including
            // every machine block and adjacency in the selected review.
            let binding = abi.library.as_ref().unwrap();
            let body = binding.implementation.as_ref().unwrap();
            let lanes = reviewed_lanes(p, usage, binding);
            for byte in 0xa0..=0xa3 {
                if lanes.contains(&byte) {
                    work.entry(byte)
                        .or_default()
                        .extend(body.routines.iter().map(|r| r.id));
                } else {
                    rejected.entry(byte).or_default().insert(*id);
                }
            }
            trace.event("runtime-observation", || {
                serde_json::json!({
                    "consumer":"NamedHomes","operation":binding.interface.name,
                    "routine":usage.owner.name,"site":format!("{:?}",usage.site),
                    "target":id.0,"reviewed_work":lanes,"error_vector":format!("{:?}",binding.error_vector)
                })
            });
        }
        for (&byte, ids) in &mut work {
            ids.retain(|id| !rejected.get(&byte).is_some_and(|s| s.contains(id)));
            self.close(ids);
        }
        work
    }
}

// Only families whose linked review accounts for these literal operands,
// including the indicated shared tails, may replace global observations.
// No handler, device, pointer, or return guarantee follows from this list.
fn reviewed_lanes(p: &MirProgram, site: &Use, binding: &MirLibraryBinding) -> BTreeSet<u8> {
    let op = site.op;
    use crate::callee6502::sys_hardware::HardwareRoutine;
    use crate::callee6502::{
        sys_cio::CioRoutine, sys_graphics::GraphicsRoutine, sys_review::SysReview,
    };
    let lanes = match (binding.kind, binding.sys_review) {
        (
            Some(
                MirLibraryRoutine::MoveBlock
                | MirLibraryRoutine::SetBlock
                | MirLibraryRoutine::Zero,
            ),
            None,
        ) if library_invocation(p, op).is_some() => {
            // Both pointers and the count. Zero supplies the fill byte
            // itself and falls into the same SetBlock implementation.
            (0xa0..=0xa3).collect()
        }
        (_, Some(SysReview::Graphics(GraphicsRoutine::SetColor)))
            if library_invocation(p, op).is_some() =>
        {
            BTreeSet::from([0xa0, 0xa2])
        }
        // The two Peek entries share a pointer in A2/A3 and write
        // both A0/A1, even for the byte result. PokeC uses Poke's A0/A1
        // pointer and consumes A3 after the first store. This proves only
        // the roles of the literal operands. Physical observers still
        // include the user address and the redirected second store, and
        // unknown pointee effects still block preservation across a call.
        (_, Some(SysReview::Memory(memory))) if canonical_memory_call(op, binding) => {
            use crate::callee6502::sys_memory::MemoryRoutine::*;
            match memory {
                Peek | PeekC => (0xa0..=0xa3).collect(),
                Poke => BTreeSet::from([0xa0, 0xa1]),
                PokeC => BTreeSet::from([0xa0, 0xa1, 0xa3]),
            }
        }
        // A2 holds the distortion and A3 supplies the fourth argument.
        // An unsupported voice can dispatch Error before consuming them.
        (_, Some(SysReview::Hardware(HardwareRoutine::Sound)))
            if library::library_invocation_at(p, site.owner, site.site, op, None).is_some() =>
        {
            BTreeSet::from([0xa2, 0xa3])
        }
        // The linked reviews check GrIO and its XIO descriptor, PutD/CCIO
        // and the Open/Close and Output/In/Prt paths through XIOstr. Their
        // A0-A3 operands are scratch, result or staged argument lanes.
        // Keep CIO buffers, DEVICE, status, callbacks and FPP separate.
        (
            _,
            Some(
                SysReview::Graphics(
                    GraphicsRoutine::Graphics
                    | GraphicsRoutine::Plot
                    | GraphicsRoutine::Locate
                    | GraphicsRoutine::DrawTo
                    | GraphicsRoutine::Fill,
                )
                | SysReview::Cio(
                    CioRoutine::Open
                    | CioRoutine::Close
                    | CioRoutine::Xio
                    | CioRoutine::Print
                    | CioRoutine::PrintE
                    | CioRoutine::PrintD
                    | CioRoutine::PrintDE
                    | CioRoutine::PutD
                    | CioRoutine::Put
                    | CioRoutine::PutE
                    | CioRoutine::PutDE
                    | CioRoutine::GetD
                    | CioRoutine::NumericPrint(_),
                ),
            ),
        ) => library::cio_entry_workspace(p, op).unwrap_or_default(),
        _ => return BTreeSet::new(),
    };
    lanes
        .into_iter()
        .filter(|b| (0xa0..=0xa3).contains(b))
        .collect()
}

fn canonical_memory_call(op: &MirOp, binding: &MirLibraryBinding) -> bool {
    use crate::mir6502::abi;
    let MirOp::Call {
        args, abi: call, ..
    } = op
    else {
        return false;
    };
    let interface = &binding.interface;
    abi::direct_parameter_frame_matches(interface)
        && call.params.iter().eq(args.iter().map(|arg| &arg.home))
        && abi::canonical_call_lanes(interface, args).is_ok()
        && abi::validate_direct_call_result(interface, op).is_ok()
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
    fn provider_capture_without_a_declaration_has_no_read_bound() {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let mut p = super::super::tests::program(
                "PROC Many(BYTE a,b,c,d,e) RETURN PROC Main() Many(1,2,3,4,5) RETURN",
                runtime,
            );
            p.runtime_helpers
                .retain(|helper| helper.helper != MirRuntimeHelper::SArgs);
            let coverage = Observations::collect(&p, Consumer::PointerReads, &Trace::disabled());
            assert!(coverage.unknown_capture);
            assert!(coverage.capture_body.is_none());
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
                assert!(obs.capture_body.is_some());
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
    #[test]
    fn provider_cio_work_requires_every_entrance_to_the_shared_descriptor() {
        let source = "PROC Main() Graphics(8) Plot(2,3) DrawTo(3,4) SetColor(2,3,4) RETURN";
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let p = super::super::tests::program(source, runtime);
            let mut entries = Entries::collect(&p);
            assert_eq!(entries.calls.len(), 4);
            for site in &entries.calls {
                let binding = library::current_binding(&p, site.op).unwrap();
                let lanes = reviewed_lanes(&p, site, binding);
                assert!(!lanes.is_empty(), "{}", binding.interface.name);
                assert!(lanes.iter().all(|b| (0xa0..=0xa3).contains(b)));
            }
            if runtime == Runtime::ActionCart {
                continue;
            }
            let id = |suffix: &str| {
                p.routines
                    .iter()
                    .find(|r| r.name.ends_with(suffix))
                    .unwrap()
                    .id
            };
            let (tail, open, put) = (id("::XIOstr"), id("::Open"), id("::CCIO"));
            let trace = Trace::disabled();
            let work = entries.named_work(&p, &trace);
            assert!(work[&0xa3].contains(&tail));
            assert!(work[&0xa1].contains(&open));
            assert!(work[&0xa0].contains(&put));
            // An untyped entrance through Open invalidates the shared
            // XIOstr operand even though DrawTo still has a current review.
            entries.edges.insert((entries.calls[0].owner.id, open));
            let work = entries.named_work(&p, &trace);
            assert!(!work[&0xa3].contains(&tail));
            assert!(work[&0xa0].contains(&put));
            let mut stale = p.clone();
            let machine = p.routines.iter().find(|r| r.id == tail).unwrap().blocks[0]
                .ops
                .iter()
                .find_map(|op| match op {
                    MirOp::MachineBlock { id, .. } => Some(*id),
                    _ => None,
                })
                .unwrap();
            stale
                .machine_blocks
                .iter_mut()
                .find(|m| m.id == machine)
                .unwrap()
                .items
                .push(MirMachineItem::Byte(0xea));
            let proof = Observations::collect(&stale, Consumer::NamedHomes, &trace);
            assert!(!proof.invocation_byte(open, 0xa1, 1));
            assert!(proof.invocation_byte(put, 0xa0, 1));
        }
    }

    #[test]
    fn provider_sound_requires_a_supported_voice_at_every_call() {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            for voice in ["3", "4", "unknown"] {
                let p = super::super::tests::program(
                    &format!(
                        "BYTE unknown=$800 PROC Main() Sound(1,2,3,4) Sound({voice},2,3,4) RETURN"
                    ),
                    runtime,
                );
                let sites = Entries::collect(&p);
                assert_eq!(sites.calls.len(), 2);
                for (index, site) in sites.calls.iter().enumerate() {
                    let binding = library::current_binding(&p, site.op).unwrap();
                    let lanes = reviewed_lanes(&p, site, binding);
                    if index == 0 || voice == "3" {
                        assert_eq!(lanes, BTreeSet::from([0xa2, 0xa3]), "{runtime:?} {voice}");
                    } else {
                        assert!(lanes.is_empty());
                    }
                }
                let obs = Observations::collect(&p, Consumer::NamedHomes, &Trace::disabled());
                if let MirOp::Call {
                    target: MirCallTarget::Routine(id),
                    ..
                } = sites.calls[0].op
                {
                    assert_eq!(obs.invocation_byte(*id, 0xa2, 2), voice == "3");
                }
            }
        }
    }
}

/// Only validated provider closures with no additional entry may substitute
/// invocation inputs for their internal machine reads.
pub(in crate::mir6502) fn arithmetic_bodies(p: &MirProgram) -> Option<BTreeSet<RoutineId>> {
    let mut bodies = BTreeSet::new();
    let mut helpers = BTreeSet::new();
    for h in &p.runtime_helpers {
        if let MirRuntimeHelperTarget::Routine(id) = h.target {
            let b = selected_helper(p, h.helper)?.binding.as_ref()?;
            helpers.insert(id);
            bodies.extend(b.routines.iter().map(|r| r.id));
        }
    }
    for r in &p.routines {
        if let Some(op @ MirOp::SArgsCapture { generated: Some(_), .. }) =
            r.blocks.first().and_then(|b| b.ops.first())
        {
            sargs_capture(p, r, op)?;
        }
    }
    let entries = Entries::collect_except(p, &helpers);
    for usage in &entries.calls {
        let binding = library::current_binding(p, usage.op)?;
        if !matches!(binding.kind, Some(MirLibraryRoutine::SetBlock | MirLibraryRoutine::MoveBlock | MirLibraryRoutine::Zero)) {
            return None;
        }
        bodies.extend(binding.implementation.as_ref()?.routines.iter().map(|r| r.id));
    }
    entries.close(&mut bodies);
    Some(bodies)
}
