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
        .early(|r| r.core_plan == Some(true) && r.ordinary_plan == Some(true))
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
        a.blocks == b.blocks && a.terminators == b.terminators && a.occupied_end == b.occupied_end
    );
}

pub(super) fn compare(nir: &crate::nir::NirProgram, config: &Mir6502Config, origin: u16) {
    let (control, expected) = capture(nir, config, origin);
    let trial = control.winner().unwrap();
    let mut study = Study::default();
    study.replay = Some(trial.choice.clone());
    let (actual, output, trace) = execute(nir, config, origin, study, Trace::disabled()).unwrap();
    assert_eq!(actual.entries, [[1; 3]; 2]);
    check(trial, &actual, &trace);
    assert!(control.final_program == actual.final_program);
    assert!(expected == output);
}

#[test]
fn standalone_early_placement_late_matches_estimated() {
    let (n, cfg) = example();
    compare(&n, &cfg, 0x41c7);
}

#[test]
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

#[test]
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
