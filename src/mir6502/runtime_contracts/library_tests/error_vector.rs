use super::{checked_nir, program};
use crate::mir6502::{self, Mir6502Config, ir::*, runtime_contracts::error::ErrorVector};
use crate::runtime::Runtime;

const RUNTIMES: [Runtime; 2] = [Runtime::ActionCart, Runtime::Standalone];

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

#[test]
fn color_byte_preserves_the_launch_handler_without_opening_page_two() {
    for runtime in RUNTIMES {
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

#[test]
fn capture_requires_the_selected_helper_and_a_complete_disjoint_frame() {
    for runtime in RUNTIMES {
        let mut p = program(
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
