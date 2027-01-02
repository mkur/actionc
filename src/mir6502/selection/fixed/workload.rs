//! Record typed inputs outside the journal. Both invocations run admission
//! and coverage checks. In the second one replace each successful regional
//! result with the result of independent whole-program preparation or link.
//! Neither run receives any output, admission verdict or proof from the other.
use super::*;
use std::collections::VecDeque;
use std::path::Path;

#[derive(PartialEq, Eq)]
enum Step {
    Expand(Family, Mir6502Config),
    Assign(Mir6502Config, Vec<MirRuntimeHelper>),
    Link(Option<Edit>),
}

#[derive(PartialEq)]
struct Input {
    step: Step,
    origin: u16,
    program: MirProgram,
}

#[derive(Default)]
pub(in crate::mir6502) struct ReplayInputs {
    fresh: bool,
    queue: VecDeque<Input>,
}

impl Trace {
    fn replay_input(&self, step: impl FnOnce() -> Step, program: &MirProgram, origin: u16) -> bool {
        let Some(tx) = &self.transaction else {
            return false;
        };
        let mut replay = tx.replay.borrow_mut();
        let Some(r) = &mut *replay else { return false };
        if r.fresh {
            let expected = r.queue.pop_front().expect("unexpected procedure trial");
            assert_eq!(expected.origin, origin);
            assert!(
                expected.step == step(),
                "changed trial order or configuration"
            );
            assert!(
                expected.program == *program,
                "different typed input before fresh replay"
            );
        } else {
            r.queue.push_back(Input {
                step: step(),
                program: program.clone(),
                origin,
            });
        }
        r.fresh
    }

    pub(in crate::mir6502) fn fixed_expansion(
        &self,
        family: Family,
        p: &MirProgram,
        c: &Mir6502Config,
        origin: u16,
    ) -> bool {
        self.replay_input(|| Step::Expand(family, c.clone()), p, origin)
    }
    pub(in crate::mir6502) fn fixed_assignment(
        &self,
        p: &MirProgram,
        input: &preparation::CoreInput,
        origin: u16,
    ) -> bool {
        self.replay_input(
            || Step::Assign(input.config.clone(), input.helpers.clone()),
            p,
            origin,
        )
    }
    pub(in crate::mir6502) fn fixed_link(&self, p: &MirProgram, origin: u16) -> bool {
        self.replay_input(|| Step::Link(self.edit), p, origin)
    }
}

fn compare(
    input: &NirProgram,
    config: &Mir6502Config,
    origin: u16,
    policy: planning::Policy,
) -> crate::codegen::CodegenOutput {
    let run = |requests: ReplayInputs| {
        let mut trace = Trace::disabled();
        trace.planned = true;
        trace.policy = policy;
        let mut tx = super::super::transaction::Transaction::default();
        tx.revisions.mode = if requests.fresh {
            tx.persistence = super::super::persistent::Reuse::OFF;
            super::super::revisions::Mode::Fresh
        } else {
            super::super::revisions::Mode::Incremental
        };
        trace.transaction = Some(std::rc::Rc::new(tx));
        trace.transaction.as_ref().unwrap().census.1.set(true);
        let slot = &trace.transaction.as_ref().unwrap().replay;
        slot.replace(Some(requests));
        let result =
            mir::generate_request(input, origin, config, Runtime::Standalone, &trace).unwrap();
        (slot.take().unwrap(), result)
    };
    let (mut recorded, expected) = run(ReplayInputs::default());
    let mut counts = [0usize; 3];
    for input in &recorded.queue {
        counts[match input.step {
            Step::Expand(..) => 0,
            Step::Assign(..) => 1,
            Step::Link(..) => 2,
        }] += 1;
    }
    eprintln!("{policy:?} {origin:#06x} expansion, binding, link {counts:?}");
    assert!(counts.into_iter().all(|n| n > 0));
    recorded.fresh = true;
    let (unused, actual) = run(recorded);
    assert!(unused.queue.is_empty(), "lost trials");
    assert!(
        expected == actual,
        "changed final output under fresh replay"
    );
    expected
}

#[test]
#[ignore = "uses the two standalone captures and original packed graphics"]
fn standalone_fixed_workloads() {
    workloads(compare)
}

#[test]
#[ignore = "uses the two standalone captures and original packed graphics"]
fn standalone_validation_workloads() {
    workloads(compare_validation)
}

#[test]
#[ignore = "uses the two standalone captures and original packed graphics"]
fn standalone_persistent_workloads() {
    workloads(compare_persistent)
}

fn compare_validation(
    input: &NirProgram,
    config: &Mir6502Config,
    origin: u16,
    policy: planning::Policy,
) -> crate::codegen::CodegenOutput {
    compare_modes(input, config, origin, policy, false)
}

fn compare_persistent(
    input: &NirProgram,
    config: &Mir6502Config,
    origin: u16,
    policy: planning::Policy,
) -> crate::codegen::CodegenOutput {
    compare_modes(input, config, origin, policy, true)
}

fn compare_modes(
    input: &NirProgram,
    config: &Mir6502Config,
    origin: u16,
    policy: planning::Policy,
    persistent: bool,
) -> crate::codegen::CodegenOutput {
    use super::super::persistent::{Reuse, Strategy};
    use mir::late_cleanup::preservation::validation::Mode;
    let run = |reuse, mode, shared, exact, reads, max_bytes: Option<usize>| {
        let work = std::rc::Rc::default();
        let session = max_bytes.map(|max_bytes| {
            Mir6502Trace::new(mir::trace::TraceOptions {
                max_bytes,
                ..Default::default()
            })
        });
        let mut t = session.as_ref().map_or_else(
            || Trace::with_counts(std::rc::Rc::clone(&work)),
            Mir6502Trace::context,
        );
        t.planned = true;
        t.policy = policy;
        let mut tx = super::super::transaction::Transaction::default();
        tx.revisions.mode = super::super::revisions::Mode::Incremental;
        tx.persistence = Reuse::all(reuse);
        let validation = std::sync::Arc::get_mut(&mut tx.validation).unwrap();
        validation.mode = mode;
        validation.shared = shared;
        validation.exact = exact;
        validation.reads = reads;
        tx.replay.replace(Some(ReplayInputs::default()));
        tx.validation
            .fixed
            .lock()
            .unwrap()
            .replace(Default::default());
        t.transaction = Some(std::rc::Rc::new(tx));
        let out = mir::generate_request(input, origin, config, Runtime::Standalone, &t).unwrap();
        let tx = t.transaction.as_ref().unwrap();
        let counts = work.borrow();
        let manifest = session.as_ref().map(|s| s.manifest());
        let count = |k: &str| {
            manifest.as_ref().map_or_else(
                || counts.get(k).copied().unwrap_or_default(),
                |m| m["work"][k].as_u64().unwrap_or_default() as usize,
            )
        };
        let checks = count("rewrite_validation_checks");
        let hits = count("rewrite_validation_hits");
        assert_eq!(checks, hits + count("rewrite_validation_fresh"));
        eprintln!(
            "{policy:?} {origin:#06x} {mode:?} shared={shared} exact={exact} reads={reads} journal={max_bytes:?} checks={checks} hits={hits} visits={}",
            tx.census.totals().visits
        );
        if persistent {
            eprintln!(
                "{reuse:?}: retention {}/{}, rewrite {}/{}, lowering {}, blocks {} + {}",
                count("persistent_retention_hits"),
                count("persistent_retention_requests"),
                count("persistent_rewrite_hits"),
                count("persistent_rewrite_requests"),
                count("binding_covered"),
                count("binding_shared_blocks"),
                count("binding_patched_blocks")
            );
        }
        let observed = tx.validation.fixed.lock().unwrap().take().unwrap();
        (out, observed, tx.replay.take().unwrap().queue)
    };
    let reference_mode = if persistent { Mode::Reuse } else { Mode::Fresh };
    let (expected, reference, inputs) = run(
        Strategy::Off,
        reference_mode,
        persistent,
        false,
        false,
        None,
    );
    let trials: &[_] = if persistent {
        &[
            (Strategy::Shadow, Mode::Reuse, false, false, Some(0)),
            (Strategy::Reuse, Mode::Reuse, false, false, Some(512 << 20)),
            (Strategy::Reuse, Mode::Reuse, false, false, None),
        ]
    } else {
        &[
            (Strategy::Off, Mode::Shadow, true, false, Some(0)),
            (Strategy::Off, Mode::Shadow, false, true, Some(512 << 20)),
            (Strategy::Off, Mode::Reuse, true, false, None),
            (Strategy::Off, Mode::Reuse, false, true, None),
            (Strategy::Off, Mode::Reuse, false, false, Some(0)),
        ]
    };
    for &(reuse, mode, exact, reads, budget) in trials {
        let (actual, checks, steps) = run(reuse, mode, true, exact, reads, budget);
        assert!(inputs == steps, "changed proposal sequence");
        reference.compare(&checks);
        assert!(expected == actual, "changed output");
    }
    expected
}

fn workloads(
    compare: fn(
        &NirProgram,
        &Mir6502Config,
        u16,
        planning::Policy,
    ) -> crate::codegen::CodegenOutput,
) {
    let root = std::env::var_os("ACTIONC_PROCEDURE_CAPTURES")
        .expect("path to the standalone measurements");
    applications(|name, input, config, origin| {
        for (policy, label) in [
            (planning::Policy::Strict, "Strict"),
            (planning::Policy::Estimated, "Forecast"),
        ] {
            let image = compare(input, config, origin, policy);
            let dir = Path::new(&root).join(label).join("O2").join(name);
            let bytes = std::fs::read(dir.join("xex")).unwrap();
            assert!(
                bytes == crate::codegen::format_load_file(&image),
                "different XEX for {name}"
            );
        }
    });
}

pub(in crate::mir6502) fn applications(
    visit: impl FnMut(&str, &NirProgram, &Mir6502Config, u16),
) {
    application_inputs(false, visit);
}

pub(in crate::mir6502) fn application_inputs(
    practice: bool,
    mut visit: impl FnMut(&str, &NirProgram, &Mir6502Config, u16),
) {
    use crate::{
        compiler::linked,
        includes::{ModuleLoadOptions, load_compilation},
        linker, semantic,
    };
    for (name, file, origin, dirs) in [
        ("tn-standalone", "samples/tn/modern/TN.ACT", 0x2c00, &[][..]),
        (
            "robot-full",
            "samples/mr-robot/main.act",
            0x3000,
            &[
                "build/mr-robot/original",
                "samples/mr-robot/atari",
                "build/mr-robot/graphics",
            ][..],
        ),
    ].into_iter().chain(practice.then_some((
        "robot-standalone", "samples/mr-robot/main.act", 0x3000, &["samples/mr-robot/practice"][..],
    ))) {
        let loaded = load_compilation(
            Path::new(file),
            &ModuleLoadOptions {
                project_root: None,
                module_paths: dirs.iter().map(Into::into).collect(),
            },
        )
        .unwrap();
        let model = semantic::analyze_compilation_with_options(
            &loaded,
            semantic::SemanticOptions::modern(),
        )
        .unwrap();
        let sem = semantic::ir::lower_compilation(&loaded, &model);
        let (sem, mut plan) =
            linker::select_semir_with_plan(&sem, linker::SemLinkPolicy::EntryReachable).unwrap();
        let (_, input) = linked::prepare(&sem, &mut plan, true).unwrap();
        let config = Mir6502Config {
            initial_error_handler_exits: true,
            default_error_vector: false,
            integer_card_output: false,
            ..Mir6502Config::optimized()
        };
        visit(name, &input, &config, origin);
    }
}

#[atari_test::case]
fn standalone_sargs_relinks_both_entries_and_preserves_later_helpers() {
    use mir::late_cleanup::preservation::Family as Late;

    let input = super::super::transaction_tests::source(
        "CARD out=$900, src=$680
         PROC Receive(BYTE a CARD b BYTE c,d) out=b*src RETURN
         PROC Second(BYTE a CARD b BYTE c,d,e) out=b/src RETURN
         PROC Main() Receive(1,2,3,4) Second(1,2,3,4,5) RETURN",
    );
    let runtime = Runtime::Standalone;
    let config = Mir6502Config::optimized();
    let run = |requests| {
        let session = Mir6502Trace::default();
        let trace = session.context().output_request(runtime, true);
        let slot = &trace.transaction.as_ref().unwrap().replay;
        slot.replace(Some(requests));
        let image = mir::generate_request(&input, 0x41c7, &config, runtime, &trace).unwrap();
        let work = &session.manifest()["work"];
        for key in [
            "sargs_trials",
            "plan_layout_solves",
            "plan_form_passes",
            "byte_encodings",
        ] {
            assert_eq!(work[key], 1, "{key}");
        }
        assert_eq!(work["zp_fallbacks"].as_u64().unwrap_or_default(), 0);
        let bound = |name| image.map.runtime_bindings.iter().any(|b| b.helper == name);
        assert!(!bound("SArgs"));
        assert!(bound("MultI") && bound("DivU16"));
        (slot.take().unwrap(), image)
    };
    let (recorded, selected) = run(ReplayInputs::default());
    assert!(
        recorded
            .queue
            .iter()
            .any(|i| i.step == Step::Link(Some(Edit::Late(Late::SArgs))))
    );
    let (remaining, fresh) = run(recorded.fresh());
    assert!(remaining.queue.is_empty());
    assert_eq!(selected, fresh);
}

#[atari_test::case]
fn standalone_fixed_recompute_trials_without_a_journal() {
    let n = super::super::transaction_tests::source(
        "BYTE input=$0680,observed=$0690
        PROC Other() BYTE temp temp=1 temp=2 observed=temp RETURN
        BYTE FUNC Keep(BYTE first,v,last) RETURN(v)
        PROC Forward(BYTE tag) observed=Keep(0,tag,0) RETURN
        INLINE BYTE FUNC Map(BYTE value) RETURN(value+1)
        PROC Main() Other() Forward(input) observed=Map(input) RETURN",
    );
    let config = Mir6502Config {
        enable_small_leaf_inlining: true,
        enable_parameter_home_selection: true,
        enable_cross_call_home_selection: false,
        ..Mir6502Config::optimized()
    };
    compare(&n, &config, 0x3000, planning::Policy::Strict);
    compare_validation(&n, &config, 0x3000, planning::Policy::Strict);
    compare_persistent(&n, &config, 0x3000, planning::Policy::Strict);
}

#[test]
#[ignore = "compares complete inputs on the two standalone captures"]
fn standalone_persistent_home_census() {
    workloads(|input, config, origin, policy| {
        let mut t = Trace::disabled();
        t.policy = policy;
        t.planned = true;
        t.transaction = Some(Default::default());
        std::rc::Rc::get_mut(t.transaction.as_mut().unwrap())
            .unwrap()
            .persistence = super::super::persistent::Reuse::OFF;
        let (output, audit) = mir::analysis::known_callees::census::homes::observe(|| {
            mir::generate_request(input, origin, config, Runtime::Standalone, &t).unwrap()
        });
        for (group, file, line) in audit.requests {
            eprintln!("home {policy:?} {origin:#06x} {group} {file} {line}");
        }
        output
    });
}

// Compare decisions on either side of the deliberately omitted ordinary
// continuation, including the exact typed program at every winning link.
impl ReplayInputs {
    pub(in crate::mir6502) fn len(&self) -> usize {
        self.queue.len()
    }

    pub(in crate::mir6502) fn fresh(mut self) -> Self {
        self.fresh = true;
        self
    }

    pub(in crate::mir6502) fn compare_placement(&self, other: &Self, prefix: usize, early: bool) {
        let assignment = |input: &Self| {
            input
                .queue
                .iter()
                .position(|i| matches!(i.step, Step::Assign(..)))
                .expect("missing binding")
        };
        let (a, b) = (assignment(self), assignment(other));
        assert!(prefix <= a);
        assert_eq!(b, if early { prefix } else { a });
        assert!(
            self.queue.iter().take(b).eq(other.queue.iter().take(b)),
            "changed entering decisions"
        );
        assert!(
            self.queue.iter().skip(a).eq(other.queue.iter().skip(b)),
            "changed winning decisions"
        );
    }
}

fn ordered_replay(input: &NirProgram, cfg: &Mir6502Config, origin: u16, callee_first: bool) {
    use mir::late_cleanup::preservation::validation::Mode;
    let run = |mut t: Trace, requests: ReplayInputs| {
        let fresh = requests.fresh;
        t.initial_zp = true;
        t.ordered = true;
        t.callee_first = callee_first;
        t.planned = true;
        t.policy = planning::Policy::Estimated;
        let mut tx = super::super::transaction::Transaction::default();
        let validation = std::sync::Arc::get_mut(&mut tx.validation).unwrap();
        validation.mode = if fresh { Mode::Fresh } else { Mode::Reuse };
        validation.fixed.lock().unwrap().replace(Default::default());
        tx.replay.replace(Some(requests));
        t.transaction = Some(std::rc::Rc::new(tx));
        // No recovery here. A failed qualification must be visible.
        let out = mir::run_request(input, origin, cfg, Runtime::Standalone, &t).unwrap();
        let tx = t.transaction.as_ref().unwrap();
        assert!(tx.inline.borrow().is_empty() && tx.procedures.borrow().is_none());
        let validation = tx.validation.fixed.lock().unwrap().take().unwrap();
        let replay = tx.replay.take().unwrap();
        (out, validation, replay)
    };
    let (control, observations, requests) = run(Trace::disabled(), ReplayInputs::default());
    assert_eq!(requests.queue.iter().filter(|i| matches!(i.step, Step::Assign(..))).count(), 1);
    assert!(!requests.queue.iter().any(|i| matches!(i.step, Step::Expand(..))));
    for limit in [0, 512 << 20] {
        let session = Mir6502Trace::new(mir::trace::TraceOptions {
            max_bytes: limit, routines: vec!["r0".into()], ..Default::default()
        });
        let (expected, observed, recorded) = run(session.context(), ReplayInputs::default());
        observations.compare(&observed);
        assert!(requests.queue == recorded.queue);
        assert!(control == expected);
        let work = &session.manifest()["work"];
        if callee_first {
            assert_eq!(work["callee_first_visits"], work["routines_lowered"]);
            assert!(work["callee_first_visits"].as_u64().unwrap() > 0);
        }
        for key in ["form_selection_passes", "plan_layout_solves", "byte_encodings", "zp_verified_images"] {
            assert_eq!(work[key], 1, "{key}");
        }
    }
    let (actual, observed, unused) = run(Trace::disabled(), requests.fresh());
    assert!(unused.queue.is_empty());
    observations.compare(&observed);
    assert!(control == actual, "changed code, maps, relocations or listing");
}

#[atari_test::case]
fn standalone_ordered_fixed_inputs() {
    let input = super::super::transaction_tests::source(
        "BYTE input=$600,output=$601 INLINE BYTE FUNC Map(BYTE value) RETURN(value+1)
         PROC Main() output=Map(input) output=Map(output) RETURN",
    );
    ordered_replay(&input, &Mir6502Config::optimized(), 0x41c7, false);
}

#[test]
#[ignore = "uses both standalone applications and original packed graphics"]
fn standalone_ordered_fixed_workloads() {
    applications(|name, input, cfg, origin| {
        eprintln!("checking {name}");
        ordered_replay(input, cfg, origin, false);
    });
}

#[atari_test::case]
fn standalone_callee_first_fixed_inputs() {
    let input = super::super::transaction_tests::source(
        "BYTE output=$680 PROC Save(BYTE a) output=a+1 RETURN
         PROC Pass(BYTE x) Save(x) Save(x+1) RETURN PROC Main() Pass(output) RETURN",
    );
    for origin in [0x3000, 0x41c7] {
        ordered_replay(&input, &Mir6502Config::optimized(), origin, true);
    }
}

#[test]
#[ignore = "uses both standalone applications and original packed graphics"]
fn standalone_callee_first_fixed_workloads() {
    application_inputs(true, |name, input, cfg, origin| {
        eprintln!("checking {name}");
        ordered_replay(input, cfg, origin, true);
    });
}

#[atari_test::case]
fn standalone_callee_first_fixed_helper_inputs() {
    let input = super::super::transaction_tests::source(
        "CARD w=$700,v=$702,out=$704,answer=$706
         PROC Product() out=w*v RETURN
         PROC Wide(BYTE a,b,c,d,e) out=a+b+c+e RETURN
         CARD FUNC Hold(CARD keep) Wide(1,2,3,4,5) Product() RETURN(keep+1)
         PROC Main() answer=Hold(w) RETURN",
    );
    ordered_replay(&input, &Mir6502Config::optimized(), 0xc800, true);
}
