//! Unsigned intervals in exact byte cells of private aggregate captures. No source
//! constructor, field name, validity assumption, or static initializer is used.
use std::collections::{BTreeMap, BTreeSet};

use super::analysis::{
    cfg::NirCfg,
    dataflow::{NirDataflowDirection, NirDataflowProblem, solve_dataflow},
};
use super::*;

mod returns;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Cell {
    local: LocalId,
    offset: ByteOffset,
}

impl Cell {
    fn memory(self) -> NirMemoryRegion {
        NirMemoryRegion {
            kind: NirMemoryRegionKind::Storage(NirStorageId::Local(self.local)),
            offset: self.offset,
            size: ByteSize::ONE,
        }
    }
}

type Facts = BTreeMap<Cell, NirUnsignedRange>;

/// An immutable proof census. Unknown reads are barriers as well as unknown
/// writes: absolute memory and opaque pointer accesses can observe hardware.
#[derive(Debug, Clone)]
enum Effect {
    Preserve,
    Barrier,
    Returned(Vec<(Cell, NirUnsignedRange)>),
    Copy {
        source: NirMemoryRegion,
        destination: NirMemoryRegion,
        mappings: Vec<(Cell, Cell)>,
    },
    Load {
        dest: TempId,
        cell: Option<Cell>,
    },
    Store {
        region: NirMemoryRegion,
        value: Option<(Cell, u8)>,
    },
}

fn eligible_locals(
    routine: &NirRoutine,
    regions: &NirRoutineAggregateRegions<'_>,
) -> BTreeSet<LocalId> {
    routine.locals.iter().filter(|local| {
        local.purpose == NirLocalPurpose::AggregateCapture
            && matches!(local.backing, NirLocalBacking::Ordinary)
            && regions.address_use(NirStorageId::Local(local.id)) != NirAggregateAddressUse::ExposedOrUnknown
            && regions.storage().homes.get(&NirStorageId::Local(local.id)).is_some_and(|home| {
                matches!(home.identity_domain,
                    NirStorageIdentityDomain::Routine(id) | NirStorageIdentityDomain::Invocation(id) if id == routine.id)
            })
    }).map(|local| local.id).collect()
}

fn cell(
    region: &NirExactStorageRegion,
    ty: &NirType,
    eligible: &BTreeSet<LocalId>,
) -> Option<Cell> {
    if ty.kind != NirTypeKind::Integer(NirIntegerType::U8) || ty.width != Some(ByteSize::ONE) {
        return None;
    }
    match region.memory.kind {
        NirMemoryRegionKind::Storage(NirStorageId::Local(local)) if eligible.contains(&local) => {
            Some(Cell {
                local,
                offset: region.memory.offset,
            })
        }
        _ => None,
    }
}

fn classify(
    op: &NirOp,
    at: NirAggregatePoint,
    regions: &NirRoutineAggregateRegions<'_>,
    eligible: &BTreeSet<LocalId>,
    returns: &mut returns::Returns,
) -> Effect {
    match op {
        NirOp::Load { dest, ty, place } => {
            match ty
                .width
                .and_then(|width| regions.region(place, width, at).ok())
            {
                Some(region) => Effect::Load {
                    dest: *dest,
                    cell: cell(&region, ty, eligible),
                },
                None => Effect::Barrier,
            }
        }
        NirOp::Store { place, ty, src } => {
            match ty
                .width
                .and_then(|width| regions.region(place, width, at).ok())
            {
                Some(region) => {
                    let value = cell(&region, ty, eligible).and_then(|cell| match src {
                        NirValue::IntegerConst {
                            bits,
                            ty: NirIntegerType::U8,
                        } => Some((cell, *bits as u8)),
                        _ => None,
                    });
                    Effect::Store {
                        region: region.memory,
                        value,
                    }
                }
                None => Effect::Barrier,
            }
        }
        NirOp::CopyBytes {
            destination,
            source,
            size,
            destination_volatile: false,
            source_volatile: false,
        } => {
            match (
                regions.region(source, *size, at),
                regions.region(destination, *size, at),
            ) {
                (Ok(source), Ok(destination)) => Effect::Copy {
                    source: source.memory,
                    destination: destination.memory,
                    mappings: Vec::new(),
                },
                _ => Effect::Barrier,
            }
        }
        NirOp::Call {
            callee: NirCallee::User { id, .. },
            signature: Some(_),
            aggregate_result:
                Some(NirPlace {
                    kind: NirPlaceKind::Local { id: local, .. },
                    ..
                }),
            ..
        } if eligible.contains(local) => returns.effect(*id, *local),
        NirOp::VolatileLoad { .. }
        | NirOp::VolatileStore { .. }
        | NirOp::CopyBytes { .. }
        | NirOp::Call { .. }
        | NirOp::ForeignCode { .. }
        | NirOp::Real(_)
        | NirOp::Unsupported { .. } => Effect::Barrier,
        NirOp::Binary { .. } if super::optimizer::binary_may_fault(op) => Effect::Barrier,
        NirOp::AddrOf { .. }
        | NirOp::Unary { .. }
        | NirOp::Cast { .. }
        | NirOp::PointerOffset { .. }
        | NirOp::Binary { .. }
        | NirOp::Compare { .. } => Effect::Preserve,
    }
}

fn transfer(effect: &Effect, facts: &mut Facts) -> Option<(TempId, NirValue)> {
    match effect {
        Effect::Barrier => facts.clear(),
        Effect::Returned(bytes) => {
            facts.clear();
            facts.extend(bytes.iter().copied());
        }
        Effect::Copy {
            destination,
            mappings,
            ..
        } => {
            // Snapshot the input before invalidation, including exact self-copy.
            let copied: Vec<_> = mappings
                .iter()
                .filter_map(|(source, dest)| facts.get(source).map(|value| (*dest, *value)))
                .collect();
            facts.retain(|cell, _| !cell.memory().overlaps(destination));
            facts.extend(copied);
        }
        Effect::Store { region, value } => {
            facts.retain(|cell, _| !cell.memory().overlaps(region));
            if let Some((cell, value)) = value {
                facts.insert(*cell, NirUnsignedRange::singleton(u32::from(*value), 8));
            }
        }
        Effect::Load {
            dest,
            cell: Some(cell),
        } => {
            return facts
                .get(cell)
                .filter(|v| v.min() == v.max())
                .map(|value| (*dest, NirValue::ConstU8(value.min() as u8)));
        }
        Effect::Preserve | Effect::Load { cell: None, .. } => {}
    }
    None
}

// The universe is derived from actual byte accesses, extended only by exact
// copy mappings. Large aggregate extents are never enumerated byte by byte.
const MAX_CELLS: usize = 4096;
const MAX_COPY_PROBES: usize = 65_536;

fn mapped_cell(
    cell: Cell,
    source: &NirMemoryRegion,
    destination: &NirMemoryRegion,
    eligible: &BTreeSet<LocalId>,
) -> Option<Cell> {
    let NirMemoryRegionKind::Storage(NirStorageId::Local(local)) = destination.kind else {
        return None;
    };
    if !eligible.contains(&local) || !cell.memory().overlaps(source) {
        return None;
    }
    let relative = cell.offset.get().checked_sub(source.offset.get())?;
    Some(Cell {
        local,
        offset: ByteOffset::new(destination.offset.get().checked_add(relative)?),
    })
}

fn prepare_copies(
    effects: &mut BTreeMap<BlockId, Vec<Effect>>,
    eligible: &BTreeSet<LocalId>,
) -> bool {
    let mut cells = BTreeSet::new();
    let mut copies = Vec::new();
    for effect in effects.values().flatten() {
        match effect {
            Effect::Returned(bytes) => cells.extend(bytes.iter().map(|(cell, _)| *cell)),
            Effect::Load {
                cell: Some(cell), ..
            }
            | Effect::Store {
                value: Some((cell, _)),
                ..
            } => {
                cells.insert(*cell);
            }
            Effect::Copy {
                source,
                destination,
                ..
            } if source == destination || !source.overlaps(destination) => {
                copies.push((source.clone(), destination.clone()));
            }
            _ => {}
        }
    }
    if cells.len() > MAX_CELLS {
        return false;
    }
    let mut pending: Vec<_> = cells.iter().copied().collect();
    let mut probes = 0;
    while let Some(cell) = pending.pop() {
        for (source, destination) in &copies {
            for (from, to) in [(source, destination), (destination, source)] {
                probes += 1;
                if probes > MAX_COPY_PROBES {
                    return false;
                }
                if let Some(mapped) = mapped_cell(cell, from, to, eligible) {
                    if cells.insert(mapped) {
                        if cells.len() > MAX_CELLS {
                            return false;
                        }
                        pending.push(mapped);
                    }
                }
            }
        }
    }
    for effect in effects.values_mut().flatten() {
        if let Effect::Copy {
            source,
            destination,
            mappings,
        } = effect
        {
            if source == destination || !source.overlaps(destination) {
                for cell in &cells {
                    // Count construction too, so many copies cannot bypass
                    // the census budget after the closure has converged.
                    probes += 1;
                    if probes > MAX_COPY_PROBES {
                        return false;
                    }
                    if let Some(mapped) = mapped_cell(*cell, source, destination, eligible) {
                        mappings.push((*cell, mapped));
                    }
                }
            }
        }
    }
    true
}

/// A branch on a load that still denotes this byte at block exit.
struct ByteTest {
    cell: Cell,
    op: NirCompareOp,
    literal: u32,
    yes: BlockId,
}

impl ByteTest {
    fn at_exit(
        block: &NirBlock,
        cfg: &NirCfg,
        effects: &BTreeMap<BlockId, Vec<Effect>>,
    ) -> Option<Self> {
        let NirTerminator::Branch {
            condition: NirValue::Temp { id, .. },
            then_edge,
            else_edge,
        } = &block.terminator
        else {
            return None;
        };
        let NirOp::Compare {
            dest,
            op,
            operand_ty,
            left: NirValue::Temp { id: load, .. },
            right:
                NirValue::IntegerConst {
                    bits,
                    ty: NirIntegerType::U8,
                },
            ..
        } = block.ops.last()?
        else {
            return None;
        };
        if dest != id
            || then_edge.target == else_edge.target
            || operand_ty.kind != NirTypeKind::Integer(NirIntegerType::U8)
        {
            return None;
        }
        // Bounds checks and the second CASE comparison can reuse the
        // preceding block's load. Stop at merges, writes and effect barriers.
        let mut current = block.id;
        for _ in 0..8 {
            for effect in effects[&current].iter().rev() {
                match effect {
                    Effect::Load {
                        dest,
                        cell: Some(cell),
                    } if dest == load => {
                        return Some(Self {
                            cell: *cell,
                            op: *op,
                            literal: u32::from(u8::try_from(*bits).ok()?),
                            yes: then_edge.target,
                        });
                    }
                    Effect::Load { .. } | Effect::Preserve => {}
                    _ => return None,
                }
            }
            let preds = cfg.predecessors(current);
            if preds.len() != 1 || Some(current) == cfg.entry() {
                break;
            }
            current = *preds.first()?;
        }
        None
    }

    fn restrict(&self, facts: &Facts, taken: bool) -> Option<NirUnsignedRange> {
        use NirCompareOp::*;
        let value = facts
            .get(&self.cell)
            .copied()
            .unwrap_or_else(|| NirUnsignedRange::top(8));
        let n = self.literal;
        match (self.op, taken) {
            (Eq, true) | (Ne, false) => value.intersect(n, n),
            (Ne, true) | (Eq, false) if n == value.min() => value.intersect(n + 1, 255),
            (Ne, true) | (Eq, false) if n == value.max() => value.intersect(0, n.checked_sub(1)?),
            (Ne, true) | (Eq, false) => Some(value),
            (Ge, true) | (Lt, false) => value.intersect(n, 255),
            (Gt, true) | (Le, false) => value.intersect(n + 1, 255),
            (Le, true) | (Gt, false) => value.intersect(0, n),
            (Lt, true) | (Ge, false) => value.intersect(0, n.checked_sub(1)?),
        }
    }
}

/// None is unreachable/unprocessed; Some(empty) is reachable but unknown.
/// A backedge cannot invent initialization on the entry path.
struct ByteProblem<'a> {
    entry: Option<BlockId>,
    effects: &'a BTreeMap<BlockId, Vec<Effect>>,
    tests: BTreeMap<BlockId, ByteTest>,
}

impl NirDataflowProblem for ByteProblem<'_> {
    type State = Option<Facts>;
    fn direction(&self) -> NirDataflowDirection {
        NirDataflowDirection::Forward
    }
    fn bottom(&self) -> Self::State {
        None
    }
    fn boundary(&self, block: BlockId) -> Option<Self::State> {
        (Some(block) == self.entry).then(|| Some(Facts::new()))
    }
    fn join(&self, into: &mut Self::State, other: &Self::State) {
        let Some(other) = other else {
            return;
        };
        match into {
            Some(into) => into.retain(|cell, value| {
                let Some(other) = other.get(cell) else {
                    return false;
                };
                *value = value.hull(*other);
                *value != NirUnsignedRange::top(8)
            }),
            None => *into = Some(other.clone()),
        }
    }
    fn transfer_forward_edge(
        &self,
        from: BlockId,
        to: BlockId,
        state: &Self::State,
    ) -> Self::State {
        let mut facts = state.clone()?;
        if let Some(test) = self.tests.get(&from) {
            let range = test.restrict(&facts, to == test.yes)?;
            if range != NirUnsignedRange::top(8) {
                facts.insert(test.cell, range);
            }
        }
        Some(facts)
    }
    fn transfer(&self, block: BlockId, state: &Self::State) -> Self::State {
        let mut facts = state.clone()?;
        for effect in &self.effects[&block] {
            transfer(effect, &mut facts);
        }
        Some(facts)
    }
}

pub(super) fn propagate_program(program: &NirProgram) -> Result<NirProgram, Vec<NirDiagnostic>> {
    propagate(program, false)
}

/// A newly direct edge can close an aggregate producer and its callers.
/// Reuse the normal callee-first analysis once, outside the fixed point.
pub(super) fn after_callbacks(program: &NirProgram) -> Result<NirProgram, Vec<NirDiagnostic>> {
    propagate(program, true)
}

fn propagate(program: &NirProgram, refresh_returns: bool) -> Result<NirProgram, Vec<NirDiagnostic>> {
    // Region analysis verifies the input and borrows this exact generation.
    let mut analyses = analyze_aggregate_regions(program)?;
    if refresh_returns {
        analyses.allow_byte_views();
    }
    let mut optimized = program.clone();
    let mut returns = returns::Returns::default();
    for (index, closed) in returns::order(program) {
        let routine = &program.routines[index];
        let output = &mut optimized.routines[index];
        let regions = analyses.routine(routine.id).expect("analyzed routine");
        let eligible = eligible_locals(routine, regions);
        if eligible.is_empty() {
            continue;
        }
        returns.start_routine();
        let cfg = NirCfg::from_routine(routine);
        let mut effects: BTreeMap<_, Vec<_>> = routine
            .blocks
            .iter()
            .map(|block| {
                (
                    block.id,
                    block
                        .ops
                        .iter()
                        .enumerate()
                        .map(|(op_index, op)| {
                            classify(
                                op,
                                NirAggregatePoint {
                                    block: block.id,
                                    op_index,
                                },
                                regions,
                                &eligible,
                                &mut returns,
                            )
                        })
                        .collect(),
                )
            })
            .collect();
        // Exhaustion is a conservative no-op for this routine, never a
        // source diagnostic or a partially applied transformation.
        if !prepare_copies(&mut effects, &eligible) {
            continue;
        }
        let problem = ByteProblem {
            entry: cfg.entry(),
            effects: &effects,
            tests: routine
                .blocks
                .iter()
                .filter_map(|block| Some((block.id, ByteTest::at_exit(block, &cfg, &effects)?)))
                .collect(),
        };
        let result = solve_dataflow(&cfg, &problem);
        if closed {
            returns.collect(routine, &result);
        }
        let mut branches = BTreeMap::new();
        let mut replacements = BTreeMap::new();
        for block in &routine.blocks {
            let Some(mut facts) = result.in_state(block.id).and_then(Option::as_ref).cloned()
            else {
                continue;
            };
            for effect in &effects[&block.id] {
                if let Some((dest, value)) = transfer(effect, &mut facts) {
                    replacements.insert(dest, value);
                }
            }
            if let Some(test) = problem.tests.get(&block.id)
                && let NirTerminator::Branch {
                    then_edge,
                    else_edge,
                    ..
                } = &block.terminator
            {
                if test.restrict(&facts, true).is_none() {
                    branches.insert(block.id, else_edge.clone());
                } else if test.restrict(&facts, false).is_none() {
                    branches.insert(block.id, then_edge.clone());
                }
            }
        }
        if replacements.is_empty() && branches.is_empty() {
            continue;
        }
        for block in &mut output.blocks {
            if let Some(edge) = branches.get(&block.id) {
                block.terminator = NirTerminator::Goto(edge.clone());
            }
            block.ops.retain(
                |op| !matches!(op, NirOp::Load { dest, .. } if replacements.contains_key(dest)),
            );
            for op in &mut block.ops {
                super::optimizer::rewrite_op_values(op, &replacements);
            }
            super::optimizer::rewrite_terminator_values(&mut block.terminator, &replacements);
        }
        if !branches.is_empty() {
            super::optimizer::remove_unreachable_blocks(output);
            if refresh_returns {
                // No subsequent scalar pass will remove the orphaned tests.
                super::optimizer::eliminate_dead_pure_temps(output);
            }
        }
        output.temps = super::optimizer::collect_temps(&output.blocks);
    }
    verify_program(&optimized)?;
    Ok(optimized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn census_budget_exhaustion_declines_the_entire_routine() {
        let eligible = BTreeSet::from([LocalId(0), LocalId(1)]);
        let source = Cell {
            local: LocalId(0),
            offset: ByteOffset::ZERO,
        };
        let destination = Cell {
            local: LocalId(1),
            offset: ByteOffset::ZERO,
        };
        let mut too_many_cells = BTreeMap::from([(
            BlockId(0),
            (0..=MAX_CELLS)
                .map(|i| Effect::Load {
                    dest: TempId(i as u32),
                    cell: Some(Cell {
                        offset: ByteOffset::new(i as u32),
                        ..source
                    }),
                })
                .collect(),
        )]);
        assert!(!prepare_copies(&mut too_many_cells, &eligible));
        let mut repeated = vec![Effect::Store {
            region: source.memory(),
            value: Some((source, 42)),
        }];
        repeated.extend((0..11_000).map(|_| Effect::Copy {
            source: source.memory(),
            destination: destination.memory(),
            mappings: vec![],
        }));
        let mut too_many_probes = BTreeMap::from([(BlockId(0), repeated)]);
        assert!(!prepare_copies(&mut too_many_probes, &eligible));
    }
}
