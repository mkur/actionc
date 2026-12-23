use super::*;
use crate::mir6502::analysis::{prehome::PreHomeAnalysisSnapshot, sites::MirRoutineGeneration};

pub(in crate::mir6502) fn program(expr: &str) -> MirProgram {
    let source = format!("BYTE FUNC Decide(BYTE x) RETURN({expr})");
    let ast = crate::parser::parse(&crate::lexer::tokenize(&source).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    let sem = crate::semantic::ir::lower_program(&ast, &model);
    let nir = crate::nir::optimize_program(&crate::nir::lower_program(&sem)).unwrap();
    crate::mir6502::lower_program(&nir).unwrap()
}

fn prove(p: &MirProgram, generation: MirRoutineGeneration) -> Result<BooleanReturn<'_>, Rejection> {
    let r = &p.routines[0];
    let snapshot = PreHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()).unwrap();
    let c = PreHomeRewriteContext::new(&snapshot);
    let site = MirSite::Terminator {
        block: r.blocks[0].id,
    };
    discover(
        r,
        &c,
        MirProgramPoint { generation, site },
        &private_inputs(p),
    )
}

#[test]
fn accepts_postorder_mixed_trees_only_at_the_current_return() {
    let initial = MirRoutineGeneration::initial();
    let p = program("x<=6 OR (x>=11 AND x<=15) OR x=144");
    let copy = p.clone();
    let result = prove(&p, initial).unwrap();
    assert_eq!((result.start, result.leaves), (0, 4));
    assert!(matches!(result.tree, Tree::Or(_)));
    assert_eq!(prove(&p, initial.next()).unwrap_err(), Rejection::Flow);
    assert_eq!(p, copy);
    for expr in ["x=1", "(x=1) OR 2", "x=1 XOR x=2", "(x=1 OR x=2) AND x"] {
        assert!(prove(&program(expr), initial).is_err(), "{expr}");
    }
}

#[test]
fn refuses_nonprivate_noncanonical_and_interleaved_inputs() {
    let initial = MirRoutineGeneration::initial();
    let p = program("x=1 OR x=2");
    assert_eq!(prove(&p, initial).unwrap().leaves, 2);
    let rejects = |change: fn(&mut MirRoutine)| {
        let mut copy = p.clone();
        change(&mut copy.routines[0]);
        assert!(prove(&copy, initial).is_err(), "{copy:?}");
    };
    rejects(|r| r.direct_result_abi = None);
    rejects(|r| r.abi = MirRoutineAbi::ActionObservable);
    rejects(|r| r.frame.parameter_homes = Some(vec![]));
    rejects(|r| r.frame.params[0].storage_size = 2);
    rejects(|r| {
        if let MirOp::Store { dst, .. } = &mut r.blocks[0].ops[5] {
            *dst = MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xa1)));
        }
    });
    rejects(|r| {
        if let MirOp::Compare { signed, .. } = &mut r.blocks[0].ops[1] {
            *signed = true;
        }
    });
    rejects(|r| {
        if let MirOp::Compare { width, .. } = &mut r.blocks[0].ops[3] {
            *width = MirWidth::Word;
        }
    });
    rejects(|r| {
        if let MirOp::Load { src, .. } = &mut r.blocks[0].ops[2] {
            *src = MirAddr::Direct(MirMem::Absolute(0xd20a));
        }
    });
    rejects(|r| {
        if let MirOp::Binary { left, right, .. } = &mut r.blocks[0].ops[4] {
            *right = left.clone();
        }
    });
    rejects(|r| {
        if let MirOp::Binary { left, right, .. } = &mut r.blocks[0].ops[4] {
            std::mem::swap(left, right);
        }
    });
    rejects(|r| {
        if let MirOp::Binary { carry_out, .. } = &mut r.blocks[0].ops[4] {
            *carry_out = MirCarryOut::Produce;
        }
    });
    rejects(|r| {
        if let MirOp::Binary { carry_in, .. } = &mut r.blocks[0].ops[4] {
            *carry_in = Some(MirCarryIn::Clear);
        }
    });
    rejects(|r| {
        r.blocks[0].ops.insert(
            2,
            MirOp::ReadVolatileByte {
                source: MirMem::Absolute(0xd20a),
            },
        )
    });
    rejects(|r| {
        let duplicate = r.blocks[0].ops[0].clone();
        r.blocks[0].ops.insert(0, duplicate);
    });
    rejects(|r| {
        r.blocks[0].ops.insert(
            0,
            MirOp::LeaAddr {
                target: MirMem::Param {
                    id: ParamId(0),
                    offset: 0,
                },
                dst: MirDef::VTemp(MirTempId(42)),
                width: MirWidth::Word,
            },
        )
    });
    rejects(|r| {
        let mut extra = r.blocks[0].clone();
        extra.id = MirBlockId(77);
        extra.ops.drain(..5);
        r.blocks.push(extra);
    });
}

#[test]
fn rejects_a_different_parameter_and_an_edge_use() {
    let initial = MirRoutineGeneration::initial();
    let mut p = program("x=1 OR x=2");
    let r = &mut p.routines[0];
    let mut other = r.frame.params[0].clone();
    other.base = MirStorageBase::Param(ParamId(1));
    r.frame.params.push(other);
    let MirOp::Load { src, .. } = &mut r.blocks[0].ops[2] else {
        panic!()
    };
    *src = MirAddr::Direct(MirMem::Param {
        id: ParamId(1),
        offset: 0,
    });
    assert_eq!(prove(&p, initial).unwrap_err(), Rejection::Input);

    let mut p = program("x=1 OR x=2");
    let r = &mut p.routines[0];
    let MirOp::Store { src, .. } = &r.blocks[0].ops[5] else {
        panic!()
    };
    let id = MirBlockId(77);
    r.blocks.push(MirBlock {
        id,
        label: "edge".into(),
        params: vec![MirBlockParam {
            dest: MirTempId(42),
            width: MirWidth::Byte,
        }],
        ops: vec![],
        terminator: MirTerminator::Jump(MirEdge {
            target: id,
            args: vec![MirEdgeArg {
                value: src.clone(),
                width: MirWidth::Byte,
            }],
        }),
    });
    assert_eq!(prove(&p, initial).unwrap_err(), Rejection::Flow);
}

/// Construct the stress case directly in MIR, independently of parser
/// and semantic recursion limits.
pub(in crate::mir6502) fn chain(count: u8) -> MirProgram {
    let mut p = program("x=0 OR x=1");
    let r = &mut p.routines[0];
    let ops = &mut r.blocks[0].ops;
    ops.truncate(2);
    let mut value = MirTempId(1);
    let temp = |id| MirValue::Def(MirDef::VTemp(id));
    for n in 1..count {
        let input = MirTempId(value.0 + 1);
        let cmp = MirTempId(value.0 + 2);
        let result = MirTempId(value.0 + 3);
        ops.push(MirOp::Load {
            dst: MirDef::VTemp(input),
            src: MirAddr::Direct(MirMem::Param {
                id: ParamId(0),
                offset: 0,
            }),
            width: MirWidth::Byte,
        });
        ops.push(MirOp::Compare {
            dst: MirCondDest::Temp(cmp),
            op: MirCompareOp::Eq,
            left: temp(input),
            right: MirValue::ConstU8(n),
            width: MirWidth::Byte,
            signed: false,
        });
        ops.push(MirOp::Binary {
            dst: MirDef::VTemp(result),
            op: MirBinaryOp::Or,
            left: temp(value),
            right: temp(cmp),
            width: MirWidth::Byte,
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
        });
        value = result;
    }
    ops.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xa0))),
        src: temp(value),
        width: MirWidth::Byte,
    });
    r.temps = (0..=value.0)
        .map(|id| MirTemp { id: MirTempId(id) })
        .collect();
    p
}

#[test]
fn bounds_the_recursive_walk() {
    let initial = MirRoutineGeneration::initial();
    assert_eq!(prove(&chain(65), initial).unwrap().leaves, 65);
    assert_eq!(prove(&chain(66), initial).unwrap_err(), Rejection::Depth);
}
