//! The bounded core tail owns its callee assumptions and its rollback input.
use super::*;
use crate::mir6502::analysis::known_callees::MirCalleeContractChange;
use crate::mir6502::ir::{MirRoutine, MirStorageSlot};
use crate::mir6502::trace::Trace;

use crate::mir6502::selection::revisions::Mode;

pub(super) struct Scope {
    mode: Mode,
    published: Option<(MirProgram, MirKnownCalleeSummaries)>,
}

impl Scope {
    fn new(mode: Mode) -> Self {
        Self { mode, published: None }
    }

    pub(super) fn refresh(
        &mut self,
        program: &MirProgram,
        trace: &Trace,
        boundary: &'static str,
    ) -> Option<MirKnownCalleeSummaries> {
        if let Some((source, facts)) = &self.published {
            if source == program {
                #[cfg(test)]
                crate::mir6502::analysis::known_callees::oracle::cached(program, facts);
                return Some(facts.clone());
            }
            if !same_domain(source, program) {
                decline(
                    trace,
                    boundary,
                    MirCalleeContractChange {
                        routine: None,
                        fact: "source-domain",
                    },
                );
                return None;
            }
        }
        trace.count("core_callee_summary_builds", 1);
        let next = {
            let _phase = crate::mir6502::analysis::known_callees::census::phase(boundary);
            match (&self.published, self.mode) {
                (Some((before,old)), Mode::Incremental) => old.rewrite_after(before, program),
                (Some((before,old)), Mode::Shadow) => old.shadow_rewrite(before, program),
                _ => MirKnownCalleeSummaries::analyze_for_rewriting(program),
            }
        };
        if let Some((_, previous)) = &self.published {
            #[cfg(test)]
            crate::mir6502::analysis::known_callees::oracle::comparison(
                &self.published.as_ref().unwrap().0,previous,program,&next);
            trace.count("core_callee_contract_checks", 1);
            if let Err(change) = previous.contracts_preserved_by(program, &next) {
                trace.event("core-callee-contract-context", || serde_json::json!({
                    "routine": change.routine.and_then(|id| program.routines.iter().find(|r| r.id == id)).map(|r| &r.name),
                    "before": change.routine.and_then(|id| previous.get(id)).map(|s| format!("{s:?}")),
                    "after": change.routine.and_then(|id| next.get(id)).map(|s| format!("{s:?}")),
                }));
                decline(trace, boundary, change);
                return None;
            }
        } else {
            trace.event("core-callee-first-publication", || serde_json::json!({
                "boundary": boundary,
            }));
        }
        self.published = Some((program.clone(), next.clone()));
        Some(next)
    }
}

/// The first published program already owns the physical bindings. Keep
/// only the planning layout and the IDs whose loops relied on that layout.
pub(super) struct LeafLoops {
    layout: MaterializeLayout,
    selected: Vec<RoutineId>,
}

pub(super) fn select_leaf_loops(
    program: &mut MirProgram,
    origin: u16,
    stats: &mut MirPeepholeStats,
) -> Result<Option<LeafLoops>, Vec<MirDiagnostic>> {
    let mut layout = None;
    let mut selected = Vec::new();
    for index in 0..program.routines.len() {
        if !cfg::early_loop_register_candidate(&program.routines[index]) {
            continue;
        }
        let layout = layout.get_or_insert_with(|| {
            MaterializeLayout::new(program, origin).with_census(&stats.trace, "leaf-loops")
        });
        let routine = &mut program.routines[index];
        if select_loop_registers(routine, layout, stats, LoopRegisterPass::Early) > 0 {
            verify_cfg_after_transform(routine, "early loop register selection")?;
            selected.push(routine.id);
        }
    }
    Ok(layout.filter(|_| !selected.is_empty()).map(|layout| LeafLoops { layout, selected }))
}

impl LeafLoops {
    // Call-result reuse can prune another frame's spills. Check before
    // refreshing the scope, while the original bindings are still available.
    pub(super) fn valid_after_reuse(
        &self,
        scope: Option<&Scope>,
        program: &MirProgram,
        layout: &MaterializeLayout,
        trace: &Trace,
    ) -> bool {
        let reject = |routine, fact| {
            decline(trace, "post-call-result-zp-reuse", MirCalleeContractChange { routine, fact });
            false
        };
        if self.layout != *layout {
            return reject(None, "leaf-loop-layout");
        }
        let Some((source, _)) = scope.and_then(|s| s.published.as_ref()) else {
            return reject(None, "leaf-loop-bindings");
        };
        for &id in &self.selected {
            let previous = source.routines.iter().find(|r| r.id == id);
            let current = program.routines.iter().find(|r| r.id == id);
            if !previous.zip(current).is_some_and(|(a, b)| {
                a.frame.zero_page_allocations == b.frame.zero_page_allocations
            }) {
                return reject(Some(id), "leaf-loop-bindings");
            }
        }
        true
    }
}

fn decline(trace: &Trace, boundary: &'static str, change: MirCalleeContractChange) {
    trace.count(
        match change.fact {
            "source-domain" | "fixed-backing" | "publication-policy" => {
                "core_callee_domain_declines"
            }
            "leaf-loop-layout" => "core_callee_leaf_layout_declines",
            "leaf-loop-bindings" => "core_callee_leaf_binding_declines",
            "expanded-reads" | "unknown-reads" => "core_callee_read_declines",
            "expanded-writes" | "unknown-writes" => "core_callee_write_declines",
            _ => "core_callee_machine_declines",
        },
        1,
    );
    trace.event("core-callee-contract-declined", || {
        serde_json::json!({
            "boundary": boundary, "routine": change.routine.map(|r| r.0), "fact": change.fact,
        })
    });
}

// Logical footprint containment is meaningful only within the same source/ABI
// domain. Private coloring retains its existing proof; allocated ZP effects are
// checked again by their physical bytes. No emitted address is certified here.
fn same_domain(before: &MirProgram, after: &MirProgram) -> bool {
    if before.globals != after.globals
        || before.statics != after.statics
        || before.machine_blocks != after.machine_blocks
        || before.runtime_helpers != after.runtime_helpers
        || before.routines.len() != after.routines.len()
    {
        return false;
    }
    before.routines.iter().all(|a| {
        after
            .routines
            .iter()
            .find(|b| b.id == a.id)
            .is_some_and(|b| {
                a.abi == b.abi
                    && a.scalar_signature == b.scalar_signature
                    && a.direct_result_abi == b.direct_result_abi
                    && a.effects == b.effects
                    && a.frame.direct_parameter_abi == b.frame.direct_parameter_abi
                    && a.frame.parameter_homes == b.frame.parameter_homes
                    && a.frame.local_homes == b.frame.local_homes
                    && a.frame.parameter_handoff == b.frame.parameter_handoff
                    && a.frame.locals == b.frame.locals
                    && same_parameters(&a.frame.params, &b.frame.params)
                    && same_calls(a, b)
            })
    })
}

fn same_parameters(before: &[MirStorageSlot], after: &[MirStorageSlot]) -> bool {
    before.len() == after.len() && before.iter().zip(after).all(|(a, b)| {
        let mut normalized = b.clone();
        // The existing write-only-home elider retires an unused capture while
        // retaining its formal ABI. It cannot create or move a live parameter.
        if matches!((&a.base, &b.base), (MirStorageBase::Param(x), MirStorageBase::ParamAbiOnly(y)) if x == y) {
            normalized.base = a.base.clone();
        }
        *a == normalized
    })
}

fn same_calls(before: &MirRoutine, after: &MirRoutine) -> bool {
    let calls = |r: &MirRoutine| {
        r.blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter_map(|op| match op {
                MirOp::Call {
                    target,
                    abi,
                    effects,
                    ..
                } => Some((target.clone(), abi.clone(), effects.clone())),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let a = calls(before);
    let mut b = calls(after);
    for call in a {
        let Some(i) = b.iter().position(|c| *c == call) else {
            return false;
        };
        b.swap_remove(i);
    }
    b.is_empty()
}

pub(super) fn run(
    program: &mut MirProgram,
    config: &Mir6502Config,
    origin: u16,
    stats: &mut MirPeepholeStats,
    homes: &mut BTreeMap<RoutineId, HomeFateTracker>,
    trace: &Trace,
    mode: Mode,
    source_zero_page: &[MirFixedZpSlot],
    reservations: &super::SpillReservations,
) -> Result<(), Vec<MirDiagnostic>> {
    run_with(program, stats, homes, trace, mode, |p, s, h, facts, t| {
        super::finish_core_callee_tail(p, config, origin, s, h, facts, source_zero_page, reservations, t)
    })
}

fn run_with(
    program: &mut MirProgram,
    stats: &mut MirPeepholeStats,
    homes: &mut BTreeMap<RoutineId, HomeFateTracker>,
    trace: &Trace,
    mode: Mode,
    mut apply: impl FnMut(
        &mut MirProgram,
        &mut MirPeepholeStats,
        &mut BTreeMap<RoutineId, HomeFateTracker>,
        Option<&mut Scope>,
        &Trace,
    ) -> Result<bool, Vec<MirDiagnostic>>,
) -> Result<(), Vec<MirDiagnostic>> {
    let baseline = program.clone();
    let old_stats = stats.clone();
    let old_homes = homes.clone();
    let checked = trace.child("core-callee-scope", "checked");
    checked.snapshot("attempt-input", program);
    stats.trace = checked.clone();
    let mut scope = Scope::new(mode);
    let outcome = apply(program, stats, homes, Some(&mut scope), &checked);
    if matches!(outcome, Ok(true)) {
        stats.trace = old_stats.trace;
        checked.event(
            "core-callee-scope-selected",
            || serde_json::json!({"mode": "checked"}),
        );
        checked.finish_attempt("core-callee-scope", Some(program), "returned");
        return Ok(());
    }
    checked.event(
        "core-callee-scope-rejected",
        || serde_json::json!({"diagnostics": outcome.err().map(|d| format!("{d:?}"))}),
    );
    checked.finish_attempt("core-callee-scope", None, "rejected");
    trace.work("core_callee_scope_fallbacks");
    *program = baseline;
    *stats = old_stats;
    *homes = old_homes;
    let fallback = trace.child("core-callee-scope", "conservative");
    fallback.snapshot("attempt-input", program);
    let stats_trace = stats.trace.clone();
    stats.trace = fallback.clone();
    // Mandatory lowering still runs, but no stale external contract can remove
    // a caller operation. This is a single retry of the bounded tail only.
    let result = apply(program, stats, homes, None, &fallback);
    stats.trace = stats_trace;
    fallback.finish_attempt(
        "core-callee-scope",
        result.as_ref().ok().map(|_| &*program),
        if result.is_ok() { "returned" } else { "failed" },
    );
    result?;
    fallback.event(
        "core-callee-scope-selected",
        || serde_json::json!({"mode": "conservative"}),
    );
    Ok(())
}

#[cfg(test)]
mod tests;
