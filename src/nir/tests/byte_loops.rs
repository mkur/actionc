use super::*;

fn optimized(source: &str) -> NirProgram {
    let p = optimize_program(&lower_modern_source(source)).unwrap();
    verify_program(&p).unwrap();
    p
}

fn has_guard(p: &NirProgram, op: NirCompareOp, threshold: u8) -> bool {
    p.routines
        .iter()
        .flat_map(|r| &r.blocks)
        .flat_map(|b| &b.ops)
        .any(|ins| {
            matches!(ins, NirOp::Compare { op: actual, right, .. }
            if *actual == op && *right == NirValue::ConstU8(threshold))
        })
}

#[test]
fn byte_step_guards_use_inclusive_thresholds_in_both_directions() {
    for step in [1, 2] {
        for limit in [253, 254, 255] {
            let p = optimized(&format!(
                "BYTE total PROC Count(BYTE n) BYTE i IF n<={limit} THEN
                 FOR i=250 TO n STEP {step} DO total==+1 OD FI RETURN"
            ));
            assert_eq!(
                has_guard(&p, NirCompareOp::Gt, 255 - step),
                limit > 255 - step
            );
        }
        for limit in [0, 1, 2] {
            let p = optimized(&format!(
                "BYTE total PROC Count(BYTE n) BYTE i IF n>={limit} THEN
                 FOR i=5 TO n STEP -{step} DO total==+1 OD FI RETURN"
            ));
            assert_eq!(has_guard(&p, NirCompareOp::Lt, step), limit < step);
        }
    }
}

#[test]
fn byte_step_guard_needs_the_counter_after_all_paths_through_the_body() {
    for (body, keep) in [
        ("total==+1 n=255", false),
        ("IF total THEN EXIT FI total==+1", false),
        ("IF total THEN i=255 FI", true),
        ("Mutate()", true),
        ("ptr=@i ptr^=255", true),
    ] {
        let p = optimized(&format!(
            "BYTE total,i BYTE POINTER ptr
             PROC Mutate() i=255 RETURN
             PROC Count(BYTE n) IF n<255 THEN
             FOR i=0 TO n DO {body} OD FI RETURN"
        ));
        assert_eq!(has_guard(&p, NirCompareOp::Gt, 254), keep, "{body}");
    }
}

#[test]
fn inner_byte_limit_is_recaptured_within_the_outer_loop() {
    let p = optimized(
        "BYTE total PROC Count(BYTE n) BYTE i,j
         IF n<255 THEN FOR i=1 TO n DO
           FOR j=1 TO i DO total==+1 OD
         OD FI RETURN",
    );
    assert!(!has_guard(&p, NirCompareOp::Gt, 254));
}

#[test]
fn positive_count_uses_the_captured_byte_and_zero_keeps_subtraction() {
    for (check, folds) in [("n>0", true), ("n<=255", false)] {
        let p = optimized(&format!(
            "CARD total PROC Sum(BYTE n) BYTE i
             IF {check} THEN FOR i=0 TO n-1 DO total==+i n=0 OD FI RETURN"
        ));
        let ops = || {
            p.routines
                .iter()
                .flat_map(|r| &r.blocks)
                .flat_map(|b| &b.ops)
        };
        assert_eq!(
            ops().any(|op| matches!(
                op,
                NirOp::Compare {
                    op: NirCompareOp::Lt,
                    right: NirValue::Temp { .. },
                    ..
                }
            )),
            folds
        );
        assert_eq!(
            ops().any(|op| matches!(
                op,
                NirOp::Binary {
                    op: NirBinaryOp::Sub,
                    ..
                }
            )),
            !folds
        );
        assert_eq!(has_guard(&p, NirCompareOp::Gt, 254), !folds);
    }
}
