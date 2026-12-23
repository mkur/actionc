use super::*;
use crate::{mir6502::*, runtime::Runtime};

pub(super) const SOURCE: &str = "BYTE out=$900
PROC Receive(BYTE a CARD b BYTE c,d) out=a+d RETURN
PROC Main() Receive(1,2,3,4) RETURN";

pub(super) fn program(source: &str, runtime: Runtime) -> MirProgram {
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

#[test]
fn sargs_generated_entry_has_a_relocated_copy_and_no_descriptor() {
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (p, i) = generated(runtime);
        for origin in [0x3000, 0x41c7] {
            let mut out = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(origin);
            let summary = emit::emit_program(&p, origin, &mut out).unwrap();
            let output = codegen_output(
                out.finish_with_relocations().unwrap(),
                origin,
                summary,
                runtime,
                &p,
            );
            let address = |name: &str| {
                output
                    .map
                    .routine_addresses
                    .iter()
                    .find(|r| r.name == name)
                    .unwrap()
                    .address
            };
            let name = format!("ACTION.RUNTIME.ACTIONC::Capture_r{}", p.routines[i].id.0);
            let entry = address(&name);
            let at = |addr: u16| &output.bytes[(addr - origin) as usize..];
            assert_eq!(
                &at(address("Receive"))[..3],
                &[0x20, entry as u8, (entry >> 8) as u8]
            );
            let copy = at(entry);
            assert_eq!(
                &copy[..12],
                &[
                    0x85, 0xa0, 0x86, 0xa1, 0x84, 0xa2, 0xa0, 4, 0xb9, 0xa0, 0, 0x99
                ]
            );
            assert_eq!(&copy[14..17], &[0x88, 0x10, 0xf7]);
            assert_eq!(address("ACTION.RUNTIME.ACTIONC::CaptureBreak"), entry + 17);
            let listing = crate::compiler::artifacts::format_listing_with_boundaries(&output);
            assert!(!listing.contains("; SArgs descriptor"));
            assert!(listing.contains("CaptureBreak"), "{listing}");
        }
    }
}

fn check_proof(p: MirProgram, runtime: Runtime, exits: bool) -> Result<(), &'static str> {
    let t = Trace::disabled();
    let input = LateProgram::new(p, 0x3000);
    let view = input.view();
    let measured = view.measure(&t).expect("measure");
    let map = measured.protected_memory(&[input.program()], &t);
    proof::check(
        input.program(),
        &map,
        &Mir6502Config {
            initial_error_handler_exits: exits,
            ..Mir6502Config::optimized()
        },
        runtime,
        &t,
    )
}

#[test]
fn sargs_proof_checks_handler_and_removed_scratch_for_both_providers() {
    for rt in [Runtime::Standalone, Runtime::ActionCart] {
        assert_eq!(check_proof(program(SOURCE, rt), rt, true), Ok(()));
        assert_eq!(
            check_proof(program(SOURCE, rt), rt, false),
            Err("break-vector")
        );
        let observe = SOURCE
            .replace("BYTE out", "BYTE alias=$83\nBYTE out")
            .replace("out=a+d", "out=a+alias");
        assert!(check_proof(program(&observe, rt), rt, true).is_err());
    }
}

#[test]
fn sargs_capture_allows_no_unproved_callback_or_vector_write() {
    for (rt, vector) in [(Runtime::Standalone, "$0B"), (Runtime::ActionCart, "$04CC")] {
        let install = format!(
            "BYTE vector={vector}\n{}",
            SOURCE.replace("Receive(1", "vector=9 Receive(1")
        );
        assert_eq!(
            check_proof(program(&install, rt), rt, true),
            Err("break-vector")
        );
    }
}

#[test]
fn sargs_scratch_overwrite_must_reach_the_join_on_both_paths() {
    let runtime = Runtime::Standalone;
    // Isolate the reaching-definition query from instruction selection.
    // These synthetic reads and stores have fixed addresses in every layout.
    use crate::mir6502::late_cleanup::{row_reads::RowReads, scratch_read_aliases};
    let t = Trace::disabled();
    let input = LateProgram::new(program(SOURCE, runtime), 0x3000);
    let view = input.view();
    let map = view
        .measure(&t)
        .unwrap()
        .protected_memory(&[input.program()], &t);
    let check = |p: &MirProgram| {
        let aliases = scratch_read_aliases(p, &map, &t);
        RowReads::new(p, &map, &aliases).prove_lanes(&[0x84])
    };
    let mut p = input.into_program();
    let r = p.routines.iter_mut().find(|r| r.name == "Receive").unwrap();
    let lane = MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x84)));
    let store = MirOp::Store {
        dst: lane.clone(),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let load = MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: lane,
        width: MirWidth::Byte,
    };
    let edge = |id| MirEdge::plain(MirBlockId(id));
    let block = |id, ops, terminator| MirBlock {
        id: MirBlockId(id),
        label: format!("arm{id}"),
        params: vec![],
        ops,
        terminator,
    };
    r.blocks.truncate(1);
    r.blocks[0].ops.truncate(1);
    r.blocks[0].terminator = MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::ZSet),
        then_edge: edge(101),
        else_edge: edge(102),
    };
    r.blocks.extend([
        block(101, vec![store.clone()], MirTerminator::Jump(edge(103))),
        block(102, vec![store], MirTerminator::Jump(edge(103))),
        block(103, vec![load], MirTerminator::Return),
    ]);
    assert_eq!(check(&p), Ok(()));
    let r = p.routines.iter_mut().find(|r| r.name == "Receive").unwrap();
    r.blocks[2].ops.clear();
    assert_eq!(check(&p), Err("incoming-read"));
}

#[test]
fn sargs_binding_controls_each_call_payload_independently() {
    let source = "BYTE out=$900
PROC Receive(BYTE a CARD b BYTE c,d) out=a+d RETURN
PROC Second(BYTE a CARD b BYTE c,d,e) out=a+e RETURN
PROC Main() Receive(1,2,3,4) Second(1,2,3,4,5) RETURN";
    let runtime = Runtime::Standalone;
    let mut p = program(source, runtime);
    let i = p.routines.iter().position(|r| r.name == "Receive").unwrap();
    let binding = bind(&p, &p.routines[i], Form::Loop).unwrap();
    let MirOp::SArgsCapture { generated, .. } = &mut p.routines[i].blocks[0].ops[0] else {
        unreachable!()
    };
    *generated = Some(binding);
    let origin = 0x3000;
    let mut out = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(origin);
    let summary = emit::emit_program(&p, origin, &mut out).unwrap();
    let output = codegen_output(
        out.finish_with_relocations().unwrap(),
        origin,
        summary,
        runtime,
        &p,
    );
    let listing = crate::compiler::artifacts::format_listing_with_boundaries(&output);
    assert_eq!(listing.matches("; SArgs descriptor").count(), 1);
    assert!(listing.contains("| copy 6 parameter bytes"));
    assert!(listing.contains("JSR.A proc_actionc_Capture_r"));
}
