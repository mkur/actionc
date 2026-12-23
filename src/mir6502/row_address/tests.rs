use super::*;
use crate::mir6502::{self, Mir6502Config};
use crate::runtime::Runtime;

const PROBES: &str = "
BYTE ARRAY grid(20,40),tiles(8,24)
BYTE col,answer
BYTE FUNC Guard(INT row)
 IF row<0 OR row>=20 THEN RETURN(0) FI
 RETURN(grid(row,col))
BYTE FUNC Open(BYTE row)
 RETURN(grid(row,col))
PROC Neighbors(BYTE row)
 IF row>0 AND row<7 THEN
   answer=tiles(row-1,col)+tiles(row+1,col)
 FI
RETURN
PROC Scan(BYTE row)
 BYTE x
 IF row<20 THEN
   FOR x=0 TO 3 DO answer=grid(row,x) OD
 FI
RETURN
PROC Main()
 answer=Guard(7)+Open(3)
 Neighbors(2)
 Scan(6)
RETURN
";

fn source(text: &str) -> crate::nir::NirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    crate::nir::optimize_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap()
}
fn program(text: &str, rt: Runtime) -> MirProgram {
    let config = Mir6502Config {
        enable_small_leaf_inlining: false,
        ..Mir6502Config::optimized()
    };
    mir6502::materialize_program_with_origin_and_runtime(
        mir6502::lower_program(&source(text)).unwrap(),
        &config,
        0x3000,
        rt,
    )
    .unwrap()
}

#[test]
fn discovery_only_counts_word_index_byte_reads() {
    for rt in [Runtime::Standalone, Runtime::ActionCart] {
        let p = program(PROBES, rt);
        let sites = p
            .routines
            .iter()
            .flat_map(|r| &r.blocks)
            .flat_map(|b| b.ops.windows(2))
            .filter(|w| candidate(w))
            .count();
        assert_eq!(sites, 5, "{}", mir6502::printer::format_program(&p));
    }
}

#[test]
fn captures_the_descriptor_and_conversion_before_helper_expansion() {
    let p = mir6502::lower_program(&source(PROBES)).unwrap();
    let products: Vec<_> = p
        .routines
        .iter()
        .flat_map(|r| &r.frame.row_reads)
        .filter_map(|s| s.product.as_ref())
        .collect();
    assert_eq!(products.len(), 5, "{products:?}");
    assert_eq!(products.iter().filter(|x| x.stride == 24).count(), 2);
    assert!(products.iter().any(|x| x.width == MirWidth::Word));
    assert!(products.iter().any(|x| x.adjustment == -1));
    let restricted = PROBES.replace("grid(20,40)", "grid(20,40)=$D0FF");
    let p = mir6502::lower_program(&source(&restricted)).unwrap();
    assert_eq!(
        p.routines
            .iter()
            .map(|r| r.frame.row_reads.len())
            .sum::<usize>(),
        2
    );
}

#[test]
fn descriptor_inherits_a_restriction_from_any_writer() {
    for (binding, count) in [("", 1), ("=$D0FF", 0)] {
        let n = source(&format!(
            "BYTE ARRAY view(8,40),other(8,40){binding}
BYTE row,col,out
PROC SetView() view=other RETURN
PROC Main() out=view(row,col) SetView() RETURN"
        ));
        let p = mir6502::lower_program(&n).unwrap();
        assert_eq!(
            p.routines
                .iter()
                .map(|r| r.frame.row_reads.len())
                .sum::<usize>(),
            count
        );
    }
}

#[test]
fn selects_a_complete_pair_without_replacing_the_helper() {
    for rt in [Runtime::Standalone, Runtime::ActionCart] {
        let old = program(PROBES, rt);
        let config = Mir6502Config {
            enable_row_address: true,
            ..Mir6502Config::optimized()
        };
        let t = super::super::trace::Mir6502Trace::default();
        let p = select(LateProgram::new(old.clone(), 0x3000), &config, &t.context()).unwrap();
        let n = p
            .program()
            .routines
            .iter()
            .flat_map(|r| &r.blocks)
            .flat_map(|b| &b.ops)
            .filter(|op| {
                matches!(
                    op,
                    MirOp::LoadIndirect {
                        consumer: MirAddressConsumer::LiveIndirectIndexedY(_),
                        ..
                    }
                )
            })
            .count();
        assert!(
            n > 0,
            "{:#?}\n{}",
            t.events(),
            mir6502::printer::format_program(&old)
        );
        assert_eq!(p.program().runtime_helpers, old.runtime_helpers);
    }
}

#[test]
fn rejects_stale_metadata_and_live_output_state() {
    let old = program(PROBES, Runtime::Standalone);
    let config = Mir6502Config {
        enable_row_address: true,
        ..Mir6502Config::optimized()
    };
    let t = Trace::disabled();
    let input = LateProgram::new(old.clone(), 0x3000);
    let view = input.view();
    let map = view.measure(&t).unwrap().protected_memory(&[&old], &t);
    let changed = proposal(&old, &map, &config, &t).unwrap();
    assert!(replay(&old, &changed, &map, &config));
    let i = old
        .routines
        .iter()
        .zip(&changed.routines)
        .position(|(r, s)| r != s)
        .unwrap();
    let mut stale = old.clone();
    stale.routines[i].frame.row_reads.clear();
    assert!(!replay(&stale, &changed, &map, &config));
    {
        let mut p = old.clone();
        let r = &mut p.routines[i];
        for b in &mut r.blocks {
            if let Some(at) = b.ops.windows(2).position(candidate) {
                b.ops.insert(
                    at + 2,
                    MirOp::Move {
                        dst: A,
                        src: MirValue::Def(Y),
                        width: BYTE,
                    },
                );
            }
        }
        let selected = proposal(&p, &map, &config, &t).unwrap_or(p.clone());
        assert_eq!(selected.routines[i], p.routines[i]);
    }
}

fn scratch_result(p: &MirProgram, helper: MirRuntimeHelper) -> Result<(), &'static str> {
    let input = LateProgram::new(p.clone(), 0x3000);
    let view = input.view();
    let t = Trace::disabled();
    let map = view.measure(&t).unwrap().protected_memory(&[p], &t);
    let obs = scratch_read_aliases(p, &map, &t);
    let reads = RowReads::new(p, &map, &obs);
    let scratch = scratch::Scratch::new(&reads);
    p.routines
        .iter()
        .flat_map(|r| &r.blocks)
        .find_map(|b| {
            let at = b
                .ops
                .iter()
                .position(|op| matches!(op,MirOp::RuntimeHelper{helper:h,..} if *h==helper))?;
            Some(scratch.check(&b.ops[..=at]))
        })
        .unwrap()
}

#[test]
fn arithmetic_arguments_need_an_independent_definition() {
    for rt in [Runtime::Standalone, Runtime::ActionCart] {
        let p = program(PROBES, rt);
        for h in [MirRuntimeHelper::MulByte, MirRuntimeHelper::Mul] {
            assert_eq!(scratch_result(&p, h), Ok(()));
        }
        let mut bad = p.clone();
        let b = bad
            .routines
            .iter_mut()
            .flat_map(|r| &mut r.blocks)
            .find(|b| {
                b.ops.iter().any(|op| {
                    matches!(
                        op,
                        MirOp::RuntimeHelper {
                            helper: MirRuntimeHelper::Mul,
                            ..
                        }
                    )
                })
            })
            .unwrap();
        let at = b
            .ops
            .iter()
            .position(|op| {
                matches!(
                    op,
                    MirOp::Store {
                        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x84))),
                        ..
                    }
                )
            })
            .unwrap();
        b.ops.remove(at);
        assert!(scratch_result(&bad, MirRuntimeHelper::MulByte).is_err());
        let mut raw = p.clone();
        raw.routines[0].blocks[0]
            .ops
            .insert(0, window::load(A, &MirMem::Absolute(0x84)));
        assert!(scratch_result(&raw, MirRuntimeHelper::MulByte).is_err());
    }
}
