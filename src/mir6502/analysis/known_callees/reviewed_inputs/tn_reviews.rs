use super::*;
use crate::mir6502::ir::MirValue;

fn tn_semir() -> crate::semantic::ir::SemProgram {
    tn_program("TN.ACT")
}

fn tn_program(name: &str) -> crate::semantic::ir::SemProgram {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/tn/modern").join(name);
    let ast = crate::includes::load_program_with_includes(path).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    crate::semantic::ir::lower_program(&ast, &model)
}

#[test]
fn tn_destination_contracts_match_both_backends_and_bound_native_writers() {
    let sem = tn_semir();
    let mir = crate::mir6502::lower_program(&crate::nir::lower_program(&sem)).unwrap();

    for name in [
        "MoveToArena",
        "_ImageAdvance",
        "Block",
        "GetImage",
        "PutImage",
    ] {
        let r = mir.routines.iter().find(|r| r.name == name).unwrap();
        let review = r.frame.callee_review.as_ref().unwrap();
        let computed = body_fingerprint(&mir, r, review.version());
        assert_eq!(
            computed,
            Some(review.fingerprint),
            "{name} fingerprint {computed:016x?}"
        );
        let f = reviewed_contract(&mir, r).unwrap();
        let classic = crate::codegen::projected_review_for_test(&sem, name)
            .unwrap_or_else(|| panic!("stale classic review for {name}"));
        let common = crate::callee6502::Review {
            facts: classic,
            fingerprint: review.fingerprint,
        }
        .map_ids(|_| None)
        .unwrap();
        assert_eq!(common.facts, *f, "{name}");
        if let Some(range) = f.indirect_writes {
            let mut altered = mir.clone();
            let body = &mut altered
                .routines
                .iter_mut()
                .find(|r| r.name == name)
                .unwrap()
                .frame;
            body.callee_review
                .as_mut()
                .unwrap()
                .facts
                .indirect_writes
                .as_mut()
                .unwrap()
                .end = range.end - 1;
            let changed = altered.routines.iter().find(|r| r.name == name).unwrap();
            assert!(
                reviewed_contract(&altered, changed).is_none(),
                "{name}: stale destination range"
            );
        }
        if name != "_ImageAdvance" {
            assert!(f.abi_inputs_only && f.physical_abi_inputs);
        }
    }
    let mir = crate::mir6502::materialize_program(mir, &Default::default()).unwrap();
    let summaries = MirKnownCalleeSummaries::analyze_for_residence(&mir);
    for name in ["Block", "GetImage", "PutImage", "Push", "SavePos"] {
        let r = mir.routines.iter().find(|r| r.name == name).unwrap();
        let writes = summaries.get(r.id).unwrap().writes();
        assert!(
            writes.preserves_fixed_byte(MirFixedZpSlot(0xe2), summaries.fixed_storage()),
            "{name}: {writes:?}"
        );
        assert!(
            !writes.preserves_fixed_byte(MirFixedZpSlot(0xa0), summaries.fixed_storage()),
            "{name}"
        );
        let state = if matches!(name, "Push" | "SavePos") {
            0xe8
        } else {
            0xe6
        };
        assert!(
            !writes.preserves_fixed_byte(MirFixedZpSlot(state), summaries.fixed_storage()),
            "{name}"
        );
    }
    check_restore_pos_writes(&mir);
}

fn check_restore_pos_writes(mir: &MirProgram) {
    let source_homes = MirKnownCalleeSummaries::analyze_for_source_homes(mir, 0x3000);
    let writes = |name| {
        let id = mir.routines.iter().find(|r| r.name == name).unwrap().id;
        source_homes.get(id).unwrap().writes()
    };
    let restore = writes("RestorePos");
    assert!(matches!(restore, MirKnownMemoryWrites::Pointee { numeric, .. }
        if numeric == &[(0x5a, 4)]), "{restore:?}");
    for slot in [0x5a, 0x5b, 0x5c, 0x5d, 0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xe8, 0xe9] {
        assert!(!restore.preserves_fixed_byte(MirFixedZpSlot(slot), source_homes.fixed_storage()), "${slot:02x}");
    }
    for slot in [0x59, 0x5e, 0xea] {
        assert!(restore.preserves_fixed_byte(MirFixedZpSlot(slot), source_homes.fixed_storage()), "${slot:02x}: {restore:?}");
    }
    assert_eq!(writes("MovePage"), &MirKnownMemoryWrites::Unknown);
    let wrapper = mir.routines.iter().find(|r| r.name == "RestorePos").unwrap();
    let copy = mir.routines.iter().find(|r| r.name == "MovePage").unwrap().id;
    let (site, call) = wrapper.blocks.iter().find_map(|block| {
        block.ops.iter().enumerate().find_map(|(op_index, op)| {
            matches!(op, MirOp::Call { target: MirCallTarget::Routine(id), .. } if *id == copy)
                .then_some((MirSite::Op { block: block.id, op_index }, op))
        })
    }).unwrap();
    let mut call = call.clone();
    let MirOp::Call { args, .. } = &mut call else { unreachable!() };
    // The diagnostic operand can be stale. The expanded call reads $A4.
    args.last_mut().unwrap().value = MirValue::ConstU8(200);
    let values = crate::mir6502::runtime_contracts::buffers::argument_values(mir, wrapper).unwrap();
    let invocation = source_homes.writes_at_site(mir, wrapper, &call, &values, site);
    assert!(matches!(invocation, MirKnownMemoryWrites::Pointee { ref numeric, .. }
        if numeric == &[(0x5a, 4)]), "{invocation:?}");
}

#[test]
fn opaque_getchar_uses_the_same_boundary_in_range_and_at_a_direct_call() {
    let sem = tn_semir();
    let input = crate::mir6502::lower_program(&crate::nir::lower_program(&sem)).unwrap();
    let p = crate::mir6502::materialize_program(input, &Default::default()).unwrap();
    let leaf = p.routines.iter().find(|r| r.name == "Getchar").unwrap();
    let wrapper = p.routines.iter().find(|r| r.name == "Range").unwrap();
    let hash = body_fingerprint(&p, leaf, crate::callee6502::CONTRACT_VERSION);
    assert_eq!(hash, Some(leaf.frame.callee_review.as_ref().unwrap().fingerprint), "{hash:016x?}");
    let facts = reviewed_contract(&p, leaf).unwrap();
    let classic = crate::codegen::projected_review_for_test(&sem, "Getchar").unwrap();
    assert_eq!(classic.preserves_zp, facts.preserves_zp);
    assert!(facts.abi_inputs_only && facts.returns_a_equals_a0);
    assert!(facts.reads.is_none() && facts.writes.is_none());
    let MirOp::MachineBlock { id, .. } = leaf.blocks[0].ops[0] else { panic!() };
    let machine = p.machine_blocks.iter().find(|m| m.id == id).unwrap();
    let inventory = machine_storage_observations(machine, leaf, &p).unwrap();
    let addresses = |items: &[super::super::observations::StorageObservation]| {
        items.iter().map(|item| {
            assert_eq!(item.extent, super::super::observations::ObservationExtent::Bytes(1));
            item.address.fixed(&p).unwrap()
        }).collect::<BTreeSet<_>>()
    };
    assert_eq!(addresses(&inventory.reads), BTreeSet::from([0xe424, 0xe425]));
    assert_eq!(addresses(&inventory.writes), BTreeSet::from([0xa0, 0x2fc]));
    let mut stale = p.clone();
    let changed = stale.machine_blocks.iter_mut().find(|m| m.id == id).unwrap();
    let edited = changed.items.iter_mut().find_map(|item| match item {
        MirMachineItem::Relocation { symbol_use: Some(usage), target: crate::mir6502::ir::MirInlineAsmTarget::Absolute(0xa0), .. } => Some(usage),
        _ => None,
    }).unwrap();
    *edited = crate::foreign::ForeignSymbolUse::IndexedWrite;
    assert!(reviewed_contract(&stale, leaf).is_none());
    let mut entries = MirAcyclicEntryAnalysis::at_origin(&p, 0x3000);
    let entry = entries.analyze(leaf.id).unwrap();
    assert_eq!(entry.inputs, Default::default());
    assert!(entries.analyze(wrapper.id).is_some());
    let homes = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    let writes = homes.get(leaf.id).unwrap().writes();
    for slot in 0..=u8::MAX {
        assert_eq!(writes.preserves_fixed_byte(MirFixedZpSlot(slot), homes.fixed_storage()),
            facts.preserves_zp.iter().any(|r| (r.start..=r.end).contains(&slot)));
    }
    // Isolate the other write in Range. The partial OS footprint composes
    // through the native loop and its scratch writes when c^ is omitted.
    let mut control = p.clone();
    let range = control.routines.iter_mut().find(|r| r.id == wrapper.id).unwrap();
    let mut count = 0;
    for b in &mut range.blocks {
        b.ops.retain(|op| {
            let indirect = crate::mir6502::analysis::effects::writes_ordinary_pointee(op);
            if indirect { count += 1; }
            !indirect
        });
    }
    assert!(count > 0);
    let control = MirKnownCalleeSummaries::analyze_for_source_homes(&control, 0x3000);
    let returned = control.get(wrapper.id).unwrap().writes();
    assert!(returned.preserves_private_fixed_byte(MirFixedZpSlot(0xef), control.fixed_storage()), "{returned:?}");
    assert!(!returned.preserves_private_fixed_byte(MirFixedZpSlot(0xa1), control.fixed_storage()));
    let general = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
    assert_eq!(general.get(leaf.id).unwrap().writes(), &MirKnownMemoryWrites::Unknown);
    assert_eq!(general.get(leaf.id).unwrap().reads(), &MirKnownMemoryReads::Unknown);
}

#[test]
fn internal_review_composes_through_native_print_callers() {
    use crate::mir6502::analysis::known_callees::{MirAcyclicEntryAnalysis, MirCalleeEntryFact, MirCalleeEntryStage};
    let input = crate::mir6502::lower_program(&crate::nir::lower_program(&tn_semir())).unwrap();
    let p = crate::mir6502::materialize_program(input, &Default::default()).unwrap();
    let id = |name| p.routines.iter().find(|r| r.name == name).unwrap().id;
    let stage = MirCalleeEntryStage::ActualEntry;
    let internal = id("Internal");
    let review = reviewed_contract(&p, p.routines.iter().find(|r| r.id == internal).unwrap()).unwrap();
    assert!(review.abi_inputs_only && !review.physical_abi_inputs);
    assert!(MirCalleeEntryFact::analyze(&p, internal, stage).is_none());
    let mut home = MirAcyclicEntryAnalysis::new(&p);
    let leaf = home.analyze(internal).unwrap();
    assert!(leaf.inputs.registers.a && !leaf.inputs.registers.x && !leaf.inputs.registers.y);
    assert!(!leaf.inputs.flags.any() && leaf.inputs.fixed.is_empty());
    // With no placement evidence the table might overlap $A0. At TN's
    // origin the checked inline array lies entirely above the zero page.
    assert!(home.analyze(id("Putchar")).unwrap().inputs.fixed.contains(&0xa0));
    let mut placed = MirAcyclicEntryAnalysis::at_origin(&p, 0x2c00);
    for name in ["Putchar", "Print"] {
        let inputs = &placed.analyze(id(name)).unwrap().inputs;
        assert!(inputs.fixed.is_empty(), "{name}: {inputs:?}");
    }
    // Removing only the guaranteed writes leaves the original may-write contract.
    let mut weaker = p.clone();
    weaker.routines.iter_mut().find(|r| r.name == "CalcAdr").unwrap()
        .frame.callee_review.as_mut().unwrap().facts.defines_on_return.clear();
    for name in ["Block", "GetImage", "PutImage"] {
        let caller = weaker.routines.iter().find(|r| r.name == name).unwrap();
        assert!(reviewed_contract(&weaker, caller).is_none(), "{name}");
    }
    let mut old = MirAcyclicEntryAnalysis::at_origin(&weaker, 0x2c00);
    assert_eq!(old.analyze(id("Putchar")).unwrap().inputs.fixed, BTreeSet::from([0xe6, 0xe7]));
    for name in ["Putchar", "Print"] {
        let wrapper = home.analyze(id(name)).unwrap();
        assert!(!wrapper.inputs.flags.c);
        assert!(wrapper.is_current(&p, stage));
        let mut stale = p.clone();
        stale.globals.iter_mut().find(|g| g.name == "internalMap").unwrap().storage_size = 3;
        assert!(!wrapper.is_current(&stale, stage));
        assert!(MirAcyclicEntryAnalysis::new(&stale).analyze(id(name)).is_none());
    }
}

#[test]
fn tn_cio_reviews_match_both_backends() {
    let sem = tn_semir();
    let mir = crate::mir6502::lower_program(&crate::nir::lower_program(&sem)).unwrap();
    for name in ["_LodChn", "_StrNam", "_Cio", "_BlockIO", "Close", "Xio", "Open", "Input", "Bget", "Bput", "GetD", "PutD"] {
        let routine = mir.routines.iter().find(|r| r.name == name).unwrap();
        let review = routine.frame.callee_review.as_ref().unwrap();
        let computed = body_fingerprint(&mir, routine, review.version());
        assert_eq!(computed, Some(review.fingerprint), "{name} fingerprint {computed:016x?}");
        let mir_facts = reviewed_contract(&mir, routine).unwrap();
        let classic = crate::codegen::projected_review_for_test(&sem, name)
            .unwrap_or_else(|| panic!("stale classic review for {name}"));
        let common = crate::callee6502::Review { facts: classic, fingerprint: 0 }.map_ids(|_| None).unwrap();
        assert_eq!(common.facts, *mir_facts, "{name}");
        assert_eq!(mir_facts.abi_inputs_only,
            matches!(name, "Close" | "Xio" | "Open" | "Input" | "Bget" | "Bput" | "GetD" | "PutD"), "{name}");
        assert_eq!(mir_facts.returns_a_equals_a0, name == "GetD", "{name}");
    }

    let mir = crate::mir6502::materialize_program(mir, &Default::default()).unwrap();
    let mut homes = MirAcyclicEntryAnalysis::at_origin(&mir, 0x3000);
    let exits = MirKnownCalleeSummaries::analyze_for_source_homes(&mir, 0x3000);
    for (name, x, y, fixed) in [
        ("GetD", false, false, &[][..]),
        ("PutD", true, false, &[][..]),
        ("Close", false, false, &[][..]),
        ("Open", true, true, &[0xa3, 0xa4][..]),
        ("Xio", true, true, &[0xa3, 0xa4, 0xa5][..]),
        ("Input", true, true, &[0xa3][..]),
        ("Bget", true, true, &[0xa3, 0xa4][..]),
        ("Bput", true, true, &[0xa3, 0xa4][..]),
    ] {
        let routine = mir.routines.iter().find(|r| r.name == name).unwrap();
        let inputs = &homes.analyze(routine.id).unwrap().inputs;
        assert!(inputs.registers.a && !inputs.flags.any(), "{name}");
        assert_eq!((inputs.registers.x, inputs.registers.y), (x, y), "{name}");
        assert_eq!(inputs.fixed, fixed.iter().copied().collect(), "{name}");
        let exit = exits.get(routine.id).unwrap();
        if matches!(name, "Close" | "Open" | "GetD" | "PutD") {
            for byte in (0xa0..=0xa3).chain(0xaa..=0xab).chain(0xae..=0xaf).chain(0xe0..=0xef) {
                let preserved = exit.writes().preserves_private_fixed_byte(MirFixedZpSlot(byte), exits.fixed_storage());
                let scratch = matches!((name, byte), ("Open", 0xa1) | ("GetD" | "PutD", 0xa0));
                assert_eq!(preserved, !scratch, "{name} ${byte:02x}");
            }
            assert!(!exit.writes().preserves_fixed_byte(MirFixedZpSlot(0xac), exits.fixed_storage()));
        } else {
            assert_eq!(exit.writes(), &MirKnownMemoryWrites::Unknown, "{name}");
        }
        assert_eq!(exit.reads(), &MirKnownMemoryReads::Unknown, "{name}");
    }

    for (helper, wrappers) in [
        ("_BlockIO", &["Bget", "Bput"][..]),
        ("_LodChn", &["Input", "Open", "Bget", "GetD", "PutD"][..]),
        ("_StrNam", &["Open"][..]),
        ("_Cio", &["Input", "Open", "Bget", "Bput", "GetD", "PutD"][..]),
    ] {
        let mut stale = mir.clone();
        let child = stale.routines.iter_mut().find(|r| r.name == helper).unwrap();
        child.frame.callee_review.as_mut().unwrap().fingerprint ^= 1;
        for &name in wrappers {
            let routine = stale.routines.iter().find(|r| r.name == name).unwrap();
            assert!(reviewed_contract(&stale, routine).is_none(), "{name} via {helper}");
        }
    }
}

#[test]
fn both_tn_store_reviews_publish_the_same_fixed_byte_write() {
    use crate::callee6502::{ArgumentBuffer, BufferLength, DataRange};

    for source in ["TN.ACT", "TNDBG.ACT"] {
        let sem = tn_program(source);
        let mir = crate::mir6502::lower_program(&crate::nir::lower_program(&sem)).unwrap();
        let store = mir.routines.iter().find(|r| r.name == "Store").unwrap();
        let facts = reviewed_contract(&mir, store).unwrap();
        let classic = crate::codegen::projected_review_for_test(&sem, "Store").unwrap();
        let common = crate::callee6502::Review {
            facts: classic,
            fingerprint: 0,
        }
        .map_ids(|_| None)
        .unwrap();
        assert_eq!(common.facts, *facts, "{source}");
        assert_eq!(
            facts.buffers,
            [ArgumentBuffer {
                pointer: 1,
                length: BufferLength::Fixed(1),
                write: true
            }]
        );
        assert_eq!(
            facts.writes.as_deref(),
            Some(
                &[DataRange {
                    global: None,
                    start: 0xa0,
                    end: 0xa1
                }][..]
            )
        );
        assert!(facts.reads.is_none());
    }
}

#[test]
fn cio_preservation_requires_the_current_entry_installed_callback() {
    use crate::semantic::ir::{SemExprKind, SemItem, SemProgram, SemRoutine, SemStmt};
    fn routine<'a>(sem: &'a mut SemProgram, name: &str) -> &'a mut SemRoutine {
        sem.modules.iter_mut().flat_map(|m| &mut m.items).find_map(|item| match item {
            SemItem::Routine(r) if r.symbol.name == name => Some(r), _ => None,
        }).unwrap()
    }
    fn check(sem: &SemProgram, strong: bool) {
        let mir = crate::mir6502::lower_program(&crate::nir::lower_program(sem)).unwrap();
        for name in ["Close", "Open", "Bget", "GetD", "PutD"] {
            let classic = crate::codegen::projected_review_for_test(sem, name).unwrap();
            let routine = mir.routines.iter().find(|r| r.name == name).unwrap();
            let facts = reviewed_contract(&mir, routine).unwrap();
            assert!(classic.abi_inputs_only && facts.abi_inputs_only);
            assert_eq!(classic.preserves_zp, facts.preserves_zp);
            assert_eq!(classic.preserves_outside_buffers, facts.preserves_outside_buffers);
            let preserved = if name == "Bget" {
                assert!(facts.preserves_zp.is_empty());
                facts.preserves_outside_buffers.as_ref().unwrap()
            } else {
                assert!(facts.preserves_outside_buffers.is_none());
                &facts.preserves_zp
            };
            assert_eq!(preserved.iter().any(|r| r.start <= 0xec && 0xed <= r.end), strong, "{name}");
            assert_eq!(preserved.iter().any(|r| r.start <= 0xa1 && 0xa1 <= r.end),
                strong && matches!(name, "Close" | "GetD" | "PutD"));
            assert!(facts.reads.is_none() && facts.writes.is_none());
        }
    }

    let program = tn_semir();
    check(&program, true);
    check(&tn_program("TNDBG.ACT"), true);

    let mut other = program.clone();
    other.select_program_entry("Copy").unwrap();
    check(&other, false);

    let mut other = program.clone();
    let replace = routine(&mut other, "SwapScr").symbol.clone();
    let SemStmt::Assign { value, .. } = &mut routine(&mut other, "NavInit").body[0] else { panic!() };
    value.kind = SemExprKind::AddressOfSymbol(replace);
    check(&other, false);

    let mut other = program.clone();
    let init = routine(&mut other, "NavInit").body[0].clone();
    routine(&mut other, "Copy").body.push(init);
    check(&other, false);

    let mut other = program.clone();
    let SemStmt::InlineAsm { program: asm, .. } = &mut routine(&mut other, "NavError").body[0] else { panic!() };
    asm.bytes[0] ^= 1;
    check(&other, false);

    let mut other = program;
    routine(&mut other, "NavInit").callback_reviews.clear();
    check(&other, false);
}

#[test]
fn tn_bget_excludes_the_destination_of_each_call() {
    use crate::callee6502::{ArgumentBuffer, BufferLength};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/tn/modern/TN.ACT");
    let mut ast = crate::includes::load_program_with_includes(path).unwrap();
    let probes = "BYTE ARRAY transferData(257) BYTE POINTER transferBuffer=[@transferData]
        PROC IndirectRead() Bget(1,transferBuffer,$0101) RETURN
        PROC OneByte() Bget(1,$EC,1) RETURN
        PROC EmptyRead() Bget(1,$EC,0) RETURN
        PROC FullRead() Bget(1,$EC,$0100) RETURN";
    let mut probes = crate::parser::parse(&crate::lexer::tokenize(probes).unwrap()).unwrap();
    ast.modules.last_mut().unwrap().items.append(&mut probes.modules[0].items);
    let model = crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern()).unwrap();
    let mut sem = crate::semantic::ir::lower_program(&ast, &model);
    sem.select_program_entry("NavInit").unwrap();
    let nir = crate::nir::optimize_program(&crate::nir::lower_program(&sem)).unwrap();
    let p = crate::mir6502::lower_program(&nir).unwrap();
    let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
    let bget = p.routines.iter().find(|r| r.name == "Bget").unwrap();
    let facts = reviewed_contract(&p, bget).unwrap();
    assert_eq!(facts.buffers, [ArgumentBuffer { pointer: 2, length: BufferLength::WordCount(3), write: true }]);
    assert_eq!(known.get(bget.id).unwrap().writes(), &MirKnownMemoryWrites::Unknown);
    let mut stale = p.clone();
    let changed = stale.routines.iter_mut().find(|r| r.id == bget.id).unwrap();
    changed.frame.callee_review.as_mut().unwrap().facts.buffers[0].pointer = 3;
    assert!(reviewed_contract(&stale, stale.routines.iter().find(|r| r.id == bget.id).unwrap()).is_none());
    let buffer = super::super::reviewed_buffers::buffer_accesses(bget, facts).unwrap()[0];
    for (name, ec, ed) in [("Copy", false, false), ("IndirectRead", true, true), ("OneByte", false, true),
        ("EmptyRead", true, true), ("FullRead", false, false)] {
        let caller = p.routines.iter().find(|r| r.name == name).unwrap();
        let (site, call) = caller.blocks.iter().find_map(|b| b.ops.iter().enumerate().find_map(|(op_index, op)|
            matches!(op, MirOp::Call { target: MirCallTarget::Routine(id), .. } if *id == bget.id)
                .then_some((MirSite::Op { block: b.id, op_index }, op)))).unwrap();
        let values = crate::mir6502::runtime_contracts::buffers::argument_values(&p, caller).unwrap();
        if name == "Copy" {
            assert_eq!(MirKnownCalleeSummaries::default().try_writes_at_site(&p, caller, call, &values, site),
                Err("missing residence callee summary"));
            assert_eq!(known.try_writes_at_site(&p, caller, call, &values, site),
                Err("unresolved reviewed buffer destination"));
            assert_eq!(known.writes_at_site(&p, caller, call, &values, site), MirKnownMemoryWrites::Unknown);
        } else if name != "IndirectRead" {
            let count = match name { "OneByte" => 1, "EmptyRead" => 0, "FullRead" => 256, _ => unreachable!() };
            assert_eq!(buffer.project(&p, call, None), (Some(0xec), count), "{name} {call:?}");
        }
        let writes = known.writes_at_site(&p, caller, call, &values, site);
        for (byte, expected) in [(0xec, ec), (0xed, ed), (0xa1, false)] {
            assert_eq!(writes.preserves_private_fixed_byte(MirFixedZpSlot(byte), known.fixed_storage()),
                expected, "{name} ${byte:02x}: {writes:?}");
        }
    }
}
