use super::*;
use crate::{
    compiler::Runtime,
    mir6502::{self, Mir6502Config},
};

const SOURCE: &str =
    include_str!("../../../../docs/benchmarks/6502-selection-and-layout/forward.act");

pub(super) fn program(source: &str, forward: bool, origin: u16) -> MirProgram {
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

fn branch_fixture(padding: usize, compound: bool) -> MirProgram {
    let mut mir = fixture(false);
    mir.routines.truncate(1);
    let r = &mut mir.routines[0];
    let mut block = r.blocks[0].clone();
    block.ops.clear();
    block.terminator = MirTerminator::Branch {
        cond: if compound {
            MirCond::AnyFlagTest([MirFlagTest::CClear, MirFlagTest::ZSet])
        } else {
            MirCond::FlagTest(MirFlagTest::ZSet)
        },
        then_edge: MirEdge::plain(MirBlockId(2)),
        else_edge: MirEdge::plain(MirBlockId(1)),
    };
    let mut space = block.clone();
    space.id = MirBlockId(1);
    space.label = "space".into();
    space.ops = vec![
        MirOp::Move {
            dst: MirDef::Reg(MirReg::X),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte
        };
        padding
    ];
    space.terminator = MirTerminator::Return;
    let mut target = space.clone();
    target.id = MirBlockId(2);
    target.label = "target".into();
    target.ops.truncate(1);
    r.blocks = vec![block, space, target];
    mir
}

#[test]
fn branch_positions_and_self_shortening() {
    for delta in [-129isize, -128, 127, 128] {
        let target = (202 + delta) as usize;
        assert_eq!(branch::displacement(200, target), i8::try_from(delta).ok());
        assert_eq!(branch_offset_fits(200, target), i8::try_from(delta).is_ok());
    }
    assert_eq!(branch::branch_cycles(0x30fc, 0, 4, true), 4);
    assert_eq!(branch::branch_cycles(0x30fc, 0, 4, false), 2);
    assert_eq!(branch::branch_cycles(0x3100, 0, 4, true), 3);
    for compound in [false, true] {
        for padding in [1, 124, 125, 126, 127, 128, 160] {
            let mir = branch_fixture(padding, compound);
            let counts = std::rc::Rc::default();
            let trace = Trace::with_counts(std::rc::Rc::clone(&counts));
            let plan = resolve(&mir, 0x30fc, &trace).unwrap();
            let mut out = TrackedEmitter::with_origin(0x30fc);
            let summary = emit_program(&mir, 0x30fc, &mut out).unwrap();
            assert_eq!(
                plan.positions.ranges, summary.block_ranges,
                "{compound} {padding}"
            );
            assert_eq!(plan.positions.payload, out.position());
            let counts = counts.borrow();
            assert!(!counts.contains_key("inner_emission_probes"));
            let trials = counts.get("plan_shortening_trials").copied().unwrap_or(0);
            if padding == 125 && !compound {
                assert!(trials > 0);
            }
            assert_eq!(
                counts["plan_region_visits"],
                3 * (counts["plan_relaxation_iterations"] + trials)
            );
        }
    }
}

fn with_deferred(mut mir: MirProgram) -> MirProgram {
    let global = &mut mir.globals[2];
    global.backing = MirGlobalBacking::Ordinary { offset: 0 };
    global.storage_size = 300;
    global.init = Some(MirGlobalInit::ZeroFill {
        bytes: 300,
        mutable: true,
        section: "bss".into(),
        array: Some(mir6502::ir::MirArrayGlobalFact {
            elem_size: 1,
            length: Some(300),
            pointer_backed: false,
            address_initializer: None,
        }),
    });
    mir
}

#[test]
fn coupled_layout_relocates_and_checks_limits() {
    let mir = with_deferred(fixture(true));
    let counts = std::rc::Rc::default();
    let trace = Trace::with_counts(std::rc::Rc::clone(&counts));
    let plan = resolve(&mir, 0xf5, &trace).unwrap();
    assert!(counts.borrow()["plan_reselected_blocks"] > 0);
    assert_eq!(
        plan.occupied_end,
        0xf5 + plan.positions.payload as u32 + 300
    );
    let mut out = TrackedEmitter::with_origin(0xf5);
    let summary = emit_program(&mir, 0xf5, &mut out).unwrap();
    assert_eq!(plan.layout.plan.skipped_ranges(), summary.skipped_ranges);
    assert_eq!(
        plan.relocations,
        out.finish_with_relocations().unwrap().relocations
    );
    assert_eq!(checked_address(1, -1), Ok(0));
    assert!(checked_address(0, -1).is_err());
    assert!(checked_address(65535, 1).is_err());
    assert!(matches!(
        solve(&mir, 0xf5, &trace, 1),
        Err(Unsupported::Convergence)
    ));
    assert!(matches!(
        resolve(&mir, 0xff00, &trace),
        Err(Unsupported::Overflow)
    ));
    assert!(!counts.borrow().contains_key("emission_invocations"));
}

#[test]
fn historical_references_use_the_new_placement() {
    let old = with_deferred(fixture(false));
    let new = with_deferred(fixture(true));
    let trace = Trace::disabled();
    let alias = resolve(&new, 0x3000, &trace)
        .unwrap()
        .layout
        .plan
        .skipped_ranges()[0]
        .start;
    let mut before = old.clone();
    let owner = before.routines[0].id;
    let removed = MirMem::Absolute(alias);
    before.routines[0].blocks[0].ops.extend([
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(removed.clone()),
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(removed.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
        },
    ]);
    for (mir, overlap) in [(&old, false), (&new, true)] {
        let facts = resolve(mir, 0x3000, &trace).unwrap().measurement();
        let planned = MeasuredInput {
            mir,
            origin: 0x3000,
            facts: &facts,
        };
        let input = PreEmission::new(mir, 0x3000);
        let reference = input.measure(&trace).unwrap();
        for witnesses in [&[mir, &before][..], &[&before, mir][..], &[mir][..]] {
            let memory = planned.protected_memory(witnesses, &trace);
            assert_eq!(memory, reference.protected_memory(witnesses, &trace));
            assert_eq!(memory.address(owner, &removed), Some(alias));
            assert_eq!(
                memory != planned.protected_memory(&[mir], &trace),
                witnesses.len() == 2
            );
            assert_eq!(memory.contains_write(alias, 1), overlap);
            assert_eq!(
                memory.program_image.as_ref().unwrap().end,
                facts.layout.plan.runtime_high_water(0x3000)
            );
        }
    }
}

#[test]
fn literal_machine_ranges_match_execution_intervals() {
    use crate::mir6502::ir::MirMachineBlock;
    let mut mir = branch_fixture(1, false);
    let id = MirMachineBlockId(0);
    mir.machine_blocks.push(MirMachineBlock {
        id,
        source_span: None,
        items: vec![MirMachineItem::Byte(0xea); 125],
    });
    mir.routines[0].blocks[1].ops = vec![MirOp::MachineBlock {
        id,
        effects: MirEffects::default(),
    }];
    let trace = Trace::disabled();
    let facts = resolve(&mir, 0x3000, &trace).unwrap().measurement();
    let planned = MeasuredInput {
        mir: &mir,
        origin: 0x3000,
        facts: &facts,
    };
    let input = PreEmission::new(&mir, 0x3000);
    let memory = planned.protected_memory(&[&mir], &trace);
    assert_eq!(
        memory,
        input
            .measure(&trace)
            .unwrap()
            .protected_memory(&[&mir], &trace)
    );
    assert_eq!(
        memory.machine_block_byte(mir.routines[0].id, id, 0),
        Some(vec![0x3002])
    );
}

#[atari_test::case]
fn encode_once_matches_all_artifacts() {
    for mir in [
        fixture(false),
        fixture(true),
        with_deferred(fixture(true)),
        branch_fixture(125, false),
        branch_fixture(127, true),
        branch_fixture(20, true),
    ] {
        for origin in [0x3000, 0x41c7] {
            let counts = std::rc::Rc::default();
            let trace = Trace::with_counts(std::rc::Rc::clone(&counts));
            let plan = resolve(&mir, origin, &trace).unwrap();
            assert!(!counts.borrow().contains_key("plan_encodings"));
            let actual = plan.encode(&trace).unwrap();
            assert_eq!(counts.borrow()["plan_encodings"], 1);
            let mut out = TrackedEmitter::with_origin(origin);
            let summary = emit_program(&mir, origin, &mut out).unwrap();
            let expected = mir6502::codegen_output(
                out.finish_with_relocations().unwrap(),
                origin,
                summary,
                Runtime::Standalone,
                &mir,
            );
            assert_eq!(actual, expected);
            let listing = crate::compiler::artifacts::format_listing_with_boundaries;
            assert_eq!(listing(&actual), listing(&expected));
        }
    }
}

#[test]
fn inconsistent_plan_is_never_published() {
    let mir = fixture(true);
    let trace = Trace::disabled();
    let mut plan = resolve(&mir, 0x3000, &trace).unwrap();
    plan.positions.ranges[0].2.end += 1;
    let err = plan.encode(&trace).unwrap_err();
    assert_eq!(
        err[0].routine.as_deref(),
        Some(mir.routines[0].name.as_str())
    );
    assert_eq!(
        err[0].block.as_deref(),
        Some(mir.routines[0].blocks[0].label.as_str())
    );
    plan.positions.ranges[0].2.end -= 1;
    plan.regions[1].items.last_mut().unwrap().form = Form::Jump(Label::Routine(mir.routines[2].id));
    assert!(
        plan.encode(&trace).unwrap_err()[0]
            .message
            .contains("relocation")
    );
}

// An immediately repeated LDY can disappear if the original flags survive.
// TAX kills those flags, undoing the two-byte saving on an absolute reload
// or causing growth when the captured argument lives on zero page.
fn repeat_y(mir: &mut MirProgram, zp: bool) {
    if zp {
        mir.routines[1]
            .frame
            .fixed_zero_page
            .push(MirFixedZpSlot(0xa0));
    }
    let ops = &mut mir.routines[1].blocks[0].ops;
    if zp {
        let home = MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xa0)));
        let MirOp::Store { dst, .. } = &mut ops[0] else {
            panic!()
        };
        *dst = home.clone();
        let MirOp::Load { src, .. } = &mut ops[2] else {
            panic!()
        };
        *src = home;
    }
    let y = MirOp::LoadImm {
        dst: MirDef::Reg(MirReg::Y),
        value: 7,
        width: MirWidth::Byte,
    };
    ops.insert(1, y.clone());
    ops.insert(0, y);
}

fn compare_selection(mir: &MirProgram, outcome: &str, plans: u64) -> MirProgram {
    let run = |enabled| {
        let trace = mir6502::trace::Mir6502Trace::default();
        let (selected, reasons) = mir6502::materialize::stats::capture(true, || {
            mir6502::materialize::argument_staging::x_forwarding::select_using(
                mir6502::LateProgram::new(mir.clone(), 0x3000),
                &Mir6502Config {
                    peephole_report: mir6502::MirPeepholeReportMode::PerRoutine,
                    ..Mir6502Config::optimized()
                },
                enabled,
                &trace.context(),
            )
            .unwrap()
        });
        let events = trace.events();
        let decision = events.iter().find(|e| e.kind == "selection").unwrap();
        assert_eq!(decision.data["outcome"], outcome);
        let work = trace.manifest()["work"].clone();

        (
            selected.into_program(),
            (decision.data.clone(), reasons),
            work,
        )
    };
    let (reference, expected, old) = run(false);
    let (actual, decision, new) = run(true);
    assert_eq!(actual, reference);
    assert_eq!(decision, expected);
    assert_eq!(
        new["selector_plan_measurements"]
            .as_u64()
            .unwrap_or_default(),
        plans
    );
    assert_eq!(new["plan_form_passes"].as_u64().unwrap_or_default(), plans);
    assert_eq!(new["plan_coverage_checks"], 1);
    assert_eq!(
        new["x_plan_unsupported"].as_u64().unwrap_or_default(),
        u64::from(plans == 0)
    );
    assert_eq!(
        old["selector_measurement_requests"],
        new["selector_measurement_requests"]
    );
    assert_eq!(
        old["selector_measurement_hits"],
        new["selector_measurement_hits"]
    );
    for counter in ["emission_invocations", "byte_encodings", "sizing_walks"] {
        assert_eq!(
            old[counter].as_u64().unwrap() - new[counter].as_u64().unwrap(),
            if counter == "sizing_walks" {
                plans * 2
            } else {
                plans
            }
        );
    }
    actual
}

#[test]
fn x_forwarding_measures_real_wins_ties_and_growth() {
    for case in 0..3 {
        let mut mir = fixture(false);
        if case != 0 {
            repeat_y(&mut mir, case == 2);
            PreEmission::new(&mir, 0x3000).verify().unwrap();
        }
        // Establish the actual proposed delta independently of the verdict.
        use mir6502::analysis::{argument_x_forwarding as facts, sites::MirSite};
        let mut proposal = mir.clone();
        let r = &mut proposal.routines[1];
        let shape = facts::shape(
            r,
            MirSite::Op {
                block: r.blocks[0].id,
                op_index: usize::from(case != 0),
            },
        )
        .unwrap();
        let replacement = facts::replacement(r, &shape).unwrap();
        r.blocks[0].ops.splice(shape.range(), replacement);
        let trace = Trace::disabled();
        let old = PreEmission::new(&mir, 0x3000);
        let trial = PreEmission::new(&proposal, 0x3000);
        let planned = PreEmission::new(&proposal, 0x3000).x_trial(true);
        let reference = trial.measure(&trace).unwrap();
        let facts = planned.measure(&trace).unwrap();
        assert_eq!(
            reference.bytes() as isize - old.measure(&trace).unwrap().bytes() as isize,
            [-2, 0, 1][case]
        );
        assert_eq!(facts.bytes(), reference.bytes());
        assert_eq!(facts.block_ranges(), reference.block_ranges());
        assert_eq!(
            facts.physical_memory(&[&mir], &trace),
            reference.physical_memory(&[&mir], &trace)
        );
        let selected = compare_selection(&mir, if case == 0 { "accepted" } else { "rejected" }, 1);
        assert_eq!(selected != mir, case == 0);
    }
}

#[test]
fn x_forwarding_restores_growth_and_prices_the_surviving_subset() {
    let mut mir = fixture(false);
    let mut sibling = mir.routines[1].clone();
    sibling.id = RoutineId(3);
    sibling.name = "Sibling".into();
    mir.routines.push(sibling);
    repeat_y(&mut mir, true);
    PreEmission::new(&mir, 0x3000).verify().unwrap();
    let selected = compare_selection(&mir, "partial", 2);
    assert_eq!(selected.routines[1], mir.routines[1]);
    assert_ne!(selected.routines[3], mir.routines[3]);
}

#[test]
fn x_forwarding_unsupported_shape_uses_only_the_ordinary_writer() {
    let mut mir = fixture(false);
    mir.routines[2].blocks[0].ops.insert(
        0,
        MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    );
    compare_selection(&mir, "accepted", 0);
}

#[test]
fn x_forwarding_smaller_image_cannot_override_a_changed_callee_exit() {
    use mir6502::{
        analysis::known_callees::MirKnownCalleeSummaries as Summaries,
        materialize::argument_staging::x_forwarding::exits_preserved,
    };
    let before = fixture(false);
    let mut after = fixture(true);
    let id = before.routines[0].id;
    let old = Summaries::analyze_for_rewriting(&before);
    assert!(exits_preserved(
        &old,
        &Summaries::analyze_for_rewriting(&after),
        id
    ));
    // Replace the callee's final store by a load defining N/Z.
    *after.routines[0].blocks[0].ops.last_mut().unwrap() = MirOp::LoadImm {
        dst: MirDef::Reg(MirReg::Y),
        value: 0,
        width: MirWidth::Byte,
    };
    let trace = Trace::disabled();
    for plan in [false, true] {
        let candidate = PreEmission::new(&after, 0x3000).x_trial(plan);
        assert!(
            candidate.measure(&trace).unwrap().bytes()
                < PreEmission::new(&before, 0x3000)
                    .measure(&trace)
                    .unwrap()
                    .bytes()
        );
    }
    assert!(!exits_preserved(
        &old,
        &Summaries::analyze_for_rewriting(&after),
        id
    ));
}

#[test]
fn forwarding_fixture_accepts_both_host_line_endings() {
    let lf = SOURCE.replace("\r\n", "\n");
    assert_eq!(
        program(&lf, false, 0x3000),
        program(&lf.replace('\n', "\r\n"), false, 0x3000)
    );
}

#[atari_test::case]
fn linked_layout_does_not_reuse_a_partially_emitted_block() {
    let mut mir = program("PROC Main() RETURN", false, 0x3000);
    // A register is not a legal right operand for 6502 ORA. The first
    // pass can emit the load but must not cache it as the whole operation.
    mir.routines[0].blocks[0].ops.push(MirOp::Binary {
        op: MirBinaryOp::Or,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::ConstU8(1),
        right: MirValue::Def(MirDef::Reg(MirReg::X)),
        width: MirWidth::Byte,
        carry_in: None,
        carry_out: mir6502::MirCarryOut::Ignore,
    });
    let input = PreEmission::new(&mir, 0x3000);
    let errors = link(&input, View::Plain, &Trace::disabled(), None, None)
        .err()
        .expect("an unsupported operand must fail the linked layout");
    assert!(
        errors
            .iter()
            .any(|e| e.message == "binary right source is not emit-ready"),
        "{errors:?}"
    );
}

#[atari_test::case]
fn linked_form_stream_matches_ordinary_physical_output() {
    let source = include_str!("../../../../fixtures/runtime/argument_x_forwarding.act")
        .replace("\r\n", "\n");
    for mir in [
        fixture(false),
        fixture(true),
        with_deferred(fixture(true)),
        program(&source, true, 0x3000),
        branch_fixture(126, true),
    ] {
        for origin in [0x3000, 0x41c7] {
            let input = PreEmission::new(&mir, origin);
            let mut out = TrackedEmitter::with_origin(origin);
            let reference =
                emit_input(&input, &mut out, true, &[&mir], &Trace::disabled()).unwrap();
            let counts = std::rc::Rc::default();
            let (mut plan, selected, _) = link(
                &input,
                View::Physical(&[&mir], false),
                &Trace::with_counts(std::rc::Rc::clone(&counts)),
                None,
                None,
            )
            .unwrap();
            let expected = out.finish_with_relocations().unwrap();
            assert_eq!(plan.checked_relocations().unwrap(), expected.relocations);
            assert_eq!(selected.block_ranges, reference.block_ranges);
            assert_eq!(selected.physical_memory, reference.physical_memory);
            assert_eq!(selected.terminators, reference.terminators);
            let actual = mir6502::codegen_output(
                plan.finish_with_relocations().unwrap(),
                origin,
                selected,
                Runtime::Standalone,
                &mir,
            );
            let expected =
                mir6502::codegen_output(expected, origin, reference, Runtime::Standalone, &mir);
            assert_eq!(actual, expected);
            assert_eq!(counts.borrow()["plan_form_passes"], 1);
            assert!(!counts.borrow().contains_key("sizing_walks"));
        }
    }
}

#[atari_test::case]
fn linked_selector_keeps_evidence_on_exact_owner_only() {
    let source = include_str!("../../../../fixtures/runtime/argument_x_forwarding.act")
        .replace("\r\n", "\n");
    let mir = program(&source, true, 0x3000);
    let counts = std::rc::Rc::default();
    let mut trace = Trace::with_counts(std::rc::Rc::clone(&counts));
    trace.planned = true;
    let owner = mir6502::LateProgram::new(mir.clone(), 0x3000);
    let reference = PreEmission::new(&mir, 0x3000);
    let ordinary = reference.measure(&Trace::disabled()).unwrap();
    let view = owner.view();
    let actual = view.measure(&trace).unwrap();
    assert_eq!(ordinary.bytes(), actual.bytes());
    assert_eq!(
        ordinary.protected_memory(&[&mir], &Trace::disabled()),
        actual.protected_memory(&[&mir], &trace)
    );
    assert_eq!(
        view.image_size(Runtime::Standalone, &trace),
        Some(crate::codegen::load_file_len(ordinary.bytes()))
    );
    assert!(owner.proposal(mir.clone()).view().measure(&trace).is_some());
    assert!(PreEmission::new(&mir, 0x4100).measure(&trace).is_some());
    let counts = counts.borrow();
    assert_eq!(counts["selector_plan_measurements"], 3);
    assert_eq!(counts["selector_measurement_hits"], 1);
    assert!(!counts.contains_key("byte_encodings"));
}

#[atari_test::case]
fn standalone_suffix_exact_cost_and_fixups_match_fresh_emission() {
    let before = fixture(false);
    let after = fixture(true);
    let mut trace = Trace::disabled();
    trace.planned = true;
    trace.transaction = Some(Default::default());
    let tx = trace.transaction.as_ref().unwrap();
    tx.core().unwrap();
    freeze(&before, 0x3000, &trace).unwrap();
    let input = PreEmission::new(&after, 0x3000);
    let delta = price_suffix(&PreEmission::new(&before, 0x3000), &input, &trace).unwrap();
    assert!(tx.available());
    let (stream, summary, _) =
        link(&input, View::Physical(&[&after], false), &trace, None, None).unwrap();
    let mut expected = TrackedEmitter::with_origin(0x3000);
    let ordinary = emit_input(&input, &mut expected, true, &[&after], &Trace::disabled()).unwrap();
    let mut control = TrackedEmitter::with_origin(0x3000);
    emit_program(&before, 0x3000, &mut control).unwrap();
    assert_eq!(
        delta,
        expected.position() as isize - control.position() as isize
    );
    assert_eq!(summary.block_ranges, ordinary.block_ranges);
    assert_eq!(summary.physical_memory, ordinary.physical_memory);
    assert_eq!(summary.occupied_end, ordinary.occupied_end);
    assert_eq!(
        stream.finish_with_relocations().unwrap(),
        expected.finish_with_relocations().unwrap()
    );
}

fn regional_input(mir: &MirProgram, origin: u16) -> (Trace, mir6502::trace::Mir6502Trace) {
    use mir6502::selection::{planning::Policy, transaction::Edit};
    let journal = mir6502::trace::Mir6502Trace::default();
    let mut trace = journal.context().for_edit(Edit::Late(
        mir6502::late_cleanup::preservation::Family::ArgumentXForwarding,
    ));
    trace.planned = true;
    trace.policy = Policy::Local;
    trace.transaction = Some(Default::default());
    trace.transaction.as_ref().unwrap().core().unwrap();
    freeze(mir, origin, &trace).unwrap();
    (trace, journal)
}

#[atari_test::case]
fn standalone_regional_forwarding_prices_saving_tie_and_growth() {
    for case in 0..3 {
        let mut mir = fixture(false);
        if case > 0 {
            repeat_y(&mut mir, case == 2);
        }
        let (trace, journal) = regional_input(&mir, 0x3000);
        let selected = mir6502::materialize::argument_staging::x_forwarding::select_costed_traced(
            mir6502::LateProgram::new(mir.clone(), 0x3000),
            &Mir6502Config::optimized(),
            Runtime::Standalone,
            &trace,
        )
        .unwrap();
        trace.retain_measurement(selected.program());
        assert_eq!(*selected.program() != mir, case == 0);
        let tx = trace.transaction.as_ref().unwrap();
        assert_eq!(tx.plans.borrow()[0].input().0, selected.program());
        assert!(tx.available());
        let work = &journal.manifest()["work"];
        assert_eq!(work["regional_exact"], 1);
        assert_eq!(work["plan_layout_solves"], 1);
    }
}

fn compare_regional_relocation(before: &MirProgram, after: &MirProgram, origin: u16) {
    let (trace, journal) = regional_input(before, origin);
    let input = PreEmission::new(after, origin);
    trace.authorize_measurement(&input).unwrap();
    let (forms, measured, _) =
        link(&input, View::Physical(&[before], false), &trace, None, None).unwrap();
    let mut output = TrackedEmitter::with_origin(origin);
    let full = emit_input(&input, &mut output, true, &[before], &Trace::disabled()).unwrap();
    assert_eq!(measured.block_ranges, full.block_ranges);
    assert_eq!(measured.skipped_ranges, full.skipped_ranges);
    assert_eq!(measured.physical_memory, full.physical_memory);
    assert_eq!(measured.occupied_end, full.occupied_end);
    assert_eq!(
        forms.finish_with_relocations().unwrap(),
        output.finish_with_relocations().unwrap()
    );
    assert_eq!(journal.manifest()["work"]["plan_layout_solves"], 1);
}

#[atari_test::case]
fn standalone_regional_deferred_coverage_counts_shared_blocks_in_edited_routines() {
    let origin = 0x30fc;
    let before = program(
        "BYTE ARRAY buffer(512) BYTE flag=$0600,out=$0601
         PROC Touch=*() [$60]
         PROC Draw() IF flag THEN out=3 ELSE out=5 FI RETURN
         PROC Main() Touch() Draw() out=buffer(0) RETURN",
        false,
        origin,
    );
    // Main must rebind the array address and Touch is machine code. Only
    // unchanged blocks inside Draw can keep the selection regional.
    let extra = MirOp::LoadImm {
        dst: MirDef::Reg(MirReg::X),
        value: 7,
        width: MirWidth::Byte,
    };
    let mut after = before.clone();
    let draw = &mut after.routines[1];
    assert!(draw.blocks.len() > 1);
    draw.blocks[0].ops.insert(0, extra.clone());
    compare_regional_relocation(&before, &after, origin);
    compare_regional_relocation(&after, &before, origin);

    // Editing every block leaves only the machine body and a deferred user.
    for block in &mut after.routines[1].blocks[1..] {
        block.ops.insert(0, extra.clone());
    }
    let (trace, journal) = regional_input(&before, origin);
    let input = PreEmission::new(&after, origin);
    assert!(trace.authorize_measurement(&input).is_err());
    assert_eq!(
        journal.manifest()["work"]["regional_open_deferred_coverage"],
        1
    );
}

#[atari_test::case]
fn standalone_regional_scaled_y_state_ends_at_the_routine_boundary() {
    let before = fixture(false);
    let mut after = before.clone();
    let consumer = MirAddressConsumer::ScaledIndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(0xac),
    });
    after.routines[0].blocks[0].ops.extend([
        MirOp::MaterializeIndexedAddress {
            consumer,
            base: MirValue::ConstU16(0x4000),
            index: MirValue::ConstU8(3),
            scale: 2,
        },
        MirOp::LoadIndirect {
            consumer,
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        },
    ]);
    compare_regional_relocation(&before, &after, 0x3000);
    compare_regional_relocation(&after, &before, 0x3000);
}

#[atari_test::case]
fn standalone_regional_relocation_moves_deferred_data_and_machine_bytes() {
    let before = with_deferred(fixture(false));
    let after = with_deferred(fixture(true));
    compare_regional_relocation(&before, &after, 0x30fc);
    let add_machine = |mut mir: MirProgram| {
        let id = MirMachineBlockId(0);
        mir.machine_blocks.push(mir6502::ir::MirMachineBlock {
            id,
            source_span: None,
            items: vec![MirMachineItem::Byte(0xea); 3],
        });
        mir.routines.last_mut().unwrap().blocks[0].ops.insert(
            0,
            MirOp::MachineBlock {
                id,
                effects: MirEffects::default(),
            },
        );
        mir
    };
    compare_regional_relocation(
        &add_machine(fixture(false)),
        &add_machine(fixture(true)),
        0x41c7,
    );
}

#[atari_test::case]
fn standalone_regional_relocation_relaxes_changed_conditional_transfers() {
    let make = |padding| {
        let mut mir = fixture(false);
        mir.routines[0] = branch_fixture(padding, false).routines.remove(0);
        mir
    };
    let short = make(125);
    let long = make(128);
    compare_regional_relocation(&short, &long, 0x30fc);
    compare_regional_relocation(&long, &short, 0x30fc);
}
