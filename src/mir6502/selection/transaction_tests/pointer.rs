use super::*;

const GROUP: &str = r#"
MODULE

CARD observedDst=$0680,observedOther=$0682
BYTE observedTag=$0684
CARD inputPointer=$0690,inputOther=$0692

PROC Observe(CARD dst,src BYTE len)
  observedDst=dst observedOther=src observedTag=len
RETURN

PROC Forward(CHAR POINTER p,q)
  Observe(p+p^+1,q+1,q^)
RETURN

BYTE POINTER text
BYTE index

BYTE FUNC Convert(BYTE c)
  IF c<32 THEN
    RETURN(c+64)
  FI
  IF c<96 THEN
    RETURN(c-32)
  FI
RETURN(c)

PROC Transform(CARD address)
  text=address
  FOR index=0 TO 3
  DO
    text(index)=Convert(text(index))
  OD
RETURN

PROC Main()
 Transform($7200)
 Forward(inputPointer,inputOther)
RETURN
"#;

fn build(
    text: &str,
    config: &Mir6502Config,
    trace: Trace,
    trial: bool,
    fault: Option<&'static str>,
) -> Vec<u8> {
    let rt = Runtime::Standalone;
    let t = trace.output_request(rt, true);
    let tx = t.transaction.as_ref().unwrap();
    tx.try_pointer.set(Some(trial));
    tx.fault.set(fault);
    let output = mir::generate_request(&source(text), 0x3000, config, rt, &t).unwrap();
    assert_eq!(tx.fault.get(), None);
    assert!(!t.in_pointer_trial());
    crate::codegen::format_load_file(&output)
}

fn winners(session: &Mir6502Trace) -> Vec<String> {
    let mut result = vec![];
    let mut start = 0;
    for event in session.events() {
        match event.kind {
            "pointer-trial-start" => start = result.len(),
            "pointer-trial-rollback" => result.truncate(start),
            "procedure-late" if event.data["outcome"] == "accepted" => {
                result.push(event.data["family"].as_str().unwrap().to_owned())
            }
            "sargs-link" if event.data["outcome"] == "accepted" => result.push("SArgs".into()),
            "late-cleanup-result" if event.data["accepted"] == true => {
                result.push("Cleanup".into())
            }
            _ => {}
        }
    }
    result
}

#[atari_test::case]
fn standalone_late_pointer_retry_restores_entering_selection() {
    let config = Mir6502Config::optimized();
    let control = Mir6502Trace::default();
    let image = build(GROUP, &config, control.context(), false, None);
    assert_eq!(
        winners(&control),
        [
            "PointerRetention",
            "PointerBytePlusOne",
            "ArgumentXForwarding",
            "SArgs",
            "Cleanup"
        ]
    );
    for fault in [
        None,
        Some("pointer-first"),
        Some("pointer-last"),
        Some("pointer-failed"),
        Some("pointer-missing-map"),
        Some("pointer-untracked"),
    ] {
        let session = Mir6502Trace::default();
        assert_eq!(image, build(GROUP, &config, session.context(), true, fault));
        assert_eq!(winners(&control), winners(&session));
        let work = &session.manifest()["work"];
        assert_eq!(
            work["pointer_group_retries"].as_u64().unwrap_or(0),
            u64::from(fault.is_some())
        );
        for name in [
            "zp_verified_images",
            "plan_layout_solves",
            "byte_encodings",
            "late_materialization_entries",
        ] {
            assert_eq!(work[name], 1, "{name}");
        }
    }
}

fn replays(session: &Mir6502Trace) -> usize {
    session
        .events()
        .iter()
        .filter(|e| e.kind == "preservation-family" && e.data["family"] == "PointerRetention")
        .count()
}

#[atari_test::case]
fn standalone_late_pointer_checks_the_surviving_layout() {
    for (enabled, reject) in [(true, false), (true, true), (false, false)] {
        let config = Mir6502Config {
            // Cleanup must be the first consumer of the pending check.
            enable_sargs_specialization: false,
            enable_late_private_store_cleanup: enabled,
            ..Mir6502Config::optimized()
        };
        let fault = reject.then_some("pointer-cleanup-reject");
        let control = Mir6502Trace::default();
        let image = build(GROUP, &config, control.context(), false, fault);
        let session = Mir6502Trace::default();
        assert_eq!(image, build(GROUP, &config, session.context(), true, fault));
        assert_eq!(winners(&control), winners(&session));
        let work = &session.manifest()["work"];
        assert_eq!(work["pointer_deferred_checks"], 2);
        assert!(work["pointer_group_retries"].is_null());
        assert_eq!(replays(&control), 2 + usize::from(enabled));
        assert_eq!(replays(&session), 1 + usize::from(reject));
        if enabled && !reject {
            assert_eq!(work["pointer_cleanup_checks"], 1);
            assert!(work["pointer_retained_checks"].is_null());
        } else {
            assert_eq!(work["pointer_retained_checks"], 1);
            assert!(work["pointer_cleanup_checks"].is_null());
            if !enabled {
                assert_eq!(
                    image,
                    build(
                        GROUP,
                        &config,
                        Trace::disabled(),
                        true,
                        Some("pointer-failed")
                    )
                );
            }
        }
    }
}

#[atari_test::case]
fn standalone_late_pointer_settles_before_an_active_selector() {
    let source = GROUP.replace(
        "PROC Main()",
        "BYTE seed,choice
        PROC Pick() IF seed AND 1 THEN choice=97 ELSE choice=96 FI RETURN
        PROC Main() Pick()",
    );
    let config = Mir6502Config::optimized();
    let control = Mir6502Trace::default();
    let session = Mir6502Trace::default();
    assert_eq!(
        build(&source, &config, control.context(), false, None),
        build(&source, &config, session.context(), true, None)
    );
    assert_eq!(winners(&control), winners(&session));
    let events = session.events();
    let checked = events
        .iter()
        .position(|e| e.kind == "pointer-retained-result")
        .unwrap();
    let outside = events
        .iter()
        .position(|e| e.kind == "procedure-late" && e.data["family"] == "ConstantSelection")
        .unwrap();
    assert!(checked < outside);
    // Both constant selection and SArgs now change the layout before cleanup.
    assert!(
        events
            .iter()
            .any(|e| e.kind == "sargs-link" && e.data["outcome"] == "accepted")
    );
    assert_eq!(replays(&session), 4);
}

#[atari_test::case]
fn standalone_late_pointer_no_change_creates_no_pending_check() {
    let config = Mir6502Config {
        enable_pointer_byte_plus_one_fusion: false,
        enable_pointer_load_sharing: false,
        enable_argument_x_forwarding: false,
        enable_word_load_sharing: false,
        enable_sargs_specialization: false,
        enable_late_private_store_cleanup: false,
        ..Mir6502Config::optimized()
    };
    let session = Mir6502Trace::default();
    build(GROUP, &config, session.context(), true, None);
    assert_eq!(winners(&session), ["PointerRetention"]);
    assert_eq!(replays(&session), 0);
    assert!(
        session
            .events()
            .iter()
            .any(|e| e.kind == "pointer-trial-commit")
    );
}

#[atari_test::case]
fn standalone_late_pointer_trace_detail_does_not_change_work() {
    let config = Mir6502Config::optimized();
    let session = Mir6502Trace::default();
    let expected = build(GROUP, &config, session.context(), true, None);
    assert_eq!(
        expected,
        build(GROUP, &config, Trace::disabled(), true, None)
    );
    let truncated = Mir6502Trace::new(TraceOptions {
        max_bytes: 0,
        ..Default::default()
    });
    assert_eq!(
        expected,
        build(GROUP, &config, truncated.context(), true, None)
    );
    for name in [
        "pointer_deferred_checks",
        "pointer_cleanup_checks",
        "late_cleanup_preservation_replays",
        "plan_layout_solves",
        "byte_encodings",
    ] {
        assert_eq!(
            session.manifest()["work"][name],
            truncated.manifest()["work"][name]
        );
    }
}

#[atari_test::case]
fn standalone_late_pointer_default_requires_initial_placement() {
    if option_env!("ACTIONC_LATE_POINTER").is_some()
        || option_env!("ACTIONC_MIR6502_SELECTION").is_some()
    {
        return;
    }
    let nir = source(GROUP);
    for standard in [true, false] {
        let config = Mir6502Config {
            enable_late_private_store_cleanup: standard,
            ..Mir6502Config::optimized()
        };
        let mut session = Mir6502Trace::default();
        mir::generate_output_with_trace(&nir, 0x3000, &config, Runtime::Standalone, &mut session)
            .unwrap();
        let work = &session.manifest()["work"];
        assert_eq!(
            work["pointer_deferred_checks"].as_u64().unwrap_or(0),
            if standard { 2 } else { 0 }
        );
        assert!(work["pointer_group_retries"].is_null());
    }
}

#[atari_test::case]
fn standalone_ordered_pointer_arguments_reserve_register_staging() {
    let session = Mir6502Trace::default();
    let mut trace = session.context().output_request(Runtime::Standalone, true);
    trace.ordered = true;
    mir::run_request(&source(GROUP), 0x3000, &Mir6502Config::optimized(), Runtime::Standalone, &trace)
        .unwrap();
    let accepted = winners(&session);
    for family in ["PointerRetention", "ArgumentXForwarding", "SArgs", "Cleanup"] {
        assert!(accepted.iter().any(|f| f == family), "{accepted:?}");
    }
    assert_eq!(session.manifest()["work"]["zp_verified_images"], 1);
}
