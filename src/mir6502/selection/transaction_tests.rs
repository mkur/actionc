use super::*;
use crate::mir6502::{
    self as mir,
    trace::{Mir6502Trace, TraceOptions},
};

pub(in crate::mir6502) fn source(text: &str) -> crate::nir::NirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    crate::nir::optimize_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap()
}

fn budget(mut trace: Trace) -> Trace {
    trace.planned = true;
    trace.transaction = Some(Default::default());
    trace
}

#[atari_test::case]
fn standalone_rotation_is_priced_only_if_the_slot_survives() {
    let nir = source(
        "BYTE ARRAY flags(8192)=$8000
         CARD first=$0600, stride=$0602, k=$E4
         PROC Main()
           k=first
           WHILE k<=8191 DO flags(k)=0 k==+stride OD
         RETURN",
    );
    let config = Mir6502Config {
        enable_late_private_store_cleanup: false,
        ..Mir6502Config::optimized()
    };
    let rt = Runtime::Standalone;
    let run = |inject| {
        let session = Mir6502Trace::default();
        let trace = budget(session.context());
        let (program, _) =
            mir::prepare_program_for_emission(&nir, 0x3000, &config, rt, &trace).unwrap();
        let control = mir::finalize_output(&nir, program, 0x3000, rt, &trace).unwrap();
        let mut selected = control.clone();
        let rotate = |input, fail| {
            mir::loop_layout::select(
                input,
                config.optimization_goal,
                &trace,
                None,
                None,
                |program, trial| {
                    let candidate = mir::finalize_output(&nir, program, 0x3000, rt, trial)?;
                    if fail {
                        Err(vec![MirDiagnostic::routine(
                            "Main",
                            "injected rejection after encoding",
                        )])
                    } else {
                        Ok(candidate)
                    }
                },
            )
        };
        if inject {
            selected = rotate(selected, true);
            assert_eq!(selected.output, control.output);
            assert_eq!(selected.trace_snapshot, control.trace_snapshot);
            assert_eq!(selected.memory, control.memory);
            assert_eq!(selected.costs, control.costs);
        } else {
            // Discovery and a local proof failure must leave the slot free.
            trace.discovered(Edit::Placement);
            trace.skipped("parameter-homes", "no-candidates");
        }
        let selected = rotate(selected, false);
        trace.select_final_artifact(selected.trace_snapshot);
        let work = &session.manifest()["work"];
        assert_eq!(work["budget_admissions"], 1);
        assert_eq!(work["byte_encodings"], 2);
        assert_eq!(work["plan_layout_solves"], 2);
        assert_eq!(work["materializations"], 1);
        assert_eq!(work["loop_layout_trials"], 1);
        assert_eq!(
            session.manifest()["final_snapshot"],
            selected.trace_snapshot.unwrap()
        );
        assert_eq!(selected.output == control.output, inject);
        (control.output, selected.output)
    };
    let (a, b) = run(false);
    let (c, d) = run(true);
    assert_eq!(a, c);
    assert_ne!(a, b);
    assert_eq!(c, d);
}

#[atari_test::case]
fn standalone_policy_does_not_depend_on_journal_or_reporting() {
    let nir = source("BYTE x,y BYTE FUNC Add(BYTE v) RETURN(v+1) PROC Main() y=Add(x) RETURN");
    for enabled in [false, true] {
        let cfg = Mir6502Config {
            enable_peepholes: enabled,
            enable_small_leaf_inlining: enabled,
            enable_cross_call_home_selection: false,
            ..Mir6502Config::optimized()
        };
        let build = |cfg, t| {
            mir::generate_request(&nir, 0x3000, cfg, Runtime::Standalone, &budget(t)).unwrap()
        };
        let output = build(&cfg, Trace::disabled());
        let mut totals = None;
        for (routines, max_bytes) in [
            (vec![], 32 << 20),
            (vec!["r0".into()], 32 << 20),
            (vec![], 0),
        ] {
            let session = Mir6502Trace::new(TraceOptions {
                routines,
                max_bytes,
                ..Default::default()
            });
            assert_eq!(output, build(&cfg, session.context()));
            let work = session.manifest()["work"].clone();
            assert!(work["inner_emission_probes"].is_null());
            assert!(work["materializations"].as_u64().unwrap() <= 2);
            if let Some(first) = totals.replace(work.clone()) {
                assert_eq!(first, work);
            }
        }
        let reporting = Mir6502Config {
            peephole_report: mir::MirPeepholeReportMode::Aggregate,
            ..cfg
        };
        assert_eq!(output, build(&reporting, Trace::disabled()));
    }
}

#[atari_test::case]
fn standalone_product_rebuild_and_resume_own_the_same_allowance() {
    let n = mir::byte_products::tests::nir("c=CARD(a)*40");
    for checkpoint in [false, true] {
        let session = Mir6502Trace::default();
        let trace = budget(session.context());
        let cfg = Mir6502Config {
            enable_peepholes: true,
            select_runtime_helpers: true,
            enable_parameter_home_selection: checkpoint,
            enable_widened_byte_products: true,
            enable_constant_byte_products: true,
            ..Default::default()
        };
        mir::generate_request(&n, 0x3000, &cfg, Runtime::Standalone, &trace).unwrap();
        let w = &session.manifest()["work"];
        let key = if checkpoint {
            "widened_byte_product_resumes"
        } else {
            "widened_byte_product_rebuilds"
        };
        assert_eq!(w[key], 1, "{w}");
        assert_eq!(w["materializations"], 2);
        assert!(w["plan_layout_solves"].as_u64().unwrap() <= 2);
        assert!(w["constant_byte_product_trials"].is_null());
        assert_eq!(w["byte_encodings"], 1);
    }
}

#[atari_test::case]
fn standalone_failed_request_has_no_selected_output() {
    let session = Mir6502Trace::default();
    let trace = budget(session.context());
    let mut n = source("BYTE n PROC Main() n=1 RETURN");
    n.target_layout.address_bits = 0;
    let result = mir::generate_request(
        &n,
        0x3000,
        &Mir6502Config::optimized(),
        Runtime::Standalone,
        &trace,
    );
    session.finish(&result);
    assert!(result.is_err());
    let report = session.manifest();
    assert!(report["final_layout"].is_null());
    assert!(report["work"]["byte_encodings"].is_null());
    assert!(
        report["work"]["materializations"]
            .as_u64()
            .unwrap_or_default()
            <= 1
    );
}

#[atari_test::case]
fn standalone_observe_keeps_selection_without_a_journal() {
    use super::planning::Policy;
    let nir = source("BYTE x,y BYTE FUNC Add(BYTE v) RETURN(v+1) PROC Main() y=Add(x) RETURN");
    let run = |mut trace: Trace, policy| {
        trace.planned = true;
        trace.policy = policy;
        mir::generate_request(&nir, 0x3000, &Mir6502Config::optimized(), Runtime::Standalone, &trace).unwrap()
    };
    let expected = run(Trace::disabled(), Policy::Established);
    let work = std::rc::Rc::new(std::cell::RefCell::new(std::collections::BTreeMap::new()));
    assert_eq!(expected, run(Trace::with_counts(work.clone()), Policy::Observe));
    assert!(work.borrow()["planning_proposals"] > 0);
    for max_bytes in [0, 32 << 20] {
        let session = Mir6502Trace::new(TraceOptions { max_bytes, ..Default::default() });
        assert_eq!(expected, run(session.context(), Policy::Observe));
        for key in ["planning_proposals","planning_summary_visits","planning_form_operations","materializations","plan_layout_solves","byte_encodings"] {
            assert_eq!(session.manifest()["work"][key], work.borrow()[key]);
        }
    }
}

#[atari_test::case]
fn standalone_reservation_survives_earlier_and_later_requests() {
    let n = source("BYTE x,y BYTE FUNC Add(BYTE v) RETURN(v+1) PROC Main() y=Add(x) RETURN");
    for homes in [true,false] {
        let session = Mir6502Trace::default();
        let mut t = budget(session.context());
        t.policy = planning::Policy::Reserve;
        let config = Mir6502Config { enable_parameter_home_selection: homes, ..Mir6502Config::optimized() };
        let output = mir::generate_request(&n, 0x3000, &config, Runtime::Standalone, &t).unwrap();
        assert!(!output.bytes.is_empty());
        let w = &session.manifest()["work"];
        assert!(w["core_entry_inline"].is_null());
        assert_eq!(w["byte_encodings"],1);
        assert!(w["plan_layout_solves"].as_u64().unwrap() <= 2);
        if !homes { assert_eq!(w["materializations"],1); }
        assert!(!t.may_try(Edit::Rotation));
        assert!(!t.may_try(Edit::Core(Family::Captured)));
    }
}

#[atari_test::case]
fn standalone_home_inventory_observes_without_installing() {
    let n=source("CARD FUNC Scan(BYTE POINTER p) WHILE p^ DO p==+1 OD RETURN(p)
                   CARD FUNC Hold(CARD keep) Scan(1536) RETURN(keep+1)
                   PROC Main() Hold(1) RETURN");
    let cfg=Mir6502Config { enable_small_leaf_inlining:false,..Mir6502Config::optimized() };
    let run=|policy| {
        let session=Mir6502Trace::default();
        let mut t=session.context();
        t.planned=true;
        t.policy=policy;
        let output=mir::generate_request(&n, 0x41c7, &cfg, Runtime::Standalone, &t).unwrap();
        (output,session.manifest()["work"].clone())
    };
    let (observed,work)=run(planning::Policy::Observe);
    assert_eq!(observed,run(planning::Policy::Established).0);
    assert!(work["planning_frame_requests"].as_u64().unwrap()>0);
    assert!(work["planning_cross_requests"].as_u64().unwrap()>0);
}

#[atari_test::case]
fn standalone_joint_placement_prices_only_the_fresh_assignment() {
    let n=source("CARD FUNC Scan(BYTE POINTER p) WHILE p^ DO p==+1 OD RETURN(p)
                   CARD FUNC Hold(CARD keep) Scan(1536) RETURN(keep+1)
                   PROC Main() Hold(1) RETURN");
    let cfg=Mir6502Config { enable_small_leaf_inlining:false,..Mir6502Config::optimized() };
    let run=|policy| {
        let session=Mir6502Trace::default();
        let mut t=budget(session.context());
        t.policy=policy;
        let output=mir::generate_request(&n, 0x41c7,&cfg,Runtime::Standalone,&t).unwrap();
        (output,session.manifest()["work"].clone())
    };
    let (_,work)=run(planning::Policy::Joint);
    assert!(work["planning_home_choices"].as_u64().unwrap()>0);
    assert_eq!(work["core_entry_placement"],1);
    assert_eq!(work["placement_relocation_replays"],1);
    assert_eq!(work["plan_layout_solves"],2);
    assert_eq!(work["byte_encodings"],1);
}

#[atari_test::case]
fn standalone_regional_forwarding_preserves_the_comparison() {
    let n = source("BYTE left=$0685,right=$0686,source=$0694
        PROC Observe(BYTE first,second) left=first right=second RETURN
        PROC Forward(BYTE tag) Observe(0,tag) RETURN
        PROC Other() left=1 RETURN
        PROC Main() Forward(source) Other() RETURN");
    for origin in [0x3000, 0x41c7] {
        let config = Mir6502Config {
            enable_small_leaf_inlining: false,
            enable_parameter_home_selection: false,
            enable_late_private_store_cleanup: false,
            enable_argument_x_forwarding: true,
            ..Mir6502Config::optimized()
        };
        let session = Mir6502Trace::default();
        let mut t = budget(session.context());
        t.policy = planning::Policy::Local;
        let (p, _) = mir::prepare_program_for_emission(&n, origin, &config, Runtime::Standalone, &t).unwrap();
        let expected = mir::finalize_output(&n, p.clone(), origin, Runtime::Standalone, &Trace::disabled()).unwrap();
        let actual = mir::finalize_output(&n, p, origin, Runtime::Standalone, &t).unwrap();
        assert_eq!(expected.output, actual.output);
        let work = &session.manifest()["work"];
        assert_eq!(work["regional_acceptances"], 1, "{work}");
        assert_eq!(work["plan_layout_solves"], 1);
        assert!(t.transaction.as_ref().unwrap().available());
    }
}

#[atari_test::case]
fn standalone_regional_capture_reproduces_the_complete_winner() {
    let n = source("MODULE BYTE index=$E0,result=$0680
       PROC Keep(BYTE POINTER p) IF index<=p^ THEN result=17 ELSE result=29 FI RETURN
       PROC Other() result=9 RETURN
       PROC Main() result=7 RETURN");
    let input = mir::lower_program(&n).unwrap();
    let cfg = Mir6502Config::optimized();
    let select = |t: &Trace| {
        Driver::new(true).bounded(&[Family::Captured], None, input.clone(), &cfg,
            0x3000, Runtime::Standalone, t).unwrap()
    };
    let session = Mir6502Trace::default();
    let mut t = budget(session.context());
    t.policy = planning::Policy::Local;
    let selected = select(&t);
    let work = &session.manifest()["work"];
    assert_eq!(work["materializations"], 1, "{work}");
    assert_eq!(work["plan_layout_solves"], 1);
    assert_eq!(work["regional_core_measurements"], 1, "{work}");
    assert_eq!(selected, select(&Trace::disabled()));
}

#[atari_test::case]
fn standalone_regional_inline_uses_the_retained_callee_and_one_layout() {
    let n = source("BYTE input=$600,output=$601
        INLINE BYTE FUNC Map(BYTE value) RETURN(value+1)
        PROC A() output=8 RETURN
        PROC B() output=9 RETURN
        PROC C() output=10 RETURN
        PROC Main() output=Map(input) RETURN");
    let cfg = Mir6502Config {
        enable_small_leaf_inlining: true,
        enable_parameter_home_selection: false,
        ..Mir6502Config::optimized()
    };
    let session = Mir6502Trace::default();
    let mut t = budget(session.context());
    t.policy = planning::Policy::Local;
    let (selected, _) = mir::prepare_program_for_emission(&n, 0x3000, &cfg,
        Runtime::Standalone, &t).unwrap();
    let work = &session.manifest()["work"];
    assert_eq!(work["regional_inline_acceptances"], 1, "{work}");
    assert_eq!(work["plan_layout_solves"], 1);
    assert_eq!(work["materializations"], 1);
    let full = mir::prepare_program_for_emission(&n, 0x3000, &cfg, Runtime::Standalone,
        &Trace::disabled()).unwrap().0;
    assert_eq!(selected, full);
}

#[atari_test::case]
fn standalone_regional_leaf_and_forwarding_share_one_build() {
    let n = source("BYTE input=$0680,observed=$0690
        PROC Other() BYTE temp temp=1 temp=2 observed=temp RETURN
        BYTE FUNC Keep(BYTE first,v,last) RETURN(v)
        PROC Forward(BYTE tag) observed=Keep(0,tag,0) RETURN
        PROC Main() Other() Forward(input) RETURN");
    let cfg = Mir6502Config {
        enable_small_leaf_inlining: false,
        enable_parameter_home_selection: true,
        enable_cross_call_home_selection: false,
        ..Mir6502Config::optimized()
    };
    for origin in [0x3000, 0x41c7] {
        let session = Mir6502Trace::default();
        let mut t = budget(session.context());
        t.policy = planning::Policy::Local;
        let got = mir::generate_request(&n, origin, &cfg, Runtime::Standalone, &t).unwrap();
        let work = &session.manifest()["work"];
        assert_eq!(work["regional_placements"], 1, "{work}");
        assert!(work["regional_acceptances"].as_u64().unwrap() >= 1);
        assert_eq!(work["materializations"], 1);
        assert_eq!(work["plan_form_passes"], 1);
        assert_eq!(work["plan_layout_solves"], 1);
        assert_eq!(work["byte_encodings"], 1);
        assert!(session.events().iter().any(|e| e.kind == "parameter-home-result" && e.data["accepted"] == true));
        let expected = mir::generate_request(&n, origin, &cfg, Runtime::Standalone, &Trace::disabled()).unwrap();
        assert_eq!(got, expected);
    }
}

#[atari_test::case]
fn standalone_ranked_placement_failure_restores_every_artifact() {
    let n=source("CARD FUNC Scan(BYTE POINTER p) WHILE p^ DO p==+1 OD RETURN(p)
                   CARD FUNC Hold(CARD keep) Scan(1536) RETURN(keep+1)
                   PROC Main() Hold(1) RETURN");
    let cfg = Mir6502Config { enable_small_leaf_inlining:false,..Mir6502Config::optimized() };
    let rt = Runtime::Standalone;
    let origin = 0x41c7;
    let ranked = |context| {
        let mut t = budget(context);
        t.policy = planning::Policy::Priority;
        t
    };
    let t = ranked(Trace::disabled());
    let (program, _) = mir::prepare_program_for_emission(&n, origin, &cfg, rt, &t).unwrap();
    let reference = mir::finalize_output(&n, program, origin, rt, &t).unwrap().output;
    for point in ["reserved","allocated","replayed","relocated"] {
        for max_bytes in [None, Some(0), Some(32 << 20)] {
            let session = Mir6502Trace::new(TraceOptions {
                max_bytes: max_bytes.unwrap_or_default(),
                ..Default::default()
            });
            let t = ranked(max_bytes.map_or_else(Trace::disabled, |_| session.context()));
            let tx = t.transaction.as_ref().unwrap();
            tx.fault.set(Some(point));
            let got = mir::generate_request(&n, origin, &cfg, rt, &t).unwrap();
            assert!(tx.fault.get().is_none(), "{point}");
            assert_eq!(got, reference, "{point}");
            assert!(!tx.available());
            if max_bytes.is_some() {
                let w = &session.manifest()["work"];
                assert_eq!(w["budget_admissions"], 1);
                assert_eq!(w["byte_encodings"], 1);
                assert_eq!(w["plan_layout_solves"], if matches!(point,"replayed"|"relocated") {2} else {1});
            }
        }
    }
}

#[atari_test::case]
fn standalone_ranked_core_uses_only_the_chosen_group() {
    for (code, group) in [
        ("BYTE index=$E0,result=$0680
          PROC Keep(BYTE POINTER p) IF index<=p^ THEN result=17 ELSE result=29 FI RETURN
          PROC Main() Keep(1536) RETURN","Core(Captured)"),
        ("BYTE input=$600,output=$601 INLINE BYTE FUNC Map(BYTE v) RETURN(v+1)
          PROC Main() output=Map(input) RETURN","Core(Inline)"),
    ] {
        let session = Mir6502Trace::default();
        let mut t = budget(session.context());
        t.policy = planning::Policy::Goal;
        let n=source(code);
        let cfg=Mir6502Config {
            enable_small_leaf_inlining:group == "Core(Inline)",
            enable_parameter_home_selection:true,
            ..Mir6502Config::optimized()
        };
        let got = mir::generate_request(&n, 0x3000, &cfg, Runtime::Standalone, &t).unwrap();
        let events = session.events();
        let selected = events.iter().find(|e| e.kind=="comparison-choice").unwrap();
        let w = &session.manifest()["work"];
        assert_eq!(selected.data["edit"], group, "{w}");
        assert_eq!(w["budget_admissions"], 1);
        assert_eq!(w["materializations"], 2, "{group} {w}");
        assert_eq!(w["plan_layout_solves"], 2);
        assert_eq!(w["byte_encodings"], 1);
        assert!(w["core_entry_placement"].is_null());
        let mut quiet = budget(Trace::disabled());
        quiet.policy = planning::Policy::Goal;
        assert_eq!(got,mir::generate_request(&n, 0x3000,&cfg,Runtime::Standalone,&quiet).unwrap());
    }
}

#[atari_test::case]
fn standalone_procedure_capture_reuses_unchanged_callee() {
    let n = source("BYTE index=$E0,result=$0680
       PROC Observe() result=9 RETURN
       PROC Keep(BYTE POINTER p) IF index<=p^ THEN Observe() ELSE result=29 FI RETURN
       PROC Main() Keep($4567) RETURN");
    let input = mir::lower_program(&n).unwrap();
    let cfg = Mir6502Config::optimized();
    let run = |t:&Trace| Driver::new(true).bounded(&[Family::Captured],None,
        input.clone(), &cfg,0x3000,Runtime::Standalone,t).unwrap();
    let session = Mir6502Trace::default();
    let mut t = budget(session.context());
    t.policy = planning::Policy::Strict;
    let selected = run(&t);
    let work = &session.manifest()["work"];
    assert_eq!(work["materializations"],1,"{work}");
    assert_eq!(work["plan_layout_solves"],1);
    assert_eq!(work["procedure_lowering_hits"],2,"{work}");
    assert_eq!(work["regional_expansions"],1);
    assert_eq!(work["regional_core_measurements"],1,"{work}");
    assert_eq!(selected,run(&Trace::disabled()));
}

#[atari_test::case]
fn standalone_procedure_inline_replays_only_the_staged_revision() {
    let n=source("BYTE input=$600,output=$601
        INLINE BYTE FUNC Map(BYTE value) RETURN(value+1)
        PROC A() output=8 RETURN PROC B() output=9 RETURN
        PROC C() output=10 RETURN PROC Main() output=Map(input) RETURN");
    let cfg=Mir6502Config { enable_small_leaf_inlining:true,
        enable_parameter_home_selection:true, ..Mir6502Config::optimized() };
    let session=Mir6502Trace::default();
    let mut t=budget(session.context());
    t.policy=planning::Policy::Strict;
    let (selected,_)=mir::prepare_program_for_emission(&n,0x3000,&cfg,Runtime::Standalone,&t).unwrap();
    assert_eq!(t.transaction.as_ref().unwrap().inline.borrow().len(),1);
    let ok=materialize::inlining::replay::validate;
    assert!(ok(&selected,0x3000,&t));
    assert!(!ok(&selected,0x3001,&t));
    let safe = materialize::inlining::replay::validate_with;
    assert!(safe(&selected, 0x3000, &t, false));
    assert!(!safe(&selected, 0x3001, &t, false));
    t.transaction.as_ref().unwrap().inline.borrow_mut()[0].invalidate_abi();
    assert!(!safe(&selected, 0x3000, &t, false));
    assert_eq!(session.manifest()["work"]["plan_layout_solves"],1);
}

#[atari_test::case]
fn standalone_procedure_register_assignment_matches_fresh() {
    let n=source("BYTE input=$0680,observed=$0690
        PROC Other() BYTE temp temp=1 temp=2 observed=temp RETURN
        BYTE FUNC Keep(BYTE first,v,last) RETURN(v)
        PROC Forward(BYTE tag) observed=Keep(0,tag,0) RETURN
        PROC Main() Other() Forward(input) RETURN");
    let cfg=Mir6502Config { enable_small_leaf_inlining:false, enable_parameter_home_selection:true,
        enable_cross_call_home_selection:false, ..Mir6502Config::optimized() };
    let session=Mir6502Trace::default();
    let mut t=budget(session.context());
    t.policy=planning::Policy::Strict;
    let run=|t:&Trace|mir::generate_request(&n,0x3000,&cfg,Runtime::Standalone,t).unwrap();
    let got=run(&t);
    let w=&session.manifest()["work"];
    assert_eq!(w["procedure_binding_trials"],1,"{w}");
    assert_eq!(w["materializations"],1);
    assert_eq!(w["plan_layout_solves"],1);
    assert_eq!(w["byte_encodings"],1);
    assert!(session.events().iter().any(|e|e.kind=="parameter-home-result" && e.data["accepted"]==true),"{w}");
    assert_eq!(got,run(&Trace::disabled()));
}

#[atari_test::case]
fn standalone_procedure_failure_restores_earlier_edits_and_budget() {
    let n=source("BYTE input=$0680,observed=$0690
        PROC Other() BYTE temp temp=1 temp=2 observed=temp RETURN
        BYTE FUNC Keep(BYTE first,v,last) RETURN(v)
        PROC Forward(BYTE tag) observed=Keep(0,tag,0) RETURN
        PROC Main() Other() Forward(input) RETURN");
    let cfg=Mir6502Config { enable_small_leaf_inlining:false, enable_parameter_home_selection:true,
        enable_cross_call_home_selection:false, ..Mir6502Config::optimized() };
    let rt=Runtime::Standalone;
    let strict=|context|{let mut t=budget(context); t.policy=planning::Policy::Strict; t};
    let t=strict(Trace::disabled());
    let (program,_)=mir::prepare_program_for_emission(&n,0x3000,&cfg,rt,&t).unwrap();
    let expected=mir::finalize_output(&n,program,0x3000,rt,&t).unwrap().output;
    for point in ["reserved","allocated","symbolic","replayed","relocated"]{
        for limit in [None,Some(0),Some(8<<20)] {
            let session=Mir6502Trace::new(TraceOptions{max_bytes:limit.unwrap_or_default(),..Default::default()});
            let t=strict(limit.map_or_else(Trace::disabled,|_|session.context()));
            let tx=t.transaction.as_ref().unwrap();
            tx.fault.set(Some(point));
            let got=mir::generate_request(&n,0x3000,&cfg,rt,&t).unwrap();
            assert!(tx.fault.get().is_none(),"{point}");
            assert_eq!(got,expected,"{point}");
            assert!(tx.available());
            if limit.is_some(){
                let work=&session.manifest()["work"];
                for k in ["materializations","plan_form_passes","plan_layout_solves","byte_encodings"]{
                    assert_eq!(work[k],1,"{point} {k}");
                }
            }
        }
    }
}

#[atari_test::case]
fn standalone_callee_failed_candidate_keeps_winner_for_next_sibling() {
    let n=source("BYTE index=$E0,result=$0680
       PROC Observe() result=9 RETURN
       PROC First(BYTE POINTER p) IF index<=p^ THEN Observe() ELSE result=29 FI RETURN
       PROC Second(BYTE POINTER p) IF index<=p^ THEN Observe() ELSE result=31 FI RETURN
       PROC Main() First($4567) Second($4568) RETURN");
    let input=mir::lower_program(&n).unwrap();
    let run=|point, mode| {
        let session=Mir6502Trace::default();
        let mut t=budget(session.context());
        t.policy=planning::Policy::Strict;
        let tx=std::rc::Rc::get_mut(t.transaction.as_mut().unwrap()).unwrap();
        tx.revisions.mode=mode;
        tx.fault.set(Some(point));
        tx.census.1.set(true);
        let _observer=mir::analysis::known_callees::census::observe(&t);
        let selected=Driver::new(true).bounded(&[Family::Captured],None,input.clone(),
            &Mir6502Config::optimized(),0x3000,Runtime::Standalone,&t).unwrap();
        let tx=t.transaction.as_ref().unwrap();
        assert_eq!(tx.fault.get(),None,"{point}");
        let work=&session.manifest()["work"];
        assert_eq!(work["regional_verified_pairs"],2,"{point}");
        if mode!=revisions::Mode::Fresh {
            assert_eq!(work["callee_winner_hits"],1);
        }
        let outcomes=session.events().iter().filter(|e|e.kind=="procedure-capture")
            .map(|e|e.data.clone()).collect::<Vec<_>>();
        assert_eq!(outcomes.len(),2);
        assert_eq!(outcomes[0]["accepted"],false);
        (selected, outcomes)
    };
    for point in ["candidate-analysis","candidate-contracts","candidate-link"] {
        assert_eq!(run(point,revisions::Mode::Fresh),run(point,revisions::Mode::Incremental));
    }
}

mod captures;

mod pointer;

#[atari_test::case]
fn standalone_plan_calls_before_placement() {
    let n = source("BYTE input=$600,output=$601
        INLINE BYTE FUNC Map(BYTE value) RETURN(value+1)
        PROC Main() output=Map(input) output=Map(output) RETURN");
    let mut p = mir::lower_program(&n).unwrap();
    let leaf = p.routines[0].clone();
    let trace = budget(Trace::disabled());
    let tx = trace.transaction.as_ref().unwrap();
    tx.schedule.replace(procedure::Plan::collect(&p, true));
    let census = mir::analysis::leaf_routines::analyze(&p);
    materialize::inlining::plan::apply(
        &mut p, census, &Mir6502Config::optimized(), 0x3000, &trace,
    ).unwrap();
    assert_eq!(p.routines[0], leaf);
    assert_eq!(tx.schedule.borrow().graph, graph::Calls::collect(&p));
    assert!(tx.schedule.borrow().graph.users.get(&leaf.id).is_none_or(|u| u.is_empty()));
    assert!(tx.inline.borrow().is_empty() && tx.plans.borrow().is_empty());
    mir::verify_program(&p, mir::MirPhase::PreMaterialization).unwrap();
}

#[atari_test::case]
fn standalone_ordered_declined_group_leaves_next_caller_edit_available() {
    let n = source(&format!(
        "BYTE input=$600,output=$601
         INLINE BYTE FUNC First(BYTE value) RETURN(value+1)
         INLINE BYTE FUNC Second(BYTE value) RETURN(value+2)
         PROC Main() {} output=Second(input) RETURN",
        "output=First(input) ".repeat(9)
    ));
    let mut p = mir::lower_program(&n).unwrap();
    let trace = budget(Trace::disabled());
    let tx = trace.transaction.as_ref().unwrap();
    tx.schedule.replace(procedure::Plan::collect(&p, true));
    let census = mir::analysis::leaf_routines::analyze(&p);
    assert_eq!(census.leaves.len(), 2);
    materialize::inlining::plan::apply(
        &mut p, census, &Mir6502Config::optimized(), 0x3000, &trace,
    ).unwrap();
    let targets = p.routines[2].blocks.iter().flat_map(|b| &b.ops).filter_map(|op| match op {
        mir::MirOp::Call { target: mir::MirCallTarget::Routine(id), .. } => Some(*id),
        _ => None,
    }).collect::<Vec<_>>();
    assert_eq!(targets, vec![p.routines[0].id; 9]);
    assert_eq!(tx.schedule.borrow().graph, graph::Calls::collect(&p));
    assert!(tx.plans.borrow().is_empty());
}
