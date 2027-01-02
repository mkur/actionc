//! Admission and physical replay with independent whole-program preparation
//! and link. Never run these extra comparisons in the timed harness.
use super::super::fixed::workload::ReplayInputs;
use super::*;
use mir::trace::{Mir6502Trace, TraceOptions};

fn audit(name: &str, nir: &crate::nir::NirProgram, cfg: &Mir6502Config, origin: u16) {
    let run = |choice: Option<Arc<Choice>>,
               early,
               inputs: ReplayInputs,
               fresh: bool,
               limit: Option<usize>| {
        let session = limit.map(|max_bytes| {
            Mir6502Trace::new(TraceOptions {
                max_bytes,
                ..Default::default()
            })
        });
        let mut trace = session
            .as_ref()
            .map_or_else(Trace::disabled, Mir6502Trace::context);
        let mut tx = transaction::Transaction::default();
        if fresh {
            tx.persistence = persistent::Reuse::OFF;
            tx.revisions.mode = revisions::Mode::Fresh;
        }
        tx.replay.replace(Some(inputs));
        trace.transaction = Some(std::rc::Rc::new(tx));
        let study = Study {
            early,
            replay: choice,
            ..Default::default()
        };
        let (run, out, trace) = execute(nir, cfg, origin, study, trace).unwrap();
        let queue = trace.transaction.as_ref().unwrap().replay.take().unwrap();
        if fresh {
            assert_eq!(queue.len(), 0);
        }
        let out = if let Some(session) = session {
            let result = Ok(out);
            session.finish(&result);
            assert_eq!(
                session.manifest()["status"],
                if limit == Some(0) {
                    "truncated"
                } else {
                    "complete"
                }
            );
            result.unwrap()
        } else {
            out
        };
        assert_eq!(run.entries, [[usize::from(!early); 3], [1; 3]]);
        assert_eq!(run.selected, Some(0));
        (run, out, trace, queue)
    };
    let (control, expected, _, mut common) = run(None, false, Default::default(), false, None);
    let trial = control.winner().unwrap();
    let bytes = crate::codegen::format_load_file(&expected);
    let hash = mir::trace::identity_bytes(&bytes);
    if name != "example" {
        let dir = std::path::PathBuf::from(std::env::var_os("ACTIONC_PROCEDURE_CAPTURES").unwrap())
            .join("Forecast/O2")
            .join(name);
        assert!(bytes == std::fs::read(dir.join("xex")).unwrap());
        assert_eq!(
            (trial.ordinary.executable.image_len(), bytes.len()),
            match name {
                "tn-standalone" => (9750, 9193),
                "robot-full" => (26149, 25200),
                _ => unreachable!(),
            }
        );
    }
    let verify = |actual: &Study, output: &crate::codegen::CodegenOutput, trace: &Trace| {
        if actual.replay.is_some() {
            replay::check(trial, actual, trace);
        } else {
            let observed = actual.winner().unwrap();
            assert!(observed.choice.proposal == trial.choice.proposal);
            assert!(observed.ordinary.executable.program == trial.ordinary.executable.program);
        }
        assert!(control.bound_core.is_some() && control.bound_core == actual.bound_core);
        assert!(control.final_program == actual.final_program);
        assert!(
            expected == *output,
            "changed bytes, proofs, addresses or source map"
        );
    };
    for (arm, fixed, early) in [
        ("late", true, false),
        ("early", true, true),
        ("estimated", false, false),
    ] {
        let choice = || fixed.then(|| trial.choice.clone());
        let mut recorded = None;
        for limit in [None, Some(0), Some(512 << 20)] {
            if !fixed && limit.is_none() {
                continue;
            }
            let (actual, out, trace, queue) =
                run(choice(), early, Default::default(), false, limit);
            verify(&actual, &out, &trace);
            assert_eq!(control.prefix, actual.prefix);
            common.compare_placement(&queue, actual.prefix, early);
            if limit.is_none() {
                recorded = Some(queue);
            }
        }
        let inputs = recorded.unwrap_or_else(|| std::mem::take(&mut common));
        let steps = inputs.len();
        let (actual, out, trace, _) = run(choice(), early, inputs.fresh(), true, None);
        verify(&actual, &out, &trace);
        eprintln!(
            "checked {name} {arm} {:?} {steps} steps {hash}",
            actual.entries
        );
    }
}

#[atari_test::case]
fn standalone_early_placement_fresh_and_journals() {
    let (n, c) = example();
    audit("example", &n, &c, 0x41c7);
}
#[test]
#[ignore = "uses the two standalone captures"]
fn standalone_early_placement_workloads() {
    super::super::fixed::workload::applications(audit);
}
