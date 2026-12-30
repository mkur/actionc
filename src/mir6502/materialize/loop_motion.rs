//! Captured-bound motion with bounded final code, home and image qualification.
use super::*;
use crate::mir6502::analysis::loop_motion::might_match;
use crate::mir6502::rewrite::motion::MirPreHomeMotionDriver;

// The motion proof includes zero-trip safety. Limit longer lifetimes to one
// invariant in a call-free routine. Its original temps and widths are reused.
pub(in crate::mir6502) fn plan(p: &mut MirProgram) -> usize {
    let mut changed = 0;
    for r in &mut p.routines {
        if !might_match(r) || r.blocks.iter().flat_map(|b| &b.ops).any(|op| {
            matches!(op, MirOp::Call { .. } | MirOp::RuntimeHelper { .. } | MirOp::MachineBlock { .. })
        }) {
            continue;
        }
        let mut candidate = r.clone();
        if matches!(MirPreHomeMotionDriver::default().run(&mut candidate), Ok(1)) {
            *r = candidate;
            changed += 1;
        }
    }
    changed
}

fn occupied_zero_page(p: &MirProgram) -> BTreeSet<u8> {
    p.routines
        .iter()
        .flat_map(|r| {
            r.frame.fixed_zero_page.iter().map(|s| s.0).chain(
                r.frame
                    .zero_page_allocations
                    .iter()
                    .flat_map(|a| (0..a.size).map(move |n| a.start.0.wrapping_add(n))),
            )
        })
        .collect()
}

#[allow(dead_code)]
pub(in crate::mir6502) fn materialize_costed(
    original: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    report: bool,
) -> Result<crate::mir6502::preparation::PreparedProgram, Vec<MirDiagnostic>> {
    materialize_costed_traced(&crate::mir6502::selection::Driver::default(), original, config, origin, runtime, report, &crate::mir6502::trace::Trace::disabled())
}

pub(in crate::mir6502) fn materialize_costed_traced(
    driver: &crate::mir6502::selection::Driver,
    original: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: crate::runtime::Runtime,
    report: bool,
    trace: &crate::mir6502::trace::Trace,
) -> Result<crate::mir6502::preparation::PreparedProgram, Vec<MirDiagnostic>> {
    let mut guarded = false;
    let result = trace.run("loop_motion", |trace| {
        trace.snapshot("attempt-input", &original);

        let mut off = config.clone();
        off.enable_captured_bound_motion = false;
        let fallback = |p, report| {
            trace.run("source-materialization", |trace| driver.after(crate::mir6502::selection::Family::Motion,
                p, &off, origin, runtime, report, trace,
            ))
        };
        if !original.routines.iter().any(might_match) {
            return fallback(original, report);
        }
        let mut selected = original.clone();
        let mut candidates = BTreeSet::new();
        for r in &mut selected.routines {
            if !might_match(r) {
                continue;
            }
            let count = MirPreHomeMotionDriver::default().run(r).map_err(|e| {
                vec![MirDiagnostic::routine(
                    &r.name,
                    format!("pre-home captured-bound motion failed: {e:?}"),
                )]
            })?;
            if count > 0 {
                candidates.insert(r.id);
            }
        }
        if candidates.is_empty() {
            return fallback(original, report);
        }
        crate::mir6502::verify::verify_program(&selected, MirPhase::PreMaterialization)?;
        let baseline = fallback(original.clone(), false)?;
        let Ok(mut proposed) = fallback(selected.clone(), false) else {
            return fallback(original, report);
        };
        let (Some(old), Some(new)) = (
            baseline.measure(origin, trace),
            proposed.measure(origin, trace),
        ) else {
            return fallback(original, report);
        };
        let mut accepted = candidates
            .iter()
            .copied()
            .filter(|&id| new.does_not_grow(&old, id))
            .collect::<BTreeSet<_>>();
        if !accepted.is_empty() && accepted != candidates {
            for r in &mut selected.routines {
                if candidates.contains(&r.id) && !accepted.contains(&r.id) {
                    *r = original
                        .routines
                        .iter()
                        .find(|old| old.id == r.id)
                        .unwrap()
                        .clone();
                }
            }
            proposed = match fallback(selected.clone(), false) {
                Ok(p) => p,
                Err(_) => return fallback(original, report),
            };
        }
        // Final image and each accepted routine must remain within the baseline's
        // code and storage budget, including any longer-lived computed bound.
        if !occupied_zero_page(&proposed).is_subset(&occupied_zero_page(&baseline))
            || proposed.measure(origin, trace).is_none_or(|cost| {
                cost.bytes > old.bytes || accepted.iter().any(|&id| !cost.does_not_grow(&old, id))
            })
        {
            accepted.clear();
        }
        guarded = !accepted.is_empty();
        if guarded && driver.is_bounded() {
            let layout = MaterializeLayout::new(&proposed, origin);
            let owners: Vec<_> = selected.routines.iter().filter(|r| accepted.contains(&r.id)).cloned().collect();
            driver.protect(move |source, image| {
                layout == MaterializeLayout::new(image, origin)
                    && owners.iter().all(|r| source.routines.contains(r))
            });
        }
        trace.decision("loop_motion", candidates.iter().copied(), |id| {
            accepted.contains(&id)
        });
        if report {
            let mut stats = MirPeepholeStats::with_trace(trace);
            for &id in &candidates {
                stats.record(
                    id,
                    if accepted.contains(&id) {
                        "captured-bound-motion-applied"
                    } else {
                        "captured-bound-motion-declined-final-cost"
                    },
                );
            }
            maybe_report_peepholes(&original, &stats, config);
        }
        if report && !driver.is_bounded() && stats::reporting_enabled(config) {
            fallback(
                if accepted.is_empty() {
                    original
                } else {
                    selected
                },
                true,
            )
        } else {
            Ok(if accepted.is_empty() {
                baseline
            } else {
                proposed
            })
        }
    });
    result.map(|p| p.guard_checkpoint(guarded))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::analysis::loop_motion::tests::{captured, program};
    #[test]
    fn standalone_structural_motion_preserves_loop_barriers() {
        let mut p = captured();
        assert_eq!(plan(&mut p), 1);
        crate::mir6502::verify_program(&p, MirPhase::PreMaterialization).unwrap();
        assert_eq!(plan(&mut p), 0);
        let mut barrier = program("PROC Touch() RETURN
            CARD FUNC Count(CARD bound) CARD ordinal LET CARD capacity=bound
            ordinal=0 WHILE ordinal<(capacity RSH 3) DO Touch() ordinal==+1 OD
            RETURN(ordinal) PROC Main() RETURN");
        let before = barrier.clone();
        assert_eq!(plan(&mut barrier), 0);
        assert_eq!(before, barrier);
    }

    #[test]
    fn costed_motion_keeps_the_final_code_and_home_budget() {
        let input = captured();
        for runtime in [
            crate::runtime::Runtime::ActionCart,
            crate::runtime::Runtime::Standalone,
        ] {
            let mut off = Mir6502Config::optimized();
            off.enable_captured_bound_motion = false;
            let on = Mir6502Config::optimized();
            let old = crate::mir6502::materialize_program_with_origin_and_runtime(
                input.clone(),
                &off,
                0x3000,
                runtime,
            )
            .unwrap();
            let new = crate::mir6502::materialize_program_with_origin_and_runtime(
                input.clone(),
                &on,
                0x3000,
                runtime,
            )
            .unwrap();
            let a = address_values::Cost::measure(&old, 0x3000).unwrap();
            let b = address_values::Cost::measure(&new, 0x3000).unwrap();
            assert!(b.bytes <= a.bytes && b.does_not_grow(&a, RoutineId(0)));
            assert_ne!(old, new, "motion should survive its cost gate");
        }
    }
    #[test]
    fn source_counterfactuals_keep_mutable_record_call_and_write_fallbacks() {
        let p = program(include_str!(
            "../../../surveys/tn/reproducers/captured-bounds.act"
        ));
        for r in &p.routines {
            let facts = crate::mir6502::analysis::loop_motion::tests::plans(r);
            if ["Count", "Snapshot", "Repeated"].contains(&r.name.as_str()) {
                assert!(!facts.is_empty(), "{}", r.name);
            } else {
                assert!(facts.is_empty(), "{}", r.name);
            }
        }
    }
}
