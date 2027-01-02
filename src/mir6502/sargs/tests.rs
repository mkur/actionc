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

#[atari_test::case]
fn sargs_binding_requires_exact_frame_position_and_canonical_effects() {
    for runtime in atari_test::runtimes!(Runtime) {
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
    }
}

#[atari_test::case]
fn sargs_generated_entry_has_a_relocated_copy_and_no_descriptor() {
    for runtime in atari_test::runtimes!(Runtime) {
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
            let entry = address(&p.routines[i].name);
            let copy = &output.bytes[(entry - origin) as usize..];
            assert_eq!(
                &copy[..12],
                &[
                    0x85, 0xa0, 0x86, 0xa1, 0x84, 0xa2, 0xa0, 4, 0xb9, 0xa0, 0, 0x99
                ]
            );
            assert_eq!(&copy[14..17], &[0x88, 0x10, 0xf7]);
            let listing = crate::compiler::artifacts::format_listing_with_boundaries(&output);
            assert!(!listing.contains("; SArgs descriptor"));
            assert!(!listing.contains("CaptureBreak") && !listing.contains("Capture_r"));
        }
    }
}

fn check_proof(p: MirProgram) -> Result<(), &'static str> {
    let t = Trace::disabled();
    let input = LateProgram::new(p, 0x3000);
    let view = input.view();
    let measured = view.measure(&t).expect("measure");
    let map = measured.protected_memory(&[input.program()], &t);
    proof::check(input.program(), &map, &t)
}

#[atari_test::case]
fn sargs_capture_depends_on_scratch_and_stack_but_not_the_error_vector() {
    for (rt, vector) in [(Runtime::Standalone, "$0B"), (Runtime::ActionCart, "$04CC")] {
        if atari_test::standalone_only!() && rt != Runtime::Standalone {
            continue;
        }
        assert_eq!(check_proof(program(SOURCE, rt)), Ok(()));
        let install = format!(
            "BYTE vector={vector}\n{}",
            SOURCE.replace("Receive(1", "vector=9 Receive(1")
        );
        assert_eq!(check_proof(program(&install, rt)), Ok(()));
        for address in ["$83", "$1F0"] {
            let observe = SOURCE
                .replace("BYTE out", &format!("BYTE alias={address}\nBYTE out"))
                .replace("out=a+d", "out=a+alias");
            assert!(check_proof(program(&observe, rt)).is_err());
        }
    }
}

#[atari_test::case]
fn sargs_scratch_proof_respects_the_canonical_fpp_workspace() {
    use crate::mir6502::late_cleanup::{row_reads::RowReads, scratch_read_aliases};

    let t = Trace::disabled();
    let input = LateProgram::new(program(SOURCE, Runtime::Standalone), 0x3000);
    let map = input
        .view()
        .measure(&t)
        .unwrap()
        .protected_memory(&[input.program()], &t);
    // Exercise the read proof directly, including calls the verifier would reject.
    let check = |call: MirOp, lanes: &[u16]| {
        let mut p = input.program().clone();
        let r = p.routines.iter_mut().find(|r| r.name == "Receive").unwrap();
        r.blocks[0].ops.insert(1, call);
        let aliases = scratch_read_aliases(&p, &map, &t);
        RowReads::new(&p, &map, &aliases).prove_lanes(lanes)
    };
    let service = MirAtariFppService::Multiply;
    assert_eq!(check(service.call(), &[0x82, 0x85, 0xd3]), Ok(()));
    for lane in [0xd4, 0xff] {
        assert_eq!(check(service.call(), &[0x82, lane]), Err("fpp-workspace"));
    }

    let mut stale = service.call();
    let MirOp::Call { effects, .. } = &mut stale else {
        unreachable!()
    };
    effects.memory_reads = MirMemoryEffect::None;
    assert_eq!(check(stale, &[0x82]), Err("opaque-call"));

    let mut lookalike = service.call();
    let MirOp::Call { target, .. } = &mut lookalike else {
        unreachable!()
    };
    *target = MirCallTarget::Builtin {
        name: service.name().into(),
        address: Some(service.address()),
    };
    assert_eq!(check(lookalike, &[0x82]), Err("opaque-call"));
}

#[atari_test::case]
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

#[atari_test::case]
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
    assert!(!listing.contains("Capture_r"));
}

#[test]
fn sargs_rejects_live_a_and_restores_only_live_descriptor_flags() {
    let mut p = program(SOURCE, Runtime::ActionCart);
    let r = p.routines.iter_mut().find(|r| r.name == "Receive").unwrap();
    r.blocks.truncate(1);
    r.blocks[0].ops.truncate(1);
    r.blocks[0].ops.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::Absolute(0x900)),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    r.blocks[0].terminator = MirTerminator::Return;
    assert!(continuation(r, Form::Direct).is_none());
    assert!(continuation(r, Form::Unrolled).is_some());
    r.blocks.push(MirBlock {
        id: MirBlockId(1),
        label: "done".into(),
        params: vec![],
        ops: vec![],
        terminator: MirTerminator::Return,
    });
    for flag in [MirFlagTest::CSet, MirFlagTest::VSet, MirFlagTest::NSet] {
        r.blocks[0].terminator = MirTerminator::Branch {
            cond: MirCond::FlagTest(flag.clone()),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(1)),
        };
        let restore = continuation(r, Form::Loop).unwrap();
        assert_eq!(restore.c, flag == MirFlagTest::CSet);
        assert_eq!(restore.v, flag == MirFlagTest::VSet);
        assert!(restore.supported(&(0x3000..0x8000)));
        assert!(restore.supported(&(0x8000..0x9000)));
        assert_eq!(restore.supported(&(0x7ff0..0x8010)), !restore.v);
    }
}
