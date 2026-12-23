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
