//! Qualify capture-preserving comparison selection after home and branch layout.
use super::address_values::Cost;
use super::*;
use crate::mir6502::{
    preparation::PreparedProgram,
    selection::{Driver, Family, transaction::Edit},
    trace::Trace,
};
use crate::runtime::Runtime;

pub(in crate::mir6502) fn eligible(routine: &crate::mir6502::ir::MirRoutine) -> bool {
    captured_byte_compare_rank(routine) > 0
}

// Keep the original read and the existing reaching-definition, exclusive
// flow and exit-state proofs. Leave competing indirect pairs to lowering.
pub(in crate::mir6502) fn plan(p: &mut MirProgram, trace: &Trace) -> Result<usize, Vec<MirDiagnostic>> {
    let mut stats = MirPeepholeStats::with_trace(trace);
    let mut count = 0;
    for r in p.routines.iter_mut().filter(|r| eligible(r)) {
        let mut candidate = r.clone();
        if let CaptureChoice::Cost = run_analyzed_captured_byte_comparisons(&mut candidate, &mut stats)? {
            *r = candidate;
            count += 1;
        }
    }
    Ok(count)
}

fn occupied_zero_page(program: &MirProgram) -> BTreeSet<u8> {
    program
        .routines
        .iter()
        .flat_map(|routine| {
            routine
                .frame
                .fixed_zero_page
                .iter()
                .map(|slot| slot.0)
                .chain(routine.frame.zero_page_allocations.iter().flat_map(|slot| {
                    (0..slot.size).map(move |offset| slot.start.0.wrapping_add(offset))
                }))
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
    // This family preserves the capture and the exact source read. Its proof
    // uses reaching definitions, exclusive temp flow, and dead exit machine
    // state, never physical aliases or callee preservation. Changing parameter
    // placement cannot invalidate those logical obligations; core expansion
    // and machine/home checks run again from the selected input. Its former
    // cost and occupied-ZP tests are profitability policy, not safety witnesses.
    trace.run("captured_comparisons", |trace| {
        trace.snapshot("attempt-input", &original);

        let mut off = config.clone();
        off.enable_captured_byte_comparisons = false;
        let fallback = |program, report| {
            trace.run("source-materialization", |trace| driver.after(crate::mir6502::selection::Family::Captured,
                program, &off, origin, runtime, report, trace,
            ))
        };
        if !original
            .routines
            .iter()
            .any(|routine| captured_byte_compare_rank(routine) > 0)
        {
            return fallback(original, report);
        }
        let mut selected = original.clone();
        let mut stats = MirPeepholeStats::with_trace(trace);
        let mut candidates = BTreeSet::new();
        let mut competing = BTreeSet::new();
        for (before, routine) in original.routines.iter().zip(&mut selected.routines) {
            if captured_byte_compare_rank(routine) == 0 {
                continue;
            }
            match run_analyzed_captured_byte_comparisons(routine, &mut stats)? {
                CaptureChoice::None => continue,
                CaptureChoice::KeepDualIndirect => {
                    // Let normal lowering recheck the original pair in its actual frame.
                    *routine = before.clone();
                    competing.insert(routine.id);
                }
                CaptureChoice::Cost => {}
            }
            candidates.insert(routine.id);
        }
        if candidates.is_empty() {
            if report {
                maybe_report_peepholes(&original, &stats, config);
            }
            return fallback(original, report);
        }
        let participants = candidates.difference(&competing).copied().collect::<BTreeSet<_>>();
        let baseline = fallback(original.clone(), false)?;
        let (proposed,accepted) = if trace.policy.procedures() {
            ProcedureTrials {
                driver,
                baseline: &baseline,
                settings: &off,
                origin,
                runtime,
                trace,
            }
            .select(&original, &selected, participants)
        } else {
            let mut proposed = if participants.is_empty() {
                None
            } else {
                fallback(selected.clone(), false).ok()
            };
            let measure = |p: &crate::mir6502::preparation::PreparedProgram| p.measure(origin, trace);
            let old = proposed.as_ref().and_then(|_| measure(&baseline));
            let mut new = proposed.as_ref().and_then(measure);
            let mut accepted = old.as_ref().zip(new.as_ref()).map_or_else(BTreeSet::new, |(old, new)| {
                participants.iter().copied().filter(|&id| new.does_not_grow(old, id)).collect()
            });
            if !accepted.is_empty() && accepted != participants {
                crate::mir6502::late_rewrite::restore_rejected(
                    &original, &mut selected, &participants, &accepted,
                );
                proposed = fallback(selected.clone(), false).ok();
                // Restoring a routine can change branch distances and allocation elsewhere.
                new = proposed.as_ref().and_then(measure);
            }
            let final_ok = old.as_ref().zip(new.as_ref()).zip(proposed.as_ref())
                .is_some_and(|((old, new), program)| {
                    new.bytes <= old.bytes
                        && accepted.iter().all(|&id| new.does_not_grow(old, id))
                        && occupied_zero_page(program).is_subset(&occupied_zero_page(&baseline))
                });
            if !final_ok {
                accepted.clear();
            }
            (proposed,accepted)
        };
        trace.decision("captured_comparisons", candidates.iter().copied(), |id| {
            accepted.contains(&id)
        });
        if report {
            for &id in &candidates {
                stats.record_many(
                    id,
                    if accepted.contains(&id) {
                        "captured-byte-compare-applied"
                    } else if competing.contains(&id) {
                        "captured-byte-compare-declined-dual-indirect"
                    } else {
                        "captured-byte-compare-declined-final-cost"
                    },
                    stats.count_for(id, "captured-byte-compare-selected"),
                );
            }
            maybe_report_peepholes(&original, &stats, config);
            if !driver.is_bounded() && stats::reporting_enabled(config) {
                return fallback(
                    if accepted.is_empty() {
                        original
                    } else {
                        selected
                    },
                    true,
                );
            }
        }
        Ok(if accepted.is_empty() {
            baseline
        } else {
            proposed.unwrap()
        })
    })
}

// A saving in one routine cannot pay for growth in a sibling. Cost
// compares machine code and storage separately, even at equal totals.
fn check_batch_cost(
    order: &[RoutineId],
    baseline: &MirProgram,
    before: &Cost,
    candidate: &MirProgram,
    after: &Cost,
) -> Result<(), &'static str> {
    if after.bytes > before.bytes {
        return Err("capture_batch_image_growth");
    }
    if !order.iter().all(|&id| after.does_not_grow(before, id)) {
        return Err("capture_batch_routine_growth");
    }
    if !occupied_zero_page(candidate).is_subset(&occupied_zero_page(baseline)) {
        return Err("capture_batch_zero_page");
    }
    Ok(())
}

struct ProcedureTrials<'a> {
    driver: &'a Driver,
    baseline: &'a PreparedProgram,
    settings: &'a Mir6502Config,
    origin: u16,
    runtime: Runtime,
    trace: &'a Trace,
}

impl ProcedureTrials<'_> {
    fn select(
        &self,
        original: &MirProgram,
        selected: &MirProgram,
        participants: BTreeSet<RoutineId>,
    ) -> (Option<PreparedProgram>, BTreeSet<RoutineId>) {
        let trace = self.trace;
        let tx = trace.transaction.as_ref().unwrap();
        let order = tx
            .schedule
            .borrow()
            .order()
            .filter(|id| participants.contains(id))
            .collect::<Vec<_>>();
        // Discovery uses the current input after inline and scalar edits.
        // The schedule supplies only the order, never a replacement body.
        for r in &original.routines {
            if participants.contains(&r.id) && tx.schedule.borrow().captures.get(&r.id) != Some(r) {
                trace.count("procedure_capture_reanalyses", 1);
            }
        }
        // Only the qualified standalone preset carries initial_zp. Keep
        // the ordered policy available as a private release control.
        let enabled = matches!(option_env!("ACTIONC_CAPTURE_BATCH"), None | Some("1"));
        #[cfg(test)]
        let enabled = tx.capture_batch.get().unwrap_or(enabled);
        if enabled && trace.initial_zp && order.len() >= 2 && order.len() == participants.len() {
            trace.count("capture_batch_attempts", 1);
            let owner = trace.for_edit(Edit::Core(Family::Captured));
            match self.batch(selected, &order) {
                Ok(winner) => {
                    trace.count("capture_batch_wins", 1);
                    owner.retain_measurement(&winner);
                    return (Some(winner), participants);
                }
                Err(reason) => {
                    // A priced group may have left a second plan in the
                    // transaction. Discard it without refunding work or
                    // replacing the lowering cache used by the next trial.
                    trace.count("capture_batch_fallbacks", 1);
                    trace.count(reason, 1);
                    owner.retain_measurement(self.baseline);
                }
            }
        }
        self.ordered(original, selected, order)
    }

    fn batch(
        &self,
        selected: &MirProgram,
        order: &[RoutineId],
    ) -> Result<PreparedProgram, &'static str> {
        let before = self
            .baseline
            .measure(self.origin, self.trace)
            .ok_or("capture_batch_cost")?;
        let candidate = self
            .driver
            .patch(
                self.baseline,
                Family::Captured,
                selected.clone(),
                self.settings,
                self.origin,
                self.runtime,
                self.trace,
            )
            .ok_or("capture_batch_patch")?;
        let after = candidate
            .measure(self.origin, self.trace)
            .ok_or("capture_batch_cost")?;
        #[cfg(test)]
        self.trace
            .inject_failure("capture-cost")
            .map_err(|_| "capture_batch_cost")?;
        check_batch_cost(order, self.baseline, &before, &candidate, &after)?;
        for &id in order {
            self.record(id, true, Some(&before), Some(&after));
        }
        Ok(candidate)
    }

    fn record(&self, id: RoutineId, wins: bool, old: Option<&Cost>, new: Option<&Cost>) {
        self.trace.event("procedure-capture", || {
            serde_json::json!({
                "routine": id.0, "accepted": wins,
                "before": old.and_then(|c| c.routine(id)),
                "after": new.and_then(|c| c.routine(id))
            })
        });
    }

    fn ordered(
        &self,
        original: &MirProgram,
        selected: &MirProgram,
        order: Vec<RoutineId>,
    ) -> (Option<PreparedProgram>, BTreeSet<RoutineId>) {
        let trace = self.trace;
        let mut accepted = BTreeSet::new();
        let mut best = None;
        let mut source = original.clone();
        let old = self.baseline.measure(self.origin, trace);
        let mut limit = old.clone();
        let zp = occupied_zero_page(self.baseline);
        let owner = trace.for_edit(Edit::Core(Family::Captured));
        for id in order {
            let Some(i) = source.routines.iter().position(|r| r.id == id) else {
                continue;
            };
            let mut trial = source.clone();
            trial.routines[i] = selected.routines[i].clone();
            let entering = best.as_ref().unwrap_or(self.baseline);
            let candidate = self.driver.patch(
                entering,
                Family::Captured,
                trial.clone(),
                self.settings,
                self.origin,
                self.runtime,
                trace,
            );
            let new = candidate
                .as_ref()
                .and_then(|p| p.measure(self.origin, trace));
            let wins = old
                .as_ref()
                .zip(limit.as_ref())
                .zip(new.as_ref())
                .is_some_and(|((base, prior), n)| {
                    n.bytes <= prior.bytes
                        && n.does_not_grow(base, id)
                        && accepted.iter().all(|&r| n.does_not_grow(base, r))
                        && occupied_zero_page(candidate.as_ref().unwrap()).is_subset(&zp)
                });
            self.record(id, wins, old.as_ref(), new.as_ref());
            if wins {
                best = candidate;
                accepted.insert(id);
                source = trial;
                limit = new;
            }
            owner.retain_measurement(best.as_ref().unwrap_or(self.baseline));
        }
        (best, accepted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::MirPeepholeReportMode;

    fn capture_input(source: &str) -> MirProgram {
        let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        let raw = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
        let nir = crate::nir::optimize_program(&raw).unwrap();
        crate::mir6502::lower_program(&nir).unwrap()
    }

    #[test]
    fn standalone_capture_batch_rejects_growth_hidden_by_another_routine() {
        // Price real layouts. Moving one store to Second while removing
        // several from First shrinks the image but makes Second larger.
        let make = |first: &str, second: &str| {
            let input = capture_input(&format!(
                "BYTE out=$D01A
                     PROC First() out=1 {first} RETURN
                     PROC Second() out=2 {second} RETURN
                     PROC Main() First() Second() RETURN"
            ));
            Driver::new(false)
                .bounded(
                    &[],
                    None,
                    input,
                    &Mir6502Config::optimized(),
                    0x41c7,
                    Runtime::Standalone,
                    &Trace::disabled(),
                )
                .unwrap()
        };
        let original = make("out=3 out=4 out=5 out=6", "");
        let changed = make("", "out=7");
        let before = original.measure(0x41c7, &Trace::disabled()).unwrap();
        let after = changed.measure(0x41c7, &Trace::disabled()).unwrap();
        let ids = [original.routines[0].id, original.routines[1].id];
        assert!(after.bytes < before.bytes);
        assert!(after.does_not_grow(&before, ids[0]));
        assert_eq!(
            check_batch_cost(&ids, &original, &before, &changed, &after),
            Err("capture_batch_routine_growth"),
        );
        let mut extra = (*original).clone();
        extra.routines[0]
            .frame
            .fixed_zero_page
            .push(MirFixedZpSlot(0x90));
        assert_eq!(
            check_batch_cost(&ids, &original, &before, &extra, &before),
            Err("capture_batch_zero_page"),
        );
    }

    #[test]
    fn captured_compare_costs_only_participating_routines_and_distinct_layouts() {
        use crate::mir6502::trace::Trace;
        let keep = "PROC Keep(BYTE POINTER p) IF index<=p^ THEN result=17 ELSE result=29 FI RETURN";
        let pair = "BYTE FUNC Pair(BYTE POINTER p,q) IF p^>q^ THEN RETURN(17) ELSE RETURN(29) FI";
        // Two legal captures in a routine must go through full costing.
        let two = "BYTE FUNC Two(BYTE POINTER p,q) IF p^>q^ THEN RETURN(17) FI
                   IF p^<=q^ THEN RETURN(29) FI RETURN(3)";
        for (routines, sites, cores, costs) in [
            ("", 0, 1, 0),
            (pair, 1, 1, 0),
            (keep, 1, 2, 2),
            (two, 2, 2, 2),
            (format!("{keep}\n{two}").as_str(), 3, 3, 3),
            (format!("{keep}\n{pair}").as_str(), 2, 2, 2),
        ] {
            let input = capture_input(&format!(
                "MODULE\nBYTE index=$E0,result=$0680\n{routines}\nPROC Main() result=7 RETURN\n"
            ));
            assert_eq!(input.routines.iter().map(captured_byte_compare_rank).sum::<usize>(), sites);
            let counts = std::rc::Rc::new(std::cell::RefCell::new(BTreeMap::new()));
            let selected = materialize_costed_traced(&crate::mir6502::selection::Driver::default(),
                input.clone(),
                &Mir6502Config::optimized(),
                0x3000,
                crate::runtime::Runtime::ActionCart,
                false,
                &Trace::with_counts(counts.clone()),
            ).unwrap();
            for reuse in [false, true] {
                let work = std::rc::Rc::new(std::cell::RefCell::new(BTreeMap::new()));
                let trace = Trace::with_counts(work.clone());
                let driver = crate::mir6502::selection::Driver::new(reuse);
                let winner = driver.bounded(&[crate::mir6502::selection::Family::Captured], None, input.clone(), &Mir6502Config::optimized(), 0x3000,
                    crate::runtime::Runtime::ActionCart, &trace).unwrap();
                assert_eq!(winner, selected);
                assert_eq!(work.borrow()["materializations"], cores);
                assert_eq!(work.borrow()["core_entry_baseline"], 1);
                assert_eq!(work.borrow().get("core_entry_restore").copied().unwrap_or(0), usize::from(cores==3));
                assert_eq!(work.borrow().get("emission_invocations").copied().unwrap_or(0), costs);
                winner.measure(0x3000, &trace).unwrap();
                let emissions=work.borrow()["emission_invocations"];
                winner.measure(0x3000, &trace).unwrap();
                assert_eq!(work.borrow()["emission_invocations"],emissions);
            }
            let counts = counts.borrow();
            assert_eq!(counts["materializations"], cores, "{routines}");
            assert_eq!(counts.get("emission_invocations").copied().unwrap_or(0), costs, "{routines}");
            let checkpoint = selected.checkpoint().unwrap();
            for before in &input.routines {
                let after = checkpoint.input.program.routines.iter().find(|r| r.id == before.id).unwrap();
                let expected = if before.name == "Keep" { 0 } else { captured_byte_compare_rank(before) };
                assert_eq!(captured_byte_compare_rank(after), expected);
            }
        }
    }

    #[test]
    fn standalone_structural_compares_preserve_dual_indirect() {
        let source = "MODULE\nBYTE index=$E0,result=$0680\n\
            PROC Keep(BYTE POINTER p)\n\
              IF index<=p^ THEN result=17 ELSE result=29 FI\nRETURN\n\
            BYTE FUNC Pair(BYTE POINTER p,q)\n\
              IF p^>q^ THEN RETURN(17) ELSE RETURN(29) FI\n\
            PROC Main()\nKeep($7000)\nresult=Pair($7000,$7100)\nRETURN\n";
        let mut p = capture_input(source);
        let before = p.routines[1].clone();
        assert_eq!(plan(&mut p, &Trace::disabled()).unwrap(), 1);
        assert_eq!(before, p.routines[1]);
        crate::mir6502::verify_program(&p, MirPhase::PreMaterialization).unwrap();
    }

    #[test]
    fn captured_compare_cost_gate_keeps_existing_dual_indirect_selection() {
        let source = "MODULE\nBYTE index=$E0,result=$0680\n\
            PROC Keep(BYTE POINTER p)\n\
              IF index<=p^ THEN result=17 ELSE result=29 FI\nRETURN\n\
            BYTE FUNC Pair(BYTE POINTER p,q)\n\
              IF p^>q^ THEN RETURN(17) ELSE RETURN(29) FI\n\
            PROC Main()\nKeep($7000)\nresult=Pair($7000,$7100)\nRETURN\n";
        let input = capture_input(source);
        assert_eq!(
            input
                .routines
                .iter()
                .map(captured_byte_compare_rank)
                .sum::<usize>(),
            2
        );
        for runtime in [
            crate::runtime::Runtime::ActionCart,
            crate::runtime::Runtime::Standalone,
        ] {
            for origin in [0x3000, 0x41C7] {
                let mut off = Mir6502Config::optimized();
                off.enable_captured_byte_comparisons = false;
                let old = crate::mir6502::materialize_program_with_origin_and_runtime(
                    input.clone(),
                    &off,
                    origin,
                    runtime,
                )
                .unwrap();
                let new = crate::mir6502::materialize_program_with_origin_and_runtime(
                    input.clone(),
                    &Mir6502Config::optimized(),
                    origin,
                    runtime,
                )
                .unwrap();
                let reported = crate::mir6502::materialize_program_with_origin_and_runtime(
                    input.clone(),
                    &Mir6502Config {
                        peephole_report: MirPeepholeReportMode::PerRoutine,
                        ..Mir6502Config::optimized()
                    },
                    origin,
                    runtime,
                )
                .unwrap();
                assert_eq!(
                    new, reported,
                    "reporting must preserve final selection and placement"
                );
                let find = |p: &MirProgram, name| {
                    p.routines.iter().find(|r| r.name == name).unwrap().clone()
                };
                assert_eq!(find(&old, "Pair"), find(&new, "Pair"));
                assert_ne!(find(&old, "Keep"), find(&new, "Keep"));
                let old_cost = address_values::Cost::measure(&old, origin).unwrap();
                let new_cost = address_values::Cost::measure(&new, origin).unwrap();
                assert!(new_cost.bytes < old_cost.bytes);
                for r in &new.routines {
                    assert!(new_cost.does_not_grow(&old_cost, r.id));
                }
                assert!(occupied_zero_page(&new).is_subset(&occupied_zero_page(&old)));
            }
        }
    }
}
