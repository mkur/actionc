//! Propagate the identity of a static object passed at every entry to a routine.
use std::collections::{BTreeMap, BTreeSet};

use crate::nir::analysis::use_def::{visit_op_values, visit_terminator_values};
use crate::nir::*;

pub(in crate::nir) fn propagate(program: &mut NirProgram, storage: &NirProgramStorageAnalysis) {
    if !program.routines.iter().any(|r| r.entry.program) {
        return;
    }
    // All incoming edges participate, even those in blocks awaiting CFG cleanup.
    let mut incoming = BTreeMap::<RoutineId, Vec<&[NirValue]>>::new();
    for op in program
        .routines
        .iter()
        .flat_map(|r| &r.blocks)
        .flat_map(|b| &b.ops)
    {
        if let NirOp::Call {
            callee: NirCallee::User { id, .. },
            args,
            ..
        } = op
        {
            incoming.entry(*id).or_default().push(args);
        }
    }
    let mut common = BTreeMap::new();
    for (routine, facts) in program.routines.iter().zip(&storage.routines) {
        let Some(calls) = incoming.get(&routine.id) else {
            continue;
        };
        if routine.entry.program
            || routine.entry.external
            || routine.entry.placement != NirRoutinePlacement::Relocatable
            || routine.entry.callee_review.is_some()
            || routine.entry.abi_inputs_only_review.is_some()
        {
            continue;
        }
        let mut params = BTreeMap::new();
        for (index, param) in routine.params.iter().enumerate() {
            let Some(NirValue::StaticAddr { id, ty, .. }) = calls[0].get(index) else {
                continue;
            };
            let cell = &facts.homes[&NirStorageId::Param(param.id)];
            if !matches!(
                param.storage,
                NirStorageClass::Scalar | NirStorageClass::Array
            ) || !matches!(ty.kind, NirTypeKind::Pointer { .. })
                || cell.direct_loads == 0
                || cell.direct_stores != 0
                || cell.address_required
                || cell.machine_visible
                || cell.address_in_data
                || cell
                    .blockers
                    .contains(&NirPromotionBlocker::AccessTypeMismatch)
                || cell
                    .direct_access_ty
                    .as_ref()
                    .is_none_or(|t| t.kind != ty.kind || t.width != ty.width)
                || ty.width != Some(param.layout.size)
            {
                continue;
            }
            if calls.iter().all(|args| matches!(args.get(index),
                Some(NirValue::StaticAddr {id: other, ty: t, ..}) if id == other && ty.kind == t.kind && ty.width == t.width)) {
                params.insert(param.id, calls[0][index].clone());
            }
        }
        if !params.is_empty() {
            common.insert(routine.id, params);
        }
    }
    if common.is_empty() {
        return;
    }
    let exposed = exposed_entries(program);
    let physical_writers = physical_writers(program);
    for routine in &mut program.routines {
        let Some(params) = common.get(&routine.id) else {
            continue;
        };
        if exposed.contains(&routine.id) || physical_writers.contains(&routine.id) {
            continue;
        }
        let mut replacements = BTreeMap::new();
        for block in &mut routine.blocks {
            block.ops.retain(|op| {
                if let NirOp::Load { dest, ty, place } = op
                    && let NirPlaceKind::Param { id, .. } = place.kind
                    && let Some(NirValue::StaticAddr { id, name, .. }) = params.get(&id)
                {
                    replacements.insert(
                        *dest,
                        NirValue::StaticAddr {
                            id: *id,
                            name: name.clone(),
                            ty: ty.clone(),
                        },
                    );
                    return false;
                }
                true
            });
        }
        for block in &mut routine.blocks {
            for op in &mut block.ops {
                super::rewrite_op_values(op, &replacements);
            }
            super::rewrite_terminator_values(&mut block.terminator, &replacements);
        }
        routine.temps = super::collect_temps(&routine.blocks);
    }
}

pub(in crate::nir) fn exposed_entries(program: &NirProgram) -> BTreeSet<RoutineId> {
    let mut exposed = BTreeSet::new();
    for binding in &program.runtime_bindings {
        if let Some(NirRuntimeTarget::Routine(id)) = binding.target {
            exposed.insert(id);
        }
    }
    fn image(data: &NirDataImage, exposed: &mut BTreeSet<RoutineId>) {
        for fragment in &data.fragments {
            if let NirDataFragment::Address {
                target: NirDataAddressTarget::Routine(id),
                ..
            } = fragment
            {
                exposed.insert(*id);
            }
        }
    }
    for g in &program.globals {
        match &g.init {
            Some(NirGlobalInit::RoutineAddress { routine, .. }) => {
                exposed.insert(*routine);
            }
            Some(NirGlobalInit::Bytes { image: data, .. }) => image(data, &mut exposed),
            Some(NirGlobalInit::Descriptor { backing, .. }) => image(&backing.image, &mut exposed),
            _ => {}
        }
    }
    for data in &program.statics {
        image(&data.image, &mut exposed);
    }
    for routine in &program.routines {
        for local in &routine.locals {
            match &local.init {
                Some(NirStorageInit::Bytes { image: data, .. }) => image(data, &mut exposed),
                Some(NirStorageInit::Descriptor { backing, .. }) => {
                    image(&backing.image, &mut exposed)
                }
                _ => {}
            }
        }
        for block in &routine.blocks {
            let mut observe = |value: &NirValue, _| {
                if let NirValue::RoutineAddr { id, .. } = value {
                    exposed.insert(*id);
                }
            };
            for (index, op) in block.ops.iter().enumerate() {
                visit_op_values(&mut observe, block.id, index, op);
            }
            visit_terminator_values(&mut observe, block.id, &block.terminator);
            for op in &block.ops {
                match op {
                    NirOp::ForeignCode { code, .. } => match &code.payload {
                        NirForeignCodePayload::Bytes { relocations, .. } => {
                            for reloc in relocations {
                                if let NirForeignCodeTarget::Routine(id) = reloc.target {
                                    exposed.insert(id);
                                }
                            }
                        }
                        NirForeignCodePayload::Structured(items) => {
                            for item in items {
                                // A legacy symbolic operand has no typed target.
                                if matches!(
                                    item,
                                    NirMachineItem::Name(_)
                                        | NirMachineItem::AddressByte { .. }
                                        | NirMachineItem::AddressExpr {
                                            atom: NirMachineAtom::Name(_),
                                            ..
                                        }
                                ) {
                                    return program
                                        .routines
                                        .iter()
                                        .map(|routine| routine.id)
                                        .collect();
                                }
                                if let NirMachineItem::Relocation {
                                    target: NirForeignCodeTarget::Routine(id),
                                    ..
                                } = item
                                {
                                    exposed.insert(*id);
                                }
                            }
                        }
                    },
                    NirOp::Call {
                        callee: NirCallee::Indirect { .. },
                        signature,
                        ..
                    } => {
                        exposed.extend(
                            program
                                .routines
                                .iter()
                                .filter(|r| {
                                    signature.as_ref().is_none_or(|s| s.id == r.signature.id)
                                })
                                .map(|r| r.id),
                        );
                    }
                    _ => {}
                }
            }
        }
    }
    exposed
}

// Defer explicitly addressed writes whose overlap depends on target layout.
// Source-declared fixed objects already reserve their full range. An ordinary
// computed pointee does not expose a compiler-chosen parameter cell.
fn physical_writers(program: &NirProgram) -> BTreeSet<RoutineId> {
    let fixed =
        program
            .globals
            .iter()
            .filter_map(|g| match g.backing {
                NirGlobalBacking::Absolute(a) => Some((a, g.storage_size)),
                _ => None,
            })
            .chain(program.routines.iter().flat_map(|r| &r.locals).filter_map(
                |l| match l.backing {
                    NirLocalBacking::Absolute(a) => Some((a, l.layout.size)),
                    _ => None,
                },
            ))
            .collect::<Vec<_>>();
    let mut parents = BTreeMap::<RoutineId, Vec<RoutineId>>::new();
    let mut writers = BTreeSet::new();
    // A numeric entry can designate code outside this program. Its empty
    // declaration contributes no body effects for the caller to inspect.
    let absolute_entries: BTreeSet<_> = program
        .routines
        .iter()
        .filter(|r| matches!(r.entry.placement, NirRoutinePlacement::Absolute(_)))
        .map(|r| r.id)
        .collect();
    for routine in &program.routines {
        for op in routine.blocks.iter().flat_map(|b| &b.ops) {
            let writes = match op {
                NirOp::Store { place, ty, .. } | NirOp::VolatileStore { place, ty, .. } => {
                    physical_destination(place, ty.width, routine, &fixed)
                }
                NirOp::CopyBytes {
                    destination, size, ..
                } => physical_destination(destination, Some(*size), routine, &fixed),
                NirOp::Call {
                    callee,
                    args,
                    effects,
                    ..
                } => {
                    if let NirCallee::User { id, .. } = callee {
                        parents.entry(*id).or_default().push(routine.id);
                    }
                    matches!(callee, NirCallee::Indirect { .. })
                        || matches!(&effects.memory.writes, NirMemoryAccess::Regions(regions)
                            if regions.iter().any(|r| matches!(r.kind, NirMemoryRegionKind::AbsoluteRange(_)
                                | NirMemoryRegionKind::Storage(NirStorageId::Param(_)))))
                        || ((!matches!(effects.memory.writes, NirMemoryAccess::None)
                            || matches!(callee, NirCallee::User { id, .. } if absolute_entries.contains(id)))
                            && args.iter().any(|arg| numeric_address(routine, arg)))
                }
                NirOp::ForeignCode { .. } | NirOp::Unsupported { .. } | NirOp::Real(_) => true,
                _ => false,
            };
            if writes {
                writers.insert(routine.id);
            }
        }
    }
    let mut pending = Vec::from_iter(writers.iter().copied());
    while let Some(id) = pending.pop() {
        for &caller in parents.get(&id).into_iter().flatten() {
            if writers.insert(caller) {
                pending.push(caller);
            }
        }
    }
    writers
}

fn physical_destination(
    place: &NirPlace,
    width: Option<ByteSize>,
    routine: &NirRoutine,
    fixed: &[(AddressValue, ByteSize)],
) -> bool {
    match &place.kind {
        NirPlaceKind::Absolute(address) => !fixed.iter().any(|(start, size)| {
            start.address_space == address.address_space
                && address
                    .value
                    .checked_sub(start.value)
                    .and_then(|offset| offset.checked_add(u64::from(width?.get())))
                    .is_some_and(|end| end <= u64::from(size.get()))
        }),
        NirPlaceKind::Deref { addr }
        | NirPlaceKind::Index {
            base_addr: addr, ..
        } => numeric_address(routine, addr),
        NirPlaceKind::Field { base, .. } => physical_destination(base, None, routine, fixed),
        _ => false,
    }
}

// A cast or displacement of an explicitly supplied physical address still
// names physical memory. Follow its SSA definition without interpreting a call.
fn numeric_address(routine: &NirRoutine, value: &NirValue) -> bool {
    let mut pending = vec![value];
    let mut seen = BTreeSet::new();
    while let Some(value) = pending.pop() {
        match value {
            NirValue::AddressConst { .. } => return true,
            NirValue::IntegerConst { ty, .. } if ty.storage_width().get() >= 2 => return true,
            NirValue::Temp { id, .. } if seen.insert(*id) => {
                let Some(def) = routine.temps.iter().find(|t| t.id == *id).map(|t| &t.def) else {
                    continue;
                };
                let Some(op) = routine
                    .blocks
                    .iter()
                    .find(|b| b.id == def.block)
                    .and_then(|block| block.ops.get(def.op_index?))
                else {
                    continue;
                };
                match op {
                    NirOp::Cast {
                        src: NirValue::IntegerConst { .. },
                        to,
                        ..
                    } => {
                        if to.width.is_some_and(|w| w.get() >= 2) {
                            return true;
                        }
                    }
                    NirOp::Cast { src, .. } => pending.push(src),
                    NirOp::PointerOffset { base, .. } => pending.push(base),
                    // CARD addresses use integer arithmetic. An explicit base
                    // can occur on either side of addition, or before subtraction.
                    NirOp::Binary {
                        op: NirBinaryOp::Add,
                        left,
                        right,
                        ..
                    } => {
                        pending.extend([left, right]);
                    }
                    NirOp::Binary {
                        op: NirBinaryOp::Sub,
                        left,
                        ..
                    } => pending.push(left),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    false
}
