use super::{checked_nir, program};
use crate::mir6502::{self, Mir6502Config, ir::*, runtime_contracts::error::ErrorVector};
use crate::runtime::Runtime;

const RUNTIMES: &[Runtime] = &atari_test::runtimes!(Runtime);

fn inherits(p: &MirProgram, runtime: Runtime) -> bool {
    ErrorVector::analyze(p, runtime, 0x3000, None).is_some_and(|proof| proof.handler.is_none())
}

fn terminal_error(source: &str, runtime: Runtime, initial: bool) -> bool {
    let p = mir6502::materialize_program_with_origin_and_runtime(
        mir6502::lower_program(&checked_nir(source)).unwrap(),
        &Mir6502Config {
            initial_error_handler_exits: initial,
            enable_small_leaf_inlining: false,
            ..Mir6502Config::optimized()
        },
        0x3000,
        runtime,
    )
    .unwrap();
    p.routines
        .iter()
        .find(|r| r.abi == MirRoutineAbi::ProgramEntry)
        .unwrap()
        .blocks
        .iter()
        .any(|b| b.terminator == MirTerminator::Unreachable)
}

#[atari_test::case]
fn color_byte_preserves_the_launch_handler_without_opening_page_two() {
    for &runtime in RUNTIMES {
        let vector_hi = if runtime == Runtime::ActionCart {
            "$04CD"
        } else {
            "$000B"
        };
        for (ty, dst, safe) in [
            ("BYTE", "$02FD", true),
            ("CARD", "$02FD", false),
            ("BYTE", "$02FC", false),
            ("BYTE", "$0224", false),
            ("BYTE", vector_hi, false),
        ] {
            let source = format!(
                "{ty} dest={dst} BYTE after=$0680
                PROC Main() dest=1 Error(130) after=42 RETURN"
            );
            assert_eq!(
                terminal_error(&source, runtime, true),
                safe,
                "{runtime:?} {ty} {dst}"
            );
            if safe {
                assert!(!terminal_error(&source, runtime, false));
            }
        }
    }
}

#[atari_test::case]
fn capture_requires_the_selected_helper_and_a_complete_disjoint_frame() {
    for &runtime in RUNTIMES {
        let mut p = super::super::tests::program(
            "BYTE out=$680
            PROC Wide(CARD x,y,r,c) out=x RETURN
            PROC Main() Wide(1,2,3,4) RETURN",
            runtime,
        );
        let index = p.routines.iter().position(|r| r.name == "Wide").unwrap();
        let frame = &mut p.routines[index].frame;
        assert!(frame.parameter_homes.is_none());
        assert!(inherits(&p, runtime), "{runtime:?} inline");
        let frame = &mut p.routines[index].frame;
        frame.parameter_homes = Some(
            frame
                .params
                .iter()
                .enumerate()
                .map(|(i, slot)| {
                    let MirStorageBase::Param(param) = slot.base else {
                        unreachable!()
                    };
                    MirParamBinding {
                        param,
                        home: MirParamHome::ZeroPage(MirFixedZpSlot(0xe0 + 2 * i as u8)),
                    }
                })
                .collect(),
        );
        assert!(inherits(&p, runtime), "{runtime:?} relocated");
        let mut stale = p.clone();
        stale
            .runtime_helpers
            .iter_mut()
            .find(|d| d.helper == MirRuntimeHelper::SArgs)
            .unwrap()
            .binding = None;
        assert!(!inherits(&stale, runtime));
        p.routines[index].frame.parameter_homes.as_mut().unwrap()[2].home =
            MirParamHome::ZeroPage(MirFixedZpSlot(0x0a));
        assert!(!inherits(&p, runtime));
    }
}

#[atari_test::case]
fn reviewed_calls_preserve_the_inherited_vector_only_with_their_operands() {
    for &runtime in RUNTIMES {
        for (setup, safe) in [
            ("Graphics(8)", true),
            ("SetColor(4,0,0)", true),
            ("SetColor(5,0,0)", false),
            ("SetColor(input,0,0)", false),
            ("result=Rand(input)", true),
            (
                "Graphics(8) SetColor(2,0,0) result=Rand(30) Plot(120,50)",
                true,
            ),
            ("Graphics(8) target^=1", false),
        ] {
            let source = format!(
                "BYTE input=$610,result=$611,after=$612 BYTE POINTER target
                PROC Main() {setup} Error(130) after=42 RETURN"
            );
            let p = program(&source, runtime);
            assert_eq!(inherits(&p, runtime), safe, "{runtime:?} {setup} selected");
            assert_eq!(
                terminal_error(&source, runtime, true),
                safe,
                "{runtime:?} {setup} retained"
            );
            if safe {
                assert!(!terminal_error(&source, runtime, false));
            }
        }
    }
}

#[atari_test::case]
fn review_depends_on_current_bindings_and_workspace_below_the_image() {
    for &runtime in RUNTIMES {
        for setup in ["Graphics(8)", "SetColor(2,0,0)", "out=Rand(30)"] {
            let mut p = program(
                &format!("BYTE out=$680 PROC Main() {setup} RETURN"),
                runtime,
            );
            assert!(inherits(&p, runtime), "{runtime:?} {setup}");
            if setup == "Graphics(8)" {
                let last = if runtime == Runtime::ActionCart {
                    0x05cf
                } else {
                    0x05ff
                };
                assert!(ErrorVector::analyze(&p, runtime, last, None).is_none());
                assert!(ErrorVector::analyze(&p, runtime, last + 1, None).is_some());
            }
            let main = p
                .routines
                .iter_mut()
                .find(|r| r.abi == MirRoutineAbi::ProgramEntry)
                .unwrap();
            let binding = main
                .blocks
                .iter_mut()
                .flat_map(|b| &mut b.ops)
                .find_map(|op| match op {
                    MirOp::Call { abi, .. } => abi.library.as_mut(),
                    _ => None,
                })
                .unwrap();
            std::sync::Arc::make_mut(binding).implementation = None;
            assert!(!inherits(&p, runtime), "{runtime:?} {setup}");
        }
    }
}
