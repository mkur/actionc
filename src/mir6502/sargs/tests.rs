use super::*;
use crate::{mir6502::*, runtime::Runtime};

const SOURCE: &str = "BYTE out=$900
PROC Receive(BYTE a CARD b BYTE c,d) out=a+d RETURN
PROC Main() Receive(1,2,3,4) RETURN";

fn program(source: &str, runtime: Runtime) -> MirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
    let model = crate::semantic::analyze(&ast).unwrap();
    let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
    materialize_program_with_origin_and_runtime(
        lower_program(&nir).unwrap(),
        &Mir6502Config {
            enable_small_leaf_inlining: false,
            enable_sargs_specialization: false,
            ..Mir6502Config::optimized()
        },
        0x3000,
        runtime,
    )
    .unwrap()
}

fn generated(runtime: Runtime) -> (MirProgram, usize) {
    let mut p = program(SOURCE, runtime);
    let i = p.routines.iter().position(|r| r.name == "Receive").unwrap();
    let capture = bind(&p, &p.routines[i], Form::Loop).expect("stock helper");
    let MirOp::SArgsCapture { generated, .. } = &mut p.routines[i].blocks[0].ops[0] else {
        unreachable!()
    };
    *generated = Some(capture);
    (p, i)
}

#[test]
fn sargs_binding_requires_exact_frame_position_and_break_closure() {
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (mut p, i) = generated(runtime);
        p.runtime_helpers
            .retain(|d| d.helper != MirRuntimeHelper::SArgs);
        let valid = |p: &MirProgram| verify_program(p, MirPhase::PreEmission).is_ok();
        assert!(valid(&p));
        let r = &p.routines[i];
        let op = &r.blocks[0].ops[0];
        let actual = sargs_capture(&p, r, op).unwrap();
        assert_eq!(actual.scratch.len(), 3);
        assert_eq!((actual.inputs.len(), actual.definitions.len()), (5, 5));
        for change in 0..5 {
            let mut bad = p.clone();
            let ops = &mut bad.routines[i].blocks[0].ops;
            match change {
                0 => ops.insert(0, op.clone()),
                1 => ops.swap(0, 1),
                2 => {
                    if let MirOp::SArgsCapture {
                        generated: Some(g), ..
                    } = &mut ops[0]
                    {
                        Arc::make_mut(g).owner = RoutineId(999)
                    }
                }
                3 => {
                    if let MirOp::SArgsCapture { byte_count, .. } = &mut ops[0] {
                        *byte_count -= 1
                    }
                }
                _ => {
                    if let MirOp::SArgsCapture { effects, .. } = &mut ops[0] {
                        *effects = MirEffects::default()
                    }
                }
            }
            assert!(!valid(&bad), "case {change}");
        }
        if runtime == Runtime::Standalone {
            let MirOp::SArgsCapture {
                generated: Some(g), ..
            } = op
            else {
                unreachable!()
            };
            let id = g.handler.machines[0].id;
            p.machine_blocks
                .iter_mut()
                .find(|m| m.id == id)
                .unwrap()
                .items
                .push(MirMachineItem::Byte(0xea));
            assert!(!valid(&p));
        }
    }
}
