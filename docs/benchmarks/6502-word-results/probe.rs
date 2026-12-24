// Read-only instrumentation for a disposable copy of materialize/peepholes.rs.
// Ask the real plan builder about the removed definitions. Never apply a plan.
use crate::mir6502::analysis::posthome::PostHomeAnalysisSnapshot;
pub(in crate::mir6502) fn audit_word_results(program: &MirProgram, origin: u16) {
    use crate::mir6502::analysis::sites::MirRoutineGeneration;
    let layout = MaterializeLayout::new(program, origin);
    for r in &program.routines {
        let snapshot = PostHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()).unwrap();
        audit_results_at(
            Some(&snapshot),
            r,
            &PostHomeRewriteContext::new(&snapshot),
            &layout,
        );
    }
}

fn audit_results_at(
    snapshot: Option<&PostHomeAnalysisSnapshot<'_>>,
    r: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
) {
    for block in &r.blocks {
        for (i, w) in block.ops.windows(8).enumerate() {
            let (Some(lo), Some(hi), Some(dst), Some(end)) = (
                store_a_direct_byte(&w[0]),
                store_a_direct_byte(&w[3]),
                store_a_direct_byte(&w[5]),
                store_a_direct_byte(&w[7]),
            ) else {
                continue;
            };
            if lo == hi
                || !mem_is_private_scratch(&lo)
                || !mem_is_private_scratch(&hi)
                || load_a_direct_byte(&w[4]) != Some(lo)
                || load_a_direct_byte(&w[6]) != Some(hi)
            {
                continue;
            }
            let MirOp::Binary { op, .. } = &w[2] else {
                continue;
            };
            let phase = if let Some(snapshot) = snapshot {
                for k in [0, 3] {
                    let home = classify_op(&w[k])
                        .homes
                        .definite_writes
                        .into_iter()
                        .next()
                        .unwrap();
                    let at = |n| MirSite::Op {
                        block: block.id,
                        op_index: i + n,
                    };
                    let _ = snapshot
                        .home_definitions()
                        .definition_dead_after_observed(home, at(k), at(7), |reader| {
                            eprintln!("reader\t{}\t{}\t{i}\t{k}\t{reader:?}", r.id.0, block.id.0)
                        })
                        .unwrap();
                }
                "materialized"
            } else {
                "staged"
            };
            let replacement = vec![w[5].clone(), w[1].clone(), w[2].clone(), w[7].clone()];
            let plan = structural_plan(
                r,
                context,
                block.id,
                i..i + 8,
                replacement,
                MirExitStateChange::default(),
                "word-result-survey",
                0,
            );
            let ordinary = layout.mem_allows_word_lane_store_reordering(&dst)
                && layout.mem_allows_word_lane_store_reordering(&end);
            let pair = end == offset_mem(&dst, 1);
            let old = i >= 2
                && staged_word_store_forward_shape_at(&block.ops, i - 2, r.id, layout).is_some();
            eprintln!(
                "audit\t{phase}\t{}\t{}\t{}\t{i}\t{op:?}\t{dst:?}\t{pair}\t{ordinary}\t{old}\t{}",
                r.id.0,
                r.name,
                block.id.0,
                plan.is_some()
            );
        }
    }
}
