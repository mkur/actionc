use super::*;

fn storage_observation_fixture(read: u8) -> MirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(
        "PROC Resident(CARD p) RETURN PROC Worker() RETURN",
    ).unwrap()).unwrap();
    let model = crate::semantic::analyze(&ast).unwrap();
    let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
    let mut p = crate::mir6502::lower_program(&nir).unwrap();
    let r = &mut p.routines[0];
    let MirStorageBase::Param(id) = r.frame.params[0].base else { panic!() };
    r.frame.parameter_homes = Some(vec![MirParamBinding {
        param: id, home: MirParamHome::ZeroPage(MirFixedZpSlot(0xe2)),
    }]);
    r.frame.fixed_zero_page.extend([MirFixedZpSlot(0xe2), MirFixedZpSlot(0xe3)]);
    let mut p = crate::mir6502::materialize_program(p, &Mir6502Config::default()).unwrap();
    let r = &mut p.routines[0];
    match read {
        0 => {},
        1 => r.blocks[0].ops.push(load(MirMem::Param { id, offset: 1 })),
        2 => r.blocks[0].ops.push(load(MirMem::FixedZeroPage(MirFixedZpSlot(0xe3)))),
        3 => r.blocks[0].ops.push(MirOp::LoadIndirect {
            consumer: consumer(0xe2), dst: MirDef::Reg(MirReg::A), offset: 0,
        }),
        _ => unreachable!(),
    }
    let r = &mut p.routines[1];
    let mem = MirMem::ZeroPage(MirZpSlot(0));
    r.frame.virtual_zero_page = vec![MirZpSlot(0)];
    r.frame.zero_page_allocations = vec![MirZpAllocation {
        slot: MirZpSlot(0), start: MirFixedZpSlot(0xe3), size: 1,
    }];
    r.blocks[0].ops = vec![imm(23), write(mem.clone()), imm(128), write(mem.clone()), load(mem), sink()];
    p
}

#[test]
fn storage_observation_baseline_has_two_independent_vetoes() {
    for read in 0..4 {
        let p = storage_observation_fixture(read);
        let m = measure(&p, &[&p], 0x3000, crate::runtime::Runtime::ActionCart, &Trace::disabled()).unwrap();
        let worker = &p.routines[1];
        let op = &worker.blocks[0].ops[1];
        let ownership = StorageOwnership::new(&p);
        assert!(ownership.private_store(worker.id, op, None).is_some());
        assert!(ownership.private_store(worker.id, op, Some(&m.memory)).is_none());
        let reads = read_aliases(&p, &m.memory, true);
        assert_eq!(reads.iter().any(|(a, n)| a.is_some_and(|a| 0xe3u16.wrapping_sub(a) < *n)), read != 0);
        assert_eq!(apply(&p, Some(&m.memory), false, &Trace::disabled()).unwrap(), p);
    }
}

#[test]
fn storage_observation_inventory_keeps_owners_aliases_and_lane_extents() {
    use crate::mir6502::analysis::record_bases::{SourceBinding, SourceObject};
    let mut p = storage_observation_fixture(0);
    let mut other = p.routines[0].clone();
    other.id = RoutineId(200);
    p.routines.push(other);
    p.globals.push(fixed_global(0xe4, 1));
    let mut alias = fixed_global(0xe4, 1);
    alias.id = crate::nir::SymbolId(1);
    p.globals.push(alias);
    let m = measure(&p, &[&p], 0x3000, crate::runtime::Runtime::ActionCart, &Trace::disabled()).unwrap();
    let records = m.memory.source_storage().unwrap();
    let aliases: Vec<_> = records.iter().filter(|s| s.contains(0xe3)).collect();
    assert_eq!(aliases.len(), 2);
    assert_eq!(records.iter().filter(|s| s.contains(0xe4)
        && matches!(s.object, SourceObject::Global(_))).count(), 2);
    for owner in [p.routines[0].id, RoutineId(200)] {
        assert!(aliases.iter().any(|s| matches!(&s.object,
            SourceObject::Routine { owner: r, base: MirStorageBase::Param(_), .. } if *r == owner)
            && s.binding == Some(SourceBinding::Parameter(MirParamHome::ZeroPage(MirFixedZpSlot(0xe2))))));
    }
    for a in 0..=255 {
        assert_eq!(m.memory.source_storage_disjoint(a), !matches!(a, 0xe2..=0xe4));
    }
    let r = &mut p.routines[0];
    r.frame.parameter_homes.as_mut().unwrap()[0].home = MirParamHome::Lanes(vec![
        MirParamLane::Reg(MirReg::A), MirParamLane::ZeroPage(MirFixedZpSlot(0xe3)),
    ]);
    r.blocks[0].ops.retain(|op| !matches!(op, MirOp::Store {
        dst: MirAddr::Direct(MirMem::Param { offset: 0, .. }), ..
    }));
    let m = measure(&p, &[&p], 0x3000, crate::runtime::Runtime::ActionCart, &Trace::disabled()).unwrap();
    let lanes: Vec<_> = m.memory.source_storage().unwrap().iter().filter(|s|
        matches!(s.object, SourceObject::Routine { owner, .. } if owner == p.routines[0].id)).collect();
    assert_eq!(lanes.len(), 1);
    assert_eq!((lanes[0].offset, lanes[0].address, lanes[0].bytes), (1, 0xe3, 1));
    let mut missing = m.memory.clone();
    missing.protect_source_storage(None);
    assert!(!missing.source_storage_disjoint(0xe4));
}

fn write(mem: MirMem) -> MirOp {
    MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    }
}

fn consumer(lo: u8) -> MirAddressConsumer {
    MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
        lo: MirFixedZpSlot(lo),
    })
}

fn fixture(mem: &MirMem) -> MirProgram {
    let mut p = program(vec![
        MirOp::MaterializeAddress {
            consumer: consumer(0xac),
            value: MirValue::ConstU16(0x680),
        },
        MirOp::MaterializeAddress {
            consumer: consumer(0xae),
            value: MirValue::ConstU16(0x681),
        },
        imm(23),
        write(mem.clone()),
        MirOp::LoadIndirect {
            consumer: consumer(0xae),
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        },
        imm(128),
        write(mem.clone()),
        load(mem.clone()),
        sink(),
    ]);
    p.routines[0].frame.fixed_zero_page = (0xac..=0xaf).map(MirFixedZpSlot).collect();
    p.routines[0].frame.virtual_zero_page.push(MirZpSlot(0));
    p.routines[0]
        .frame
        .zero_page_allocations
        .push(MirZpAllocation {
            slot: MirZpSlot(0),
            start: MirFixedZpSlot(0xe2),
            size: 1,
        });
    p
}

#[test]
fn same_definition_lifetime_rule_for_spill_allocated_zp_and_fixed_pointer_scratch() {
    for mem in [
        home(),
        MirMem::ZeroPage(MirZpSlot(0)),
        MirMem::FixedZeroPage(MirFixedZpSlot(0xac)),
    ] {
        let p = fixture(&mem);
        let (selected, _, events) = run(&p, &clean(&p));
        let mut expected = p.clone();
        expected.routines[0].blocks[0].ops.remove(3);
        assert_eq!(selected, expected, "{mem:?}: {events:?}");
        assert_eq!(selected.routines[0].frame, p.routines[0].frame);
        let result = &events
            .iter()
            .find(|e| e.kind == "late-cleanup-result")
            .unwrap()
            .data;
        assert_eq!(result["removed_stores"], 1);
        assert_eq!(
            result["image_bytes_before"].as_u64().unwrap()
                - result["image_bytes_after"].as_u64().unwrap(),
            if mem == home() { 3 } else { 2 }
        );
        // A real home read before the overwrite keeps the first definition.
        let mut read = p.clone();
        read.routines[0].blocks[0].ops[4] = load(mem.clone());
        assert_eq!(run(&read, &clean(&read)).0, read, "{mem:?}");
    }
}

fn fixed_global(address: u16, bytes: u16) -> MirGlobal {
    MirGlobal {
        id: crate::nir::SymbolId(0),
        name: "source_cell".into(),
        kind: "BYTE".into(),
        width: Some(MirWidth::Byte),
        storage_size: bytes,
        backing: MirGlobalBacking::Absolute(address),
        init: None,
    }
}

#[test]
fn declared_source_zp_blocks_private_placement_and_ownership() {
    for address in [0xe0, 0xe1, 0xe6, 0xe7, 0xe8, 0xe9, 0xac, 0xad] {
        let mem = if address >= 0xe0 {
            MirMem::ZeroPage(MirZpSlot(0))
        } else {
            MirMem::FixedZeroPage(MirFixedZpSlot(address as u8))
        };
        let mut p = fixture(&mem);
        p.globals.push(fixed_global(address, 1));
        if address >= 0xe0 {
            p.routines[0].frame.zero_page_allocations[0].start = MirFixedZpSlot(address as u8);
        }
        let measured = measure(
            &p,
            &[&p],
            0x3000,
            crate::runtime::Runtime::ActionCart,
            &Trace::disabled(),
        );
        if address >= 0xe0 {
            let diagnostics = measured.err().expect("overlapping allocation rejected");
            let expected = format!("zero-page allocation `zp0` overlaps source-declared byte ${address:02X}");
            assert!(diagnostics.iter().any(|d| d.message == expected), "{diagnostics:?}");
            continue;
        }
        // The declaration has no MIR reads. Emission still publishes it in
        // the source-storage inventory for explicitly addressed scratch.
        let measured = measured.unwrap();
        let ownership = StorageOwnership::new(&p);
        assert!(
            ownership
                .private_store(RoutineId(0), &write(mem), Some(&measured.memory))
                .is_none(),
            "{address:x}"
        );
    }
}

#[test]
fn missing_source_inventory_cannot_certify_private_storage() {
    let p = fixture(&home());
    let mut memory = MirPhysicalMemory::default();
    memory.insert(RoutineId(0), home(), 0x3000, true);
    assert!(
        StorageOwnership::new(&p)
            .private_store(RoutineId(0), &store(), Some(&memory))
            .is_none()
    );
}

#[atari_test::case]
fn ownership_cleanup_executes_all_bytes_in_both_runtimes_and_origins() {
    use crate::runtime::Runtime;
    for runtime in atari_test::runtimes!(Runtime) {
        for origin in [0x3000, 0x41c7] {
            for mem in [
                home(),
                MirMem::ZeroPage(MirZpSlot(0)),
                MirMem::FixedZeroPage(MirFixedZpSlot(0xac)),
            ] {
                let mut p = fixture(&mem);
                p.routines[0].blocks[0]
                    .ops
                    .insert(5, write(MirMem::Absolute(0x7001)));
                let selected = select(
                    p.clone(),
                    &clean(&p),
                    None,
                    &Mir6502Config {
                        enable_late_dead_register_cleanup: false,
                        ..Mir6502Config::optimized()
                    },
                    origin,
                    runtime,
                    &Trace::disabled(),
                )
                .unwrap();
                assert_eq!(count_ops(&p) - count_ops(&selected), 1);
                for program in [&p, &selected] {
                    let mut emitter =
                        crate::codegen::tracked_emitter::TrackedEmitter::with_origin(origin);
                    let summary = emit::emit_program(program, origin, &mut emitter).unwrap();
                    let output = crate::mir6502::codegen_output(
                        emitter.finish_with_relocations().unwrap(),
                        origin,
                        summary,
                        runtime,
                        program,
                    );
                    for input in 0..=255u8 {
                        let mut ram = [0u8; 65536];
                        let start = usize::from(origin);
                        ram[start..start + output.bytes.len()].copy_from_slice(&output.bytes);
                        ram[0x681] = input;
                        for a in [0xe0, 0xe1, 0xe6, 0xe7, 0xe8, 0xe9] {
                            ram[a] = 0xa5;
                        }
                        crate::mir6502::materialize::leaf_test_cpu::run_memory(
                            &mut ram,
                            usize::from(output.routine_addresses[0].address),
                        );
                        assert_eq!((ram[0x7000], ram[0x7001], ram[0x681]), (128, input, input));
                        for a in [0xe0, 0xe1, 0xe6, 0xe7, 0xe8, 0xe9] {
                            assert_eq!(ram[a], 0xa5);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn role_requires_a_declared_home_or_reserved_typed_pointer_use() {
    let mut p = fixture(&home());
    let own = StorageOwnership::new(&p);
    for slot in [0xa0, 0xa1, 0xa3, 0xaa, 0xe0, 0xe6, 0xe8] {
        assert_eq!(
            own.role(RoutineId(0), &MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
            StorageRole::ProgramOrAbi
        );
    }
    assert_eq!(
        own.role(RoutineId(0), &MirMem::Absolute(0xac)),
        StorageRole::ProgramOrAbi
    );
    assert_eq!(
        own.role(RoutineId(0), &MirMem::FixedZeroPage(MirFixedZpSlot(0xac))),
        StorageRole::PointerScratch
    );
    p.routines[0].frame.fixed_zero_page.clear();
    assert_eq!(
        StorageOwnership::new(&p).role(RoutineId(0), &MirMem::FixedZeroPage(MirFixedZpSlot(0xac))),
        StorageRole::ProgramOrAbi
    );
    p.routines[0].blocks[0].ops.push(MirOp::LeaAddr {
        dst: MirDef::Reg(MirReg::A),
        target: home(),
        width: MirWidth::Word,
    });
    assert_eq!(
        StorageOwnership::new(&p).role(RoutineId(0), &home()),
        StorageRole::ProgramOrAbi
    );
}

#[test]
fn explicit_physical_and_abi_readers_keep_all_private_placements() {
    for mem in [
        home(),
        MirMem::ZeroPage(MirZpSlot(0)),
        MirMem::FixedZeroPage(MirFixedZpSlot(0xac)),
    ] {
        let mut p = fixture(&mem);
        p.routines[0].blocks[0].ops[4] = MirOp::Barrier {
            effects: MirEffects {
                memory_reads: MirMemoryEffect::Regions(vec![MirMemoryRegion {
                    kind: MirMemoryRegionKind::AbsoluteRange,
                    offset: 0,
                    size: u16::MAX,
                }]),
                opaque: true,
                ..Default::default()
            },
        };
        assert_eq!(run(&p, &clean(&p)).0, p, "{mem:?}");
        let measured = measure(
            &p,
            &[&p],
            0x3000,
            crate::runtime::Runtime::ActionCart,
            &Trace::disabled(),
        )
        .unwrap();
        let address = measured.memory.address(RoutineId(0), &mem).unwrap();
        p.routines[0].blocks[0].ops[4] = MirOp::Barrier {
            effects: MirEffects {
                memory_reads: MirMemoryEffect::Regions(vec![MirMemoryRegion {
                    kind: if address < 0x100 {
                        MirMemoryRegionKind::ZeroPage
                    } else {
                        MirMemoryRegionKind::AbsoluteRange
                    },
                    offset: address,
                    size: 1,
                }]),
                ..Default::default()
            },
        };
        assert_eq!(run(&p, &clean(&p)).0, p, "explicit physical region {mem:?}");
    }
    let mem = MirMem::FixedZeroPage(MirFixedZpSlot(0xac));
    let mut p = fixture(&mem);
    // A helper explicitly consumes this physical ABI byte even when its other
    // memory effects are empty. Being used as pointer scratch elsewhere does
    // not erase that argument use.
    p.routines[0].blocks[0].ops[4] = MirOp::RuntimeHelper {
        factor: None,
        helper: MirRuntimeHelper::SArgs,
        args: vec![MirArgHome::FixedZeroPage(MirFixedZpSlot(0xac))],
        result: None,
        additional_results: vec![],
        effects: Default::default(),
    };
    // Logical discovery must retain it, without attempting helper emission.
    assert_eq!(apply(&p, None, false, &Trace::disabled()).unwrap(), p);
}

#[test]
fn unknown_source_memory_does_not_expose_non_escaping_temporaries() {
    for mem in [home(), MirMem::ZeroPage(MirZpSlot(0))] {
        for effect in [MirMemoryEffect::Unknown, MirMemoryEffect::All] {
            let mut p = fixture(&mem);
            p.routines[0].blocks[0].ops[4] = MirOp::Barrier {
                effects: MirEffects {
                    memory_reads: effect,
                    opaque: true,
                    ..Default::default()
                },
            };
            let mut expected = p.clone();
            expected.routines[0].blocks[0].ops.remove(3);
            assert_eq!(run(&p, &clean(&p)).0, expected);
        }
    }
}

#[test]
fn private_storage_machine_observations_survive_unknown_effects() {
    for opcode in [0xad, 0x8d, 0xee] { // LDA, STA, INC
        for unknown_first in [false, true] {
            let direct = [opcode, 0xff, 0x6f];
            let unknown = [0xb1, 0x80]; // LDA ($80),Y
            let bytes: Vec<_> = if unknown_first {
                unknown.iter().chain(&direct).copied().collect()
            } else {
                direct.iter().chain(&unknown).copied().collect()
            };
            let mut p = program(vec![MirOp::MachineBlock {
                id: MirMachineBlockId(0),
                effects: MirEffects { memory_reads: MirMemoryEffect::Unknown,
                    memory_writes: MirMemoryEffect::Unknown, ..Default::default() },
            }]);
            p.machine_blocks.push(MirMachineBlock { id: MirMachineBlockId(0),
                source_span: None, items: bytes.into_iter().map(MirMachineItem::Byte).collect() });
            let inventory = machine_storage_observations(&p.machine_blocks[0], &p.routines[0], &p).unwrap();
            let reads: Vec<_> = inventory.reads.iter().flat_map(|a| a.resolve(&p, p.routines[0].id, None).unwrap()).collect();
            let writes: Vec<_> = inventory.writes.iter().flat_map(|a| a.resolve(&p, p.routines[0].id, None).unwrap()).collect();
            assert_eq!(reads.iter().any(|a| a.base == MirMem::Absolute(0x6fff)), opcode != 0x8d);
            assert_eq!(writes.iter().any(|a| a.base == MirMem::Absolute(0x6fff)), opcode != 0xad);
            for address in [0x80, 0x81] {
                assert!(reads.iter().any(|a| a.base == MirMem::FixedZeroPage(MirFixedZpSlot(address))));
            }
            assert_eq!(MirKnownCalleeSummaries::analyze_for_rewriting(&p)
                .get(RoutineId(0)).unwrap().reads(), &MirKnownMemoryReads::Unknown);
            let memory = MirPhysicalMemory::default();
            for writes in [false, true] {
                let observations = machine_observations(&p, &memory, writes);
                assert_eq!(observations.iter().any(|o| o.address == Some(0x6fff)),
                    if writes { opcode != 0xad } else { opcode != 0x8d });
            }
        }
    }
    for (bytes, expected) in [
        (vec![0xb1, 0xff], vec![(0xff, 1), (0, 1)]),
        (vec![0x6c, 0xff, 0x30], vec![(0x30ff, 1), (0x3000, 1)]),
        (vec![0xb5, 0xf0], vec![(0, 256)]),
        (vec![0xbd, 0xff, 0xff], vec![(0xffff, 256)]),
    ] {
        let mut p = program(vec![MirOp::MachineBlock {
            id: MirMachineBlockId(0), effects: Default::default(),
        }]);
        p.machine_blocks.push(MirMachineBlock { id: MirMachineBlockId(0),
            source_span: None, items: bytes.into_iter().map(MirMachineItem::Byte).collect() });
        let actual: Vec<_> = machine_observations(&p, &MirPhysicalMemory::default(), false)
            .into_iter().map(|o| (o.address.unwrap(), o.bytes)).collect();
        assert_eq!(actual, expected);
    }
}

#[test]
fn private_storage_unknown_assembly_read_keeps_only_explicitly_observed_store() {
    for exposed in [false, true] {
        let mem = MirMem::ZeroPage(MirZpSlot(0));
        let mut p = fixture(&mem);
        p.routines[0].blocks[0].ops[4] = MirOp::MachineBlock {
            id: MirMachineBlockId(0),
            effects: MirEffects { memory_reads: MirMemoryEffect::Unknown,
                ..Default::default() },
        };
        let mut bytes = vec![0xb1, 0x80];
        if exposed { bytes.extend([0xa5, 0xe2]); }
        p.machine_blocks.push(MirMachineBlock { id: MirMachineBlockId(0),
            source_span: None, items: bytes.into_iter().map(MirMachineItem::Byte).collect() });
        let mut expected = p.clone();
        if !exposed { expected.routines[0].blocks[0].ops.remove(3); }
        assert_eq!(run(&p, &clean(&p)).0, expected);
    }
}

#[test]
fn typed_machine_reference_exposes_a_temporary_even_with_unknown_reads() {
    let mut p = fixture(&home());
    p.routines[0].blocks[0].ops[4] = MirOp::MachineBlock {
        id: MirMachineBlockId(0),
        effects: MirEffects {
            memory_reads: MirMemoryEffect::Unknown,
            ..Default::default()
        },
    };
    p.machine_blocks.push(MirMachineBlock {
        id: MirMachineBlockId(0),
        source_span: None,
        items: vec![
            MirMachineItem::Byte(0xad),
            MirMachineItem::Relocation {
                symbol_use: None,
                kind: crate::asm6502::InlineAsmRelocationKind::Absolute16,
                target: MirInlineAsmTarget::Memory(home()),
                addend: 0,
                requires_zero_page: false,
                span: crate::source::Span { start: 0, end: 0 },
            },
        ],
    });
    assert_eq!(run(&p, &clean(&p)).0, p);
}

fn call_observer() -> MirOp {
    MirOp::Call {
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            params: vec![],
            result: None,
            additional_results: vec![],
            clobbers: Default::default(),
            preserves: Default::default(),
        },
        args: vec![],
        result: None,
        additional_results: vec![],
        effects: Default::default(),
    }
}

#[test]
fn scratch_reads_keep_explicit_observers_without_transitive_summary_reads() {
    let mut p = program(vec![call_observer()]);
    let mut observer = p.routines[0].clone();
    observer.id = RoutineId(1);
    observer.name = "Observer".into();
    observer.abi = MirRoutineAbi::Action;
    observer.blocks[0].ops = vec![load(MirMem::Absolute(0x680))];
    p.routines.push(observer);
    let memory = MirPhysicalMemory::default();
    let observations = |scratch| {
        read_observations(&p, &memory, scratch).into_iter()
            .filter(|o| o.address == Some(0x680))
            .map(|o| {
                assert_eq!(o.origin == ObservationOrigin::Unscoped, o.site().is_none());
                (o.owner.0, o.site().is_some())
            }).collect::<Vec<_>>()
    };
    assert_eq!(observations(true), [(1, true)]);
    assert_eq!(observations(false), [(1, true), (0, false), (1, false)]);

    let scratch = MirMem::FixedZeroPage(MirFixedZpSlot(0xac));
    let mut p = fixture(&scratch);
    p.routines[0].blocks[0].ops[4] = MirOp::MachineBlock {
        id: MirMachineBlockId(0), effects: Default::default(),
    };
    p.machine_blocks.push(MirMachineBlock {
        id: MirMachineBlockId(0), source_span: None,
        items: [0xa5, 0xac].into_iter().map(MirMachineItem::Byte).collect(),
    });
    for mode in [false, true] {
        assert!(read_observations(&p, &memory, mode).iter()
            .any(|o| o.origin == ObservationOrigin::MachineOperand
                && o.site().is_none() && o.address == Some(0xac)));
    }
    p.machine_blocks.clear();
    let unknown = machine_observations(&p, &memory, false);
    assert_eq!(unknown.len(), 1);
    assert_eq!(unknown[0].origin, ObservationOrigin::Unscoped);
    assert_eq!(unknown[0].address, None);
}

#[test]
fn explicit_numeric_alias_and_called_pointer_pair_keep_definitions() {
    let mem = MirMem::FixedZeroPage(MirFixedZpSlot(0xac));
    let mut p = fixture(&mem);
    p.routines[0].blocks[0].ops[4] = load(MirMem::Absolute(0xac));
    assert_eq!(run(&p, &clean(&p)).0, p);
    let mut callee = fixture(&mem).routines.remove(0);
    callee.id = RoutineId(1);
    callee.name = "ObservePair".into();
    callee.abi = MirRoutineAbi::Action;
    callee.blocks[0].ops = vec![MirOp::LoadIndirect {
        consumer: consumer(0xac),
        dst: MirDef::Reg(MirReg::A),
        offset: 0,
    }];
    p.routines.push(callee);
    p.routines[0].blocks[0].ops[4] = call_observer();
    assert_eq!(run(&p, &clean(&p)).0, p);
}

#[test]
fn storage_observation_certificates_require_logical_definitions_and_current_bindings() {
    use crate::mir6502::{parameter_homes::InvocationHomes, analysis::sites::MirSite};
    for read in [1, 2, 3] {
        let p = storage_observation_fixture(read);
        let m = measure(&p, &[&p], 0x3000, crate::runtime::Runtime::ActionCart, &Trace::disabled()).unwrap();
        let record = &m.memory.source_storage().unwrap()[0];
        let facts = InvocationHomes::new(&p);
        assert!(facts.is_current(&p));
        assert!(facts.certifies_storage(record), "{}", crate::mir6502::format_program(&p));
        let r = &p.routines[0];
        let site = MirSite::Op { block: r.blocks[0].id, op_index: r.blocks[0].ops.len() - 1 };
        let mem = if read == 1 { MirMem::Param { id: crate::nir::ParamId(0), offset: 1 } }
            else { MirMem::FixedZeroPage(MirFixedZpSlot(0xe3)) };
        assert!(facts.read_object(r.id, site, &mem).is_some());
        assert!(facts.read_object(r.id, site, &MirMem::Absolute(0xe3)).is_none());
        assert!(facts.read_object(r.id, MirSite::Op { block: r.blocks[0].id, op_index: 0 }, &mem).is_none());
        let mut bad = p.clone();
        for op in &mut bad.routines[0].blocks[0].ops {
            if let MirOp::Store { dst, .. } = op
                && matches!(dst, MirAddr::Direct(MirMem::Param { offset: 1, .. })) {
                *dst = MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xe3)));
            }
        }
        assert!(!InvocationHomes::new(&bad).certifies_storage(record));
        let mut moved = p.clone();
        moved.routines[0].frame.parameter_homes.as_mut().unwrap()[0].home = MirParamHome::ZeroPage(MirFixedZpSlot(0xe4));
        moved.routines[0].frame.fixed_zero_page.extend([MirFixedZpSlot(0xe4), MirFixedZpSlot(0xe5)]);
        assert!(!InvocationHomes::new(&moved).certifies_storage(record));
    }
}

#[test]
fn storage_observation_local_certificate_excludes_entry_dependence() {
    use crate::mir6502::parameter_homes::InvocationHomes;
    let ast = crate::parser::parse(&crate::lexer::tokenize(
        "CARD output=$7002 PROC Resident() CARD kept kept=23 output=kept RETURN PROC Main() RETURN",
    ).unwrap()).unwrap();
    let model = crate::semantic::analyze(&ast).unwrap();
    let mut p = crate::mir6502::lower_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast, &model))).unwrap();
    let r = &mut p.routines[0];
    let MirStorageBase::Local(id) = r.frame.locals[0].base else { panic!() };
    r.frame.local_homes = Some(vec![MirLocalBinding { local: id, home: MirLocalHome::ZeroPage(MirFixedZpSlot(0xe4)) }]);
    r.frame.fixed_zero_page.extend([MirFixedZpSlot(0xe4), MirFixedZpSlot(0xe5)]);
    let mut p = crate::mir6502::materialize_program(p, &Mir6502Config::default()).unwrap();
    p.routines[0].blocks[0].ops.push(load(MirMem::Local { id, offset: 1 }));
    let m = measure(&p, &[&p], 0x3000, crate::runtime::Runtime::ActionCart, &Trace::disabled()).unwrap();
    let record = m.memory.source_storage().unwrap().iter().find(|s| s.address == 0xe4).unwrap();
    assert!(InvocationHomes::new(&p).certifies_storage(record));
    p.routines[0].blocks[0].ops.retain(|op| !matches!(op,
        MirOp::Store { dst: MirAddr::Direct(MirMem::Local { offset: 1, .. }), .. }));
    assert!(!InvocationHomes::new(&p).certifies_storage(record));
}

#[test]
fn storage_observation_scoped_cleanup_keeps_live_reads_and_replays_placement() {
    use crate::mir6502::{parameter_homes::InvocationHomes, analysis::record_bases::{SourceObject, SourceStorage}};
    for read in 0..4 {
        let p = storage_observation_fixture(read);
        let facts = InvocationHomes::new(&p);
        let m = measure(&p, &[&p], 0x3000, crate::runtime::Runtime::ActionCart, &Trace::disabled()).unwrap();
        let selected = apply_with_observations(&RewriteInput::new(&p), Some(&m.memory), false, &Trace::disabled(), Some(&facts)).unwrap();
        let mut expected = p.clone();
        expected.routines[1].blocks[0].ops.remove(1);
        assert_eq!(selected, expected);
        assert!(only_cleanup_deletions_with_observations(&p, &selected, false, Some(&m.memory), Some(&facts)));
        assert!(!only_cleanup_deletions(&p, &selected, false, Some(&m.memory)));
        let clone = p.clone();
        assert!(!facts.is_current(&clone));
        assert_eq!(apply_with_observations(&RewriteInput::new(&clone), Some(&m.memory), false, &Trace::disabled(), Some(&facts)), Err(Declined::Analysis));
        let mut conflict = m.memory.clone();
        let mut records = conflict.source_storage().unwrap().to_vec();
        records.push(SourceStorage { object: SourceObject::Global(crate::nir::SymbolId(99)), binding: None, offset: 0, address: 0xe3, bytes: 1 });
        conflict.protect_source_storage(Some(records));
        assert_eq!(apply_with_observations(&RewriteInput::new(&p), Some(&conflict), false, &Trace::disabled(), Some(&facts)).unwrap(), p);
        assert!(!only_cleanup_deletions_with_observations(&p, &selected, false, Some(&conflict), Some(&facts)));
        let config = Mir6502Config { enable_scoped_storage_observation: true,
            enable_late_dead_register_cleanup: false, enable_late_register_reuse: false,
            ..Mir6502Config::optimized() };
        assert_eq!(select(p.clone(), &clean(&p), None, &config, 0x3000,
            crate::runtime::Runtime::ActionCart, &Trace::disabled()).unwrap(), expected);
        let mut live = p.clone();
        live.routines[1].blocks[0].ops.insert(2, load(MirMem::ZeroPage(MirZpSlot(0))));
        live.routines[1].blocks[0].ops.insert(3, sink());
        let live_facts = InvocationHomes::new(&live);
        assert_eq!(apply_with_observations(&RewriteInput::new(&live), Some(&m.memory), false, &Trace::disabled(), Some(&live_facts)).unwrap(), live);
        let mut exposed = p.clone();
        exposed.routines[1].blocks[0].ops.insert(2, load(MirMem::Absolute(0xe3)));
        let exposed_facts = InvocationHomes::new(&exposed);
        assert_eq!(apply_with_observations(&RewriteInput::new(&exposed), Some(&m.memory), false, &Trace::disabled(), Some(&exposed_facts)).unwrap(), exposed);
        let mut historical = p.clone();
        historical.routines[0].blocks[0].ops.push(MirOp::LeaAddr {
            dst: MirDef::Reg(MirReg::A), target: MirMem::Param { id: crate::nir::ParamId(0), offset: 0 }, width: MirWidth::Word,
        });
        let constrained = InvocationHomes::with_references(&p, &[&historical]);
        assert_eq!(apply_with_observations(&RewriteInput::new(&p), Some(&m.memory), false, &Trace::disabled(), Some(&constrained)).unwrap(), p);
    }
}

#[atari_test::case]
fn provider_capture_projection_is_exclusive_to_pointer_reads() {
    use crate::mir6502::{lower_program, materialize_program_with_origin_and_runtime};
    let source = "PROC Capture(BYTE a,b,c,d,e) RETURN PROC Main() Capture(1,2,3,4,5) RETURN";
    let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
    let model = crate::semantic::analyze(&ast).unwrap();
    let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
    let mut p = materialize_program_with_origin_and_runtime(
        lower_program(&nir).unwrap(), &Mir6502Config::default(), 0x3000, crate::runtime::Runtime::Standalone,
    ).unwrap();
    let memory = MirPhysicalMemory::default();
    let aliases = |p: &MirProgram| scratch_read_aliases(p, &memory, &Trace::disabled()).ranges().collect::<Vec<_>>();
    let id = p.runtime_helpers.iter().find_map(|h| match h.target {
        MirRuntimeHelperTarget::Routine(id) if h.helper == MirRuntimeHelper::SArgs => Some(id),
        _ => None,
    }).unwrap();
    // The copy body has no data tail. Raw scans see the indexed source
    // and the staging stores. Only pointer analysis projects ABI lanes.
    for writes in [false, true] {
        let accesses: Vec<_> = machine_observations(&p, &memory, writes).into_iter()
            .filter(|o| o.owner == id).map(|o| (o.address, o.bytes)).collect();
        assert!(accesses.iter().any(|(a, _)| *a == Some(0xa0)), "{writes}: {accesses:?}");
    }
    assert!(read_observations(&p, &memory, true).iter().any(|o|
        o.owner == id && o.site().is_none() && o.address == Some(0xa0)));
    assert!(aliases(&p).contains(&(Some(0xa3), 2)));
    p.routines[0].blocks[0].ops.push(load(MirMem::Absolute(0xad)));
    assert!(aliases(&p).contains(&(Some(0xad), 1)));
    p.runtime_helpers.iter_mut().find(|h| h.helper == MirRuntimeHelper::SArgs).unwrap().binding = None;
    assert!(aliases(&p).contains(&(None, 1)));
}

#[atari_test::case]
fn masked_reads_require_proven_leaf_capture_before_sharing_parameter_bytes() {
    use crate::mir6502::{lower_program, materialize_program_with_origin_and_runtime};
    let text =
        "BYTE out PROC Capture(BYTE a,b,c,d,e) out=b RETURN PROC Main() Capture(1,2,3,4,5) RETURN";
    let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
    let model = crate::semantic::analyze(&ast).unwrap();
    let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
    let mut p = materialize_program_with_origin_and_runtime(
        lower_program(&nir).unwrap(),
        &Mir6502Config::default(),
        0x3000,
        crate::runtime::Runtime::Standalone,
    )
    .unwrap();
    let r = &mut p.routines[0];
    let mut bindings = vec![];
    for i in 0..5 {
        let MirStorageBase::Param(param) = r.frame.params[i].base else {
            panic!()
        };
        let slot = MirFixedZpSlot(0xe0 + i as u8);
        r.frame.reserve_named_lane(slot);
        bindings.push(MirParamBinding {
            param,
            home: MirParamHome::ZeroPage(slot),
        });
    }
    r.frame.parameter_homes = Some(bindings);
    let id = r.id;
    let m = measure(
        &p,
        &[],
        0x3000,
        crate::runtime::Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap();
    let param=m.memory.source_storage().unwrap().iter().find(|obj|obj.contains(0xe1) && matches!(obj.object,crate::mir6502::analysis::record_bases::SourceObject::Routine{owner,..} if owner==id)).unwrap();
    let certified = |p: &MirProgram| {
        let mut facts = InvocationHomes::new(p);
        assert!(!facts.certifies_storage(param));
        facts.include_captured_parameters(p);
        facts.certifies_storage(param)
    };
    assert!(certified(&p));
    let mut changed = p.clone();
    changed.routines[0].blocks[0].ops.swap(0, 1);
    assert!(!certified(&changed));
    let mut changed = p.clone();
    changed.routines[0].blocks[0]
        .ops
        .push(p.routines[0].blocks[0].ops[0].clone());
    assert!(!certified(&changed));
    p.runtime_helpers
        .iter_mut()
        .find(|h| h.helper == MirRuntimeHelper::SArgs)
        .unwrap()
        .binding = None;
    assert!(!certified(&p));
}
