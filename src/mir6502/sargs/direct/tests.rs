use super::*;
use crate::mir6502::sargs::tests::program;
use crate::runtime::Runtime;

const CALLS: &str = "BYTE out=$900
PROC First(BYTE a,b,c,d,e) out=a+e RETURN
PROC Second(BYTE a,b,c,d,e) out=b+e RETURN
PROC Sibling() out=42 RETURN
PROC Tail() First(1,2,3,4,5) RETURN
PROC Parent() Tail() Second(5,4,3,2,1) RETURN
PROC Main() Parent() Sibling() RETURN";

fn candidate(source: &str, runtime: Runtime) -> MirProgram {
    let mut p = program(source, runtime);
    for i in 0..p.routines.len() {
        if let Some(g) = bind(&p, &p.routines[i], Form::Direct) {
            let MirOp::SArgsCapture { generated, .. } = &mut p.routines[i].blocks[0].ops[0] else {
                unreachable!()
            };
            *generated = Some(g);
        }
    }
    let body = p
        .runtime_helpers
        .iter()
        .find_map(|h| match h.target {
            MirRuntimeHelperTarget::Routine(id) if h.helper == MirRuntimeHelper::SArgs => Some(id),
            _ => None,
        })
        .unwrap();
    p.runtime_helpers
        .retain(|h| h.helper != MirRuntimeHelper::SArgs);
    p.routines.retain(|r| r.id != body);
    assert!(direct_owners(&p).next().is_some());
    p
}

fn id(p: &MirProgram, name: &str) -> RoutineId {
    p.routines.iter().find(|r| r.name == name).unwrap().id
}

#[test]
fn callers_include_both_roots_tail_calls_and_cycles_but_exclude_siblings() {
    let mut p = candidate(CALLS, Runtime::Standalone);
    let expected = ["First", "Second", "Tail", "Parent", "Main"].map(|name| id(&p, name));
    let providers = observations::arithmetic_bodies(&p).unwrap();
    assert_eq!(affected(&p, &providers).unwrap(), BTreeSet::from(expected));
    let call = p
        .routines
        .iter()
        .find(|r| r.name == "Main")
        .unwrap()
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|op| matches!(op,MirOp::Call{target:MirCallTarget::Routine(t),..} if *t==expected[3]))
        .unwrap()
        .clone();
    let append = |p: &mut MirProgram, name: &str| {
        p.routines
            .iter_mut()
            .find(|r| r.name == name)
            .unwrap()
            .blocks[0]
            .ops
            .push(call.clone())
    };
    append(&mut p, "Tail");
    assert_eq!(affected(&p, &providers).unwrap(), BTreeSet::from(expected));
    append(&mut p, "Sibling");
    assert!(
        affected(&p, &providers)
            .unwrap()
            .contains(&id(&p, "Sibling"))
    );
}

#[test]
fn escaped_entries_and_unknown_callbacks_refuse_the_proof() {
    let mut p = candidate(CALLS, Runtime::Standalone);
    let root = id(&p, "First");
    let providers = observations::arithmetic_bodies(&p).unwrap();
    let main = p.routines.iter_mut().find(|r| r.name == "Main").unwrap();
    let call = main
        .blocks
        .iter_mut()
        .flat_map(|b| &mut b.ops)
        .find(|op| matches!(op, MirOp::Call { .. }))
        .unwrap();
    let MirOp::Call { target, .. } = call else {
        unreachable!()
    };
    *target = MirCallTarget::Indirect {
        target: MirValue::ConstU16(0x600),
        width: MirWidth::Word,
    };
    assert_eq!(affected(&p, &providers), Err("unknown-edge"));
    p.routines[0].blocks[0].ops.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::Absolute(0x900)),
        src: MirValue::RoutineAddr(root),
        width: MirWidth::Word,
    });
    assert_eq!(affected(&p, &providers), Err("alternate-entry"));
}

use crate::mir6502::{
    LateProgram,
    analysis::record_bases::MirPhysicalMemory,
    late_cleanup::{row_reads::RowReads, scratch_read_aliases},
};

fn layout(p: &MirProgram) -> MirPhysicalMemory {
    let t = Trace::disabled();
    let input = LateProgram::new(p.clone(), 0x3000);
    input.view().measure(&t).unwrap().protected_memory(&[p], &t)
}

fn inventory(p: &MirProgram, map: &MirPhysicalMemory) -> Result<Vec<Read>, Refusal> {
    let aliases = scratch_read_aliases(p, map, &Trace::disabled());
    let rows = RowReads::new(p, map, &aliases);
    let providers = rows.checked_bodies(&LANES)?;
    reads::collect(&rows, &providers)
}

fn load(mem: MirMem) -> MirOp {
    MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    }
}

#[test]
fn the_map_and_all_read_kinds_still_matter() {
    use crate::mir6502::analysis::record_bases::{SourceObject, SourceStorage};
    let p = candidate(CALLS, Runtime::Standalone);
    let mut map = layout(&p);
    let user = id(&p, "Sibling");
    let temp = MirMem::ZeroPage(MirZpSlot(1234));
    map.insert(user, temp.clone(), 0xa1, true);
    let probe = |op| {
        let mut q = p.clone();
        q.routines.iter_mut().find(|r| r.id == user).unwrap().blocks[0]
            .ops
            .push(op);
        inventory(&q, &map)
    };
    assert!(inventory(&p, &map).is_ok());
    let err = probe(load(MirMem::Absolute(0xa2))).unwrap_err();
    assert_eq!(err.reason, "explicit-read");
    assert_eq!(err.read.unwrap().byte, 0xa2);
    assert_eq!(probe(load(temp)).unwrap_err().reason, "temporary");
    assert_eq!(
        probe(MirOp::UpdateIndexedMem {
            base: MirMem::Absolute(0xffa3),
            op: MirUpdateOp::Inc
        })
        .unwrap_err()
        .reason,
        "indexed-read"
    );
    let mut records = map.source_storage().unwrap().to_vec();
    records.push(SourceStorage {
        object: SourceObject::Global(crate::nir::SymbolId(9000)),
        binding: None,
        address: 0x9f,
        offset: 0,
        bytes: 2,
    });
    map.protect_source_storage(Some(records));
    assert_eq!(inventory(&p, &map).unwrap_err().reason, "source-storage");
    map.protect_source_storage(None);
    assert_eq!(inventory(&p, &map).unwrap_err().reason, "missing-storage");
}

#[test]
fn buffer_order_is_bound_to_the_actual_provider() {
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        let source = "CARD count=$904
            PROC Main() MoveBlock($700,$9F,3) MoveBlock($710,$A2,count) RETURN";
        let mut p = program(source, runtime);
        let map = layout(&p);
        let calls: Vec<_> = p
            .routines
            .iter()
            .flat_map(|r| &r.blocks)
            .flat_map(|b| &b.ops)
            .filter(|op| matches!(op, MirOp::Call { .. }))
            .collect();
        assert_eq!(calls.len(), 2);
        for op in &calls {
            assert!(reads::stores_before_buffer(op), "{op:?}");
        }
        inventory(&p, &map).unwrap();
        let MirOp::Call { abi, .. } = calls[0] else {
            unreachable!()
        };
        let implementation = abi
            .library
            .as_ref()
            .unwrap()
            .implementation
            .as_ref()
            .unwrap();
        match implementation.target {
            MirRuntimeHelperTarget::Routine(_) => {
                let id = implementation.machines[0].id;
                p.machine_blocks
                    .iter_mut()
                    .find(|m| m.id == id)
                    .unwrap()
                    .items[0] = MirMachineItem::Byte(0xa5);
            }
            MirRuntimeHelperTarget::KnownAbsolute(a) => {
                let call = p
                    .routines
                    .iter_mut()
                    .flat_map(|r| &mut r.blocks)
                    .flat_map(|b| &mut b.ops)
                    .find(|op| matches!(op, MirOp::Call { .. }))
                    .unwrap();
                let MirOp::Call {
                    target: MirCallTarget::Runtime { address, .. },
                    ..
                } = call
                else {
                    unreachable!()
                };
                *address = Some(a + 2);
            }
            _ => unreachable!(),
        }
        assert!(inventory(&p, &map).is_err());
    }
}
