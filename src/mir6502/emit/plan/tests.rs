use super::*;
use crate::{
    compiler::Runtime,
    mir6502::{self, Mir6502Config},
};

const SOURCE: &str =
    include_str!("../../../../docs/benchmarks/6502-selection-and-layout/forward.act");

fn program(source: &str, forward: bool, origin: u16) -> MirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    let nir = crate::nir::optimize_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap();
    let config = Mir6502Config {
        enable_parameter_home_selection: false,
        enable_late_private_store_cleanup: false,
        enable_argument_x_forwarding: forward,
        ..Mir6502Config::optimized()
    };
    mir6502::materialize_program_with_origin_and_runtime(
        mir6502::lower_program(&nir).unwrap(),
        &config,
        origin,
        Runtime::Standalone,
    )
    .unwrap()
}

fn fixture(forward: bool) -> MirProgram {
    program(&SOURCE.replace("\r\n", "\n"), forward, 0x3000)
}

#[test]
fn forwarding_inventory() {
    for forward in [false, true] {
        let mir = fixture(forward);
        let mut errors = Vec::new();
        let layout = MirObjectLayout::new(&mir, 0x3000, Some(0x3000), &mut errors);
        assert!(errors.is_empty());
        let blocks = select(&mir, &layout).unwrap();
        assert_eq!(blocks.len(), 3);
        let body = &blocks[1].items;
        assert!(matches!(body[0].form, Form::Byte(Byte::Sta(_))));
        assert!(matches!(
            body.last().unwrap().form,
            Form::Jump(Label::Routine(_))
        ));
        assert_eq!(
            body.iter().any(|item| item.form == Form::Byte(Byte::Tax)),
            forward
        );
        assert_eq!(
            body.iter()
                .map(|item| item.form.size_and_cycles().0)
                .sum::<u8>(),
            if forward { 9 } else { 11 }
        );
        assert!(!blocks[0].tail);
        let mut other = mir.clone();
        other.routines[0].blocks[0].ops[0] = MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        };
        assert!(matches!(
            select(&other, &layout),
            Err(Unsupported::Operation(Site { op: Some(0), .. }))
        ));
    }
}

#[test]
fn planned_and_tracked_states_match_at_each_instruction() {
    use crate::codegen::Emitter;
    let mut emitter = TrackedEmitter::with_origin(0x80);
    let mut writer = Emitter::with_origin(0x80);
    let mut state = FormState::default();
    let data = Absolute::output_relative(0x80);
    for (op, expected) in [
        (Byte::LdaImm(3), Byte::LdaImm(3)),
        (Byte::Sta(data.into()), Byte::Sta(Access::Absolute(data))),
        (Byte::Lda(data.into()), Byte::Omit),
        (Byte::LdyImm(3), Byte::LdyImm(3)),
        (Byte::LdyImm(4), Byte::Iny),
        (Byte::LdyImm(3), Byte::Dey),
        (Byte::LdyImm(3), Byte::Omit),
        (
            Byte::Lda(Absolute::new(0xff).into()),
            Byte::Lda(Access::ZeroPage(255)),
        ),
        (
            Byte::Lda(Absolute::new(0x100).into()),
            Byte::Lda(Access::Absolute(Absolute::new(256))),
        ),
    ] {
        match op {
            Byte::LdaImm(v) => emitter.emit_lda_imm(v),
            Byte::Sta(Access::Absolute(a)) => emitter.emit_sta_absolute(a),
            Byte::Lda(Access::Absolute(a)) => emitter.emit_lda_abs(a),
            Byte::Lda(Access::ZeroPage(a)) => emitter.emit_lda_abs(u16::from(a)),
            Byte::LdyImm(v) => emitter.emit_ldy_imm(v),
            _ => unreachable!(),
        }
        let chosen = state.select(op);
        assert_eq!(chosen, expected);
        let before = writer.position();
        chosen.write(&mut writer);
        assert_eq!(
            writer.position() - before,
            usize::from(Form::Byte(chosen).size_and_cycles().0)
        );
        assert_eq!(writer.position(), emitter.position());
        assert!(state.matches(&emitter));
    }
    emitter.compiler_barrier();
    Form::Barrier.choose(&mut state);
    assert!(state.matches(&emitter));
    for a in [data, Absolute::new(0xd200), Absolute::new(0xd200)] {
        let op = Byte::Lda(a.into());
        assert_eq!(state.select(op), op);
        op.write(&mut writer);
        emitter.emit_lda_abs(a);
        assert!(state.matches(&emitter));
    }
    assert_eq!(
        writer.finish_with_relocations().unwrap(),
        emitter.finish_with_relocations().unwrap()
    );
}

#[test]
fn fixed_placement_matches_both_origins() {
    for origin in [0x3000, 0x41c7] {
        let mir = program(&SOURCE.replace("\r\n", "\n"), true, origin);
        let plan = resolve(&mir, origin, &Trace::disabled()).unwrap();
        let mut out = TrackedEmitter::with_origin(origin);
        let summary = emit_program(&mir, origin, &mut out).unwrap();
        assert_eq!(plan.positions.ranges, summary.block_ranges);
        assert_eq!(plan.positions.payload, out.position());
        assert_eq!(plan.packaged_len(), out.position() + 12);
        assert_eq!(Some(plan.occupied_end), summary.occupied_end);
        assert_eq!(plan.layout.storage_symbols(&mir), summary.storage_symbols);
        for (region, address) in plan.regions.iter().zip(summary.routine_addresses) {
            assert_eq!(
                plan.positions.labels[&Label::Routine(region.routine.id)],
                usize::from(address.address - origin)
            );
        }
        assert_eq!(plan.positions.ends[0], [Form::Return]);
    }
}
