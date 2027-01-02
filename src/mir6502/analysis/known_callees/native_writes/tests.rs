use super::*;
use crate::mir6502::ir::{MirDef, MirValue};

fn materialized(source: &str) -> MirProgram {
    crate::mir6502::materialize_program(
        crate::mir6502::lower_program(&lower(source)).unwrap(),
        &Default::default(),
    ).unwrap()
}

fn lower(source: &str) -> crate::nir::NirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model))
}

#[test]
fn indexed_array_keeps_private_words_except_at_physical_destinations() {
    let mut program = materialized("BYTE ARRAY table(32) BYTE i PROC Paint() table(i)=7 RETURN PROC Main() Paint() RETURN");
    let owner = program.routines.iter().find(|r| r.name == "Paint").unwrap().id;
    let global = program.globals.iter().position(|g| g.name == "table").unwrap();
    for address in [None, Some(0xfff0)] {
        if let Some(a) = address { program.globals[global].backing = crate::mir6502::ir::MirGlobalBacking::Absolute(a); }
        let known = MirKnownCalleeSummaries::analyze_for_source_homes(&program, 0x3000);
        let writes = known.get(owner).unwrap().writes();
        for slot in [0xe4, 0xe5] {
            assert_eq!(writes.preserves_private_fixed_byte(MirFixedZpSlot(slot), known.fixed_storage()), address.is_none(), "{writes:?}");
        }
        assert!(!writes.preserves_fixed_byte(MirFixedZpSlot(0xe4), known.fixed_storage()));
    }
}

#[test]
fn indexed_pointer_cell_writes_use_the_prepared_word_and_scale() {
    let mut p = materialized(
        "BYTE ARRAY ptr BYTE ARRAY data(16) PROC Draw() ptr(0)=15 RETURN PROC Main() Draw() RETURN",
    );
    let descriptor = p.globals.iter().find(|g| g.name == "ptr").unwrap().id;
    let object = p.globals.iter().find(|g| g.name == "data").unwrap().id;
    p.globals.iter_mut().find(|g| g.id == descriptor).unwrap().backing =
        MirGlobalBacking::Absolute(0x600);
    let descriptor_byte = |offset| MirMem::Global { id: descriptor, offset };
    let word = |lo, hi| MirValue::Word { lo: Box::new(lo), hi: Box::new(hi) };
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: MirFixedZpSlot(0xac) });
    let set = |offset, src| MirOp::Store {
        dst: MirAddr::Direct(descriptor_byte(offset)), src, width: MirWidth::Byte,
    };
    let prepare = |index, scale| MirOp::MaterializeIndexedAddress {
        consumer,
        base: word(MirValue::PointerCell(descriptor_byte(0)), MirValue::PointerCell(descriptor_byte(1))),
        index: MirValue::ConstU16(index),
        scale,
    };
    let store = MirOp::CopyDirectWordToIndirect {
        source: MirMem::Absolute(0x700), destination: consumer, destination_offset: 0,
    };
    let target = p.routines[0].id;
    let ops = |base: u16, index, scale| {
        let [lo, hi] = base.to_le_bytes();
        vec![set(0, MirValue::ConstU8(lo)), set(1, MirValue::ConstU8(hi)),
            prepare(index, scale), store.clone()]
    };
    p.routines[0].blocks[0].ops = ops(0xff01, 127, 2);
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    let writes = known.get(target).unwrap().writes();
    assert!(matches!(writes, MirKnownMemoryWrites::Pointee { numeric, .. } if numeric == &[(0xffff, 2)]), "{writes:?}");
    assert!(!writes.preserves_private_fixed_byte(MirFixedZpSlot(0), known.fixed_storage()));
    assert!(native_numeric_observations(&p).contains(&(0xffff, 2)));
    assert_eq!(MirKnownCalleeSummaries::analyze_for_rewriting(&p).get(target).unwrap().writes(),
        &MirKnownMemoryWrites::Unknown);

    p.routines[0].blocks[0].ops = ops(0x5ff, 0, 1);
    p.routines[0].blocks[0].ops.extend([prepare(3, 1), store.clone()]);
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    assert_eq!(known.get(target).unwrap().writes(), &MirKnownMemoryWrites::Unknown);

    let address = |byte| MirValue::StorageAddrByte { mem: MirMem::Global { id: object, offset: 0 }, byte };
    p.routines[0].blocks[0].ops = vec![set(0, address(0)), set(1, address(1)),
        prepare(6, 2), store.clone(), prepare(7, 2), store.clone()];
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    let writes = known.get(target).unwrap().writes();
    for offset in 12..16 {
        assert!(matches!(writes, MirKnownMemoryWrites::Exact(bytes)
            if bytes.contains(&MirMem::Global { id: object, offset })), "{writes:?}");
    }
    let mut dynamic = prepare(0, 1);
    let MirOp::MaterializeIndexedAddress { index, .. } = &mut dynamic else { unreachable!() };
    *index = word(MirValue::PointerCell(MirMem::Absolute(0x700)),
        MirValue::PointerCell(MirMem::Absolute(0x701)));
    let write = MirOp::StoreIndirect { consumer, offset: 0, src: MirValue::Def(MirDef::Reg(MirReg::A)) };
    // A word's low-byte store can redirect its high byte via the carrier.
    for sequence in [ops(0xac, 0, 2), vec![set(0, address(0)), set(1, address(1)), dynamic.clone(), store]] {
        p.routines[0].blocks[0].ops = sequence;
        let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
        assert_eq!(known.get(target).unwrap().writes(), &MirKnownMemoryWrites::Unknown);
    }
    // Only the two coherent relocation lanes identify ordinary storage.
    for (high, safe) in [(address(1), true), (address(0), false), (MirValue::ConstU8(0), false)] {
        p.routines[0].blocks[0].ops = vec![set(0, address(0)), set(1, high), dynamic.clone(), write.clone()];
        let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
        let writes = known.get(target).unwrap().writes();
        assert_eq!(writes.preserves_private_fixed_byte(MirFixedZpSlot(0xe4), known.fixed_storage()), safe, "{writes:?}");
    }
}

#[test]
fn indexed_pointer_cell_writes_bind_native_caller_values() {
    let nir = crate::nir::optimize_program(&lower(
        "BYTE ARRAY target(512), ptr
        PROC Write(CARD i)
          ptr(i)=22
        RETURN
        PROC Forward(CARD i)
          Write(i)
        RETURN
        PROC Ordinary()
          ptr=target
          Forward(300)
        RETURN
        PROC Numeric()
          ptr=$00E0
          Forward(3)
        RETURN
        PROC Wrap()
          ptr=$FFFF
          Forward(2)
        RETURN
        PROC Guarded(CARD i)
          IF i<=7 THEN Forward(i) FI
        RETURN
        PROC WithGuard(CARD i)
          ptr=$00E0
          Guarded(i)
        RETURN
        BYTE ARRAY unchecked
        BYTE observed=$0700
        PROC ReadThenOpen(CARD i,j)
          observed=ptr(i)
          unchecked(j)=42
        RETURN
        PROC Observe()
          ptr=$7100
          ReadThenOpen(3,7)
        RETURN
        BYTE POINTER stackCell=$01A0
        PROC WriteStack(CARD i) stackCell(i)=42 RETURN
        PROC StackBacked()
          stackCell=$7000
          WriteStack(3)
        RETURN
        PROC Main() Ordinary() Numeric() Wrap() WithGuard(0) Observe() StackBacked() RETURN",
    )).unwrap();
    let p = crate::mir6502::materialize_program(
        crate::mir6502::lower_program(&nir).unwrap(),
        &crate::mir6502::Mir6502Config {
            enable_small_leaf_inlining: false,
            ..crate::mir6502::Mir6502Config::optimized()
        },
    ).unwrap();
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    let writes = |name| known.get(p.routines.iter().find(|r| r.name == name).unwrap().id).unwrap().writes();
    assert_eq!(writes("Write"), &MirKnownMemoryWrites::Unknown);
    assert_eq!(writes("Forward"), &MirKnownMemoryWrites::Unknown);
    let object = p.globals.iter().find(|g| g.name == "target").unwrap().id;
    assert!(matches!(writes("Ordinary"), MirKnownMemoryWrites::Exact(bytes)
        if bytes.contains(&MirMem::Global { id: object, offset: 300 })), "{:?}", writes("Ordinary"));
    let mut layout = crate::mir6502::analysis::record_bases::MirPhysicalMemory::default();
    layout.program_image = Some(0x3000..0x4000);
    let observed = native_numeric_observations_with_layout(&p, Some(&layout));
    assert_eq!(writes("Observe"), &MirKnownMemoryWrites::Unknown);
    assert_eq!(writes("StackBacked"), &MirKnownMemoryWrites::Unknown);
    assert!(observed.contains(&(0x7103, 1)), "{observed:?}");
    for (name, start, size) in [("Numeric", 0x00e3, 1), ("Wrap", 1, 1), ("WithGuard", 0x00e0, 8)] {
        let footprint = writes(name);
        assert!(matches!(footprint, MirKnownMemoryWrites::Pointee { numeric, .. }
            if numeric == &[(start, size)]), "{name} {footprint:?}\n{}", crate::mir6502::format_program(&p));
        assert!(observed.contains(&(start, size)), "{name}: {observed:?}");
    }
}

#[test]
fn pointer_writes_keep_general_memory_unknown_and_physical_stores_visible() {
    let mut p = materialized("BYTE v PROC Draw() v=1 RETURN PROC Main() Draw() RETURN");
    let pair = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(0xac),
    });
    let cell = |slot| MirMem::FixedZeroPage(MirFixedZpSlot(slot));
    let store = |slot, n| MirOp::Store {
        dst: MirAddr::Direct(cell(slot)),
        src: MirValue::ConstU8(n),
        width: MirWidth::Byte,
    };
    for op in [
        MirOp::StoreIndirect {
            consumer: pair,
            offset: 1,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
        },
        MirOp::CopyDirectWordToIndirect {
            source: cell(0xa0),
            destination: pair,
            destination_offset: 1,
        },
    ] {
        let bytes = if matches!(op, MirOp::StoreIndirect { .. }) {
            1
        } else {
            2
        };
        p.routines[0].blocks[0].ops = vec![
            store(0xac, 0xff),
            store(0xad, 0xff),
            store(0xe4, 9),
            op,
            store(0xe4, 0),
        ];
        let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0);
        let writes = known.get(p.routines[0].id).unwrap().writes();
        assert!(
            matches!(writes, MirKnownMemoryWrites::Pointee { numeric, .. } if numeric == &[(0, bytes)]),
            "{writes:?}"
        );
        assert!(writes.may_write_mem(&cell(0xed), &known.fixed_storage));
        assert!(!writes.preserves_private_fixed_byte(MirFixedZpSlot(0xe4), &known.fixed_storage));
        assert!(writes.preserves_private_fixed_byte(MirFixedZpSlot(0xed), &known.fixed_storage));
    }
}

#[test]
fn forwarded_pointer_is_instantiated_separately_at_each_call() {
    let mut p = materialized(
        "PROC Draw(BYTE POINTER p BYTE n) p^=n RETURN
            PROC Forward(BYTE POINTER p BYTE n) Draw(p,n) RETURN
            PROC Near() Forward($A2,7) RETURN PROC Far() Forward($7100,8) RETURN
            PROC Wrap() Forward($FFFF,9) RETURN
            PROC Branch(BYTE which) IF which THEN Near() ELSE Far() FI RETURN
            PROC Main() Branch(0) Wrap() RETURN",
    );
    for width in [1, 2] {
        if width == 2 {
            let op = p.routines[0].blocks[0]
                .ops
                .iter_mut()
                .find(|op| matches!(op, MirOp::StoreIndirect { .. }))
                .unwrap();
            let MirOp::StoreIndirect { consumer, .. } = op else {
                unreachable!()
            };
            *op = MirOp::CopyDirectWordToIndirect {
                source: MirMem::Absolute(0x680),
                destination: *consumer,
                destination_offset: 0,
            };
        }
        let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0);
        for (name, ranges) in [
            ("Near", vec![(0xA2, width)]),
            ("Far", vec![(0x7100, width)]),
            ("Wrap", vec![(0xFFFF, width)]),
            ("Branch", vec![(0xA2, width), (0x7100, width)]),
        ] {
            let r = p.routines.iter().find(|r| r.name == name).unwrap();
            let writes = known.get(r.id).unwrap().writes();
            assert!(
                matches!(writes, MirKnownMemoryWrites::Pointee { numeric, formals, .. }
                    if formals.is_empty() && numeric.len() == ranges.len() && ranges.iter().all(|r|numeric.contains(r))),
                "{name}: {writes:?}"
            );
            for lane in [0, 0xA2, 0xA3] {
                assert_eq!(
                    writes.preserves_private_fixed_byte(MirFixedZpSlot(lane), &known.fixed_storage),
                    ranges
                        .iter()
                        .all(|&(a, n)| u16::from(lane).wrapping_sub(a) >= n)
                );
            }
        }
        assert!(
            known
                .get(p.routines[1].id)
                .unwrap()
                .writes()
                .has_formal_writes()
        );
    }
}

fn tn_program() -> MirProgram {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/tn/modern/TN.ACT");
    let ast = crate::includes::load_program_with_includes(path).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
    crate::mir6502::materialize_program(
        crate::mir6502::lower_program(&nir).unwrap(),
        &Default::default(),
    )
    .unwrap()
}

#[test]
fn tn_screen_store_uses_program_pointer_and_keeps_reviewed_scratch() {
    let mut p = tn_program();
    let putchar = p.routines.iter().find(|r| r.name == "Putchar").unwrap();
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0);
    let writes = known.get(putchar.id).unwrap().writes();
    assert!(
        matches!(writes, MirKnownMemoryWrites::Pointee { ordinary: true, .. }),
        "{writes:?}"
    );
    for slot in [0xa0, 0xe6, 0xe7, 0xff] {
        assert!(!writes.preserves_private_fixed_byte(MirFixedZpSlot(slot), &known.fixed_storage));
    }
    assert!(writes.preserves_private_fixed_byte(MirFixedZpSlot(0xa8), &known.fixed_storage));
    assert!(!writes.preserves_fixed_byte(MirFixedZpSlot(0xa8), &known.fixed_storage));
    let id = putchar.id;
    let producer = p.routines.iter_mut().find(|r| r.name == "CalcAdr").unwrap();
    producer.frame.callee_review.as_mut().unwrap().fingerprint ^= 1;
    let stale = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0);
    assert_eq!(
        stale.get(id).unwrap().writes(),
        &MirKnownMemoryWrites::Unknown
    );
}

#[test]
fn a_captured_pointer_uses_the_staged_zp_arguments() {
    let mut p = materialized(
        "PROC Paint(BYTE a,b,c BYTE POINTER dst) dst^=c RETURN
        PROC Apply() Paint(1,2,3,$7100) RETURN PROC Main() Apply() RETURN",
    );
    let call = p.routines[1].blocks[0]
        .ops
        .iter_mut()
        .find(|op| matches!(op, MirOp::Call { .. }))
        .unwrap();
    let MirOp::Call { args, .. } = call else {
        unreachable!()
    };
    // A materialized call retains diagnostic values beside the physical lanes.
    // Deliberately disagree with the bytes actually staged at $A3/$A4.
    args[3].value = MirValue::ConstU8(0xa8);
    args[4].value = MirValue::ConstU8(0);
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0);
    let writes = known.get(p.routines[1].id).unwrap().writes();
    assert!(
        matches!(writes,MirKnownMemoryWrites::Pointee{numeric,formals,..}
        if numeric == &[(0x7100,1)] && formals.is_empty()),
        "{writes:?}"
    );
    assert!(writes.preserves_private_fixed_byte(MirFixedZpSlot(0xa8), &known.fixed_storage));
    assert!(native_numeric_observations(&p).contains(&(0x7100, 1)));
    let capture = p.routines[0].blocks[0]
        .ops
        .iter_mut()
        .find(|op| matches!(op, MirOp::SArgsCapture { .. }))
        .unwrap();
    let MirOp::SArgsCapture { byte_count, .. } = capture else {
        unreachable!()
    };
    *byte_count -= 1;
    let stale = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0);
    assert_eq!(
        stale.get(p.routines[1].id).unwrap().writes(),
        &MirKnownMemoryWrites::Unknown
    );
}

#[test]
fn reviewed_and_native_row_writes_keep_numeric_destinations_and_scratch() {
    let source = concat!(
        include_str!("../../../../../fixtures/runtime/reviewed_fixed_store.act"),
        "
        CARD ARRAY rows(4)
        PROC Forward(CARD p BYTE value) Store(p,value) RETURN
        PROC Row(BYTE i) Forward(rows(i),7) RETURN
        PROC First() Forward(rows(0),7) RETURN
        PROC Near() Forward($A2,7) RETURN
        PROC Mixed(BYTE i) IF i THEN Near() ELSE Row(i) FI RETURN
        PROC Native(BYTE i) BYTE POINTER rowptr rowptr=rows(i) rowptr^=i RETURN
        PROC Main() Mixed(1) Native(1) RETURN"
    );
    let mut p = materialized(source);
    let id = |name: &str| p.routines.iter().find(|r| r.name == name).unwrap().id;
    let (row, near, mixed, native, forward) = (
        id("Row"),
        id("Near"),
        id("Mixed"),
        id("Native"),
        id("Forward"),
    );
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    for (id, numeric) in [
        (row, false),
        (near, true),
        (mixed, true),
        (native, false),
        (id("First"), false),
    ] {
        let writes = known.get(id).unwrap().writes();
        for (byte, preserved) in [
            (0xa0, id == native),
            (0xa1, id == native),
            (0xa2, !numeric),
            (0xef, true),
        ] {
            assert_eq!(
                writes.preserves_private_fixed_byte(MirFixedZpSlot(byte), known.fixed_storage()),
                preserved,
                "{id:?} ${byte:02x} {writes:?}"
            );
        }
        if id != near {
            assert!(!writes.preserves_fixed_byte(MirFixedZpSlot(0xef), known.fixed_storage()));
        }
    }
    assert!(known.get(forward).unwrap().writes().has_formal_writes());
    assert!(native_numeric_observations(&p).contains(&(0xa2, 1)));

    // Both register lanes must come from one word. Reusing the other offset
    // is still a valid byte load, but does not reconstruct that word.
    let mut broken = p.clone();
    let row_block = &mut broken
        .routines
        .iter_mut()
        .find(|r| r.id == row)
        .unwrap()
        .blocks[0];
    let lane = row_block
        .ops
        .iter_mut()
        .find_map(|op| match op {
            MirOp::LoadIndirect { offset, .. } if *offset == 1 => Some(offset),
            _ => None,
        })
        .unwrap();
    *lane = 0;
    // The displayed A/X values cannot certify a physical destination when
    // the actual definition of one register comes from the wrong word lane.
    let args = row_block.ops.iter_mut().find_map(|op| match op {
        MirOp::Call { args, .. } => Some(args),
        _ => None,
    }).unwrap();
    args[0].value = MirValue::ConstU8(0x00);
    args[1].value = MirValue::ConstU8(0x71);
    assert_eq!(
        MirKnownCalleeSummaries::analyze_for_source_homes(&broken, 0)
            .get(row)
            .unwrap()
            .writes(),
        &MirKnownMemoryWrites::Unknown
    );

    p.routines[0]
        .frame
        .callee_review
        .as_mut()
        .unwrap()
        .fingerprint ^= 1;
    assert_eq!(
        MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0)
            .get(row)
            .unwrap()
            .writes(),
        &MirKnownMemoryWrites::Unknown
    );
}

#[test]
fn write_through_join_requires_both_entry_pointer_bytes() {
    let mut p = materialized("BYTE out=$680
        PROC Draw(BYTE a,b,c BYTE POINTER dst) BYTE which
          IF a THEN which=b ELSE which=c FI
          IF which THEN dst^==+1 FI RETURN
        PROC Main() Draw(1,2,3,$7100) RETURN");
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    let draw = &p.routines[0];
    let summary = known.get(draw.id).unwrap();
    assert!(matches!(summary.writes(), MirKnownMemoryWrites::Pointee { formals, .. }
        if formals.iter().any(|w| (w.argument, w.offset, w.bytes) == (3, 0, 1))), "{summary:?}");
    assert!(summary.reads().may_read_caller_private_byte(0x7100, known.fixed_storage()));
    let target = draw.frame.params.last().unwrap().base.clone();
    let MirStorageBase::Param(id) = target else { unreachable!() };
    let branch = p.routines[0].blocks.iter_mut().find(|b| b.ops.iter().any(|op|
        matches!(op, MirOp::Store { dst: MirAddr::Direct(MirMem::Local { .. }), .. }))).unwrap();
    branch.ops.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::Param { id, offset: 1 }),
        src: MirValue::ConstU8(0x82), width: MirWidth::Byte,
    });
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    assert_eq!(known.get(p.routines[0].id).unwrap().writes(), &MirKnownMemoryWrites::Unknown);
}

/// Model the contiguous capture frame that the allocator gives a wide ABI.
fn bind_capture(routine: &mut MirRoutine, mut slot: u8) {
    use crate::mir6502::ir::{MirParamBinding, MirParamHome};
    routine.frame.parameter_homes = Some(routine.frame.params.iter().map(|p| {
        let MirStorageBase::Param(id) = p.base else { unreachable!() };
        let home = MirParamHome::ZeroPage(MirFixedZpSlot(slot));
        slot += p.storage_size as u8;
        MirParamBinding { param: id, home }
    }).collect());
}

#[test]
fn loop_write_bound_requires_the_entry_pointer_to_survive_every_iteration() {
    let mut p = materialized("PROC Paint(BYTE a,b,count BYTE POINTER dst)
        WHILE count DO dst^==+1 count==-1 OD RETURN
        PROC Near() Paint(1,2,3,$EF) RETURN
        PROC Alias() Paint(1,2,3,$EE) RETURN
        PROC Main() Near() Alias() RETURN");
    bind_capture(&mut p.routines[0], 0xea);
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    assert!(matches!(known.get(p.routines[1].id).unwrap().writes(),
        MirKnownMemoryWrites::Pointee { numeric, formals, .. }
        if numeric == &[(0xef, 1)] && formals.is_empty()));
    assert_eq!(known.get(p.routines[2].id).unwrap().writes(), &MirKnownMemoryWrites::Unknown);
    // A failed call-site bound still exposes its explicit numeric destination
    // to relocation replay in both the baseline and candidate layouts.
    let observed = native_numeric_observations(&p);
    assert!(observed.contains(&(0xee, 1)) && observed.contains(&(0xef, 1)));
    // A new value in either pointer byte can redirect the next iteration.
    let body = p.routines[0].blocks.iter_mut().find(|b| b.ops.iter().any(|op|
        matches!(op, MirOp::StoreIndirect { .. }))).unwrap();
    body.ops.push(MirOp::Store { dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xed))),
        src: MirValue::ConstU8(0x20), width: MirWidth::Byte });
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    assert_eq!(known.get(p.routines[1].id).unwrap().writes(), &MirKnownMemoryWrites::Unknown);
}

#[test]
fn range_loop_uses_the_opaque_keyboard_preservation_for_its_pointer() {
    let mut p = tn_program();
    let index = p.routines.iter().position(|r| r.name == "Range").unwrap();
    let id = p.routines[index].id;
    bind_capture(&mut p.routines[index], 0xea);
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    let writes = known.get(id).unwrap().writes();
    assert!(matches!(writes, MirKnownMemoryWrites::Pointee { formals, opaque_preserves: Some(kept), .. }
        if formals.len() == 1 && formals.iter().all(|w| (w.argument,w.offset,w.bytes) == (3,0,1))
        && kept.contains(&0xef)), "{writes:?}");
    // Move the high byte outside the keyboard's reviewed $E0-$EF range.
    bind_capture(&mut p.routines[index], 0xec);
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    assert_eq!(known.get(id).unwrap().writes(), &MirKnownMemoryWrites::Unknown);
}

#[test]
fn each_call_discharges_forwarded_and_aliased_write_arguments() {
    let mut p = materialized("PROC Paint(BYTE a,b,count BYTE POINTER dst)
          WHILE count DO dst^==+1 count==-1 OD RETURN
        PROC Forward(BYTE POINTER p) Paint(1,2,2,p) RETURN
        PROC Good() BYTE c Forward(@c) RETURN
        PROC Bad() Forward($EE) RETURN
        PROC Either(BYTE POINTER first, second BYTE which)
          IF which THEN first^=1 ELSE second^=2 FI RETURN
        PROC Aliased() Either($A2,$A2,1) RETURN
        PROC Main() Good() Bad() Aliased() RETURN");
    bind_capture(&mut p.routines[0], 0xea);
    let facts = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    let writes = |name| facts.get(p.routines.iter().find(|r| r.name == name).unwrap().id).unwrap().writes();
    assert!(writes("Forward").has_formal_writes());
    assert!(writes("Good").preserves_private_fixed_byte(MirFixedZpSlot(0xef), facts.fixed_storage()), "{:?}", writes("Good"));
    assert_eq!(writes("Bad"), &MirKnownMemoryWrites::Unknown);
    assert!(matches!(writes("Aliased"), MirKnownMemoryWrites::Pointee { numeric, .. }
        if numeric == &[(0xa2, 1)]), "{:?}", writes("Aliased"));
}

#[test]
fn compound_observations_include_both_word_operands_at_the_call() {
    for (target, source, expected) in [
        ("$7000", "$00E6", (0x00e6, 2)),
        ("$00E6", "$7100", (0x00e6, 2)),
        ("$00AA", "$7100", (0, u16::MAX)),
    ] {
        let program = materialized(&format!("TYPE BLOCK=[CARD size,next] CARD out=$600
            PROC Merge(BLOCK POINTER target,source CARD seed)
              CARD keep
              keep=seed+1 target.size=target.size+source.size out=keep
            RETURN
            PROC Main() Merge({target},{source},$1234) RETURN"));
        assert!(program.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
            .any(|op| matches!(op, MirOp::IndirectWordCompound { .. })));
        assert!(native_numeric_observations(&program).contains(&expected), "{target}/{source}");
    }
}

#[test]
fn paged_store_needs_an_ordinary_base_and_an_intact_pair_but_no_index_bound() {
    let mut p = materialized("BYTE ARRAY data(512) PROC Paint(CARD i) data(i)=7 RETURN PROC Main() Paint(1) RETURN");
    let global = p.globals.iter().position(|g| g.name == "data").unwrap();
    let target = p.routines[0].id;
    let consumer = MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(0xac),
    });
    let setup = MirOp::MaterializeIndexedAddress {
        consumer,
        base: MirValue::GlobalAddr(p.globals[global].id),
        index: MirValue::Word {
            lo: Box::new(MirValue::PointerCell(MirMem::Absolute(0x700))),
            hi: Box::new(MirValue::PointerCell(MirMem::Absolute(0x701))),
        },
        scale: 1,
    };
    let store = MirOp::StoreIndirect {
        consumer,
        offset: 0,
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
    };
    let ops = vec![setup, store];
    let check = |p: &MirProgram, ordinary| {
        let known = MirKnownCalleeSummaries::analyze_for_source_homes(p, 0x3000);
        let writes = known.get(target).unwrap().writes();
        let fixed = known.fixed_storage();
        let slot = MirFixedZpSlot(0xe4);
        assert_eq!(writes.preserves_private_fixed_byte(slot, fixed), ordinary, "{writes:?}");
        assert!(!writes.preserves_fixed_byte(slot, fixed));
        assert!(writes.may_write_mem(&MirMem::Absolute(0x700), fixed));
        for scratch in [0xac, 0xad] {
            assert!(!writes.preserves_private_fixed_byte(MirFixedZpSlot(scratch), fixed));
        }
    };
    p.routines[0].blocks[0].ops = ops.clone();
    check(&p, true);
    for clobber in [
        MirOp::LoadImm { dst: MirDef::Reg(MirReg::Y), value: 1, width: MirWidth::Byte },
        MirOp::Store { dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xad))),
            src: MirValue::ConstU8(0), width: MirWidth::Byte },
    ] {
        p.routines[0].blocks[0].ops = ops.clone();
        p.routines[0].blocks[0].ops.insert(1, clobber);
        check(&p, false);
    }
    p.routines[0].blocks[0].ops = ops;
    p.globals[global].backing = MirGlobalBacking::Absolute(0xfff0);
    check(&p, false);
}

#[test]
fn numeric_pointer_reads_are_observations_through_forwarded_arguments() {
    let program = materialized(
        "BYTE seen=$0712
         PROC ReadByte(BYTE POINTER p) seen=p^ RETURN
         PROC Forward(BYTE POINTER p) ReadByte(p) RETURN
         PROC Main() Forward($E3) Forward($0700) RETURN",
    );
    let observed = native_numeric_observations(&program);
    for address in [0xe3, 0x0700] {
        assert!(observed.contains(&(address, 1)), "{observed:?}");
    }
    assert!(
        !observed
            .iter()
            .any(|&(base, len)| 0xe4u16.wrapping_sub(base) < len)
    );
}

#[test]
fn both_numeric_sources_of_a_word_comparison_are_observed_with_wrap() {
    let mut program = materialized("PROC Main() RETURN");
    let pair = |lo| {
        MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(lo),
        })
    };
    let store = |slot, byte| MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
        src: MirValue::ConstU8(byte),
        width: MirWidth::Byte,
    };
    program.routines[0].blocks[0].ops = vec![
        store(0xac, 0xff),
        store(0xad, 0xff),
        store(0xae, 0xe0),
        store(0xaf, 0),
        MirOp::CompareIndirectWords {
            dst: crate::mir6502::ir::MirCondDest::Flags,
            op: crate::mir6502::ir::MirCompareOp::Eq,
            left: pair(0xac),
            right: pair(0xae),
            offset: 0,
            signed: false,
        },
    ];
    let observed = native_numeric_observations(&program);
    assert!(
        observed.contains(&(0xffff, 2)) && observed.contains(&(0xe0, 2)),
        "{observed:?}"
    );
}

#[test]
fn retained_pointer_reloads_collect_aliases_and_branch_alternatives() {
    let source = "BYTE raw=$0714, result=$0712
         CARD start=$0710, alias=$0710
         PROC Work()
           BYTE POINTER p, q
           IF raw#0 THEN p=$E0 ELSE p=$0800 FI
           result=p^
           q=alias result=q^
         RETURN
         PROC Main()
           CARD n
           n=$E8
           start=$E4
           Work()
         RETURN";
    let p = crate::mir6502::lower_program(&lower(source)).unwrap();
    let observed = native_numeric_observations(&p);
    for address in [0xe0, 0x800, 0xe4] {
        assert!(observed.contains(&(address, 1)), "{observed:?}");
    }
    // A word in another routine can have the same local ID as p.
    assert!(!observed.contains(&(0xe8, 1)), "{observed:?}");
}

mod scheduled;
