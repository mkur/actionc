//! Fold complete adjacent diamonds after counter and address selection.

use super::{
    address_values::Cost,
    cfg::{estimated_edge_transfer_bytes, estimated_routine_layout_bytes},
    stats::{self, MirPeepholeStats},
};
use crate::mir6502::{
    LateProgram, Mir6502Config, MirDiagnostic, RewriteInput,
    analysis::{
        constant_selection::{self as facts, Decline, Proof, Selection},
        posthome::PostHomeAnalysisSnapshot,
        record_bases::MirPhysicalMemory,
        sites::MirRoutineGeneration,
    },
    ir::*,
    late_rewrite::exit_facts_preserved,
    rewrite::posthome::estimated_6502_cost,
    trace::Trace,
};
use std::collections::BTreeSet;

#[derive(Debug)]
struct Saving {
    bytes: usize,
    // Lower bounds, in zero / nonzero order.
    cycles: [usize; 2],
}

fn logic(selection: Selection) -> Option<MirOp> {
    let (op, imm) = match selection {
        Selection::Identity => return None,
        Selection::Or(v) => (MirBinaryOp::Or, v),
        Selection::Xor(v) => (MirBinaryOp::Xor, v),
    };
    let a = MirDef::Reg(MirReg::A);
    Some(MirOp::Binary {
        op,
        dst: a.clone(),
        left: MirValue::Def(a),
        right: MirValue::ConstU8(imm),
        width: MirWidth::Byte,
        carry_in: None,
        carry_out: MirCarryOut::Ignore,
    })
}

fn saving(blocks: &[MirBlock], i: usize, p: &Proof, replacement: &[MirOp]) -> Option<Saving> {
    let [_, first, second, join] = blocks.get(i..i + 4)? else {
        return None;
    };
    if join.id != p.join
        || ![first.id, second.id].contains(&p.zero)
        || ![first.id, second.id].contains(&p.nonzero)
    {
        return None;
    }
    // Bcc over one LDA, store and transfer always fits. Ignore any
    // old page penalty and CMP #0. The join falls through in the new CFG.
    let transfer = estimated_edge_transfer_bytes(blocks, join.id);
    let (bytes, cycles) = estimated_6502_cost(&first.ops);
    let (new_bytes, new_cycles) = estimated_6502_cost(replacement);
    // The operation estimate omits implicit LDY. Charge its full cost only
    // to the replacement, even if it is suppressed or becomes INY/DEY.
    let y = if matches!(p.store, MirOp::StoreIndirect { .. }) {
        2
    } else {
        0
    };
    let old_bytes = 2 + 2 * usize::from(bytes) + transfer;
    let new_bytes = usize::from(new_bytes) + y;
    let first_jump = if transfer == 1 { 0 } else { 3 }; // RTS is common to both paths.
    let cycles = [p.zero, p.nonzero].map(|id| {
        let control = if id == first.id { 2 + first_jump } else { 3 };
        (control + usize::from(cycles)).saturating_sub(usize::from(new_cycles) + y)
    });
    (old_bytes > new_bytes && !cycles.contains(&0)).then(|| Saving {
        bytes: old_bytes - new_bytes,
        cycles,
    })
}

fn transaction(
    snapshot: &PostHomeAnalysisSnapshot<'_>,
    map: &MirPhysicalMemory,
    p: &Proof,
) -> Result<(Vec<MirBlock>, Saving), Decline> {
    let id = p.compare.site.block();
    snapshot
        .routine()
        .validate_point(p.compare)
        .map_err(|_| Decline::Test)?;
    if facts::prove(snapshot, id, map).as_ref() != Ok(p) {
        return Err(Decline::Test);
    }
    let i = snapshot.cfg().block_index(id).ok_or(Decline::Edges)?;
    let blocks = &snapshot.source().blocks;
    let ops: Vec<_> = logic(p.selection)
        .into_iter()
        .chain([p.store.clone()])
        .collect();
    let win = saving(blocks, i, p, &ops).ok_or(Decline::Layout)?;
    let mut next = blocks.clone();
    let b = &mut next[i];
    b.ops.pop(); // The proof pins the last op to the fused compare.
    b.ops.extend(ops);
    b.terminator = MirTerminator::Jump(MirEdge::plain(p.join));
    next.drain(i + 1..i + 3);
    if estimated_routine_layout_bytes(&next) >= estimated_routine_layout_bytes(blocks) {
        return Err(Decline::Layout);
    }
    Ok((next, win))
}

// A rewrite removes two private blocks, never another candidate's test.
// Visit the original test IDs once. Rebuild dataflow only on mutation.
fn rewrite(
    r: &mut MirRoutine,
    map: &MirPhysicalMemory,
    mut record: impl FnMut(MirBlockId, Result<(&Proof, Saving), Decline>),
) -> Option<bool> {
    let mut tests = r
        .blocks
        .iter()
        .filter(|b| facts::candidate(b))
        .map(|b| b.id)
        .collect::<Vec<_>>()
        .into_iter();
    let mut generation = MirRoutineGeneration::initial();
    loop {
        let snapshot = PostHomeAnalysisSnapshot::new(r, generation).ok()?;
        let next = tests.find_map(|id| {
            let result = facts::prove(&snapshot, id, map).and_then(|proof| {
                transaction(&snapshot, map, &proof).map(|(blocks, saving)| (blocks, proof, saving))
            });
            match result {
                Ok((blocks, p, saving)) => {
                    record(id, Ok((&p, saving)));
                    Some(blocks)
                }
                Err(reason) => {
                    record(id, Err(reason));
                    None
                }
            }
        });
        let Some(next) = next else {
            return Some(generation != MirRoutineGeneration::initial());
        };
        r.blocks = next;
        generation = generation.next();
    }
}

type Outcome = Result<(Selection, u8, [u8; 2], Saving), Decline>;

fn proposal(
    before: &MirProgram,
    map: &MirPhysicalMemory,
    mut record: impl FnMut(RoutineId, MirBlockId, Outcome),
) -> Option<(MirProgram, BTreeSet<RoutineId>)> {
    let mut next = before.clone();
    let mut affected = BTreeSet::new();
    for r in next.routines.iter_mut().filter(|r| facts::possible(r)) {
        let id = r.id;
        if rewrite(r, map, |b, result| {
            record(
                id,
                b,
                result.map(|(p, s)| (p.selection, p.mask, p.values, s)),
            )
        })? {
            affected.insert(id);
        }
    }
    Some((next, affected))
}

/// Replay from the input, including previously declined tests. A changed
/// placement cannot silently choose a different subset of arms.
pub(in crate::mir6502) fn replay(
    before: &MirProgram,
    selected: &MirProgram,
    map: &MirPhysicalMemory,
) -> bool {
    proposal(before, map, |_, _, _| {}).is_some_and(|(p, ids)| !ids.is_empty() && p == *selected)
}

fn check(
    original: &LateProgram,
    proposed: &LateProgram,
    ids: &BTreeSet<RoutineId>,
    trace: &Trace,
) -> Result<(), &'static str> {
    let before = original.program();
    let after = proposed.program();
    let view = proposed.view();
    view.verify().map_err(|_| "verification")?;
    let old = Cost::measure_input(&original.view(), trace).ok_or("baseline")?;
    let new = Cost::measure_input(&view, trace).ok_or("proposal")?;
    if !new.improves_image(&old, ids) {
        return Err("linked-cost");
    }
    let map = view
        .measure(trace)
        .ok_or("proposal")?
        .protected_memory(&[before], trace);
    if !replay(before, after, &map) {
        return Err("placement");
    }
    let original = RewriteInput::new(before)
        .summaries()
        .clone()
        .with_precise_entry_flags(before, ids);
    let next = RewriteInput::new(after);
    let exits = next.summaries();
    if !original.entry_inputs_preserved_by(after, exits)
        || !before
            .routines
            .iter()
            .zip(&after.routines)
            .all(|(a, b)| a.frame == b.frame && exit_facts_preserved(&original, exits, a.id))
    {
        return Err("callee-or-frame");
    }
    Ok(())
}

pub(in crate::mir6502) fn select(
    input: LateProgram,
    config: &Mir6502Config,
    trace: &Trace,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    trace.run("constant-selection", |trace| {
        let before = input.program();
        trace.snapshot("attempt-input", before);
        let view = input.view();
        let Some(measured) = view.measure(trace) else {
            return Ok(input);
        };
        let map = measured.protected_memory(&[before], trace);
        let mut sites = Vec::new();
        let Some((p, ids)) = proposal(before, &map, |r, b, result| sites.push((r, b, result))) else {
            return Ok(input);
        };
        let trial = input.proposal(p);
        let result = if ids.is_empty() {
            Err("no-candidate")
        } else {
            check(&input, &trial, &ids, trace)
        };
        trace.decision("constant-selection", ids.iter().copied(), |_| result.is_ok());
        let selected = if result.is_ok() { trial } else { input };
        let mut stats = MirPeepholeStats::with_trace(trace);
        let reporting = stats::reporting_enabled(config);
        for (r, b, outcome) in sites {
            let rule = if result.is_ok() && outcome.is_ok() {
                "constant-selection-applied"
            } else {
                "constant-selection-declined"
            };
            stats.record(r, rule);
            if trace.wants(r) || reporting {
                let detail = match outcome {
                    Ok((operation, mask, [zero, nonzero], saving)) => format!(
                        "b{} mask=${mask:02x} zero=${zero:02x} nonzero=${nonzero:02x} op={operation:?} min-bytes={} min-cycles={:?} {}",
                        b.0, saving.bytes, saving.cycles, result.err().unwrap_or("accepted")),
                    Err(reason) => format!("b{} {reason:?}", b.0),
                };
                if trace.wants(r) {
                    trace.event("constant-selection-site", || serde_json::json!({
                        "routine": r.0, "block": b.0, "rule": rule, "detail": detail
                    }));
                }
                stats.record_site(r, rule, detail);
            }
        }
        stats::maybe_report_peepholes(selected.program(), &stats, config);
        Ok(selected)
    })
}

#[cfg(test)]
#[path = "constant_selection_tests.rs"]
mod tests;
