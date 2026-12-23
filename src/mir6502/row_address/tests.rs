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
