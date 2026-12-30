//! Predict once while the ordinary continuation has yet to run. The
//! prediction cannot supply any decisions to that continuation.
use super::*;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Observation {
    sealed: Option<std::result::Result<Option<MirProgram>, &'static str>>,
    micros: u128,
}

impl Observation {
    pub(super) fn observe(
        &mut self,
        core: Option<&preparation::SelectedCore>,
        cfg: &Mir6502Config,
        origin: u16,
    ) {
        let start = Instant::now();
        let decision = core
            .ok_or("no current checkpoint or allowance")
            .and_then(|c| mir::parameter_homes::early::predict(&c.checkpoint, cfg, origin));
        assert!(self.sealed.replace(decision).is_none());
        self.micros = start.elapsed().as_micros();
    }
    fn outcome(&self, run: &Study) -> &'static str {
        match (self.sealed.as_ref().unwrap(), run.winner()) {
            (Err(_), _) => "missing evidence",
            (Ok(None), Ok(_)) => "missed winner",
            (Ok(None), Err(_)) => "no opportunity",
            (Ok(Some(_)), Err(_)) => "predicted win lost",
            (Ok(Some(p)), Ok(t)) if p == t.choice.proposal.as_ref() => "identical winner",
            (Ok(Some(_)), Ok(_)) => "different proposal",
        }
    }
}

fn study() -> Study {
    Study {
        shadow: Some(Observation::default()),
        ..Default::default()
    }
}

#[test]
fn standalone_early_placement_shadow_is_independent() {
    let (n, cfg) = example();
    for journal in [false, true] {
        let run = |state| {
            let session = mir::trace::Mir6502Trace::default();
            let counts = std::rc::Rc::default();
            let trace = if journal {
                session.context()
            } else {
                Trace::with_counts(std::rc::Rc::clone(&counts))
            };
            let (run, out, _) = execute(&n, &cfg, 0x41c7, state, trace).unwrap();
            (run, out, counts.take(), session.manifest()["work"].clone())
        };
        let (ordinary, expected, work, manifest) = run(Study::default());
        let (observed, actual, after, reported) = run(study());
        assert!(expected == actual);
        assert!(ordinary.final_program == observed.final_program);
        assert_eq!(work, after);
        assert_eq!(manifest, reported);
        assert_eq!(
            observed.shadow.as_ref().unwrap().outcome(&observed),
            "identical winner"
        );
    }
    let empty = super::super::transaction_tests::source("PROC Main() RETURN");
    let (nothing, _, _) = execute(&empty, &cfg, 0x3000, study(), Trace::disabled()).unwrap();
    assert_eq!(
        nothing.shadow.as_ref().unwrap().outcome(&nothing),
        "no opportunity"
    );
}

#[test]
#[ignore = "uses the two standalone captures"]
fn standalone_early_placement_shadow_applications() {
    super::super::fixed::workload::applications(|name, nir, config, origin| {
        let (control, expected) = capture(nir, config, origin);
        let reference = control.winner().unwrap();
        let mut samples = Vec::new();
        for index in 0..=6 {
            let (run, out, _) = execute(nir, config, origin, study(), Trace::disabled()).unwrap();
            assert!(
                expected == out
                    && control.final_program == run.final_program
                    && control.bound_core == run.bound_core
            );
            let actual = run.winner().unwrap();
            assert!(actual.choice.proposal == reference.choice.proposal);
            let obs = run.shadow.as_ref().unwrap();
            let outcome = obs.outcome(&run);
            if index == 0 {
                if let Ok(Some(predicted)) = obs.sealed.as_ref().unwrap() {
                    let facts = mir::parameter_homes::early::explain(
                        &actual.choice.checkpoint,
                        config,
                        origin,
                        &actual.ordinary,
                        predicted,
                        &actual.choice.proposal,
                        actual.winner.as_ref().unwrap(),
                    );
                    eprintln!("comparison {name} {facts}");
                }
            } else {
                samples.push((outcome, obs.micros));
            }
        }
        eprintln!(
            "discovery {name} {}",
            serde_json::to_string(&samples).unwrap()
        );
    });
}
