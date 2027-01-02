//! Re-expand a closed set of routines. Reproducing the entering expansion
//! exactly protects against implicit differences in entry and layout facts.
use super::*;
use crate::mir6502::pre_emission::PreEmission;
use std::collections::BTreeSet;

impl Driver {
    pub(super) fn regional(
        &self,
        family: Family,
        source: MirProgram,
        settings: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
        trace: &Trace,
    ) -> Result {
        let owner = self.winner.as_ref().unwrap();
        let affected = trace.policy.ranked().then(|| {
            Proposal::new(
                Edit::Core(family),
                &owner.choice.as_ref().unwrap().source,
                &source,
            )
            .affected
        });
        self.patch(
            self.winner.as_ref().unwrap(),
            family,
            source,
            settings,
            origin,
            runtime,
            trace,
        )
        .ok_or_else(|| {
            trace.count("regional_core_deferrals", 1);
            if let Some(sites) = affected {
                trace.defer_group(family, owner, sites, None, None);
            }
            vec![MirDiagnostic::routine(
                "<selection>",
                "open regional dependency",
            )]
        })
    }

    pub(in crate::mir6502) fn patch(
        &self,
        winner: &PreparedProgram,
        family: Family,
        source: MirProgram,
        settings: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
        trace: &Trace,
    ) -> Option<PreparedProgram> {
        let choice = winner.choice.as_ref()?;
        let previous = &choice.source;
        if previous.globals != source.globals
            || previous.statics != source.statics
            || previous.machine_blocks != source.machine_blocks
            || previous.runtime_helpers != source.runtime_helpers
            || previous.routines.len() != source.routines.len()
            || choice.origin != origin
            || &choice.settings != settings
        {
            return None;
        }
        let mut ids = BTreeSet::new();
        for (old, new) in previous.routines.iter().zip(&source.routines) {
            if old.id != new.id {
                return None;
            }
            if old != new {
                ids.insert(new.id);
            }
        }
        let old_graph = graph::Calls::collect(previous);
        let new_graph = graph::Calls::collect(&source);
        let (output, checkpoint) = if trace.policy.procedures() {
            if ids.is_empty() {
                return None;
            }
            verify::verify_program(&source, MirPhase::PreMaterialization).ok()?;
            trace.regional_copy(&source);
            let (mut output, checkpoint) =
                materialize::revise_procedures(source.clone(), settings, origin, trace).ok()?;
            runtime::resolve_helpers(&mut output, runtime).ok()?;
            if output.runtime_helpers != winner.runtime_helpers {
                trace.count("procedure_changed_helpers", 1);
                return None;
            }
            if option_env!("ACTIONC_VERIFY_PROCEDURES") == Some("1") {
                let (mut fresh, _) = materialize::expand_region(
                    source.clone(),
                    settings,
                    origin,
                    &Trace::disabled(),
                )
                .unwrap();
                runtime::resolve_helpers(&mut fresh, runtime).unwrap();
                assert_eq!(output, fresh);
                trace.count("fixed_procedure_expansions_checked", 1);
            }
            #[cfg(test)]
            let (output, checkpoint) = if trace.fixed_expansion(family, &source, settings, origin) {
                let (mut fresh, fresh_input) = materialize::expand_region(
                    source.clone(), settings, origin, &Trace::disabled(),
                ).unwrap();
                runtime::resolve_helpers(&mut fresh, runtime).unwrap();
                assert!(output == fresh, "changed procedure expansion");
                assert!(checkpoint == fresh_input, "changed placement continuation");
                (fresh, fresh_input)
            } else {
                (output, checkpoint)
            };
            (output, checkpoint)
        } else {
            let mut visit: Vec<_> = ids.iter().copied().collect();
            while let Some(id) = visit.pop() {
                for calls in [&old_graph, &new_graph] {
                    if calls.open.contains(&id) {
                        return None;
                    }
                    for &callee in calls.callees.get(&id)? {
                        if ids.insert(callee) {
                            visit.push(callee);
                        }
                    }
                }
            }
            // Count both expansions. Rebuilding the whole program in pieces
            // would consume an additional complete evaluation.
            if ids.is_empty() || 2 * ids.len() >= previous.routines.len() {
                return None;
            }
            let expand = |input: &MirProgram| {
                let tx = trace.transaction.as_ref()?;
                for &id in &ids {
                    if !tx.work.borrow_mut().expand(id, input, trace) {
                        return None;
                    }
                }
                let part = MirProgram {
                    routines: input
                        .routines
                        .iter()
                        .filter(|r| ids.contains(&r.id))
                        .cloned()
                        .collect(),
                    globals: input.globals.clone(),
                    statics: input.statics.clone(),
                    machine_blocks: input.machine_blocks.clone(),
                    runtime_helpers: input.runtime_helpers.clone(),
                };
                trace.regional_copy(&part);
                let (mut output, checkpoint) =
                    materialize::expand_region(part, settings, origin, trace).ok()?;
                runtime::resolve_helpers(&mut output, runtime).ok()?;
                if output.routines.len() != ids.len()
                    || output.routines.iter().any(|r| !ids.contains(&r.id))
                    || !output
                        .runtime_helpers
                        .iter()
                        .all(|h| winner.runtime_helpers.contains(h))
                    || output.machine_blocks != input.machine_blocks
                {
                    return None;
                }
                Some((output, checkpoint))
            };
            let (old, old_input) = expand(previous)?;
            if !old.routines.iter().all(|r| winner.routines.contains(r)) {
                return None;
            }
            let (new, new_input) = expand(&source)?;
            if new.runtime_helpers != old.runtime_helpers {
                return None;
            }
            trace.count("regional_expanded_pairs", 1);
            trace.regional_copy(winner);
            let mut output = (**winner).clone();
            let install = |whole: &mut MirProgram, part: MirProgram| -> Option<()> {
                for r in part.routines {
                    let current = whole.routines.iter_mut().find(|other| other.id == r.id)?;
                    *current = r;
                }
                Some(())
            };
            install(&mut output, new)?;
            let checkpoint = match (winner.checkpoint(), old_input, new_input) {
                (Some(full), Some(a), Some(b))
                    if a.helpers == b.helpers
                        && a.config == b.config
                        && a.config == full.input.config
                        && a.program
                            .routines
                            .iter()
                            .all(|r| full.input.program.routines.contains(r)) =>
                {
                    trace.regional_copy(&full.input.program);
                    let mut next = full.input.clone();
                    install(&mut next.program, b.program)?;
                    verify::verify_program(&next.program, MirPhase::PreMaterialization).ok()?;
                    Some(next)
                }
                (None, _, _) => None,
                _ => return None,
            };
            (output, checkpoint)
        };
        verify::verify_program_at_origin(&output, MirPhase::PostMaterialization, origin).ok()?;
        if self
            .witnesses
            .borrow()
            .iter()
            .any(|check| !check(&source, &output))
        {
            return None;
        }
        trace.count("regional_verified_pairs", 1);
        let old = winner.entering_facts(trace, origin);
        let mode = if winner.revision(trace,origin).is_some() {
            trace.rewrite_mode()
        } else {
            revisions::Mode::Fresh
        };
        let copies = if mode == revisions::Mode::Incremental {
            trace.transaction.as_ref()?.schedule.borrow().changed_copies(&source)
        } else {
            BTreeSet::new()
        };
        let new = revisions::candidate_facts(&output, winner, &old, mode, copies);
        #[cfg(test)]
        trace.inject_failure("candidate-analysis").ok()?;
        if trace.counting() {
            let entering = super::interface::publish(winner, origin, &old, trace);
            let leaving = super::interface::publish(&output, origin, &new, trace);
            let mut reads = super::dependencies::Dependencies::from_calls(&old_graph);
            if family == Family::Inline {
                for &caller in &ids {
                    for &target in &old_graph.callees[&caller] {
                        if !new_graph.callees[&caller].contains(&target) {
                            reads.copy(caller, target);
                        }
                    }
                }
            }
            reads.changes(winner, &output, &entering, &leaving, trace);
        }
        #[cfg(test)]
        crate::mir6502::analysis::known_callees::oracle::comparison(winner, &old, &output, &new);
        old.contracts_preserved_by(&output, &new).ok()?;
        if !old.entry_inputs_preserved_by(&output, &new) {
            return None;
        }
        #[cfg(test)]
        trace.inject_failure("candidate-contracts").ok()?;
        trace.count("regional_preserved_pairs", 1);
        let t = trace.for_edit(Edit::Core(family));
        let tx = trace.transaction.as_ref()?;
        let plans = tx.plans.borrow();
        if !plans.iter().any(|p| p.input() == (&output, origin)) {
            let plan = plans
                .first()?
                .revise(&PreEmission::new(&output, origin), &t)?;
            #[cfg(test)]
            trace.inject_failure("candidate-link").ok()?;
            drop(plans);
            tx.plans.borrow_mut().push(plan);
        }
        trace.count("regional_core_measurements", 1);
        let mut prepared = PreparedProgram::new(output, checkpoint);
        prepared.identify(trace, origin);
        prepared.retain_facts(trace, origin, new);
        prepared.choice = Some(Rc::new(Choice {
            source,
            settings: settings.clone(),
            origin,
            cost: OnceCell::new(),
            report: String::new(),
        }));
        Some(prepared)
    }
}
