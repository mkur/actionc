use crate::mir6502::{preparation::Executable, trace::Trace, *};
use crate::runtime::Runtime;

fn nir(text: &str) -> crate::nir::NirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    crate::nir::optimize_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap()
}

const MARK: &str = r#"
BYTE ARRAY flags(8192)=$8000
CARD first=$0600, stride=$0602, k=$E4
PROC Main()
  k=first
  WHILE k<=8191 DO
    flags(k)=0
    k==+stride
  OD
RETURN
"#;

fn control(nir: &crate::nir::NirProgram, origin: u16) -> Executable {
    select_image(
        nir,
        origin,
        &Mir6502Config::optimized(),
        Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap()
}

#[test]
fn linked_layout_tracks_final_transfers_at_each_origin() {
    let n = nir(MARK);
    for origin in [0x3000, 0x30f7] {
        let image = control(&n, origin);
        let facts = image.layout.as_ref().unwrap();
        assert_eq!(facts.blocks.len(), facts.terminators.len());
        let mut branches = 0;
        let mut jumps = 0;
        for ((r, b, range), term) in facts.blocks.iter().zip(&facts.terminators) {
            let routine = image.program.routines.iter().find(|f| f.id == *r).unwrap();
            let block = routine.blocks.iter().find(|x| x.id == *b).unwrap();
            let start = term.unwrap();
            assert!(range.start <= start && start <= range.end);
            let dest = |id| {
                facts
                    .blocks
                    .iter()
                    .find(|(rid, bid, _)| rid == r && *bid == id)
                    .unwrap()
                    .2
                    .start
            };
            let bytes = &image.output.bytes[start..range.end];
            match &block.terminator {
                MirTerminator::Jump(e) if bytes.is_empty() => assert_eq!(range.end, dest(e.target)),
                MirTerminator::Jump(e) if bytes.len() == 3 => {
                    assert_eq!(bytes[0], 0x4c);
                    assert_eq!(
                        u16::from_le_bytes([bytes[1], bytes[2]]),
                        origin + dest(e.target) as u16
                    );
                    jumps += 1;
                }
                MirTerminator::Branch {
                    then_edge,
                    else_edge,
                    ..
                } => {
                    let mut expected = [dest(then_edge.target), dest(else_edge.target)];
                    let mut actual = [
                        start + 2,
                        (start + 2)
                            .checked_add_signed(bytes[1] as i8 as isize)
                            .unwrap(),
                    ];
                    expected.sort();
                    actual.sort();
                    assert_eq!(expected, actual);
                    branches += 1;
                }
                MirTerminator::Return | MirTerminator::Exit => assert_eq!(bytes, [0x60]),
                _ => {}
            }
        }
        assert!(branches > 0 && jumps > 0);
    }
}

#[test]
fn tail_call_and_empty_fallthrough_have_distinct_evidence() {
    let n = nir("BYTE result=$0600\nPROC Leaf() result==+1 RETURN\nPROC Main() Leaf() RETURN\n");
    let config = Mir6502Config {
        enable_small_leaf_inlining: false,
        ..Mir6502Config::optimized()
    };
    let mut image =
        select_image(&n, 0x3100, &config, Runtime::Standalone, &Trace::disabled()).unwrap();
    let facts = image.layout.as_ref().unwrap();
    assert!(facts.terminators.contains(&None));
    let routine = &mut image.program.routines[0];
    let first = routine.blocks[0].id;
    routine.blocks.insert(
        0,
        MirBlock {
            id: MirBlockId(77),
            label: "empty".into(),
            params: vec![],
            ops: vec![],
            terminator: MirTerminator::Jump(MirEdge::plain(first)),
        },
    );
    let second = finalize_output(
        &n,
        image.program,
        0x3100,
        Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap();
    let other = second.layout.unwrap();
    assert_eq!(other.storage, facts.storage);
    assert!(other.blocks[0].2.is_empty());
    assert_eq!(other.terminators[0], Some(other.blocks[0].2.start));
    assert_eq!(image.output.bytes, second.output.bytes);
}
