use super::*;
use crate::{mir6502::preparation::Executable, runtime::Runtime};

const SOURCE: &str = "fixtures/runtime/direct_parameter_bytes.act";
fn image(source: &str, rt: Runtime) -> Executable {
    super::super::tests::linked_image(source, rt, &Mir6502Config::optimized())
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
    plans(&x.program, &x.memory, &Trace::disabled())
        .get(&id)
        .into_iter()
        .flatten()
        .map(|u| u.capture.reg)
        .collect()
}
fn checkpoint(mut x: Executable, names: [&str; 4]) {
    use MirReg::*;
    let edits = plans(&x.program, &x.memory, &Trace::disabled());
    for (name, regs) in names
        .into_iter()
        .zip([vec![A, X, Y], vec![A, X, Y], vec![A, X], vec![X]])
    {
        let r = named(&mut x.program, name);
        let uses = edits
            .get(&r.id)
            .unwrap_or_else(|| panic!("no plan for {name}"));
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
            let mut probe = x.clone();
            let stores = run(&mut probe);
            assert_eq!(
                stores.values().map(Vec::len).sum::<usize>(),
                if rt == Runtime::ActionCart { 6 } else { 0 },
                "{source} {rt:?}"
            );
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
    let (_, stores) = consume(&mut x.program, &x.memory, true, &Trace::disabled());
    stores
}

#[test]
fn shared_homes_and_result_overwrites_are_checked_together() {
    let mut x = neutral();
    let stores = run(&mut x);
    assert_eq!(stores.values().map(Vec::len).sum::<usize>(), 9);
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
        let (uses, stores) = consume(&mut x.program, &x.memory, true, &Trace::disabled());
        assert_eq!(uses, 9);
        assert!(!stores.contains_key(&0xa1), "{case}");
    }
}
