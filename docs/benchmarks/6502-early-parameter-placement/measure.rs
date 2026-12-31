//! Only compiled into the isolated test executable produced by build.py.
mod allocator;
use super::*;
use crate::compiler::{CompileMode, CompileOptions, OptimizationGoal, compile_file};
use std::{cell::RefCell, rc::Rc, time::Instant};

type Counts = Rc<RefCell<BTreeMap<&'static str, usize>>>;
thread_local! {
    static INPUT: RefCell<Option<(Study, bool)>> = const { RefCell::new(None) };
    static OUTPUT: RefCell<Option<(Study,Trace,Counts)>> = const { RefCell::new(None) };
    static START: RefCell<Option<Stamp>> = const { RefCell::new(None) };
    static END: RefCell<Option<Stamp>> = const { RefCell::new(None) };
}

pub(in crate::mir6502) fn request(
    nir: &crate::nir::NirProgram,
    origin: u16,
    cfg: &Mir6502Config,
    runtime: Runtime,
    trace: &Trace,
) -> std::result::Result<crate::codegen::CodegenOutput, Vec<MirDiagnostic>> {
    let Some((study, work)) = INPUT.take() else {
        return mir::generate_request(nir, origin, cfg, runtime, &trace.output_request(runtime));
    };
    assert_eq!(runtime, Runtime::Standalone);
    let counts = Counts::default();
    let mut trace = if work {
        Trace::with_counts(counts.clone())
    } else {
        Trace::disabled()
    };
    trace = trace.output_request(runtime);
    assert_eq!(trace.policy, Policy::Estimated);
    trace.transaction.as_ref().unwrap().census.1.set(work);
    let (observed, out, trace) = execute(nir, cfg, origin, study, trace)?;
    assert!(OUTPUT.replace(Some((observed, trace, counts))).is_none());
    Ok(out)
}

// POSIX process CPU time in microseconds on the study host.
unsafe extern "C" {
    fn clock() -> std::os::raw::c_long;
}
struct Stamp(Instant, i64);
impl Stamp {
    fn now() -> Self {
        let ticks = unsafe { clock() };
        assert!(ticks >= 0);
        Self(Instant::now(), ticks)
    }
    fn since(&self, first: &Self) -> [u64; 2] {
        [
            self.0.duration_since(first.0).as_micros() as u64,
            (self.1 - first.1) as u64,
        ]
    }
}
pub(in crate::mir6502) fn start() {
    assert!(START.replace(Some(Stamp::now())).is_none());
}
pub(in crate::mir6502) fn stop() {
    assert!(END.replace(Some(Stamp::now())).is_none());
}

#[test]
#[ignore = "isolated standalone release benchmark"]
fn standalone_early_placement_measure() {
    assert!(!cfg!(debug_assertions));
    let mode = std::env::var("PLACEMENT_MODE").unwrap();
    let timed = mode == "time";
    let work = mode == "work";
    assert!(timed || work || mode == "alloc");
    assert_eq!(mode == "alloc", allocator::ENABLED);
    for (name, file, origin) in [
        ("tn-standalone", "samples/tn/modern/TN.ACT", 0x2c00),
        ("robot-full", "samples/mr-robot/main.act", 0x3000),
    ] {
        let mut options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(Runtime::Standalone)
            .with_optimization_goal(OptimizationGoal::Balanced)
            .with_origin(origin);
        if name == "robot-full" {
            for path in [
                "build/mr-robot/original",
                "samples/mr-robot/atari",
                "build/mr-robot/graphics",
            ] {
                options = options.with_module_path(path);
            }
        }
        let root =
            std::path::PathBuf::from(std::env::var_os("ACTIONC_PROCEDURE_CAPTURES").unwrap());
        let xex = std::fs::read(root.join("Forecast/O2").join(name).join("xex")).unwrap();
        for batch in 0..if timed { 2 } else { 1 } {
            INPUT.replace(Some((Study::default(), false)));
            let begin = Stamp::now();
            let reference = compile_file(file, &options).unwrap();
            let capture = Stamp::now().since(&begin);
            let (control, _, _) = OUTPUT.take().unwrap();
            let trial = control.winner().unwrap();
            assert!(reference.object_bytes() == xex);
            assert_eq!(
                trial.ordinary.executable.image_len(),
                if name == "robot-full" { 26149 } else { 9750 }
            );
            let listing = reference.source_listing();
            let hash = mir::trace::identity_bytes(&xex);
            START.take();
            END.take();
            for round in if timed { 0..4 } else { 1..2 } {
                let mut arms = vec!["estimated", "late", "early"];
                if timed && round > 0 {
                    arms.push("repeat");
                }
                if (batch + round) % 2 == 1 {
                    arms.reverse();
                }
                for arm in arms {
                    let early = arm == "early";
                    let study = Study {
                        early,
                        measured: true,
                        replay: (arm != "estimated").then(|| trial.choice.clone()),
                        ..Default::default()
                    };
                    INPUT.replace(Some((study, work)));
                    allocator::reset();
                    let begin = Stamp::now();
                    let artifact = compile_file(file, &options).unwrap();
                    let whole = Stamp::now().since(&begin);
                    let allocation = allocator::read();
                    let interval = END.take().unwrap().since(&START.take().unwrap());
                    let (run, trace, counts) = OUTPUT.take().unwrap();
                    let counters = counts.take();
                    assert_eq!(run.entries, [[usize::from(!early); 3], [1; 3]]);
                    let verify = Stamp::now();
                    replay::check(trial, &run, &trace);
                    assert!(artifact == reference);
                    assert!(artifact.source_listing() == listing);
                    let check = Stamp::now().since(&verify);
                    if round > 0 {
                        let row = serde_json::json!({"name":name,"batch":batch,"round":round,"arm":arm,"hash":hash,
                            "whole":whole,"interval":interval,"check":check,"capture":capture,"alloc":allocation,
                            "work":counters,"entries":run.entries});
                        eprintln!("PLACEMENT {row}");
                    }
                }
            }
        }
    }
}
