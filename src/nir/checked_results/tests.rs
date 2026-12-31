use super::*;
use crate::{
    lexer::tokenize,
    parser::parse,
    semantic::{SemanticOptions, analyze_with_options, ir},
};

fn program(text: &str) -> NirProgram {
    let ast = parse(&tokenize(text).unwrap()).unwrap();
    let model = analyze_with_options(&ast, SemanticOptions::modern()).unwrap();
    let sem = ir::lower_program(&ast, &model);
    let linked =
        crate::linker::select_semir(&sem, crate::linker::SemLinkPolicy::EntryReachable).unwrap();
    optimize_program(&lower_program(&linked)).unwrap()
}

const DIRECT: &str = "TYPE R=VARIANT [FAILED [BYTE e] OK [BYTE v]]
BYTE output,mode
R FUNC Next(BYTE n)
  IF n=0 THEN RETURN(R.FAILED(37)) FI
RETURN(R.OK(n+1))
BYTE FUNC Take(BYTE n)
  ON BYTE(e) RETURN(e)
RETURN(Next(n)?+2)
PROC Main()
  output=Take(mode)
RETURN";

fn specialize(p: &NirProgram) -> Option<NirProgram> {
    let input = crate::backend::verify_program(p).unwrap();
    select(input, |_, decision| decision.is_ok()).unwrap()
}

#[test]
fn forward_into_checked_or_explicit_dispatch() {
    let explicit=DIRECT.replace("ON BYTE(e) RETURN(e)\nRETURN(Next(n)?+2)",
        "CASE Next(n) OF WHEN R.OK(v) THEN RETURN(v+2) WHEN R.FAILED(e) THEN RETURN(e) ESAC\nRETURN(0)");
    let reversed = DIRECT.replace("FAILED [BYTE e] OK [BYTE v]", "OK [BYTE v] FAILED [BYTE e]");
    for source in [DIRECT, &explicit, &reversed] {
        let p = program(source);
        let rewritten = specialize(&p).unwrap();
        assert!(specialize(&rewritten).is_none());
        let r = &rewritten.routines[1];
        let calls = r.blocks.iter().flat_map(|b| &b.ops).filter(|op| {
            matches!(
                op,
                NirOp::Call {
                    aggregate_result: Some(_),
                    ..
                }
            )
        });
        assert_eq!(calls.count(), 1);
        assert!(r.blocks.iter().any(|b| b.params.len() == 1));
        assert!(r.blocks.iter().any(|b| {
            matches!(&b.ops[..], [NirOp::Binary { .. }])
                && matches!(&b.terminator,NirTerminator::Goto(e) if e.args.len()==1)
        }));
    }
}

#[test]
fn decline_a_producer_that_reads_a_device() {
    let p = program(
        &DIRECT
            .replace(
                "BYTE output,mode",
                "VOLATILE BYTE port=$610 BYTE output,mode",
            )
            .replace("n=0", "port=0"),
    );
    assert!(specialize(&p).is_none());
}

#[test]
fn no_placeholder_for_a_nullary_arm_and_exact_word_for_a_card() {
    let nullary = program(
        &DIRECT
            .replace("OK [BYTE v]", "OK")
            .replace("OK(n+1)", "OK")
            .replace("RETURN(Next(n)?+2)", "Next(n)? RETURN(2)"),
    );
    let p = specialize(&nullary).unwrap();
    assert!(p.routines[1].blocks.iter().all(|b| b.params.is_empty()));
    let word = program(
        &DIRECT
            .replace("OK [BYTE v]", "OK [CARD v]")
            .replace("OK(n+1)", "OK(500)")
            .replace("BYTE FUNC Take", "CARD FUNC Take")
            .replace("output=Take(mode)", "output=BYTE(Take(mode))"),
    );
    let p = specialize(&word).unwrap();
    assert!(p.routines[1].blocks.iter().any(
        |b| matches!(&b.terminator,NirTerminator::Goto(e) if e.args==[NirValue::ConstU16(500)])
    ));
}

#[test]
fn later_observer_or_overlap_with_the_tag_blocks_elision() {
    let mut p = program(DIRECT);
    let r = &mut p.routines[1];
    let load = r.blocks[0].ops[3].clone();
    let mut observer = load;
    let NirOp::Load { dest, .. } = &mut observer else {
        unreachable!()
    };
    *dest = TempId(100);
    r.blocks.last_mut().unwrap().ops.push(observer);
    r.temps = optimizer::collect_temps(&r.blocks);
    assert!(specialize(&p).is_none());
    let mut p = program(
        &DIRECT
            .replace("OK [BYTE v]", "OK")
            .replace("OK(n+1)", "OK")
            .replace("RETURN(Next(n)?+2)", "Next(n)? RETURN(2)"),
    );
    let NirOp::Store {
        place:
            NirPlace {
                kind: NirPlaceKind::Index { index, .. },
                ..
            },
        ..
    } = &mut p.routines[0].blocks.last_mut().unwrap().ops[2]
    else {
        unreachable!()
    };
    *index = NirValue::ConstU16(0);
    assert!(specialize(&p).is_none());
}

const HELPER: &str = "TYPE Err=VARIANT [BAD [BYTE e] EMPTY]
TYPE Result=VARIANT [OK [BYTE v] FAILED [Err err]]
TYPE Queue=[BYTE marker BYTE POINTER endPos,at]
Queue input
BYTE output
BYTE FUNC Recover(Queue POINTER q)
  output==+1
RETURN(0)
BYTE FUNC Pull(Queue POINTER q BYTE POINTER into)
  BYTE POINTER src
  src=q^.at
  IF src=q^.endPos THEN
    IF Recover(q)=0 THEN RETURN(0) FI
    src=q^.at
  FI
  into^=src^
  q^.at=src+1
RETURN(7)
Result FUNC Get(Queue POINTER q)
  BYTE v
  IF Pull(q,@v)=0 THEN RETURN(Result.FAILED(Err.EMPTY)) FI
RETURN(Result.OK(v))
BYTE FUNC Take()
  ON Err(e) RETURN(17)
RETURN(Get(@input)?)
PROC Main()
  output=Take()
RETURN
";

#[test]
fn expose_one_helper_without_replaying_the_data_read() {
    let p = program(HELPER);
    let rewritten = specialize(&p).unwrap();
    let r = &rewritten.routines[3];
    assert!(r.blocks.iter().any(|b| matches!(
        &b.ops[..],
        [
            NirOp::Load { .. },
            NirOp::Load {
                place: NirPlace {
                    kind: NirPlaceKind::Deref { .. },
                    ..
                },
                ..
            },
            NirOp::PointerOffset { .. },
            NirOp::Store { .. }
        ]
    )));
    assert!(specialize(&rewritten).is_none());
    crate::mir6502::lower_program(&rewritten).unwrap();
}

#[test]
fn require_private_output_and_stable_guard() {
    for source in [
        HELPER
            .replace("BYTE output", "BYTE output BYTE POINTER saved")
            .replace("into^=src^", "saved=into into^=src^"),
        HELPER
            .replace("BYTE output", "BYTE output VOLATILE BYTE port=$610")
            .replace("src=q^.at\n  IF", "output=port src=q^.at\n  IF"),
        HELPER.replace("into^=src^", "into^=0 into^=src^"),
        HELPER.replace("Recover(q)=0 THEN RETURN(0)", "Recover(q)=0 THEN RETURN(7)"),
        HELPER.replace("Queue input", "Queue input=$600"),
        HELPER
            .replace("Queue input", "Queue POINTER input")
            .replace("@input", "input"),
    ] {
        assert!(specialize(&program(&source)).is_none());
    }
}
