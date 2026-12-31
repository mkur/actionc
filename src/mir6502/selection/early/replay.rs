//! Replay an accepted placement. Independent validation runs after the
//! measured request. No unchecked output can leave this private harness.
use super::*;

pub(in crate::mir6502) fn placed(
    nir: &crate::nir::NirProgram,
    resume: Option<Resume>,
    config: &Mir6502Config,
    origin: u16,
    runtime: Runtime,
    trace: &Trace,
) -> std::result::Result<((Executable, bool), Option<(Resume, Arc<MirProgram>)>), Vec<MirDiagnostic>>
{
    let resume = resume.ok_or_else(|| vec![MirDiagnostic::routine("<replay>", "no checkpoint")])?;
    let (mut image, input) = bind(nir, &resume, config, origin, runtime, trace)?;
    mir::outline::Proof::placement(&mut image, Arc::clone(&input), false);
    Ok(((image, true), Some((resume, input))))
}

fn bind(
    nir: &crate::nir::NirProgram,
    resume: &Resume,
    config: &Mir6502Config,
    origin: u16,
    runtime: Runtime,
    trace: &Trace,
) -> std::result::Result<(Executable, Arc<MirProgram>), Vec<MirDiagnostic>> {
    let choice = trace
        .early(|r| r.replay.clone())
        .flatten()
        .expect("private replay");
    let reject = |reason| vec![MirDiagnostic::routine("<replay>", reason)];
    if !trace
        .early(|r| {
            r.core_plan == Some(true)
                && if r.early {
                    r.ordinary_plan.is_none()
                        && current_plan(trace, resume.core.checkpoint.resolved(), origin)
                } else {
                    r.ordinary_plan == Some(true)
                }
        })
        .unwrap_or_default()
        || trace.policy != Policy::Estimated
        || !trace.may_try(Edit::Placement)
        || !config.enable_peepholes
        || !mir::analysis::storage_ownership::local_aliases_bounded(
            &resume.core.checkpoint.input.program,
        )
    {
        return Err(reject("unavailable placement"));
    }
    let input = choice
        .apply(&resume.core.checkpoint, config, origin, runtime)
        .ok_or_else(|| reject("stale placement input"))?;
    let tx = trace.transaction.as_ref().unwrap();
    if input.routines.iter().any(|r| {
        (r.frame.parameter_homes.is_some() || r.frame.local_homes.is_some())
            && !tx.reservations.borrow().allows(r)
    }) {
        return Err(reject("invalid home reservation"));
    }
    trace.early(|r| r.binding = true);
    let child = trace.child("cross-call-homes", "procedure-binding");
    let image = preparation::place_procedures(nir, resume, &input, config, origin, runtime, &child);
    trace.early(|r| r.binding = false);
    let mut image = image?;
    mir::parameter_homes::check_replay_installation(&input, &image.program, &child)?;
    image.placement_id = Some(0);
    trace.early(|r| {
        assert!(
            r.candidate.replace(image.clone()).is_none(),
            "placement submitted twice"
        );
    });
    Ok((image, Arc::new(input)))
}

pub(super) fn check(trial: &Attempt, run: &Study, trace: &Trace) {
    assert_eq!(run.selected, Some(0), "lost placement");
    let candidate = run.candidate.as_ref().unwrap();
    let choice = &trial.choice;
    mir::parameter_homes::verify_replay(
        &trial.ordinary,
        &choice.proposal,
        candidate,
        &choice.config,
        &choice.checkpoint.input.config,
        choice.origin,
        trace,
    )
    .unwrap();
    let expected = trial.winner.as_ref().unwrap();
    assert!(expected.memory == candidate.memory);
    assert!(expected.program == candidate.program, "changed placed MIR");
    assert!(
        expected.output == candidate.output,
        "changed placement output"
    );
    assert!(expected.costs == candidate.costs, "changed routine costs");
    assert!(expected.image_len() == candidate.image_len());
    let a = expected.layout.as_ref().unwrap();
    let b = candidate.layout.as_ref().unwrap();
    assert!(
        a.storage == b.storage
            && a.blocks == b.blocks
            && a.terminators == b.terminators
            && a.occupied_end == b.occupied_end
    );
}

pub(super) fn compare(nir: &crate::nir::NirProgram, config: &Mir6502Config, origin: u16) {
    let (control, expected) = capture(nir, config, origin);
    let trial = control.winner().unwrap();
    for early in [false, true] {
        let mut study = Study {
            early,
            ..Default::default()
        };
        study.replay = Some(trial.choice.clone());
        let (actual, output, trace) =
            execute(nir, config, origin, study, Trace::disabled()).unwrap();
        assert_eq!(actual.entries, [[usize::from(!early); 3], [1; 3]]);
        assert!(control.bound_core.is_some() && control.bound_core == actual.bound_core);
        check(trial, &actual, &trace);
        assert!(control.final_program == actual.final_program);
        assert!(expected == output);
    }
}

#[atari_test::case]
fn standalone_early_placement_both_match_estimated() {
    let (n, cfg) = example();
    compare(&n, &cfg, 0x41c7);
}

#[atari_test::case]
fn standalone_early_placement_stale_choice_and_tie() {
    let (n, cfg) = example();
    let (run, _) = capture(&n, &cfg, 0x41c7);
    let trial = run.winner().unwrap();
    let c = &trial.choice;
    let valid = |cp, origin| c.apply(cp, &c.config, origin, c.runtime).is_some();
    assert!(!valid(&c.checkpoint, 0x3000));
    let mut changed = (*c.checkpoint).clone();
    changed.input.config.enable_parameter_home_selection =
        !changed.input.config.enable_parameter_home_selection;
    assert!(!valid(&changed, 0x41c7));
    let mut changed = (*c.checkpoint).clone();
    changed.input.program.routines[0]
        .frame
        .fixed_zero_page
        .push(MirFixedZpSlot(0xe4));
    assert!(!valid(&changed, 0x41c7));
    assert!(
        !trial
            .ordinary
            .executable
            .improves(&trial.ordinary.executable)
    );
}

#[atari_test::case]
fn standalone_early_placement_requires_reservations_and_both_maps() {
    let (n, cfg) = example();
    let (run, _) = capture(&n, &cfg, 0x41c7);
    let trial = run.winner().unwrap();
    let c = &trial.choice;
    let mut stale = (*c.checkpoint).clone();
    stale.input.helpers.push(MirRuntimeHelper::Mul32);
    assert!(c.apply(&stale, &cfg, c.origin, c.runtime).is_none());
    let mut trace = Trace::disabled();
    trace.policy = Policy::Estimated;
    trace.transaction = Some(Default::default());
    let new = trial.winner.as_ref().unwrap();
    assert!(
        mir::parameter_homes::check_replay_installation(&c.proposal, &new.program, &trace).is_err()
    );
    let mut old = trial.ordinary.executable.clone();
    // Ordinary register homes alone need no old numeric address. Simulate
    // removal of an inline slot, which requires its exact previous placement.
    let mut removed = (*c.proposal).clone();
    let slot = removed
        .routines
        .iter_mut()
        .flat_map(|r| &mut r.frame.params)
        .find(|s| matches!(s.base, MirStorageBase::Param(_)))
        .unwrap();
    let MirStorageBase::Param(id) = slot.base else {
        unreachable!()
    };
    slot.base = MirStorageBase::ParamAbiOnly(id);
    old.memory.protect_source_storage(None);
    assert!(
        mir::parameter_homes::verify_relocation(&old, new, &trial.ordinary.input, &removed)
            .is_err()
    );
}

#[atari_test::case]
fn standalone_early_placement_never_retries_failed_binding() {
    let (n, cfg) = example();
    let (control, _) = capture(&n, &cfg, 0x41c7);
    let choice = &control.winner().unwrap().choice;
    for point in ["reserved", "allocated", "symbolic"] {
        let session = mir::trace::Mir6502Trace::default();
        let mut trace = session.context();
        let tx = std::rc::Rc::new(transaction::Transaction::default());
        trace.transaction = Some(tx.clone());
        tx.fault.set(Some(point));
        let study = Study {
            early: true,
            replay: Some(choice.clone()),
            ..Default::default()
        };
        let errors = execute(&n, &cfg, 0x41c7, study, trace).err().unwrap();
        assert_eq!(errors[0].message, point);
        assert!(tx.fault.get().is_none());
        let run = tx.early.take().unwrap();
        assert_eq!(run.entries, [[0; 3]; 2]);
        assert!(run.candidate.is_none());
        let w = &session.manifest()["work"];
        assert_eq!(w["plan_layout_solves"], 1);
        assert_eq!(
            w["procedure_binding_trials"].as_u64().unwrap_or_default(),
            u64::from(point != "reserved")
        );
    }
}

#[atari_test::case]
fn standalone_early_placement_refuses_stale_forms_and_busy_budget() {
    let (n, cfg) = example();
    let (control, _) = capture(&n, &cfg, 0x41c7);
    let choice = &control.winner().unwrap().choice;
    for stale in [true, false] {
        let mut trace = Trace::disabled();
        trace.planned = true;
        trace.policy = Policy::Estimated;
        let tx = std::rc::Rc::new(transaction::Transaction::default());
        trace.transaction = Some(tx.clone());
        tx.early.replace(Some(Study {
            early: true,
            replay: Some(choice.clone()),
            ..Default::default()
        }));
        let core = mir::prepare_emission_core(
            mir::lower_program(&n).unwrap(),
            0x41c7,
            &cfg,
            Runtime::Standalone,
            &trace,
        )
        .unwrap();
        if stale {
            tx.plans.borrow_mut().clear();
        } else {
            trace.policy = Policy::Joint;
            assert!(tx.admit(
                Proposal::new(
                    Edit::Placement,
                    &choice.checkpoint.input.program,
                    &choice.proposal
                ),
                &trace
            ));
            trace.policy = Policy::Estimated;
            assert!(!trace.may_try(Edit::Placement));
        }
        let resume = Resume {
            core: core.core.unwrap(),
            range_source: core.range_source,
        };
        assert!(bind(&n, &resume, &cfg, 0x41c7, Runtime::Standalone, &trace).is_err());
        assert_eq!(tx.early.take().unwrap().entries, [[0; 3]; 2]);
    }
}
