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
            "late-cleanup-result" if event.data["accepted"] == true => {
                result.push("Cleanup".into())
            }
            _ => {}
        }
    }
    result
}

#[test]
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
            "Cleanup"
        ]
    );
    for fault in [None, Some("pointer-first"), Some("pointer-last")] {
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
