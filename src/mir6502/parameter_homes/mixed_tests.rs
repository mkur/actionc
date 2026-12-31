use super::*;
#[allow(dead_code)]
#[path = "../../codegen/test_cpu.rs"]
mod cpu;

fn nir(text: &str) -> crate::nir::NirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    crate::nir::optimize_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast, &model),
    )).unwrap()
}

fn source(text: &str) -> MirProgram {
    super::super::lower_program(&nir(text)).unwrap()
}
fn bind(program: &mut MirProgram, lanes: Vec<MirParamLane>) -> (RoutineId, crate::nir::ParamId) {
    let routine = program
        .routines
        .iter_mut()
        .find(|r| r.name == "Echo")
        .unwrap();
    let MirStorageBase::Param(id) = routine.frame.params[0].base else {
        panic!()
    };
    routine.frame.parameter_homes = Some(vec![MirParamBinding {
        param: id,
        home: MirParamHome::Lanes(lanes),
    }]);
    routine.frame.fixed_zero_page.push(MirFixedZpSlot(0xa0));
    (routine.id, id)
}
const SOURCE: &str = "CARD input=$600,observed=$602\nCARD FUNC Echo(CARD value) RETURN(value)\nPROC Main() observed=Echo(input) RETURN\n";

#[atari_test::case]
fn mixed_lanes_execute_and_publish_only_the_real_memory_fragment() {
    for origin in [0x3000u16, 0x41c7] {
        for runtime in atari_test::runtimes!(crate::runtime::Runtime) {
            for text in [SOURCE.to_string(), SOURCE.replace('\n', "\r\n")] {
                let mut program = source(&text);
                let (owner, id) = bind(
                    &mut program,
                    vec![
                        MirParamLane::ZeroPage(MirFixedZpSlot(0xa0)),
                        MirParamLane::Reg(MirReg::X),
                    ],
                );
                super::super::verify_program(&program, MirPhase::PreMaterialization).unwrap();
                let program = super::super::materialize_program_with_origin_and_runtime(
                    program,
                    &super::super::Mir6502Config {
                        enable_small_leaf_inlining: false,
                        ..super::super::Mir6502Config::optimized()
                    },
                    origin,
                    runtime,
                )
                .unwrap();
                let layout = super::super::materialize::MaterializeLayout::new(&program, origin);
                let mut emitter =
                    crate::codegen::tracked_emitter::TrackedEmitter::with_origin(origin);
                let summary = super::super::emit::emit_program_with_physical_memory(
                    &program,
                    origin,
                    &mut emitter,
                    true,
                )
                .unwrap();
                let bytes = emitter.finish_with_relocations().unwrap().bytes;
                for (offset, expected) in [(0, Some(0xa0)), (1, None)] {
                    let mem = MirMem::Param { id, offset };
                    assert_eq!(layout.mem_address(owner, &mem), expected);
                    assert_eq!(summary.physical_memory.address(owner, &mem), expected);
                }
                let symbols: Vec<_> = summary
                    .storage_symbols
                    .iter()
                    .filter(|s| {
                        s.scope == crate::codegen::CodegenSymbolScope::Routine("Echo".into())
                    })
                    .collect();
                assert_eq!(symbols.len(), 1);
                assert_eq!(
                    (&*symbols[0].name, symbols[0].address, symbols[0].size),
                    ("value+0", 0xa0, 1)
                );
                let entry = summary
                    .routine_addresses
                    .iter()
                    .find(|r| r.name == "Main")
                    .unwrap()
                    .address;
                for low in 0..=255u16 {
                    let value = low | ((low ^ 0xa5) << 8);
                    let mut memory = [0x5au8; 65536];
                    memory[origin as usize..origin as usize + bytes.len()].copy_from_slice(&bytes);
                    memory[0x600..0x602].copy_from_slice(&value.to_le_bytes());
                    cpu::run_memory(&mut memory, entry as usize);
                    assert_eq!(&memory[0x602..0x604], &value.to_le_bytes());
                }
            }
        }
    }
}

#[test]
fn malformed_mixed_bindings_and_source_overlap_are_rejected() {
    for lanes in [
        vec![],
        vec![MirParamLane::ZeroPage(MirFixedZpSlot(0xa0))],
        vec![
            MirParamLane::Reg(MirReg::X),
            MirParamLane::ZeroPage(MirFixedZpSlot(0xa0)),
        ],
        vec![MirParamLane::ZeroPage(MirFixedZpSlot(0xa0)); 2],
        vec![
            MirParamLane::ZeroPage(MirFixedZpSlot(0xe0)),
            MirParamLane::Reg(MirReg::X),
        ],
    ] {
        let mut p = source(SOURCE);
        bind(&mut p, lanes);
        assert!(super::super::verify_program(&p, MirPhase::PreMaterialization).is_err());
    }
    let mut p = source(&format!("BYTE reserved=$A0\n{SOURCE}"));
    bind(
        &mut p,
        vec![
            MirParamLane::ZeroPage(MirFixedZpSlot(0xa0)),
            MirParamLane::Reg(MirReg::X),
        ],
    );
    assert!(
        super::super::verify_program(&p, MirPhase::PreMaterialization)
            .unwrap_err()
            .iter()
            .any(|d| d.message.contains("source-owned"))
    );
}

#[test]
fn mixed_register_clobber_cannot_fall_back_to_a_fictitious_address() {
    let mut p = source(SOURCE);
    let (owner, _) = bind(
        &mut p,
        vec![
            MirParamLane::ZeroPage(MirFixedZpSlot(0xa0)),
            MirParamLane::Reg(MirReg::X),
        ],
    );
    p.routines
        .iter_mut()
        .find(|r| r.id == owner)
        .unwrap()
        .blocks[0]
        .ops
        .insert(
            0,
            // An observable read cannot disappear as a dead constant write.
            MirOp::Load {
                dst: MirDef::Reg(MirReg::X),
                src: MirAddr::Direct(MirMem::Absolute(0xd20a)),
                width: MirWidth::Byte,
            },
        );
    assert!(
        super::super::materialize_program(p, &super::super::Mir6502Config::optimized()).is_err()
    );
}

const MIXED_FRAMES: &str = include_str!("../../../fixtures/runtime/mixed_parameter_frames.act");

#[atari_test::case]
fn leaf_trial_preserves_an_elided_argument_when_its_sibling_moves_to_zp() {
    use crate::mir6502::{self as mir, Mir6502Config, trace::Mir6502Trace};
    use crate::codegen::CodegenSymbolScope;
    use crate::runtime::Runtime;

    let text = MIXED_FRAMES.replace("\r\n", "\n");
    let config = Mir6502Config {
        enable_small_leaf_inlining: false,
        enable_cross_call_home_selection: false,
        ..Mir6502Config::optimized()
    };
    for (runtime, text) in [
        (Runtime::Standalone, text.clone()),
        (Runtime::ActionCart, text.replace('\n', "\r\n")),
    ] {
        if atari_test::standalone_only!() && runtime != Runtime::Standalone {
            continue;
        }
        let mut trace = Mir6502Trace::default();
        let output = mir::generate_output_with_trace(&nir(&text), 0x3000, &config, runtime, &mut trace)
            .unwrap();
        assert!(trace.events().iter().any(|event| event.kind == "parameter-home-result"
            && event.data["accepted"] == true));
        let symbols: Vec<_> = output.map.storage_symbols.iter()
            .filter(|symbol| symbol.scope == CodegenSymbolScope::Routine("Paint".into()))
            .collect();
        let x = symbols.iter().find(|symbol| symbol.name == "x").unwrap();
        assert!(x.address < 0x100);
        assert!(!symbols.iter().any(|symbol| symbol.name == "y"));
        let paint = output.routine_addresses.iter().find(|r| r.name == "Paint").unwrap();
        let start = usize::from(paint.address - output.origin);
        // STA x captures A, then TXA consumes y from its incoming ABI lane.
        assert_eq!(&output.bytes[start..start + 3], &[0x85, x.address as u8, 0x8a]);
    }
}

#[atari_test::case]
fn cross_call_trial_replays_the_mixed_frame_and_places_a_live_caller_home() {
    use crate::mir6502::{self as mir, Mir6502Config, trace::Mir6502Trace};
    use crate::runtime::Runtime;
    use crate::nir::ParamId;

    let input = nir(&MIXED_FRAMES.replace("\r\n", "\n"));
    let config = Mir6502Config { enable_small_leaf_inlining: false, ..Mir6502Config::optimized() };
    let session = Mir6502Trace::default();
    let trace = session.context();
    let runtime = Runtime::Standalone;
    let (_, resume) = mir::prepare_program_for_emission(&input, 0x3000, &config, runtime, &trace)
        .unwrap();
    let resume = resume.unwrap();
    let retained = Arc::new(resume.core.checkpoint.input.program.clone());
    let baseline = mir::preparation::resume_output(
        &input, &resume, (*retained).clone(), &config, 0x3000, runtime, &trace, None,
    ).unwrap();
    let paint_id = baseline.program.routines.iter().find(|r| r.name == "Paint").unwrap().id;
    let x = MirMem::Param { id: ParamId(0), offset: 0 };
    let y = MirMem::Param { id: ParamId(1), offset: 0 };
    let old_x = baseline.memory.address(paint_id, &x).unwrap();
    assert!(old_x >= 0x100);
    assert_eq!(baseline.memory.address(paint_id, &y), None);
    let proposal = cross_call::propose_configured(
        &retained, &baseline.program, Some(&baseline.memory), &config, 0x3000, &trace,
    ).unwrap();
    let selected = SelectedPlacement { input: Arc::clone(&retained), executable: baseline.clone() };
    let result = try_proposal(&input, selected, &resume, proposal, "cross-call-homes",
        &config, 0x3000, runtime, &trace);
    assert!(session.events().iter().any(|event| event.kind == "cross-call-home-result"
        && event.data["accepted"] == true));

    let paint = result.executable.program.routines.iter().find(|r| r.id == paint_id).unwrap();
    assert_eq!(paint.frame.parameter_home(ParamId(1)), Some(&MirParamHome::Registers(vec![MirReg::X])));
    let new_x = result.executable.memory.address(paint_id, &x).unwrap();
    assert!(new_x < 0x100);
    assert_eq!(result.executable.memory.address(paint_id, &y), None);
    let hold = result.executable.program.routines.iter().find(|r| r.name == "Hold").unwrap();
    let Some(MirParamHome::ZeroPage(keep)) = hold.frame.parameter_home(ParamId(0)) else {
        panic!("the caller's live word should have a ZP home");
    };
    assert!(!(u16::from(keep.0)..=u16::from(keep.0) + 1).contains(&new_x));

    for address in [old_x, new_x] {
        let mut observed = (*result.input).clone();
        observed.routines.iter_mut().find(|r| r.name == "Main").unwrap().blocks[0].ops.push(
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::Absolute(address)),
                width: MirWidth::Byte,
            },
        );
        let errors = physical::verify_relocation(&baseline, &result.executable, &retained, &observed)
            .unwrap_err();
        assert!(errors.iter().any(|error| error.message.contains("numeric observation overlaps")));

        // The same old and new addresses can be observed through a pointer
        // even if the selected instruction later loses its literal origin.
        let mut observed = (*result.input).clone();
        observed.routines.iter_mut().find(|r| r.name == "Main").unwrap().blocks[0].ops.push(
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Deref { ptr: MirValue::ConstU16(address), offset: 0 },
                width: MirWidth::Byte,
            },
        );
        let errors = physical::verify_relocation(&baseline, &result.executable, &retained, &observed)
            .unwrap_err();
        let reason = if address == old_x { "overlaps an old home" } else { "overlaps a proposed home" };
        assert!(errors.iter().any(|error| error.message.contains(reason)), "{errors:?}");
    }
}

#[test]
fn mixed_frame_discovery_requires_an_unclobbered_unexposed_register_argument() {
    use crate::nir::ParamId;

    let program = source(&MIXED_FRAMES.replace("\r\n", "\n"));
    let selected = super::super::materialize_program(
        program.clone(), &super::super::Mir6502Config::optimized(),
    ).unwrap();
    let selected = selected.routines.iter().find(|r| r.name == "Paint").unwrap();
    assert_eq!(selected.frame.params[1].base, MirStorageBase::ParamAbiOnly(ParamId(1)));
    let paint = program.routines.iter().position(|r| r.name == "Paint").unwrap();
    for blocker in [
        MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            src: MirAddr::Direct(MirMem::Absolute(0xd20a)),
            width: MirWidth::Byte,
        },
        MirOp::LeaAddr {
            dst: MirDef::VTemp(MirTempId(100)),
            target: MirMem::Param { id: ParamId(1), offset: 0 },
            width: MirWidth::Word,
        },
    ] {
        let mut changed = program.clone();
        changed.routines[paint].temps.push(MirTemp { id: MirTempId(100) });
        changed.routines[paint].blocks[0].ops.insert(0, blocker);
        let addresses = ObjectAddressControl::for_home_placement(&changed);
        assert!(zero_page::bindings(
            &zero_page::Pool::collect(&changed, &crate::mir6502::trace::Trace::disabled()),
            &changed.routines[paint], selected, &addresses, &BTreeSet::new(),
        ).is_none());
    }
}
