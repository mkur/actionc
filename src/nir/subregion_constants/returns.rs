//! Numeric facts about complete, nominal aggregate returns on normal exits.
//! Even a summarized direct call remains a full memory barrier.
use super::super::analysis::dataflow::NirDataflowResult;
use super::*;

type Bytes = BTreeMap<ByteOffset, NirUnsignedRange>;

#[derive(Default)]
pub(super) struct Returns {
    summaries: BTreeMap<RoutineId, Bytes>,
    remaining: usize,
}

/// Visit closed producers callee first. Other routines still get local
/// analysis, but cannot supply a summary. Like the scalar range analysis,
/// decline recursion, opaque implementations and deep dependencies.
pub(super) fn order(program: &NirProgram) -> Vec<(usize, bool)> {
    const LIMIT: usize = 16;
    fn visit(
        i: usize,
        routines: &[NirRoutine],
        index: &BTreeMap<RoutineId, usize>,
        heights: &mut [Option<usize>],
        order: &mut Vec<(usize, bool)>,
        depth: usize,
    ) -> Option<usize> {
        if let Some(height) = heights[i] {
            return (height != 0).then_some(height);
        }
        if depth >= LIMIT {
            return None;
        }
        heights[i] = Some(0); // Active or declined, never a recursive assumption.
        let r = &routines[i];
        if r.entry.external
            || r.entry.external_symbol.is_some()
            || matches!(r.entry.placement, NirRoutinePlacement::Absolute(_))
        {
            return None;
        }
        let mut height = 1;
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            match op {
                NirOp::Call {
                    callee: NirCallee::User { id, .. },
                    ..
                } => {
                    let child = visit(*index.get(id)?, routines, index, heights, order, depth + 1)?;
                    height = height.max(1 + child);
                }
                NirOp::Call {
                    callee: NirCallee::Fault(_),
                    ..
                } => {}
                NirOp::Call { .. } | NirOp::ForeignCode { .. } | NirOp::Unsupported { .. } => {
                    return None;
                }
                _ => {}
            }
        }
        if height > LIMIT {
            return None;
        }
        heights[i] = Some(height);
        order.push((i, true));
        Some(height)
    }
    let routines = &program.routines;
    let index = routines
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id, i))
        .collect();
    let mut heights = vec![None; routines.len()];
    let mut order = Vec::with_capacity(routines.len());
    for (i, routine) in routines.iter().enumerate() {
        if matches!(
            routine.signature.result.as_ref().map(|ty| &ty.kind),
            Some(NirTypeKind::Record { .. })
        ) {
            visit(i, routines, &index, &mut heights, &mut order, 0);
        }
    }
    for (i, height) in heights.iter().enumerate() {
        if matches!(height, None | Some(0)) {
            order.push((i, false));
        }
    }
    order
}

impl Returns {
    pub(super) fn start_routine(&mut self) {
        self.remaining = MAX_CELLS;
    }

    pub(super) fn effect(&mut self, callee: RoutineId, local: LocalId) -> Effect {
        let Some(bytes) = self.summaries.get(&callee) else {
            return Effect::Barrier;
        };
        let Some(remaining) = self.remaining.checked_sub(bytes.len()) else {
            return Effect::Barrier;
        };
        self.remaining = remaining;
        Effect::Returned(
            bytes
                .iter()
                .map(|(&offset, &range)| (Cell { local, offset }, range))
                .collect(),
        )
    }

    pub(super) fn collect(
        &mut self,
        routine: &NirRoutine,
        flow: &NirDataflowResult<Option<Facts>>,
    ) {
        // Verification requires an exact whole local of the signature's
        // nominal type at both return and call. Compare *relative offsets*,
        // since each return may construct into a different capture.
        let mut common: Option<Bytes> = None;
        for block in &routine.blocks {
            let NirTerminator::Return(value) = &block.terminator else {
                continue;
            };
            let Some(facts) = flow.out_state(block.id).and_then(Option::as_ref) else {
                continue;
            };
            let Some(NirValue::Aggregate { place }) = value else {
                return;
            };
            let NirPlaceKind::Local { id, .. } = place.kind else {
                return;
            };
            let bytes = common.get_or_insert_with(|| {
                facts
                    .iter()
                    .filter_map(|(cell, value)| (cell.local == id).then_some((cell.offset, *value)))
                    .collect()
            });
            bytes.retain(|offset, range| {
                let Some(other) = facts.get(&Cell {
                    local: id,
                    offset: *offset,
                }) else {
                    return false;
                };
                *range = range.hull(*other);
                *range != NirUnsignedRange::top(8)
            });
            if bytes.is_empty() {
                return;
            }
        }
        if let Some(bytes) = common {
            self.summaries.insert(routine.id, bytes);
        }
    }
}
