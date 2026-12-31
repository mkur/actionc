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
    select(input, |site, decision| {
        eprintln!(
            "{:?} {:?} {:?} {:?}",
            site.caller,
            site.callee,
            site.block,
            decision.as_ref().err()
        );
        decision.is_ok()
    })
    .unwrap()
}

#[test]
fn forward_into_checked_or_explicit_dispatch() {
    for source in [DIRECT.to_string(),DIRECT.replace("FAILED [BYTE e] OK [BYTE v]","OK [BYTE v] FAILED [BYTE e]"),
        DIRECT.replace("ON BYTE(e) RETURN(e)\nRETURN(Next(n)?+2)","CASE Next(n) OF WHEN R.OK(v) THEN RETURN(v+2) WHEN R.FAILED(e) THEN RETURN(e) ESAC\nRETURN(0)") ]{
        let p=program(&source);
        let rewritten=specialize(&p).unwrap();
        assert!(specialize(&rewritten).is_none());
        let r=&rewritten.routines[1];
        assert_eq!(r.blocks.iter().flat_map(|b|&b.ops).filter(|op|matches!(op,NirOp::Call{aggregate_result:Some(_),..})).count(),1);
        assert!(r.blocks.iter().any(|b|b.params.len()==1));
        assert!(r.blocks.iter().any(|b|matches!(&b.ops[..],[NirOp::Binary{..}]) && matches!(&b.terminator,NirTerminator::Goto(e) if e.args.len()==1)));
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
