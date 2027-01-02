//! Private standalone experiment. Only typed placement choices can be replayed.
//! The checker retains the ordinary image separately from the replay input.
use super::{planning::Policy, *};
use crate::mir6502::{
    self as mir,
    ir::*,
    preparation::{Checkpoint, Executable, Resume, SelectedPlacement},
};
use std::{collections::BTreeMap, sync::Arc};

mod audit;
pub(in crate::mir6502) mod replay;
mod shadow;

impl Trace {
    pub(in crate::mir6502) fn fixed_placement(&self, early: bool) -> bool {
        self.early(|r| r.replay.is_some() && r.early == early)
            .unwrap_or_default()
    }

    pub(in crate::mir6502) fn early<T>(&self, f: impl FnOnce(&mut Study) -> T) -> Option<T> {
        self.transaction
            .as_ref()?
            .early
            .borrow_mut()
            .as_mut()
            .map(f)
    }
}

struct Choice {
    checkpoint: Arc<Checkpoint>,
    config: Mir6502Config,
    origin: u16,
    runtime: Runtime,
    proposal: Arc<MirProgram>,
}

impl Choice {
    // Apply just the frame choices, including the canonical removal of stores
    // to absent parameters. Any other difference must fail the equality check.
    fn apply(
        &self,
        checkpoint: &Checkpoint,
        config: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
    ) -> Option<MirProgram> {
        if self.checkpoint.as_ref() != checkpoint
            || &self.config != config
            || self.origin != origin
            || self.runtime != runtime
        {
            return None;
        }
        let mut input = checkpoint.input.program.clone();
        let by_id: BTreeMap<_, _> = self
            .proposal
            .routines
            .iter()
            .map(|r| (r.id, &r.frame))
            .collect();
        for r in &mut input.routines {
            let frame = *by_id.get(&r.id)?;
            if &r.frame == frame {
                continue;
            }
            for &slot in &frame.named_zp_reservations {
                r.frame.reserve_named_lane(slot);
            }
            if let Some(bindings) = &frame.parameter_homes {
                mir::parameter_homes::install_bindings(r, bindings.clone());
            }
            r.frame.parameter_handoff = frame.parameter_handoff.clone();
            r.frame.local_homes = frame.local_homes.clone();
            r.frame.shared_fixed_parameter_lanes = frame.shared_fixed_parameter_lanes.clone();
        }
        (input == *self.proposal).then_some(input)
    }
}

struct Attempt {
    choice: Arc<Choice>,
    ordinary: SelectedPlacement,
    winner: Option<Executable>,
}

#[derive(Default)]
pub(in crate::mir6502) struct Study {
    // Ordinary / placed, each with materialization, cleanup and finalization.
    pub entries: [[usize; 3]; 2],
    pub binding: bool,
    shadow: Option<shadow::Observation>,
    prefix: usize,
    core_plan: Option<bool>,
    pub ordinary_plan: Option<bool>,
    early: bool,
    replay: Option<Arc<Choice>>,
    pub bound_core: Option<MirProgram>,
    candidate: Option<Executable>,
    trials: Vec<Attempt>,
    pub guarded: bool,
    selected: Option<usize>,
    final_program: Option<MirProgram>,
}

pub(in crate::mir6502) fn current_plan(trace: &Trace, program: &MirProgram, origin: u16) -> bool {
    trace.transaction.as_ref().is_some_and(|tx| {
        let plans = tx.plans.borrow();
        matches!(plans.as_slice(), [p] if p.input()==(program,origin))
    })
}

impl Study {
    pub fn boundary(
        &mut self,
        trace: &Trace,
        program: &MirProgram,
        origin: u16,
        config: &Mir6502Config,
        core: Option<&preparation::SelectedCore>,
    ) {
        if let Some(tx) = &trace.transaction
            && let Some(inputs) = tx.replay.borrow().as_ref()
        {
            self.prefix = inputs.len();
        }
        self.core_plan = core
            .map(|c| c.checkpoint.resolved() == program && current_plan(trace, program, origin));
        if let Some(obs) = &mut self.shadow {
            assert!(self.replay.is_none() && self.trials.is_empty());
            obs.observe(
                core.filter(|_| self.core_plan == Some(true) && trace.may_try(Edit::Placement)),
                config,
                origin,
            );
        }
    }
    pub fn stage(
        &mut self,
        ordinary: &SelectedPlacement,
        resume: &Resume,
        proposal: &Arc<MirProgram>,
        config: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
        stage: &str,
    ) -> Option<usize> {
        if stage != "cross-call-homes" {
            return None;
        }
        assert_eq!(runtime, Runtime::Standalone);
        let id = self.trials.len();
        self.trials.push(Attempt {
            choice: Arc::new(Choice {
                checkpoint: resume.core.checkpoint.clone(),
                config: config.clone(),
                origin,
                runtime,
                proposal: proposal.clone(),
            }),
            ordinary: SelectedPlacement {
                input: ordinary.input.clone(),
                executable: ordinary.executable.clone(),
            },
            winner: None,
        });
        Some(id)
    }
    pub fn accept(&mut self, id: usize, image: &Executable) {
        assert!(self.trials[id].winner.replace(image.clone()).is_none());
    }
    pub fn finish(&mut self, image: &Executable) {
        self.selected = image.placement_id;
        self.final_program = Some(image.program.clone());
    }
    fn winner(&self) -> std::result::Result<&Attempt, &'static str> {
        match self.trials.as_slice() {
            [] if self.guarded => Err("guarded"),
            [] => Err("no proposal"),
            [trial] if trial.winner.is_none() => Err("rejected"),
            [_] if self.selected != Some(0) => Err("displaced"),
            [trial] => Ok(trial),
            _ => Err("ambiguous"),
        }
    }
}

fn capture(
    nir: &crate::nir::NirProgram,
    cfg: &Mir6502Config,
    origin: u16,
) -> (Study, crate::codegen::CodegenOutput) {
    let (run, out, _) = execute(nir, cfg, origin, Study::default(), Trace::disabled()).unwrap();
    (run, out)
}

fn execute(
    nir: &crate::nir::NirProgram,
    cfg: &Mir6502Config,
    origin: u16,
    study: Study,
    mut trace: Trace,
) -> std::result::Result<(Study, crate::codegen::CodegenOutput, Trace), Vec<MirDiagnostic>> {
    trace.planned = true;
    trace.policy = Policy::Estimated;
    trace.transaction.get_or_insert_with(Default::default);
    let state = &trace.transaction.as_ref().unwrap().early;
    state.replace(Some(study));
    let output = mir::generate_request(nir, origin, cfg, Runtime::Standalone, &trace)?;
    let run = state.take().unwrap();
    Ok((run, output, trace))
}

#[test]
#[ignore = "uses the two standalone captures"]
fn standalone_early_placement_capture() {
    super::fixed::workload::applications(|name, nir, config, origin| {
        let (run, output) = capture(nir, config, origin);
        let trial = run.winner().unwrap();
        let c = &trial.choice;
        assert!(
            c.apply(&c.checkpoint, &c.config, origin, c.runtime)
                .is_some(),
            "unsupported proposal {name}"
        );
        let bytes = crate::codegen::format_load_file(&output);
        let dir = std::path::PathBuf::from(std::env::var_os("ACTIONC_PROCEDURE_CAPTURES").unwrap())
            .join("Forecast/O2")
            .join(name);
        assert!(bytes == std::fs::read(dir.join("xex")).unwrap());
        eprintln!(
            "{name} {} -> {} bytes",
            trial.ordinary.executable.image_len(),
            trial.winner.as_ref().unwrap().image_len()
        );
        assert_eq!(run.entries, [[1; 3]; 2]);
        assert_eq!(run.core_plan, Some(true));
        assert_eq!(run.ordinary_plan, Some(true));
    });
}

fn example() -> (crate::nir::NirProgram, Mir6502Config) {
    let n = super::transaction_tests::source(
        "CARD FUNC Scan(BYTE POINTER p) WHILE p^ DO p==+1 OD RETURN(p)
                   CARD FUNC Hold(CARD keep) Scan(1536) RETURN(keep+1)
                   PROC Other() RETURN
                   PROC Main() Hold(1) Other() RETURN",
    );
    (
        n,
        Mir6502Config {
            enable_small_leaf_inlining: false,
            ..Mir6502Config::optimized()
        },
    )
}

#[atari_test::case]
fn standalone_early_placement_exports_only_surviving_choice() {
    let (n, cfg) = example();
    let (mut run, _) = capture(&n, &cfg, 0x41c7);
    let winner = run.winner().unwrap().winner.as_ref().unwrap().clone();
    let mut other = winner.clone();
    other.placement_id = None;
    run.finish(&other);
    assert_eq!(run.winner().err(), Some("displaced"));
    run.finish(&winner);
    assert!(run.winner().is_ok());
    run.trials[0].winner = None;
    assert_eq!(run.winner().err(), Some("rejected"));
    run.trials.extend(capture(&n, &cfg, 0x41c7).0.trials);
    assert_eq!(run.winner().err(), Some("ambiguous"));
    let empty = super::transaction_tests::source("PROC Main() RETURN");
    assert_eq!(
        capture(&empty, &cfg, 0x3000).0.winner().err(),
        Some("no proposal")
    );
}

#[atari_test::case]
fn standalone_early_placement_requires_a_current_checkpoint() {
    let (n, config) = example();
    let (run, _) = capture(&n, &config, 0x41c7);
    let cp = &run.winner().unwrap().choice.checkpoint;
    let prepared = preparation::PreparedProgram::new(cp.resolved().clone(), Some(cp.input.clone()));
    assert!(prepared.checkpoint().is_some());
    assert!(
        prepared
            .clone()
            .guard_checkpoint(true)
            .checkpoint()
            .is_none()
    );
    let mut stale = prepared;
    stale.routines.swap(0, 1);
    assert!(stale.checkpoint().is_none());
    assert!(
        preparation::PreparedProgram::new(cp.resolved().clone(), None)
            .checkpoint()
            .is_none()
    );
}

#[test]
#[ignore = "uses the two standalone captures"]
fn standalone_early_placement_dependencies() {
    super::fixed::workload::applications(|name, nir, config, origin| {
        let (control, output) = capture(nir, config, origin);
        let facts = |study: &Study| {
            let trial = study.winner().unwrap();
            mir::parameter_homes::early::dependencies(
                &trial.ordinary,
                trial.choice.checkpoint.resolved(),
                config,
                origin,
            )
        };
        let observed = facts(&control);
        let journal = mir::trace::Mir6502Trace::new(mir::trace::TraceOptions {
            max_bytes: 0,
            ..Default::default()
        });
        let (again, out, _) =
            execute(nir, config, origin, Study::default(), journal.context()).unwrap();
        let before = journal.manifest();
        assert_eq!(facts(&again), observed);
        assert!(
            out == output
                && again.winner().unwrap().choice.proposal
                    == control.winner().unwrap().choice.proposal
        );
        assert_eq!(journal.manifest(), before);
        eprintln!("dependencies {name} {observed}");
    });
}

#[atari_test::case]
fn standalone_initial_zp_one_continuation_and_clean_recovery() {
    check_recovery(false, false);
}

#[atari_test::case]
fn standalone_ordered_one_continuation_and_clean_recovery() {
    check_recovery(true, false);
}

#[atari_test::case]
fn standalone_callee_first_one_continuation_and_clean_recovery() {
    check_recovery(true, true);
}

fn check_recovery(ordered: bool, callee_first: bool) {
    let (n, cfg) = example();
    let (_, reference) = capture(&n, &cfg, 0x41c7);
    let mut failures = vec![None, Some("reserved"), Some("symbolic"), Some("late-conflict"), Some("unresolved-address")];
    if callee_first {
        failures.push(Some("allocated"));
    }
    for failure in failures {
        let session = mir::trace::Mir6502Trace::default();
        let mut trace = session.context();
        trace.initial_zp = true;
        trace.ordered = ordered;
        trace.callee_first = callee_first;
        let tx = std::rc::Rc::new(transaction::Transaction::default());
        tx.fault.set(failure);
        trace.transaction = Some(tx.clone());
        let (run, out, _) = execute(&n, &cfg, 0x41c7, Study::default(), trace).unwrap();
        let w = &session.manifest()["work"];
        assert!(tx.fault.get().is_none(), "{failure:?}");
        assert_eq!(w["zp_fallbacks"].as_u64().unwrap_or(0), u64::from(failure.is_some()), "{w}");
        assert!(run.trials.is_empty());
        if failure.is_none() {
            assert_eq!(w["zp_verified_images"], 1);
            if ordered {
                assert_eq!(run.entries, [[1; 3], [0; 3]]);
                for operation in ["zp_program_scans", "ordered_assignments", "form_selection_passes",
                    "materializations", "late_materialization_entries", "plan_layout_solves", "byte_encodings"] {
                    assert_eq!(w[operation], 1, "{operation}: {w}");
                }
                for operation in ["procedure_binding_trials", "selection_batches", "regional_expansions"] {
                    assert_eq!(w[operation].as_u64().unwrap_or_default(), 0, "{operation}");
                }
                assert!(w["ordered_bound_routines"].as_u64().unwrap_or_default() > 0);
            } else {
                assert_eq!(run.entries, [[0; 3], [1; 3]]);
                assert_eq!(w["procedure_binding_trials"], 1);
            }
        } else {
            assert!(reference == out, "{failure:?}");
        }
    }
    let empty = super::transaction_tests::source("PROC Main() RETURN");
    let mut trace = Trace::disabled();
    trace.initial_zp = true;
    trace.ordered = ordered;
    trace.callee_first = callee_first;
    let (run, _, _) = execute(&empty, &cfg, 0x3000, Study::default(), trace).unwrap();
    assert_eq!(run.entries, [[1; 3], [0; 3]]);
    assert!(run.trials.is_empty());

    // The failed speculative image must never mask the checked diagnostic.
    let errors = |initial_zp| {
        let mut trace = Trace::disabled();
        trace.initial_zp = initial_zp;
        trace.ordered = ordered;
        trace.callee_first = callee_first;
        execute(&n, &cfg, u16::MAX, Study::default(), trace).err().unwrap()
    };
    assert_eq!(errors(true), errors(false));
}

#[test]
#[ignore = "uses both standalone applications"]
fn standalone_initial_zp_full_requests() {
    super::fixed::workload::applications(|name, nir, cfg, origin| {
        let mut trace = Trace::disabled();
        trace.initial_zp = true;
        trace.planned = true;
        trace.policy = Policy::Estimated;
        trace.transaction = Some(Default::default());
        let out = mir::run_request(nir, origin, cfg, Runtime::Standalone, &trace).unwrap();
        eprintln!("{name} initial XEX {}", crate::codegen::format_load_file(&out).len());
    });
}

#[atari_test::case]
fn standalone_initial_zp_only_for_the_qualified_preset() {
    use crate::compiler::OptimizationGoal;
    use mir::parameter_homes::initial::eligible;
    let (n, custom) = example();
    let no_homes = super::transaction_tests::source("BYTE x=$E4 PROC Main() x==+1 RETURN");
    for scheduled in [false, true] {
        let mut cfg = Mir6502Config::optimized();
        assert!(eligible(&n, &cfg, scheduled));
        cfg.peephole_report = mir::MirPeepholeReportMode::PerRoutine;
        assert!(eligible(&n, &cfg, scheduled));
        assert!(!eligible(&n, &custom, scheduled));
        assert!(!eligible(&no_homes, &cfg, scheduled));
        cfg.optimization_goal = OptimizationGoal::Size;
        assert_eq!(eligible(&n, &cfg, scheduled), scheduled);
        assert!(!eligible(&no_homes, &cfg, scheduled));
        cfg.optimization_goal = OptimizationGoal::Speed;
        assert!(!eligible(&n, &cfg, scheduled));
    }
}

#[atari_test::case]
fn standalone_callee_first_helper_recovery() {
    let n = super::transaction_tests::source(
        "CARD w=$700,v=$702,out=$704,answer=$706
         CARD FUNC Hold(CARD keep) out=w*v RETURN(keep+1)
         PROC Main() answer=Hold(w) RETURN",
    );
    let cfg = Mir6502Config::optimized();
    let origin = 0xc800;
    let (_, reference) = capture(&n, &cfg, origin);
    let session = mir::trace::Mir6502Trace::default();
    let mut trace = session.context();
    trace.initial_zp = true;
    trace.ordered = true;
    trace.callee_first = true;
    let tx = std::rc::Rc::new(transaction::Transaction::default());
    tx.fault.set(Some("stale-helper"));
    trace.transaction = Some(tx.clone());
    let (run, out, _) = execute(&n, &cfg, origin, Study::default(), trace).unwrap();
    assert!(tx.fault.get().is_none());
    assert_eq!(session.manifest()["work"]["zp_fallbacks"], 1);
    assert!(run.trials.is_empty());
    assert!(out == reference);
}
