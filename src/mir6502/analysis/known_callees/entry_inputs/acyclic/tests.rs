use super::*;
use crate::mir6502::ir::*;

fn load(value: u16) -> MirOp {
    MirOp::LoadImm { dst: MirDef::Reg(MirReg::A), value, width: MirWidth::Byte }
}
fn read(slot: u8) -> MirOp {
    MirOp::Load { dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))), width: MirWidth::Byte }
}
fn store(slot: u8) -> MirOp {
    MirOp::Store { dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
        src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte }
}
fn call(target: u32) -> MirOp {
    MirOp::Call { target: MirCallTarget::Routine(RoutineId(target)), args: vec![], result: None,
        additional_results: vec![], effects: MirEffects::default(),
        abi: MirCallAbi { library: None, params: vec![], result: None, additional_results: vec![],
            clobbers: crate::mir6502::abi::action_call_clobbers(), preserves: MirRegisterSet::default() } }
}
fn block(id: u32, ops: Vec<MirOp>, terminator: MirTerminator) -> MirBlock {
    MirBlock { id: MirBlockId(id), label: format!("b{id}"), params: vec![], ops, terminator }
}
fn branch(then_block: u32, else_block: u32) -> MirTerminator {
    MirTerminator::Branch { cond: MirCond::FlagTest(MirFlagTest::ZSet),
        then_edge: MirEdge::plain(MirBlockId(then_block)), else_edge: MirEdge::plain(MirBlockId(else_block)) }
}
fn program() -> MirProgram {
    let bodies = [vec![load(7), store(0xa0)], vec![call(0), read(0xa0)],
        vec![call(0), read(0xa0)], vec![call(1), call(2), read(0xa0)]];
    MirProgram { statics: vec![], globals: vec![], machine_blocks: vec![], runtime_helpers: vec![],
        routines: bodies.into_iter().enumerate().map(|(id, ops)| MirRoutine {
            id: RoutineId(id as u32), name: format!("R{id}"), abi: MirRoutineAbi::Action,
            inline: Default::default(), direct_result_abi: Some(MirDirectResultAbi::Scalar(crate::mir6502::ir::MirAbiIntegerWidth::Byte)),
            scalar_signature: Some(MirScalarSignature {
                params: vec![], result: vec![MirWidth::Byte] }),
            frame: MirFrame { direct_parameter_abi: Some(vec![]), ..Default::default() },
            temps: vec![], blocks: vec![block(0, ops, MirTerminator::Return)], effects: MirEffects::default(),
        }).collect() }
}
fn fact(p: &MirProgram) -> Arc<MirCalleeEntryFact> {
    MirAcyclicEntryAnalysis::new(p).analyze(RoutineId(3)).unwrap()
}

#[test]
fn acyclic_entries_compose_diamonds_results_and_transitive_freshness() {
    for abi in [MirRoutineAbi::Action, MirRoutineAbi::ActionObservable] {
        let mut p = program();
        p.routines[1].abi = abi;
        let mut context = MirAcyclicEntryAnalysis::new(&p);
        let f = context.analyze(RoutineId(3)).unwrap();
        assert_eq!(context.entries.len(), 4);
        assert!(Arc::ptr_eq(&f, &context.analyze(RoutineId(3)).unwrap()));
        assert!(f.inputs.fixed.is_empty(), "{:?}", f.inputs);
        assert!(!f.inputs.flags.any() && !f.inputs.registers.sp);
        assert_eq!(f.defined_results, BTreeSet::from([0xa0]));
        assert!(f.is_current(&p, MirCalleeEntryStage::ActualEntry));
        assert!(!f.is_current(&p, MirCalleeEntryStage::PlannedCapture));
        assert!(MirCalleeEntryFact::analyze(&p, RoutineId(1), MirCalleeEntryStage::PlannedCapture).is_none());
        for mutation in 0..4 {
            let mut changed = p.clone();
            let leaf = &mut changed.routines[0];
            match mutation {
                0 => leaf.blocks[0].ops.insert(0, read(0xe8)),
                1 => leaf.frame.fixed_zero_page.push(MirFixedZpSlot(0xe8)),
                2 => leaf.abi = MirRoutineAbi::ActionObservable,
                _ => leaf.frame.direct_parameter_abi = None,
            }
            assert!(!f.is_current(&changed, MirCalleeEntryStage::ActualEntry));
        }
        // Removing the typed guarantee or making the result store conditional
        // must not let an incidental/may-write erase the outer dependency.
        let mut untyped = p.clone();
        untyped.routines[0].direct_result_abi = None;
        assert!(fact(&untyped).inputs.fixed.contains(&0xa0));
        let mut conditional = p.clone();
        conditional.routines[0].blocks = vec![
            block(0, vec![load(7)], branch(1, 2)),
            block(1, vec![store(0xa0)], MirTerminator::Return),
            block(2, vec![], MirTerminator::Return),
        ];
        assert!(fact(&conditional).inputs.fixed.contains(&0xa0));
    }
}

mod results;
mod assembly;

#[test]
fn reviewed_inline_entry_composes_native_calls_and_conditional_definitions() {
    use crate::asm6502::InlineAsmRelocationKind;
    use crate::foreign::ForeignSymbolUse;

    let mut p = program();
    let id = MirMachineBlockId(0);
    let operand = |address, symbol_use| MirMachineItem::Relocation {
        kind: InlineAsmRelocationKind::Byte8,
        target: MirInlineAsmTarget::Absolute(address),
        addend: 0,
        requires_zero_page: true,
        symbol_use: Some(symbol_use),
        span: crate::source::Span { start: 0, end: 0 },
    };
    p.machine_blocks.push(MirMachineBlock {
        id,
        source_span: None,
        items: vec![
            MirMachineItem::Byte(0xa5), operand(0xe8, ForeignSymbolUse::Read),
            MirMachineItem::Byte(0xf0), MirMachineItem::Byte(2),
            MirMachineItem::Byte(0x85), operand(0xe9, ForeignSymbolUse::Write),
        ],
    });
    let mixed = &mut p.routines[1];
    mixed.frame.contains_source_asm = true;
    mixed.effects.opaque = true;
    mixed.frame.block_reviews.insert(id, crate::callee6502::block::Review {
        fingerprint: 0,
        clobbers: crate::ast::AnnotationRegisterSet { a: true, ..Default::default() },
        reads_through: None,
        writes_through: None,
        patched: None,
    });
    mixed.frame.block_reviews.get_mut(&id).unwrap().fingerprint =
        block_fingerprint(mixed, &p.machine_blocks[0]).unwrap();
    mixed.blocks = vec![
        block(0, vec![load(1)], branch(1, 2)),
        block(1, vec![store(0xe8)], MirTerminator::Jump(MirEdge::plain(MirBlockId(2)))),
        block(2, vec![
            call(0),
            MirOp::MachineBlock { id, effects: MirEffects { opaque: true, ..Default::default() } },
            read(0xe9),
        ], MirTerminator::Return),
    ];
    let origin = 0x3000;
    let analyze = |p: &MirProgram| MirAcyclicEntryAnalysis::at_origin(p, origin).analyze(RoutineId(3));
    let fact = analyze(&p).unwrap();
    assert_eq!(fact.inputs.fixed, BTreeSet::from([0xe8, 0xe9]));
    assert!(!fact.inputs.flags.any());
    let mut terminal = p.clone();
    let blocks = &mut terminal.routines[1].blocks;
    blocks[0].terminator = branch(1, 3);
    blocks[2].terminator = MirTerminator::Jump(MirEdge::plain(MirBlockId(2)));
    blocks.push(block(3, vec![], MirTerminator::Return));
    let exits = MirKnownCalleeSummaries::analyze_for_source_homes(&terminal, origin);
    assert!(exits.get(RoutineId(1)).unwrap().writes()
        .preserves_fixed_byte(MirFixedZpSlot(0xe9), exits.fixed_storage()));
    assert!(analyze(&terminal).unwrap().inputs.fixed.contains(&0xe9));

    p.routines[1].blocks[0].ops.push(store(0xe8));
    let fact = analyze(&p).unwrap();
    assert_eq!(fact.inputs.fixed, BTreeSet::from([0xe9]));
    assert!(fact.is_current_for_layout(&p, MirCalleeEntryStage::ActualEntry, true));
    p.machine_blocks[0].items[2] = MirMachineItem::Byte(0xd0);
    assert!(!fact.is_current_for_layout(&p, MirCalleeEntryStage::ActualEntry, true));
    assert!(analyze(&p).is_none());
}

#[test]
fn literal_capture_composes_with_the_native_entry_and_exit() {
    use crate::mir6502::analysis::known_callees::MirKnownCalleeSummaries;

    let mut p = program();
    let id = MirMachineBlockId(0);
    p.machine_blocks.push(MirMachineBlock {
        id,
        source_span: None,
        items: vec![
            MirMachineItem::Word(0xe485), // STA $E4
            MirMachineItem::Byte(0x86),
            MirMachineItem::Byte(0xe5),   // STX $E5
            MirMachineItem::Word(0xe684), // STY $E6
        ],
    });
    p.routines[0].blocks[0].ops = vec![
        MirOp::MachineBlock {
            id,
            effects: MirEffects {
                opaque: true,
                ..Default::default()
            },
        },
        read(0xe5),
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(0),
            width: MirWidth::Byte,
            carry_in: Some(MirCarryIn::FromPrevious),
            carry_out: MirCarryOut::Produce,
        },
        store(0xa0),
    ];
    let target = RoutineId(0);
    let origin = 0x3000;
    let fact = MirAcyclicEntryAnalysis::at_origin(&p, origin)
        .analyze(target)
        .unwrap();
    assert!(fact.inputs.registers.a && fact.inputs.registers.x && fact.inputs.registers.y);
    assert!(fact.inputs.flags.c, "the capture preserves incoming carry");
    assert!(
        fact.inputs.fixed.is_empty(),
        "STX defines the byte read by the body"
    );
    assert_eq!(fact.defined_results, BTreeSet::from([0xa0]));
    assert!(fact.is_current_for_layout(&p, MirCalleeEntryStage::ActualEntry, true));
    let exits = MirKnownCalleeSummaries::analyze_for_source_homes(&p, origin);
    let writes = exits.get(target).unwrap().writes();
    for slot in [0xa0, 0xe4, 0xe5, 0xe6] {
        assert!(!writes.preserves_fixed_byte(MirFixedZpSlot(slot), exits.fixed_storage()));
    }
    assert!(writes.preserves_fixed_byte(MirFixedZpSlot(0xe7), exits.fixed_storage()));
    assert!(
        MirAcyclicEntryAnalysis::at_origin(&p, 0)
            .analyze(target)
            .is_none()
    );

    for items in [
        vec![MirMachineItem::Word(0xe495)], // indexed STA
        vec![MirMachineItem::Byte(0x85)],   // truncated STA
        vec![MirMachineItem::Byte(0x60)],   // RTS before the native body
    ] {
        let mut changed = p.clone();
        changed.machine_blocks[0].items = items;
        assert!(!fact.is_current_for_layout(&changed, MirCalleeEntryStage::ActualEntry, true));
        assert!(
            MirAcyclicEntryAnalysis::at_origin(&changed, origin)
                .analyze(target)
                .is_none()
        );
        let exits = MirKnownCalleeSummaries::analyze_for_source_homes(&changed, origin);
        assert!(
            !exits
                .get(target)
                .unwrap()
                .writes()
                .preserves_fixed_byte(MirFixedZpSlot(0xe7), exits.fixed_storage())
        );
    }
    p.routines[0].frame.contains_source_asm = true;
    assert!(
        MirAcyclicEntryAnalysis::at_origin(&p, origin)
            .analyze(target)
            .is_none()
    );
}

#[test]
fn acyclic_entry_requirements_follow_setup_on_every_path() {
    let mut p = program();
    let adc = |carry_in| MirOp::Binary { op: MirBinaryOp::Add, dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)), right: MirValue::ConstU8(0),
        width: MirWidth::Byte, carry_in: Some(carry_in), carry_out: MirCarryOut::Produce };
    p.routines[0].blocks[0].ops = vec![read(0xe8), adc(MirCarryIn::FromPrevious), store(0xa0)];
    let f = fact(&p);
    assert!(f.inputs.fixed.contains(&0xe8) && f.inputs.flags.c);
    // The same leaf is reached through both arms of the diamond. Initialize
    // the requirement in each middle routine, not just one cached call site.
    for index in [1, 2] {
        p.routines[index].blocks[0].ops.splice(0..0, [load(1), store(0xe8), adc(MirCarryIn::Clear)]);
    }
    assert!(!fact(&p).inputs.flags.c);
    assert!(!fact(&p).inputs.fixed.contains(&0xe8));
    p.routines[1].blocks = vec![
        block(0, vec![load(1)], branch(1, 2)),
        block(1, vec![store(0xe8), adc(MirCarryIn::Clear)], MirTerminator::Jump(MirEdge::plain(MirBlockId(2)))),
        block(2, vec![call(0), read(0xa0)], MirTerminator::Return),
    ];
    assert!(fact(&p).inputs.flags.c && fact(&p).inputs.fixed.contains(&0xe8));
    // ABI clobbers on a preceding call are may-writes, not definitions of C.
    p.routines[3].blocks[0].ops.insert(0, call(2));
    assert!(fact(&p).inputs.flags.c);
}

#[test]
fn acyclic_entry_rejects_cycles_unsupported_descendants_and_each_bad_site() {
    for mutation in 0..5 {
        let mut p = program();
        match mutation {
            0 => p.routines[0].blocks[0].ops.insert(0, call(3)),
            1 => p.routines[0].effects.may_call_os = true,
            2 => p.routines[0].effects.opaque = true,
            3 => p.routines[0].frame.direct_parameter_abi = None,
            _ => {
                let mut invalid = call(0);
                let MirOp::Call { args, .. } = &mut invalid else { unreachable!() };
                args.push(MirCallArg { value: MirValue::ConstU8(1), width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A) });
                p.routines[1].blocks[0].ops.push(invalid);
            }
        }
        let mut analysis = MirAcyclicEntryAnalysis::new(&p);
        assert!(analysis.analyze(RoutineId(3)).is_none(), "{mutation}");
        assert!(analysis.analyze(RoutineId(3)).is_none());
    }
}
