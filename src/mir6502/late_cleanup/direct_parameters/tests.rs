use super::*;
use crate::{mir6502::preparation::Executable, runtime::Runtime};

const SOURCE: &str = "fixtures/runtime/direct_parameter_bytes.act";
fn image(source: &str, rt: Runtime) -> Executable {
    super::super::tests::linked_image(
        source,
        rt,
        &Mir6502Config {
            enable_direct_parameter_byte_consumption: false,
            ..Mir6502Config::optimized()
        },
    )
}
fn neutral() -> Executable {
    static BASE: std::sync::OnceLock<Executable> = std::sync::OnceLock::new();
    BASE.get_or_init(|| image(SOURCE, Runtime::ActionCart))
        .clone()
}
fn named<'a>(p: &'a mut MirProgram, name: &str) -> &'a mut MirRoutine {
    p.routines.iter_mut().find(|r| r.name == name).unwrap()
}
fn sources(x: &Executable, name: &str) -> Vec<MirReg> {
    let id = x
        .program
        .routines
        .iter()
        .find(|r| r.name == name)
        .unwrap()
        .id;
    plans(&x.program, &x.memory, &Trace::disabled(), false)
        .get(&id)
        .into_iter()
        .flat_map(|plan| &plan.uses)
        .map(|u| u.capture.reg)
        .collect()
}
fn checkpoint(mut x: Executable, names: [&str; 4]) {
    use MirReg::*;
    let edits = plans(&x.program, &x.memory, &Trace::disabled(), false);
    for (name, regs) in names
        .into_iter()
        .zip([vec![A, X, Y], vec![A, X, Y], vec![A, X], vec![X]])
    {
        let r = named(&mut x.program, name);
        let uses = &edits
            .get(&r.id)
            .unwrap_or_else(|| panic!("no plan for {name}"))
            .uses;
        assert_eq!(
            uses.iter().map(|u| u.capture.reg).collect::<Vec<_>>(),
            regs,
            "{name}"
        );
        let before = r.blocks[0].ops.clone();
        apply_uses(r, uses);
        for (old, new) in before.iter().zip(&r.blocks[0].ops) {
            if !matches!(old, MirOp::MaterializeIndexedAddress { .. }) {
                assert_eq!(old, new);
            }
        }
    }
    PreEmission::new(&x.program, 0x3000).verify().unwrap();
}
#[test]
fn uses_each_register_until_its_own_clobber() {
    checkpoint(neutral(), ["Earlier", "Lower", "Sequential", "Matching"]);
}

#[test]
#[ignore = "build all four SORT images"]
fn sort_index_inventory() {
    for rt in [Runtime::ActionCart, Runtime::Standalone] {
        for source in [
            "samples/toolkit/modern/SORT.DM1",
            "samples/toolkit/modern/SORT.DM2",
        ] {
            let x = image(source, rt);
            checkpoint(x.clone(), ["BAscend", "CAscend", "IAscend", "SAscend"]);
            for name in ["BSwap", "CSwap", "ISwap"] {
                let expected = if rt == Runtime::ActionCart {
                    vec![MirReg::A, MirReg::X]
                } else {
                    vec![MirReg::X]
                };
                assert_eq!(sources(&x, name), expected, "{name} {rt:?}");
            }
            let mut probe = x.clone();
            let stores = run(&mut probe);
            assert_eq!(stores.len(), 1, "{source} {rt:?}");
            let actual: BTreeSet<_> = stores[&0xa0].iter().map(|s| s.0).collect();
            let expected = [
                "BAscend", "BDescend", "CAscend", "CDescend", "IAscend", "IDescend",
            ]
            .map(|name| named(&mut probe.program, name).id);
            assert_eq!(actual, BTreeSet::from(expected), "{source} {rt:?}");
            PreEmission::new(&probe.program, 0x3000).verify().unwrap();
            checkpoint(x, ["BDescend", "CDescend", "IDescend", "SDescend"]);
        }
    }
}

#[test]
fn rejects_broken_prefix_lanes_aliases_and_reentry() {
    for case in 0..7 {
        let mut x = neutral();
        let r = named(&mut x.program, "Earlier");
        let entry = r.blocks[0].id;
        let ops = &mut r.blocks[0].ops;
        match case {
            0 => ops.swap(0, 1),
            1 => r.blocks[1].terminator = MirTerminator::Jump(MirEdge::plain(entry)),
            2 => x.memory.protect_execution_ranges(vec![(0xa0, 0xa1)]),
            3..=5 => {
                let MirOp::MaterializeIndexedAddress {
                    index: MirValue::Word { lo, hi },
                    consumer:
                        MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: pair }),
                    scale,
                    ..
                } = &mut ops[3]
                else {
                    unreachable!()
                };
                match case {
                    3 => std::mem::swap(lo, hi),
                    4 => pair.0 = 0xa1,
                    _ => *scale = 3,
                }
            }
            _ => {
                let store = ops[0].clone();
                ops.insert(3, store);
            }
        }
        assert!(sources(&x, "Earlier").is_empty(), "{case}");
    }
}

#[test]
fn writes_through_registers_or_physical_aliases_invalidate_only_affected_lanes() {
    use MirReg::*;
    let mut x = neutral();
    named(&mut x.program, "Earlier").blocks[0].ops.insert(
        3,
        MirOp::LoadImm {
            dst: MirDef::Reg(X),
            width: MirWidth::Byte,
            value: 4,
        },
    );
    assert_eq!(sources(&x, "Earlier"), [A, Y]);
    let mut x = neutral();
    named(&mut x.program, "Earlier").blocks[0].ops.insert(
        3,
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xa1))),
            src: MirValue::Def(MirDef::Reg(A)),
            width: MirWidth::Byte,
        },
    );
    let regs = sources(&x, "Earlier");
    assert!(!regs.contains(&X));
    assert!(regs.contains(&Y));
    let mut x = neutral();
    let call = named(&mut x.program, "Matching").blocks[0].ops[18].clone();
    named(&mut x.program, "Earlier").blocks[0]
        .ops
        .insert(3, call);
    assert!(sources(&x, "Earlier").is_empty());
}

fn run(x: &mut Executable) -> entry::Stores {
    consume(&mut x.program, &x.memory, true, &Trace::disabled()).stores
}

#[test]
fn shared_homes_and_result_overwrites_are_checked_together() {
    let mut x = neutral();
    let stores = run(&mut x);
    assert_eq!(stores.values().map(Vec::len).sum::<usize>(), 11);
    assert_eq!(stores[&0xa0].len(), 3);
    PreEmission::new(&x.program, 0x3000).verify().unwrap();
}

fn read(a: u8) -> MirOp {
    MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(a))),
        width: MirWidth::Byte,
    }
}

fn with_machine_reader() -> Executable {
    let mut x = neutral();
    let id = MirMachineBlockId(x.program.machine_blocks.len() as u32);
    x.program.machine_blocks.push(MirMachineBlock {
        id,
        source_span: None,
        items: [0xa5, 0xa0].into_iter().map(MirMachineItem::Byte).collect(), // LDA $A0
    });
    named(&mut x.program, "Main").blocks[0]
        .ops
        .push(MirOp::MachineBlock {
            id,
            effects: MirEffects::default(),
        });
    x
}

#[test]
fn separate_machine_reader_cannot_see_the_capture_before_both_result_writes() {
    let mut x = with_machine_reader();
    let owner = named(&mut x.program, "Earlier").id;
    let session = crate::mir6502::trace::Mir6502Trace::default();
    let changes = consume(&mut x.program, &x.memory, true, &session.context());
    assert!(changes.stores[&0xa0].iter().any(|s| s.0 == owner));
    assert!(!changes.stores.contains_key(&0xa1));
    let remaining = &changes.remaining[&owner];
    assert_eq!(
        remaining
            .iter()
            .map(|c| (c.slot.0, c.index))
            .collect::<Vec<_>>(),
        [(0xa1, 0), (0xa2, 1)]
    );
    for c in remaining {
        assert!(
            matches!(&named(&mut x.program, "Earlier").blocks[0].ops[c.index],
            MirOp::Store { dst: MirAddr::Direct(m), src: MirValue::Def(MirDef::Reg(r)), .. }
            if *m == c.mem && *r == c.reg)
        );
    }
    let events = session.events();
    let decision = |byte: u8| {
        &events
            .iter()
            .find(|e| {
                e.kind == "direct-parameter-capture"
                    && e.data["owner"] == owner.0
                    && e.data["byte"] == byte
            })
            .unwrap()
            .data
    };
    assert_eq!(decision(0xa0)["outcome"], "overwritten");
    assert_eq!(decision(0xa0)["global_refusal"], "opaque-machine");
    assert!(decision(0xa0)["local_refusal"].is_null());
    assert_eq!(decision(0xa1)["local_refusal"], "missing-overwrite");
    assert!(changes.preserved(&x.program, &x.memory, &Trace::disabled()));
    // A missing inventory on final replay must invalidate the deletion.
    x.program.machine_blocks.clear();
    assert!(!changes.preserved(&x.program, &x.memory, &Trace::disabled()));
}

#[test]
fn machine_exception_needs_a_closed_path_to_the_single_result_byte() {
    let mut base = with_machine_reader();
    run(&mut base);
    let call = named(&mut base.program, "Matching").blocks[0]
        .ops
        .iter()
        .find(|op| matches!(op, MirOp::Call { .. }))
        .unwrap()
        .clone();
    for case in 0..8 {
        let mut x = base.clone();
        let r = named(&mut x.program, "Earlier");
        let owner = r.id;
        let arm = &mut r.blocks[1];
        match case {
            0 => {}
            1 => r.direct_result_abi = None,
            2 => r.direct_result_abi = Some(MirDirectResultAbi::Scalar(MirAbiIntegerWidth::Word)),
            3 => {
                arm.ops.pop();
            }
            4 => arm.ops.insert(0, read(0xa0)),
            5 => arm.ops.insert(0, call.clone()),
            6 => {
                arm.ops.pop();
                arm.terminator = MirTerminator::Jump(MirEdge::plain(arm.id));
            }
            _ => x.memory.protect_execution_ranges(vec![(0xa0, 0xa1)]),
        }
        let aliases = scratch_read_aliases(&x.program, &x.memory, &Trace::disabled());
        let rows = row_reads::RowReads::new(&x.program, &x.memory, &aliases);
        assert_eq!(overwritten(&rows, owner, 0xa0).is_ok(), case == 0, "{case}");
    }
}

#[test]
fn same_owner_unresolved_and_unscoped_reads_still_block_the_local_proof() {
    let mut x = with_machine_reader();
    run(&mut x);
    let owner = named(&mut x.program, "Earlier").id;
    for case in 0..4 {
        let mut aliases = scratch_read_aliases(&x.program, &x.memory, &Trace::disabled());
        let read = aliases
            .sites
            .iter_mut()
            .find(|r| r.origin == ObservationOrigin::MachineOperand && r.address == Some(0xa0))
            .unwrap();
        match case {
            0 => read.owner = owner,
            1 => read.address = None,
            2 => read.origin = ObservationOrigin::Unscoped, // transitive summary
            _ => {
                read.origin = ObservationOrigin::Unscoped;
                read.mem = None;
                read.address = Some(0x9f);
                read.bytes = 2; // numeric buffer overlaps only at its second byte
            }
        }
        let rows = row_reads::RowReads::new(&x.program, &x.memory, &aliases);
        assert!(overwritten(&rows, owner, 0xa0).is_err(), "{case}");
    }
}

#[test]
fn keep_the_store_on_a_missing_result_path_or_an_earlier_observation() {
    for case in 0..3 {
        let mut x = neutral();
        let r = named(&mut x.program, "Earlier");
        let saved = r.blocks[0].ops[0].clone();
        let owner = r.id;
        match case {
            0 => {
                r.blocks[1].ops.pop();
            }
            1 => r.blocks[1].ops.insert(0, read(0xa0)),
            _ => r.blocks[0].terminator = MirTerminator::Jump(MirEdge::plain(r.blocks[2].id)),
        }
        let removed = run(&mut x);
        let dropped = removed
            .get(&0xa0)
            .is_some_and(|s| s.iter().any(|&(id, _, _)| id == owner));
        assert_eq!(dropped, case == 2, "{case}");
        let ops = &named(&mut x.program, "Earlier").blocks[0].ops;
        assert_eq!(ops.contains(&saved), !dropped);
        assert!(ops.iter().any(|op| matches!(op,MirOp::MaterializeIndexedAddress{index:MirValue::Word{lo,..},..} if **lo==MirValue::Def(MirDef::Reg(MirReg::A)))));
    }
}

#[test]
fn caller_reads_overlapping_storage_and_missing_inventory_keep_the_saved_byte() {
    use crate::mir6502::analysis::record_bases::{SourceObject, SourceStorage};
    for case in 0..3 {
        let mut x = neutral();
        match case {
            0 => named(&mut x.program, "Main").blocks[0].ops.push(read(0xa1)),
            1 => {
                let mut records = x.memory.source_storage().unwrap().to_vec();
                records.push(SourceStorage {
                    address: 0xa0,
                    bytes: 2,
                    offset: 0,
                    binding: None,
                    object: SourceObject::Global(crate::nir::SymbolId(9000)),
                });
                x.memory.protect_source_storage(Some(records));
            }
            _ => x.memory.protect_source_storage(None),
        }
        let changes = consume(&mut x.program, &x.memory, true, &Trace::disabled());
        assert!(changes.registers >= 9);
        assert!(!changes.stores.contains_key(&0xa1), "{case}");
    }
}

#[test]
fn the_incoming_fourth_byte_and_outgoing_call_have_distinct_lifetimes() {
    for case in 0..6 {
        let mut x = neutral();
        let b = &mut named(&mut x.program, "Matching").blocks[0];
        let saved = b.ops[4].clone();
        let outgoing = b.ops[14].clone();
        let call = b.ops[18].clone();
        match case {
            0 => {}
            1 => b.ops.insert(10, outgoing.clone()),
            2 => b.ops.insert(11, read(0xe3)),
            3 => b.ops.insert(
                5,
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    width: MirWidth::Byte,
                    value: 4,
                },
            ),
            4 => {
                let MirOp::MaterializeIndexedAddress {
                    consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }),
                    ..
                } = &mut b.ops[10]
                else {
                    unreachable!()
                };
                lo.0 = 0xa3;
            }
            _ => x.memory.protect_execution_ranges(vec![(0xa3, 0xa4)]),
        }
        let changes = consume(&mut x.program, &x.memory, true, &Trace::disabled());
        let ops = &named(&mut x.program, "Matching").blocks[0].ops;
        assert_eq!(changes.copies, usize::from(case == 0), "{case}");
        assert_eq!(ops.contains(&saved), case != 0);
        assert!(ops.contains(&outgoing) && ops.contains(&call));
        let indexes = ops
            .iter()
            .filter_map(|op| {
                if let MirOp::MaterializeIndexedAddress {
                    index: MirValue::Word { lo, hi },
                    ..
                } = op
                {
                    Some((lo.as_ref(), hi.as_ref()))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(indexes[0].1, &MirValue::Def(MirDef::Reg(MirReg::X)));
        assert_eq!(
            indexes[0].0 == &MirValue::Def(MirDef::Reg(MirReg::A)),
            case == 0
        );
        assert!(matches!(
            indexes[1].0,
            MirValue::PointerCell(MirMem::Param { offset: 0, .. })
        ));
        assert_eq!(
            indexes[1].1 == &MirValue::PointerCell(MirMem::FixedZeroPage(MirFixedZpSlot(0xa3))),
            case == 0
        );
    }
}

#[test]
fn a_flag_branch_immediately_after_the_copy_cannot_lose_its_load() {
    let mut x = neutral();
    let b = &mut named(&mut x.program, "Matching").blocks[0];
    b.ops.truncate(5);
    let MirTerminator::Branch { cond, .. } = &mut b.terminator else {
        unreachable!()
    };
    *cond = MirCond::FlagTest(MirFlagTest::ZSet);
    let original = b.clone();
    run(&mut x);
    assert_eq!(named(&mut x.program, "Matching").blocks[0], original);
}

#[test]
#[ignore = "four linked SORT builds with independent forwarding switches"]
fn sort_uses_and_tail_forwarding_compose() {
    let source = "samples/toolkit/modern/SORT.DM1";
    let size = |direct, tail| {
        let config = Mir6502Config {
            enable_direct_parameter_byte_consumption: direct,
            enable_branching_tail_call_forwarding: tail,
            ..Mir6502Config::optimized()
        };
        let x = super::super::tests::linked_image(source, Runtime::ActionCart, &config);
        x.output.bytes.len()
    };
    let both = size(true, true);
    let tails = size(false, true);
    let direct = size(true, false);
    let neither = size(false, false);
    assert_eq!(
        (neither - tails, neither - direct, neither - both),
        // Ten more saves need the substituted reads and the validated jumps.
        (46, 45, 111)
    );
}

#[test]
fn the_final_map_and_a_new_read_can_each_invalidate_a_deletion() {
    let mut x = neutral();
    let changes = consume(&mut x.program, &x.memory, true, &Trace::disabled());
    assert!(changes.preserved(&x.program, &x.memory, &Trace::disabled()));
    let mut other = x.memory.clone();
    other.protect_execution_ranges(vec![(0xa1, 0xa2)]);
    assert!(!changes.preserved(&x.program, &other, &Trace::disabled()));
    named(&mut x.program, "Main").blocks[0].ops.push(read(0xe3));
    assert!(!changes.preserved(&x.program, &x.memory, &Trace::disabled()));
}

#[test]
fn the_first_pointer_write_may_invalidate_a_later_saved_index() {
    let mut x = neutral();
    let ops = &mut named(&mut x.program, "Earlier").blocks[0].ops;
    let MirOp::MaterializeIndexedAddress {
        consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }),
        ..
    } = &mut ops[3]
    else {
        unreachable!()
    };
    lo.0 = 0xa2;
    assert!(!sources(&x, "Earlier").contains(&MirReg::Y));
}
