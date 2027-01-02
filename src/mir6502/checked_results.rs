//! Price the simplified region once, before the physical aggregate ABI.
//! The existing call stays reachable on a miss, so it earns no size credit.
use super::{
    Mir6502Config, MirDiagnostic,
    goal::{Change, Timing},
    materialize::inlining::growth_budget,
    trace::Trace,
};
use crate::{
    nir::{
        NirDiagnostic, NirOp, NirPlaceKind, NirProgram,
        checked_results::{self, Expansion},
    },
    runtime::Runtime,
};
use std::collections::BTreeMap;

fn diagnostics(errors: Vec<NirDiagnostic>) -> Vec<MirDiagnostic> {
    errors
        .into_iter()
        .map(|d| MirDiagnostic {
            routine: d.routine,
            block: d.block,
            message: format!("NIR verification failed: {}", d.message),
        })
        .collect()
}

// Absolute addressing, a guarded branch, a jump back to the continuation,
// and a pair of scalar moves for the join. Give no credit for dead setup.
// The estimate is for selection only, never a proof of linked size.
fn bytes(ops: &[NirOp]) -> Option<usize> {
    let mut n = 0;
    for op in ops {
        n += match op {
            NirOp::Load { place, ty, .. } if matches!(place.kind, NirPlaceKind::Deref { .. }) => {
                7 * ty.width?.get()
            }
            NirOp::Load { ty, .. } | NirOp::Store { ty, .. } => 3 * ty.width?.get(),
            NirOp::PointerOffset { .. } => 12,
            NirOp::Compare { operand_ty, .. } => 4 * operand_ty.width?.get(),
            NirOp::Binary { ty, .. } => 7 * ty.width?.get(),
            _ => return None,
        };
    }
    Some(n as usize)
}

struct Estimate {
    growth: usize,
    hit_saving: u32,
    miss_cost: usize,
}

fn estimate(e: &Expansion) -> Option<Estimate> {
    let guard = bytes(&e.guard)?;
    let hit = bytes(&e.hit)?;
    let join = if e.value.is_some() { 6 } else { 0 };
    // Count bypassed JSR/RTS pairs and one indirect write per result byte.
    // Charge a jump and a scalar move even when the join can fall through.
    let saved = 12 * (1 + u32::from(e.helper.is_some())) + 6 * e.result_bytes;
    Some(Estimate {
        growth: guard + hit + join + 6,
        hit_saving: saved.saturating_sub(3 + join as u32),
        miss_cost: guard * 2 + 4,
    })
}

pub(super) fn select(
    nir: &NirProgram,
    config: &Mir6502Config,
    runtime: Runtime,
    trace: &Trace,
) -> Result<Option<NirProgram>, Vec<MirDiagnostic>> {
    if !config.enable_checked_results
        || runtime != Runtime::Standalone
        || !nir.routines.iter().flat_map(|r| &r.blocks).any(|b| {
            matches!(
                b.ops.iter().rev().nth(2),
                Some(NirOp::Call {
                    aggregate_result: Some(_),
                    ..
                })
            )
        })
    {
        return Ok(None);
    }
    let input = crate::backend::verify_program(nir).map_err(diagnostics)?;
    let goal = config.optimization_goal;
    let limits = growth_budget(goal, false);
    let mut callers = BTreeMap::new();
    let mut total = 0;
    checked_results::select(input, |site, candidate| {
        let cost = candidate.and_then(|e| estimate(e).ok_or("unsupported-cost"));
        let choice = cost.as_ref().map_err(|why| *why).and_then(|cost| {
            let e = candidate?;
            let n = cost.growth;
            // Each exposed call consumes one site allowance. The caller
            // and program are charged the full estimate exactly once.
            let sites = 1 + usize::from(e.helper.is_some());
            let caller = callers.entry(site.caller).or_insert(0);
            let change = Change {
                bytes: n as i64,
                before_end: None,
                after_end: None,
            };
            change.decide(
                goal,
                Timing::Faster(cost.hit_saving),
                cost.hit_saving >= 4,
                false,
            )?;
            if n > limits.site * sites || *caller + n > limits.caller || total + n > limits.program
            {
                return Err("growth-budget");
            }
            total += n;
            *caller += n;
            Ok(())
        });
        trace.event("checked-result", || {
            serde_json::json!({
                "caller":site.caller.0, "block":site.block.0, "callee":site.callee.0,
                "helper":candidate.ok().and_then(|e|e.helper.map(|h|h.0)),
                "elided_result_bytes_on_hit":candidate.ok().map(|e|e.result_bytes),
                "estimated_growth":cost.as_ref().ok().map(|e|e.growth),
                "estimated_hit_saving":cost.as_ref().ok().map(|e|e.hit_saving),
                "estimated_miss_cost":cost.as_ref().ok().map(|e|e.miss_cost),
                "decision":choice.err().unwrap_or("accepted"),
            })
        });
        choice.is_ok()
    })
    .map_err(diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        compiler::OptimizationGoal,
        lexer::tokenize,
        mir6502::trace::Mir6502Trace,
        nir,
        parser::parse,
        semantic::{SemanticOptions, analyze_with_options, ir},
    };
    fn program() -> NirProgram {
        let text = "TYPE Either=VARIANT [OK [BYTE n] FAILED [BYTE e]]
            BYTE result,input
            Either FUNC Parse(BYTE v)
              IF v=0 THEN RETURN(Either.FAILED(5)) FI
            RETURN(Either.OK(v+1))
            BYTE FUNC Read(BYTE v)
              ON BYTE(e) RETURN(e)
            RETURN(Parse(v)?)
            PROC Main() result=Read(input) RETURN";
        let ast = parse(&tokenize(text).unwrap()).unwrap();
        let model = analyze_with_options(&ast, SemanticOptions::modern()).unwrap();
        nir::optimize_program(&nir::lower_program(&ir::lower_program(&ast, &model))).unwrap()
    }
    #[atari_test::case]
    fn standalone_selects_once_for_speed_but_needs_extent_evidence_for_size() {
        let p = program();
        let rt = Runtime::Standalone;
        assert!(
            select(&p, &Mir6502Config::default(), rt, &Trace::disabled())
                .unwrap()
                .is_none()
        );
        for goal in [
            OptimizationGoal::Balanced,
            OptimizationGoal::Size,
            OptimizationGoal::Speed,
        ] {
            let config = Mir6502Config {
                optimization_goal: goal,
                ..Mir6502Config::optimized()
            };
            let session = Mir6502Trace::new(Default::default());
            let selected = select(&p, &config, rt, &session.context()).unwrap();
            let events = session.events();
            assert_eq!(
                events.iter().filter(|e| e.kind == "checked-result").count(),
                1
            );
            let decision = &events
                .iter()
                .find(|e| e.kind == "checked-result")
                .unwrap()
                .data["decision"];
            assert_eq!(
                decision,
                if goal == OptimizationGoal::Size {
                    "declined-occupied-extent"
                } else {
                    "accepted"
                }
            );
            assert_eq!(selected.is_some(), goal != OptimizationGoal::Size);
            let inspected = crate::mir6502::lower_configured(&p, &config, rt).unwrap();
            let expected = crate::mir6502::lower_program(selected.as_ref().unwrap_or(&p)).unwrap();
            assert_eq!(inspected, expected);
        }
    }
}
