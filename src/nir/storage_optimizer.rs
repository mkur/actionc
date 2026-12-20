use std::collections::{BTreeMap, BTreeSet};

use super::analysis::{
    cfg::NirCfg,
    dataflow::{NirDataflowDirection, NirDataflowProblem, solve_dataflow},
    dominance::NirDominance,
    storage::NirRoutineStorageAnalysis,
    use_def::NirUseDef,
};
use super::facts::{BlockId, NirStorageId, NirType, NirValue, RoutineId, TempId, value_width};
use super::ir::*;
use super::{NirDiagnostic, analyze_program_storage, direct_storage_id, verify_program};
use crate::target::{ByteOffset, ByteSize};

pub(super) fn propagate_program(program: &NirProgram) -> Result<NirProgram, Vec<NirDiagnostic>> {
    verify_program(program)?;
    let analyses = analyze_program_storage(program);
    let mut optimized = program.clone();
    for (routine, analysis) in optimized.routines.iter_mut().zip(&analyses.routines) {
        propagate_routine(routine, analysis);
    }
    verify_program(&optimized)?;
    Ok(optimized)
}

fn propagate_routine(routine: &mut NirRoutine, analysis: &NirRoutineStorageAnalysis) {
    let trackable = analysis
        .homes
        .values()
        .filter(|facts| facts.is_value_trackable())
        .filter_map(|facts| {
            facts
                .direct_access_ty
                .as_ref()
                .and_then(|ty| ty.width)
                .or(facts.width)
                .map(|width| (facts.id, width))
        })
        .collect::<BTreeMap<_, _>>();
    let private_invocation = analysis
        .homes
        .values()
        .filter(|facts| facts.is_proven_private_to_invocation())
        .map(|facts| facts.id)
        .collect::<BTreeSet<_>>();
    if trackable.is_empty() {
        return;
    }

    let cfg = NirCfg::from_routine(routine);
    let dominance = NirDominance::from_cfg(&cfg);
    let use_def = NirUseDef::from_routine(routine);
    let routine_id = routine.id;
    let result = solve_dataflow(
        &cfg,
        &StorageValueProblem::new(
            routine,
            &cfg,
            &dominance,
            &use_def,
            &trackable,
            &private_invocation,
            routine_id,
        ),
    );

    for block in &mut routine.blocks {
        let mut facts = result
            .in_state(block.id)
            .and_then(Option::as_ref)
            .cloned()
            .unwrap_or_default();
        let mut rewritten = Vec::with_capacity(block.ops.len());
        for (op_index, op) in block.ops.drain(..).enumerate() {
            if let Some(op) = transfer_op(
                op,
                block.id,
                op_index,
                &trackable,
                &use_def,
                &dominance,
                &private_invocation,
                routine_id,
                &mut facts,
            ) {
                rewritten.push(op);
            }
        }
        block.ops = rewritten;
        rewrite_terminator(&mut block.terminator, &facts.replacements);
    }
    routine.temps = collect_temps(&routine.blocks);
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct StorageValueFacts {
    /// Temp aliases introduced by eliminated loads.
    replacements: BTreeMap<TempId, NirValue>,
    /// Last known value of an exact direct storage home.
    storage: BTreeMap<NirStorageId, NirValue>,
}

impl StorageValueFacts {
    fn intersect_with(&mut self, other: &Self) {
        self.replacements
            .retain(|temp, value| other.replacements.get(temp) == Some(value));
        self.storage
            .retain(|storage, value| other.storage.get(storage) == Some(value));
    }
}

struct StorageValueProblem<'a> {
    entry: Option<BlockId>,
    blocks: BTreeMap<BlockId, &'a NirBlock>,
    dominance: &'a NirDominance,
    use_def: &'a NirUseDef,
    trackable: &'a BTreeMap<NirStorageId, ByteSize>,
    private_invocation: &'a BTreeSet<NirStorageId>,
    routine_id: RoutineId,
}

impl<'a> StorageValueProblem<'a> {
    fn new(
        routine: &'a NirRoutine,
        cfg: &NirCfg,
        dominance: &'a NirDominance,
        use_def: &'a NirUseDef,
        trackable: &'a BTreeMap<NirStorageId, ByteSize>,
        private_invocation: &'a BTreeSet<NirStorageId>,
        routine_id: RoutineId,
    ) -> Self {
        Self {
            entry: cfg.entry(),
            blocks: routine
                .blocks
                .iter()
                .map(|block| (block.id, block))
                .collect(),
            dominance,
            use_def,
            trackable,
            private_invocation,
            routine_id,
        }
    }
}

impl NirDataflowProblem for StorageValueProblem<'_> {
    type State = Option<StorageValueFacts>;

    fn direction(&self) -> NirDataflowDirection {
        NirDataflowDirection::Forward
    }

    fn bottom(&self) -> Self::State {
        None
    }

    fn boundary(&self, block: BlockId) -> Option<Self::State> {
        (Some(block) == self.entry).then(|| Some(StorageValueFacts::default()))
    }

    fn join(&self, into: &mut Self::State, other: &Self::State) {
        let Some(other) = other else {
            return;
        };
        if let Some(into) = into {
            into.intersect_with(other);
        } else {
            *into = Some(other.clone());
        }
    }

    fn transfer(&self, block: BlockId, input: &Self::State) -> Self::State {
        let mut facts = input.clone()?;
        for (op_index, op) in self.blocks.get(&block)?.ops.iter().cloned().enumerate() {
            transfer_op(
                op,
                block,
                op_index,
                self.trackable,
                self.use_def,
                self.dominance,
                self.private_invocation,
                self.routine_id,
                &mut facts,
            );
        }
        Some(facts)
    }
}

fn transfer_op(
    mut op: NirOp,
    block: BlockId,
    op_index: usize,
    trackable: &BTreeMap<NirStorageId, ByteSize>,
    use_def: &NirUseDef,
    dominance: &NirDominance,
    private_invocation: &BTreeSet<NirStorageId>,
    routine_id: RoutineId,
    facts: &mut StorageValueFacts,
) -> Option<NirOp> {
    rewrite_op_values(&mut op, &facts.replacements);
    match &op {
        NirOp::VolatileLoad { dest, .. } => {
            // Volatile reads cannot be forwarded. They also delimit the
            // validity of every cached memory value.
            facts.replacements.remove(dest);
            facts.storage.clear();
        }
        NirOp::VolatileStore { .. } => {
            facts.storage.clear();
        }
        NirOp::CopyBytes { .. } => {
            // Aggregate reads and writes can alias tracked scalar homes
            // through indirect, indexed, field, or absolute places.
            facts.storage.clear();
        }
        NirOp::Load {
            dest, ty, place, ..
        } => {
            let direct = direct_storage_id(place).filter(|id| trackable.contains_key(id));
            if let Some(id) = direct
                && let Some(value) = facts.storage.get(&id)
            {
                let value = resolve_value(value, &facts.replacements);
                if value_width(&value) == ty.width
                    && value_available(&value, block, op_index, use_def, dominance)
                {
                    facts.replacements.insert(*dest, value);
                    return None;
                }
            }
            facts.replacements.remove(dest);
            retain_available_storage_values(facts, block, op_index, use_def);
            if let Some(id) = direct {
                facts.storage.insert(
                    id,
                    NirValue::Temp {
                        id: *dest,
                        ty: ty.clone(),
                    },
                );
            }
        }
        NirOp::Store { place, src, ty } => {
            if let Some(id) = direct_storage_id(place) {
                let value = resolve_value(src, &facts.replacements);
                let value = if trackable.contains_key(&id) {
                    value_for_storage(value, ty)
                } else {
                    None
                };
                if let Some(value) = value {
                    facts.storage.insert(id, value);
                } else {
                    facts.storage.remove(&id);
                }
            } else {
                // Until Phase 3 carries exact effect regions, an indirect,
                // indexed, field, or absolute write may overlap any tracked
                // home.
                facts.storage.clear();
            }
        }
        NirOp::Call {
            callee,
            result,
            effects,
            ..
        } => {
            if let Some(result) = result {
                facts.replacements.remove(&result.dest);
            }
            retain_available_storage_values(facts, block, op_index, use_def);
            apply_call_barrier(
                facts,
                callee,
                effects,
                trackable,
                private_invocation,
                routine_id,
            );
        }
        NirOp::Binary { dest, .. } if super::optimizer::binary_may_fault(&op) => {
            facts.replacements.remove(dest);
            retain_available_storage_values(facts, block, op_index, use_def);
            facts.storage.clear();
        }
        NirOp::Real(real) => {
            if let NirRealOp::Compare { result, .. } | NirRealOp::RealToInteger { result, .. } =
                real
            {
                facts.replacements.remove(result);
            }
            retain_available_storage_values(facts, block, op_index, use_def);
            facts.storage.clear();
        }
        NirOp::ForeignCode { .. } | NirOp::Unsupported { .. } => {
            facts.storage.clear();
        }
        NirOp::AddrOf { dest, .. }
        | NirOp::Unary { dest, .. }
        | NirOp::PointerOffset { dest, .. }
        | NirOp::Binary { dest, .. }
        | NirOp::Compare { dest, .. } => {
            facts.replacements.remove(dest);
            retain_available_storage_values(facts, block, op_index, use_def);
        }
        NirOp::Cast { dest, .. } => {
            facts.replacements.remove(dest);
            retain_available_storage_values(facts, block, op_index, use_def);
        }
    }
    Some(op)
}

fn value_for_storage(value: NirValue, ty: &NirType) -> Option<NirValue> {
    match (value, ty.width.map(ByteSize::get)) {
        (NirValue::IntegerConst { bits, .. }, Some(width)) if width <= 8 => {
            let mask = if width == 8 {
                u64::MAX
            } else {
                (1_u64 << (width * 8)) - 1
            };
            let integer = ty.kind.integer()?;
            Some(NirValue::integer_const(bits & mask, integer))
        }
        (value, width) if value_width(&value).map(ByteSize::get) == width => Some(value),
        _ => None,
    }
}

fn retain_available_storage_values(
    facts: &mut StorageValueFacts,
    block: BlockId,
    op_index: usize,
    use_def: &NirUseDef,
) {
    facts.storage.retain(|_, value| {
        let NirValue::Temp { id, .. } = value else {
            return true;
        };
        use_def.uses(*id).iter().any(|site| {
            site.block() == block && site.op_index().is_none_or(|index| index > op_index)
        })
    });
}

fn apply_call_barrier(
    facts: &mut StorageValueFacts,
    callee: &NirCallee,
    effects: &NirCallEffects,
    trackable: &BTreeMap<NirStorageId, ByteSize>,
    private_invocation: &BTreeSet<NirStorageId>,
    routine_id: RoutineId,
) {
    let broad_barrier = effects.opaque
        || effects.may_call_external
        || matches!(callee, NirCallee::Indirect { .. })
        || matches!(callee, NirCallee::User { id, .. } if *id == routine_id);
    if broad_barrier {
        // A call cannot name an unescaped object in its caller's activation,
        // including a recursive callee's fresh instance of the same lexical
        // LocalId. Preserve only those proven-private values. Explicit region
        // effects below still win if the call records a concrete exposure.
        facts
            .storage
            .retain(|id, _| private_invocation.contains(id));
        invalidate_explicit_call_writes(facts, &effects.memory.writes, trackable);
        return;
    }

    match &effects.memory.writes {
        NirMemoryAccess::None => {
            // The current source pipeline has not yet annotated every direct
            // call with a trustworthy summary. Keep the Phase 2 transitional
            // rule for globals while allowing private caller storage to flow.
            facts
                .storage
                .retain(|id, _| !matches!(id, NirStorageId::Global(_)));
        }
        NirMemoryAccess::Regions(regions) => facts.storage.retain(|id, _| {
            let Some(size) = trackable.get(id) else {
                return false;
            };
            let storage = NirMemoryRegion {
                kind: NirMemoryRegionKind::Storage(*id),
                offset: ByteOffset::ZERO,
                size: *size,
            };
            !regions.iter().any(|region| region.overlaps(&storage))
        }),
        NirMemoryAccess::Unknown | NirMemoryAccess::All => facts
            .storage
            .retain(|id, _| private_invocation.contains(id)),
    }
}

fn invalidate_explicit_call_writes(
    facts: &mut StorageValueFacts,
    writes: &NirMemoryAccess,
    trackable: &BTreeMap<NirStorageId, ByteSize>,
) {
    let NirMemoryAccess::Regions(regions) = writes else {
        return;
    };
    facts.storage.retain(|id, _| {
        let Some(size) = trackable.get(id) else {
            return false;
        };
        let storage = NirMemoryRegion {
            kind: NirMemoryRegionKind::Storage(*id),
            offset: ByteOffset::ZERO,
            size: *size,
        };
        !regions.iter().any(|region| region.overlaps(&storage))
    });
}

fn value_available(
    value: &NirValue,
    block: BlockId,
    op_index: usize,
    use_def: &NirUseDef,
    dominance: &NirDominance,
) -> bool {
    let NirValue::Temp { id, .. } = value else {
        return !matches!(value, NirValue::Param(_) | NirValue::GlobalAddr(_));
    };
    let Some(definition) = use_def.unique_definition(*id) else {
        return false;
    };
    if definition.block == block {
        definition
            .op_index
            .is_none_or(|definition| definition < op_index)
    } else {
        // Do not create a new cross-block temp live range merely to remove a
        // source-home load. Until private-scalar promotion explicitly inserts
        // typed block arguments, that exchange can turn a cheap home reload
        // into a spill. Constants remain freely propagatable, and an
        // already-live temp may be reused safely.
        dominance.dominates(definition.block, block)
            && use_def.uses(*id).iter().any(|site| site.block() == block)
    }
}

fn resolve_value(value: &NirValue, replacements: &BTreeMap<TempId, NirValue>) -> NirValue {
    let mut value = value.clone();
    let mut visited = BTreeSet::new();
    while let NirValue::Temp { id, .. } = &value {
        if !visited.insert(*id) {
            break;
        }
        let Some(replacement) = replacements.get(id) else {
            break;
        };
        if value_width(replacement) != value_width(&value) {
            break;
        }
        value = replacement.clone();
    }
    value
}

fn rewrite_op_values(op: &mut NirOp, replacements: &BTreeMap<TempId, NirValue>) {
    match op {
        NirOp::Store { place, src, .. } | NirOp::VolatileStore { place, src, .. } => {
            rewrite_place_values(place, replacements);
            rewrite_value(src, replacements);
        }
        NirOp::Load { place, .. }
        | NirOp::VolatileLoad { place, .. }
        | NirOp::AddrOf { place, .. } => {
            rewrite_place_values(place, replacements);
        }
        NirOp::CopyBytes {
            destination,
            source,
            ..
        } => {
            rewrite_place_values(destination, replacements);
            rewrite_place_values(source, replacements);
        }
        NirOp::Unary { src, .. } | NirOp::Cast { src, .. } => {
            rewrite_value(src, replacements);
        }
        NirOp::Binary { left, right, .. } | NirOp::Compare { left, right, .. } => {
            rewrite_value(left, replacements);
            rewrite_value(right, replacements);
            super::optimizer::preserve_byte_result(op);
        }
        NirOp::PointerOffset { base, offset, .. } => {
            rewrite_value(base, replacements);
            rewrite_value(offset, replacements);
        }
        NirOp::Real(real) => rewrite_real_op_values(real, replacements),
        NirOp::Call { callee, args, aggregate_result, .. } => {
            if let Some(place) = aggregate_result { rewrite_place_values(place, replacements); }
            if let NirCallee::Indirect { target, .. } = callee {
                rewrite_value(target, replacements);
            }
            for arg in args {
                rewrite_value(arg, replacements);
            }
        }
        NirOp::ForeignCode { .. } | NirOp::Unsupported { .. } => {}
    }
}

fn rewrite_real_op_values(op: &mut NirRealOp, replacements: &BTreeMap<TempId, NirValue>) {
    let rewrite_place = |place: &mut NirPlace| rewrite_place_values(place, replacements);
    match op {
        NirRealOp::Copy {
            destination,
            source,
        } => {
            rewrite_place(destination);
            if let NirRealSource::Place(source) = source {
                rewrite_place(source);
            }
        }
        NirRealOp::Unary {
            destination,
            operand,
            ..
        } => {
            rewrite_place(destination);
            if let NirRealSource::Place(operand) = operand {
                rewrite_place(operand);
            }
        }
        NirRealOp::Binary {
            destination,
            left,
            right,
            ..
        } => {
            rewrite_place(destination);
            if let NirRealSource::Place(left) = left {
                rewrite_place(left);
            }
            if let NirRealSource::Place(right) = right {
                rewrite_place(right);
            }
        }
        NirRealOp::Compare { left, right, .. } => {
            if let NirRealSource::Place(left) = left {
                rewrite_place(left);
            }
            if let NirRealSource::Place(right) = right {
                rewrite_place(right);
            }
        }
        NirRealOp::IntegerToReal {
            destination,
            source,
            ..
        } => {
            rewrite_place(destination);
            rewrite_value(source, replacements);
        }
        NirRealOp::RealToInteger { source, .. } => rewrite_place(source),
    }
}

fn rewrite_place_values(place: &mut NirPlace, replacements: &BTreeMap<TempId, NirValue>) {
    match &mut place.kind {
        NirPlaceKind::Deref { addr } => rewrite_value(addr, replacements),
        NirPlaceKind::Index {
            base_addr, index, ..
        } => {
            rewrite_value(base_addr, replacements);
            rewrite_value(index, replacements);
        }
        NirPlaceKind::Field { base, .. } => rewrite_place_values(base, replacements),
        NirPlaceKind::Param { .. }
        | NirPlaceKind::Local { .. }
        | NirPlaceKind::Global { .. }
        | NirPlaceKind::Absolute(_) => {}
    }
}

fn rewrite_value(value: &mut NirValue, replacements: &BTreeMap<TempId, NirValue>) {
    if let NirValue::Aggregate { place } = value { rewrite_place_values(place, replacements); }
    *value = resolve_value(value, replacements);
}

fn rewrite_terminator(terminator: &mut NirTerminator, replacements: &BTreeMap<TempId, NirValue>) {
    match terminator {
        NirTerminator::Goto(edge) => {
            for arg in &mut edge.args {
                rewrite_value(arg, replacements);
            }
        }
        NirTerminator::Branch {
            condition,
            then_edge,
            else_edge,
        } => {
            rewrite_value(condition, replacements);
            for arg in then_edge.args.iter_mut().chain(&mut else_edge.args) {
                rewrite_value(arg, replacements);
            }
        }
        NirTerminator::Return(Some(condition)) => {
            rewrite_value(condition, replacements);
        }
        NirTerminator::Open
        | NirTerminator::Fallthrough
        | NirTerminator::Return(None)
        | NirTerminator::Exit => {}
    }
}

fn op_definition(op: &NirOp) -> Option<(TempId, &NirType)> {
    match op {
        NirOp::Load { dest, ty, .. }
        | NirOp::VolatileLoad { dest, ty, .. }
        | NirOp::AddrOf { dest, ty, .. }
        | NirOp::Unary { dest, ty, .. }
        | NirOp::PointerOffset { dest, ty, .. }
        | NirOp::Binary { dest, ty, .. }
        | NirOp::Compare { dest, ty, .. } => Some((*dest, ty)),
        NirOp::Real(NirRealOp::Compare {
            result,
            result_type,
            ..
        })
        | NirOp::Real(NirRealOp::RealToInteger {
            result,
            result_type,
            ..
        }) => Some((*result, result_type)),
        NirOp::Cast { dest, to, .. } => Some((*dest, to)),
        NirOp::Call {
            result: Some(result),
            ..
        } => Some((result.dest, &result.ty)),
        NirOp::Store { .. }
        | NirOp::VolatileStore { .. }
        | NirOp::CopyBytes { .. }
        | NirOp::Real(_)
        | NirOp::Call { result: None, .. }
        | NirOp::ForeignCode { .. }
        | NirOp::Unsupported { .. } => None,
    }
}

fn collect_temps(blocks: &[NirBlock]) -> Vec<NirTemp> {
    let mut temps = Vec::new();
    for block in blocks {
        temps.extend(block.params.iter().map(|param| NirTemp {
            id: param.dest,
            ty: param.ty.clone(),
            def: NirTempDef {
                block: block.id,
                op_index: None,
            },
        }));
        for (op_index, op) in block.ops.iter().enumerate() {
            if let Some((id, ty)) = op_definition(op) {
                temps.push(NirTemp {
                    id,
                    ty: ty.clone(),
                    def: NirTempDef {
                        block: block.id,
                        op_index: Some(op_index),
                    },
                });
            }
        }
    }
    temps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nir::{LocalId, NirLocal, NirLocalBacking, NirStorageClass, NirTypeKind};

    fn byte_type() -> NirType {
        NirType {
            kind: NirTypeKind::U8,
            summary: "Byte".to_string(),
            width: Some(crate::target::ByteSize::ONE),
            pointer: false,
        }
    }

    fn local(id: u32, name: &str) -> NirLocal {
        NirLocal {
            id: LocalId(id),
            name: name.to_string(),
            kind: "Byte".to_string(),
            purpose: NirLocalPurpose::Storage,
            storage: NirStorageClass::Scalar,
            duration: crate::nir::NirStorageDuration::RoutineStatic,
            layout: crate::nir::NirObjectLayout::byte(),
            ty: byte_type(),
            backing: NirLocalBacking::Ordinary,
            init: None,
        }
    }

    fn place(id: u32, name: &str) -> NirPlace {
        NirPlace {
            kind: NirPlaceKind::Local {
                id: LocalId(id),
                name: name.to_string(),
            },
            ty: Some(byte_type()),
        }
    }

    fn store(id: u32, name: &str, src: NirValue) -> NirOp {
        NirOp::Store {
            place: place(id, name),
            src,
            ty: byte_type(),
        }
    }

    fn load(dest: u32, id: u32, name: &str) -> NirOp {
        NirOp::Load {
            dest: TempId(dest),
            ty: byte_type(),
            place: place(id, name),
        }
    }

    fn block(id: u32, label: &str, ops: Vec<NirOp>, terminator: NirTerminator) -> NirBlock {
        NirBlock {
            id: BlockId(id),
            label: label.to_string(),
            params: Vec::new(),
            ops,
            terminator,
        }
    }

    fn edge(target: u32) -> NirEdge {
        NirEdge {
            target: BlockId(target),
            args: Vec::new(),
        }
    }

    fn program(locals: Vec<NirLocal>, blocks: Vec<NirBlock>) -> NirProgram {
        let mut routine = NirRoutine {
            inline: Default::default(),
            id: crate::nir::RoutineId(0),
            signature: crate::nir::NirCallableSignature::default(),
            convention: crate::nir::NirCallConvention::TargetPublic,
            activation: crate::nir::NirActivationModel::ClassicStatic,
            entry: crate::nir::NirRoutineEntry::default(),
            name: "Main".to_string(),
            params: Vec::new(),
            locals,
            temps: Vec::new(),
            notes: Vec::new(),
            blocks,
        };
        routine.temps = collect_temps(&routine.blocks);
        NirProgram {
            target_layout: crate::target::TargetLayout::atari_6502(),
            runtime_bindings: Vec::new(),
            globals: Vec::new(),
            statics: Vec::new(),
            routines: vec![routine],
        }
    }

    fn native(mut program: NirProgram) -> NirProgram {
        program.target_layout = crate::target::TargetLayout::motorola_68000();
        for routine in &mut program.routines {
            routine.activation = crate::nir::NirActivationModel::NativeReentrant;
            for local in &mut routine.locals {
                local.duration = crate::nir::NirStorageDuration::Automatic;
            }
        }
        program
    }

    fn recursive_call(effects: NirCallEffects) -> NirOp {
        NirOp::Call {
            aggregate_result: None,
            callee: NirCallee::User {
                id: crate::nir::RoutineId(0),
                name: "Main".to_string(),
            },
            args: Vec::new(),
            result: None,
            signature: Some(crate::nir::NirCallableSignature::default()),
            effects,
        }
    }

    fn optimized(program: NirProgram) -> NirRoutine {
        propagate_program(&program).unwrap().routines.remove(0)
    }

    fn loads(routine: &NirRoutine) -> usize {
        routine
            .blocks
            .iter()
            .flat_map(|block| &block.ops)
            .filter(|op| matches!(op, NirOp::Load { .. }))
            .count()
    }

    #[test]
    fn forwards_store_load_and_repeated_load_in_one_block() {
        let routine = optimized(program(
            vec![local(0, "x"), local(1, "out")],
            vec![block(
                0,
                "entry",
                vec![
                    store(0, "x", NirValue::ConstU8(7)),
                    load(0, 0, "x"),
                    load(1, 0, "x"),
                    store(
                        1,
                        "out",
                        NirValue::Temp {
                            id: TempId(1),
                            ty: byte_type(),
                        },
                    ),
                ],
                NirTerminator::Return(None),
            )],
        ));

        assert_eq!(loads(&routine), 0);
        assert!(matches!(
            routine.blocks[0].ops.last(),
            Some(NirOp::Store {
                src: NirValue::IntegerConst { bits: 7, .. },
                ..
            })
        ));
    }

    #[test]
    fn first_load_can_seed_a_persistent_home_fact() {
        let routine = optimized(program(
            vec![local(0, "x"), local(1, "out")],
            vec![block(
                0,
                "entry",
                vec![
                    load(0, 0, "x"),
                    load(1, 0, "x"),
                    store(
                        1,
                        "out",
                        NirValue::Temp {
                            id: TempId(1),
                            ty: byte_type(),
                        },
                    ),
                ],
                NirTerminator::Return(None),
            )],
        ));

        assert_eq!(loads(&routine), 1);
        assert!(matches!(
            routine.blocks[0].ops.last(),
            Some(NirOp::Store {
                src: NirValue::Temp { id: TempId(0), .. },
                ..
            })
        ));
    }

    #[test]
    fn join_forwards_only_equal_incoming_storage_values() {
        let equal = optimized(diamond(4, 4));
        assert_eq!(loads(&equal), 0);

        let different = optimized(diamond(4, 5));
        assert_eq!(loads(&different), 1);
    }

    #[test]
    fn join_forwards_a_common_dominating_temp() {
        let routine = optimized(program(
            vec![local(0, "x"), local(1, "out"), local(2, "existing_use")],
            vec![
                block(
                    0,
                    "entry",
                    vec![NirOp::Binary {
                        dest: TempId(0),
                        ty: byte_type(),
                        op: NirBinaryOp::Add,
                        left: NirValue::ConstU8(1),
                        right: NirValue::ConstU8(2),
                    }],
                    NirTerminator::Branch {
                        condition: NirValue::ConstU8(1),
                        then_edge: edge(1),
                        else_edge: edge(2),
                    },
                ),
                block(
                    1,
                    "left",
                    vec![store(
                        0,
                        "x",
                        NirValue::Temp {
                            id: TempId(0),
                            ty: byte_type(),
                        },
                    )],
                    NirTerminator::Goto(edge(3)),
                ),
                block(
                    2,
                    "right",
                    vec![store(
                        0,
                        "x",
                        NirValue::Temp {
                            id: TempId(0),
                            ty: byte_type(),
                        },
                    )],
                    NirTerminator::Goto(edge(3)),
                ),
                block(
                    3,
                    "join",
                    vec![
                        store(
                            2,
                            "existing_use",
                            NirValue::Temp {
                                id: TempId(0),
                                ty: byte_type(),
                            },
                        ),
                        load(1, 0, "x"),
                        store(
                            1,
                            "out",
                            NirValue::Temp {
                                id: TempId(1),
                                ty: byte_type(),
                            },
                        ),
                    ],
                    NirTerminator::Return(None),
                ),
            ],
        ));

        assert_eq!(loads(&routine), 0);
        assert!(matches!(
            routine.blocks[3].ops.last(),
            Some(NirOp::Store {
                src: NirValue::Temp { id: TempId(0), .. },
                ..
            })
        ));
    }

    #[test]
    fn does_not_create_a_new_cross_block_temp_live_range() {
        let routine = optimized(program(
            vec![local(0, "x"), local(1, "out")],
            vec![
                block(
                    0,
                    "entry",
                    vec![
                        NirOp::Binary {
                            dest: TempId(0),
                            ty: byte_type(),
                            op: NirBinaryOp::Add,
                            left: NirValue::ConstU8(1),
                            right: NirValue::ConstU8(2),
                        },
                        store(
                            0,
                            "x",
                            NirValue::Temp {
                                id: TempId(0),
                                ty: byte_type(),
                            },
                        ),
                    ],
                    NirTerminator::Goto(edge(1)),
                ),
                block(
                    1,
                    "next",
                    vec![
                        load(1, 0, "x"),
                        store(
                            1,
                            "out",
                            NirValue::Temp {
                                id: TempId(1),
                                ty: byte_type(),
                            },
                        ),
                    ],
                    NirTerminator::Return(None),
                ),
            ],
        ));

        assert_eq!(loads(&routine), 1);
    }

    fn diamond(left: u8, right: u8) -> NirProgram {
        program(
            vec![local(0, "x"), local(1, "out")],
            vec![
                block(
                    0,
                    "entry",
                    Vec::new(),
                    NirTerminator::Branch {
                        condition: NirValue::ConstU8(1),
                        then_edge: edge(1),
                        else_edge: edge(2),
                    },
                ),
                block(
                    1,
                    "left",
                    vec![store(0, "x", NirValue::ConstU8(left))],
                    NirTerminator::Goto(edge(3)),
                ),
                block(
                    2,
                    "right",
                    vec![store(0, "x", NirValue::ConstU8(right))],
                    NirTerminator::Goto(edge(3)),
                ),
                block(
                    3,
                    "join",
                    vec![
                        load(0, 0, "x"),
                        store(
                            1,
                            "out",
                            NirValue::Temp {
                                id: TempId(0),
                                ty: byte_type(),
                            },
                        ),
                    ],
                    NirTerminator::Return(None),
                ),
            ],
        )
    }

    #[test]
    fn loop_backedge_prevents_stale_entry_propagation() {
        let routine = optimized(program(
            vec![local(0, "x"), local(1, "out")],
            vec![
                block(
                    0,
                    "entry",
                    vec![store(0, "x", NirValue::ConstU8(0))],
                    NirTerminator::Goto(edge(1)),
                ),
                block(
                    1,
                    "header",
                    vec![
                        load(0, 0, "x"),
                        store(
                            1,
                            "out",
                            NirValue::Temp {
                                id: TempId(0),
                                ty: byte_type(),
                            },
                        ),
                    ],
                    NirTerminator::Branch {
                        condition: NirValue::ConstU8(1),
                        then_edge: edge(2),
                        else_edge: edge(3),
                    },
                ),
                block(
                    2,
                    "body",
                    vec![store(0, "x", NirValue::ConstU8(1))],
                    NirTerminator::Goto(edge(1)),
                ),
                block(3, "exit", Vec::new(), NirTerminator::Return(None)),
            ],
        ));

        assert_eq!(loads(&routine), 1);
    }

    #[test]
    fn direct_pure_calls_preserve_private_facts_but_unknown_writes_kill_them() {
        let no_effects = NirCallEffects {
            memory: NirMemoryEffects {
                reads: NirMemoryAccess::None,
                writes: NirMemoryAccess::None,
            },
            may_call_external: false,
            opaque: false,
        };
        let unknown_writes = NirCallEffects {
            memory: NirMemoryEffects {
                reads: NirMemoryAccess::Unknown,
                writes: NirMemoryAccess::Unknown,
            },
            may_call_external: false,
            opaque: true,
        };
        let routine = optimized(program(
            vec![local(0, "x"), local(1, "out")],
            vec![block(
                0,
                "entry",
                vec![
                    store(0, "x", NirValue::ConstU8(3)),
                    NirOp::Call {
                        aggregate_result: None,
                        callee: NirCallee::Builtin("Pure".to_string()),
                        args: Vec::new(),
                        result: None,
                        signature: Some(crate::nir::NirCallableSignature::empty_proc(
                            crate::nir::NirCallConvention::Runtime,
                        )),
                        effects: no_effects,
                    },
                    load(0, 0, "x"),
                    store(0, "x", NirValue::ConstU8(4)),
                    NirOp::Call {
                        aggregate_result: None,
                        callee: NirCallee::Builtin("Unknown".to_string()),
                        args: Vec::new(),
                        result: None,
                        signature: Some(crate::nir::NirCallableSignature::empty_proc(
                            crate::nir::NirCallConvention::Runtime,
                        )),
                        effects: unknown_writes,
                    },
                    load(1, 0, "x"),
                    store(
                        1,
                        "out",
                        NirValue::Temp {
                            id: TempId(1),
                            ty: byte_type(),
                        },
                    ),
                ],
                NirTerminator::Return(None),
            )],
        ));

        assert_eq!(loads(&routine), 1);
    }

    #[test]
    fn recursive_calls_preserve_only_private_automatic_values() {
        let effects = NirCallEffects {
            memory: NirMemoryEffects {
                reads: NirMemoryAccess::Unknown,
                writes: NirMemoryAccess::Unknown,
            },
            may_call_external: false,
            opaque: true,
        };
        let input = program(
            vec![local(0, "x"), local(1, "out")],
            vec![block(
                0,
                "entry",
                vec![
                    store(0, "x", NirValue::ConstU8(3)),
                    recursive_call(effects),
                    load(0, 0, "x"),
                    store(
                        1,
                        "out",
                        NirValue::Temp {
                            id: TempId(0),
                            ty: byte_type(),
                        },
                    ),
                ],
                NirTerminator::Return(None),
            )],
        );

        assert_eq!(loads(&optimized(input.clone())), 1);
        let optimized = optimized(native(input));
        assert_eq!(loads(&optimized), 0);
        assert!(matches!(
            optimized.blocks[0].ops.last(),
            Some(NirOp::Store {
                src: NirValue::IntegerConst { bits: 3, .. },
                ..
            })
        ));
    }

    #[test]
    fn explicit_call_regions_override_private_automatic_values() {
        let effects = NirCallEffects {
            memory: NirMemoryEffects {
                reads: NirMemoryAccess::None,
                writes: NirMemoryAccess::Regions(vec![NirMemoryRegion {
                    kind: NirMemoryRegionKind::Storage(NirStorageId::Local(LocalId(0))),
                    offset: ByteOffset::ZERO,
                    size: ByteSize::ONE,
                }]),
            },
            may_call_external: false,
            opaque: false,
        };
        let input = native(program(
            vec![local(0, "x"), local(1, "out")],
            vec![block(
                0,
                "entry",
                vec![
                    store(0, "x", NirValue::ConstU8(3)),
                    recursive_call(effects),
                    load(0, 0, "x"),
                    store(
                        1,
                        "out",
                        NirValue::Temp {
                            id: TempId(0),
                            ty: byte_type(),
                        },
                    ),
                ],
                NirTerminator::Return(None),
            )],
        ));

        assert_eq!(loads(&optimized(input)), 1);
    }

    #[test]
    fn structured_call_writes_kill_only_the_overlapping_storage_fact() {
        let routine = optimized(program(
            vec![local(0, "x"), local(1, "y"), local(2, "out")],
            vec![block(
                0,
                "entry",
                vec![
                    store(0, "x", NirValue::ConstU8(3)),
                    store(1, "y", NirValue::ConstU8(4)),
                    NirOp::Call {
                        aggregate_result: None,
                        callee: NirCallee::Builtin("WritesX".to_string()),
                        args: Vec::new(),
                        result: None,
                        signature: Some(crate::nir::NirCallableSignature::empty_proc(
                            crate::nir::NirCallConvention::Runtime,
                        )),
                        effects: NirCallEffects {
                            memory: NirMemoryEffects {
                                reads: NirMemoryAccess::None,
                                writes: NirMemoryAccess::Regions(vec![NirMemoryRegion {
                                    kind: NirMemoryRegionKind::Storage(NirStorageId::Local(
                                        LocalId(0),
                                    )),
                                    offset: ByteOffset::ZERO,
                                    size: ByteSize::ONE,
                                }]),
                            },
                            may_call_external: false,
                            opaque: false,
                        },
                    },
                    load(0, 0, "x"),
                    load(1, 1, "y"),
                    store(
                        2,
                        "out",
                        NirValue::Temp {
                            id: TempId(1),
                            ty: byte_type(),
                        },
                    ),
                ],
                NirTerminator::Return(None),
            )],
        ));

        assert_eq!(loads(&routine), 1);
        assert!(matches!(
            routine.blocks[0].ops.last(),
            Some(NirOp::Store {
                src: NirValue::IntegerConst { bits: 4, .. },
                ..
            })
        ));
    }

    #[test]
    fn indirect_absolute_writes_and_machine_blocks_kill_storage_facts() {
        let routine = optimized(program(
            vec![local(0, "x"), local(1, "out")],
            vec![block(
                0,
                "entry",
                vec![
                    store(0, "x", NirValue::ConstU8(3)),
                    NirOp::Store {
                        place: NirPlace {
                            kind: NirPlaceKind::Absolute(crate::target::AddressValue::data(0xD000)),
                            ty: Some(byte_type()),
                        },
                        src: NirValue::ConstU8(0),
                        ty: byte_type(),
                    },
                    load(0, 0, "x"),
                    NirOp::ForeignCode {
                        code: NirForeignCode {
                            target: crate::target::TargetId::Atari6502,
                            kind: NirForeignCodeKind::LegacyMachineBlock,
                            payload: NirForeignCodePayload::Structured(vec![NirMachineItem::Byte(
                                0x60,
                            )]),
                            source: String::new(),
                            span: crate::source::Span::new(0, 0),
                        },
                        effects: NirMachineEffects {
                            memory: NirMemoryEffects {
                                reads: NirMemoryAccess::Unknown,
                                writes: NirMemoryAccess::Unknown,
                            },
                            may_call_external: false,
                            opaque: true,
                        },
                    },
                    load(1, 0, "x"),
                    store(0, "x", NirValue::ConstU8(4)),
                    NirOp::Store {
                        place: NirPlace {
                            kind: NirPlaceKind::Deref {
                                addr: NirValue::ConstU16(0x2000),
                            },
                            ty: Some(byte_type()),
                        },
                        src: NirValue::ConstU8(0),
                        ty: byte_type(),
                    },
                    load(2, 0, "x"),
                    store(
                        1,
                        "out",
                        NirValue::Temp {
                            id: TempId(2),
                            ty: byte_type(),
                        },
                    ),
                ],
                NirTerminator::Return(None),
            )],
        ));

        assert_eq!(loads(&routine), 3);
    }
}
