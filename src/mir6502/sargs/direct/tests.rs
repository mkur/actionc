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

#[atari_test::case]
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

#[atari_test::case]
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
    reads::collect(&rows, &providers, &LANES)
}

fn load(mem: MirMem) -> MirOp {
    MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    }
}

#[atari_test::case]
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

#[atari_test::case]
fn buffer_order_is_bound_to_the_actual_provider() {
    for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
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
fn check(p: &MirProgram, map: &MirPhysicalMemory) -> Result<(), Refusal> {
    let aliases = scratch_read_aliases(p, map, &Trace::disabled());
    prove(&RowReads::new(p, map, &aliases))
}

fn slot(byte: u8) -> MirMem {
    MirMem::FixedZeroPage(MirFixedZpSlot(byte))
}
fn store(byte: u8) -> MirOp {
    MirOp::Store {
        dst: MirAddr::Direct(slot(byte)),
        src: MirValue::Def(MirDef::Reg(MirReg::X)),
        width: MirWidth::Byte,
    }
}

#[atari_test::case]
fn independent_reads_need_definitions_on_both_branches() {
    let mut p = candidate(CALLS, Runtime::Standalone);
    let map = layout(&p);
    let sibling = p.routines.iter().position(|r| r.name == "Sibling").unwrap();
    let block = |n, ops, terminator| MirBlock {
        id: MirBlockId(n),
        ops,
        terminator,
        params: vec![],
        label: format!("test{n}"),
    };
    let edge = |n| MirEdge::plain(MirBlockId(n));
    p.routines[sibling].blocks = vec![
        block(
            0,
            vec![],
            MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZSet),
                then_edge: edge(1),
                else_edge: edge(2),
            },
        ),
        block(1, vec![store(0xa1)], MirTerminator::Jump(edge(3))),
        block(2, vec![store(0xa1)], MirTerminator::Jump(edge(3))),
        block(3, vec![load(slot(0xa1))], MirTerminator::Return),
    ];
    check(&p, &map).unwrap();
    p.routines[sibling].blocks[2].ops.clear();
    assert_eq!(check(&p, &map).unwrap_err().reason, "incoming-read");
    p.routines[sibling].blocks[2].ops.push(MirOp::UpdateMem {
        op: MirUpdateOp::Inc,
        mem: slot(0xa1),
        width: MirWidth::Byte,
    });
    assert!(check(&p, &map).is_err());
}

#[atari_test::case]
fn both_entries_are_checked_together_including_the_returning_caller() {
    let mut p = candidate(CALLS, Runtime::Standalone);
    let map = layout(&p);
    check(&p, &map).unwrap();
    let caller = id(&p, "Parent");
    let r = p.routines.iter_mut().find(|r| r.id == caller).unwrap();
    r.blocks.last_mut().unwrap().ops.push(load(slot(0xa2)));
    let err = check(&p, &map).unwrap_err();
    assert_eq!(err.reason, "caller-read");
    assert_eq!(err.read.unwrap().owner, caller);
    let second = p.routines.iter_mut().find(|r| r.name == "Second").unwrap();
    let MirOp::SArgsCapture {
        generated: Some(g), ..
    } = &mut second.blocks[0].ops[0]
    else {
        unreachable!()
    };
    Arc::make_mut(g).form = Form::Loop;
    assert_eq!(direct_owners(&p).count(), 1);
    // The first version conservatively rejects reads even with a staged sibling.
    assert_eq!(check(&p, &map).unwrap_err().reason, "caller-read");
}

#[test]
#[ignore = "release qualification for the practice image"]
fn practice_capture_inventory() {
    use crate::mir6502::{Mir6502Config, select_image};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/mr-robot");
    let loaded = crate::includes::load_compilation(
        &root.join("main.act"),
        &crate::includes::ModuleLoadOptions {
            module_paths: vec![root.join("practice")],
            ..Default::default()
        },
    )
    .unwrap();
    let model = crate::semantic::analyze_compilation_with_options(
        &loaded,
        crate::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let semir = crate::linker::select_semir(
        &crate::semantic::ir::lower_compilation(&loaded, &model),
        crate::linker::SemLinkPolicy::EntryReachable,
    )
    .unwrap();
    let nir = crate::nir::optimize_program(&crate::nir::lower_program(&semir)).unwrap();
    let config = Mir6502Config {
        initial_error_handler_exits: true,
        enable_direct_sargs: false,
        ..Mir6502Config::optimized()
    };
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        let trace = Trace::disabled();
        let selected = select_image(&nir, 0x3000, &config, runtime, &trace).unwrap();
        eprintln!(
            "staged {runtime:?} {}",
            crate::codegen::format_load_file(&selected.output).len()
        );
        let mut p = selected.program;
        for r in &mut p.routines {
            if let Some(MirOp::SArgsCapture {
                generated: Some(g), ..
            }) = r.blocks.first_mut().and_then(|b| b.ops.first_mut())
            {
                Arc::make_mut(g).form = Form::Direct;
            }
        }
        assert_eq!(direct_owners(&p).count(), 2);
        let map = layout(&p);
        let providers = observations::arithmetic_bodies(&p).unwrap();
        let names = |s: BTreeSet<_>| {
            p.routines
                .iter()
                .filter(|r| s.contains(&r.id))
                .map(|r| r.name.clone())
                .collect::<Vec<_>>()
        };
        let users = affected(&p, &providers).unwrap();
        eprintln!("callers {:?}", names(users.clone()));
        let reads = inventory(&p, &map).unwrap();
        let direct = reads
            .iter()
            .filter(|r| r.site.is_some())
            .collect::<Vec<_>>();
        eprintln!(
            "reads {:?} {:?}",
            direct.len(),
            names(direct.iter().map(|r| r.owner).collect())
        );
        check(&p, &map).unwrap();
        assert_eq!(users.len(), 6);
        assert!(reads.iter().all(|r| !users.contains(&r.owner)));
    }
}

#[atari_test::case]
fn the_result_must_be_supplied_and_cannot_hide_an_old_value() {
    let source = "BYTE out=$900
PROC Receive(BYTE a,b,c,d,e) out=a+e RETURN
BYTE FUNC Value() RETURN (out)
PROC Reader() out=Value()+1 RETURN
PROC Main() Receive(1,2,3,4,5) Reader() RETURN";
    let mut p = candidate(source, Runtime::Standalone);
    let map = layout(&p);
    let result = id(&p, "Value");
    let index = p.routines.iter().position(|r| r.id == result).unwrap();
    let r = &mut p.routines[index];
    r.blocks.truncate(1);
    r.blocks[0].ops = vec![store(0xa0)];
    r.blocks[0].terminator = MirTerminator::Return;
    check(&p, &map).unwrap();
    p.routines[index].blocks[0].ops.insert(0, load(slot(0xa0)));
    assert_eq!(check(&p, &map).unwrap_err().reason, "incoming-read");
    p.routines[index].blocks[0].ops.clear();
    let err = check(&p, &map).unwrap_err();
    assert_eq!(err.reason, "missing-result");
    assert_eq!(err.read.unwrap().owner, result);
}
