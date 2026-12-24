use super::*;
use crate::{mir6502::preparation::Executable, runtime::Runtime};

const SOURCE: &str = "fixtures/runtime/branching_tail_calls.act";
fn image(source: &str, rt: Runtime, enabled: bool) -> Executable {
    super::super::tests::linked_image(
        source,
        rt,
        &Mir6502Config {
            enable_branching_tail_call_forwarding: enabled,
            enable_direct_parameter_byte_consumption: false,
            ..Mir6502Config::optimized()
        },
    )
}
fn neutral() -> Executable {
    static BASE: std::sync::OnceLock<Executable> = std::sync::OnceLock::new();
    BASE.get_or_init(|| image(SOURCE, Runtime::ActionCart, false))
        .clone()
}
fn shape(p: &MirProgram) -> Vec<(&str, usize)> {
    dispatchers(p, 0x3000)
        .into_iter()
        .map(|d| {
            assert_eq!(d.captures.len(), 2);
            for c in &d.captures {
                assert!(c.index < 3 && matches!(c.reg, MirReg::X | MirReg::Y));
                assert_eq!(
                    d.routine.frame.object_lane(&c.mem, 0),
                    Some(MirParamLane::ZeroPage(c.slot))
                );
            }
            for t in &d.tails {
                assert!(d.cfg.reachable().contains(&t.block));
                assert_ne!(d.routine.id, t.target);
            }
            (d.routine.name.as_str(), d.tails.len())
        })
        .collect()
}
#[test]
fn recognizes_both_tail_shapes() {
    assert_eq!(shape(&neutral().program), [("Evaluate", 3), ("Arrange", 2)]);
}
#[test]
#[ignore = "full Toolkit SORT link and placement on each Atari runtime"]
fn sort_dispatch_inventory() {
    for rt in [Runtime::ActionCart, Runtime::Standalone] {
        for file in [
            "samples/toolkit/modern/SORT.DM1",
            "samples/toolkit/modern/SORT.DM2",
        ] {
            let x = image(file, rt, false);
            assert_eq!(shape(&x.program), [("Compare", 8), ("Swap", 3)]);
            assert_eq!(count(&plan(&x, true)), 22, "{file} {rt:?}");
            let optimized = image(file, rt, true);
            let mut x = x;
            let stores = usize::from(rt == Runtime::ActionCart);
            assert_eq!(run(&mut x), (22, stores), "{file} {rt:?}");
            assert_eq!(
                x.output.bytes.len() - optimized.output.bytes.len(),
                44 + 2 * stores,
                "{file} {rt:?}"
            );
            for name in ["Compare", "Swap"] {
                let actual = optimized
                    .program
                    .routines
                    .iter()
                    .find(|r| r.name == name)
                    .unwrap();
                assert_eq!(actual, named(&mut x.program, name));
            }
            if rt == Runtime::ActionCart {
                // A proof about a target before direct-index substitution
                // must never justify a caller deletion on the new body.
                let owner = named(&mut x.program, "Swap").id;
                let defines = |p: &MirProgram| {
                    let aliases = scratch_read_aliases(p, &x.memory, &Trace::disabled());
                    overwritten(
                        &row_reads::RowReads::new(p, &x.memory, &aliases),
                        owner,
                        0xa2,
                    )
                };
                assert!(defines(&x.program));
                named(&mut x.program, "BSwap").blocks[0].ops.remove(2);
                assert!(!defines(&x.program));
            }
        }
    }
}

fn named<'a>(p: &'a mut MirProgram, name: &str) -> &'a mut MirRoutine {
    p.routines.iter_mut().find(|r| r.name == name).unwrap()
}

#[test]
fn rejects_bad_returns_loops_and_call_boundaries() {
    for change in 0..5 {
        let mut p = neutral().program;
        let r = named(&mut p, "Arrange");
        let entry = r.blocks[0].id;
        let first = r.blocks[0].ops[0].clone();
        let b = &mut r.blocks[1];
        match change {
            0 => r.blocks.last_mut().unwrap().ops.push(first),
            1 => b.terminator = MirTerminator::Jump(MirEdge::plain(entry)),
            2 => {
                let MirOp::Call { args, .. } = b.ops.last_mut().unwrap() else {
                    panic!()
                };
                args.swap(1, 2);
            }
            3 => named(&mut p, "Reverse").direct_result_abi = None,
            _ => b.ops.push(first),
        }
        assert_eq!(shape(&p), [("Evaluate", 3)], "change {change}");
    }
}

fn plan(x: &Executable, precise: bool) -> Edits {
    let ds = dispatchers(&x.program, 0x3000);
    reloads(&x.program, &ds, &x.memory, precise, &Trace::disabled())
}
fn count(edits: &Edits) -> usize {
    edits.values().map(BTreeSet::len).sum()
}

#[test]
fn forwards_only_matching_physical_lanes_and_preserves_captures() {
    let mut x = neutral();
    let edits = plan(&x, true);
    assert_eq!(count(&edits), 10);
    assert_eq!(count(&plan(&x, false)), 5);
    x.memory.protect_execution_ranges(vec![(0xe1, 0xe2)]);
    assert_eq!(count(&plan(&x, true)), 5);
    let r = named(&mut x.program, "Evaluate");
    let prefix = r.blocks[0].clone();
    erase(&mut x.program, &edits);
    assert_eq!(named(&mut x.program, "Evaluate").blocks[0], prefix);
    assert_eq!(count(&plan(&x, true)), 0);
}

#[test]
fn one_clobber_only_blocks_its_own_reload_and_join() {
    let mut x = neutral();
    let r = named(&mut x.program, "Evaluate");
    let path = r.blocks[1].id;
    let tail = r.blocks[4].id;
    let mut leg = r.blocks[1].clone();
    leg.id = MirBlockId(99);
    leg.ops = vec![MirOp::LoadImm {
        dst: MirDef::Reg(MirReg::X),
        width: MirWidth::Byte,
        value: 4,
    }];
    leg.terminator = MirTerminator::Jump(MirEdge::plain(tail));
    let MirTerminator::Branch { else_edge, .. } = &mut r.blocks[0].terminator else {
        panic!()
    };
    else_edge.target = leg.id;
    r.blocks.push(leg);
    assert_eq!(count(&plan(&x, true)), 9);
    // Reach that same exit from the other arm with the original X.
    let r = named(&mut x.program, "Evaluate");
    let MirTerminator::Branch { then_edge, .. } = &mut r
        .blocks
        .iter_mut()
        .find(|b| b.id == path)
        .unwrap()
        .terminator
    else {
        panic!()
    };
    then_edge.target = tail;
    r.blocks.remove(2);
    assert_eq!(count(&plan(&x, true)), 7);
}

#[test]
fn changed_callee_cannot_borrow_deleted_y_flags() {
    let mut x = neutral();
    let before = plan(&x, true);
    let r = named(&mut x.program, "Plus");
    r.effects.reads.flags = true;
    let after = plan(&x, true);
    assert_ne!(before, after);
    assert_eq!(count(&after), 9);
    let mut partial = x.clone();
    let saved = named(&mut x.program, "Evaluate").blocks[0].ops[2].clone();
    assert_eq!(run(&mut partial).0, 9);
    assert!(
        named(&mut partial.program, "Evaluate").blocks[0]
            .ops
            .contains(&saved)
    );
    let r = named(&mut x.program, "Arrange");
    let ops = &mut r.blocks[1].ops;
    let n = ops.len();
    let (a, b) = ops.split_at_mut(n - 2);
    let (MirOp::Load { src: left, .. }, MirOp::Load { src: right, .. }) =
        (&mut a[n - 3], &mut b[0])
    else {
        panic!()
    };
    std::mem::swap(left, right);
    assert_eq!(count(&plan(&x, true)), 7);
}

fn run(x: &mut Executable) -> (usize, usize) {
    let changes = forward(
        &mut x.program,
        &x.memory,
        &Mir6502Config::optimized(),
        &Trace::disabled(),
    )
    .unwrap();
    (changes.reloads, changes.stores.values().map(Vec::len).sum())
}
#[test]
fn removes_the_captures_together_with_fused_producer_repair() {
    let mut x = neutral();
    assert_eq!(run(&mut x), (10, 4));
    assert!(PreEmission::new(&x.program, 0x3000).verify().is_ok());
}

#[test]
fn independent_sibling_definitions_but_not_explicit_observations_justify_deletion() {
    use crate::mir6502::analysis::record_bases::{SourceObject, SourceStorage};
    for what in 0..4 {
        let mut x = neutral();
        let byte = 0xe1;
        let load = MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(byte))),
            width: MirWidth::Byte,
        };
        match what {
            0 => named(&mut x.program, "Plus").blocks[0].ops.insert(0, load),
            1 => named(&mut x.program, "Main").blocks[0].ops.push(load),
            2 => {
                let mut records = x.memory.source_storage().unwrap().to_vec();
                records.push(SourceStorage {
                    address: u16::from(byte) - 1,
                    bytes: 2,
                    offset: 0,
                    binding: None,
                    object: SourceObject::Global(crate::nir::SymbolId(9000)),
                });
                x.memory.protect_source_storage(Some(records));
            }
            _ => x.memory.protect_source_storage(None),
        }
        let (loads, stores) = run(&mut x);
        assert!(loads > 0);
        assert!(stores <= 2, "{what} {stores}");
    }
}
