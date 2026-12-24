use super::*;
use crate::{
    mir6502::{self, preparation::Executable},
    runtime::Runtime,
};

const SOURCE: &str = "fixtures/runtime/branching_tail_calls.act";
fn image(source: &str, rt: Runtime) -> Executable {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(source);
    let loaded = crate::includes::load_compilation(&path, &Default::default()).unwrap();
    let model = crate::semantic::analyze_compilation_with_options(
        &loaded,
        crate::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let sem = crate::semantic::ir::lower_compilation(&loaded, &model);
    let linked =
        crate::linker::select_semir(&sem, crate::linker::SemLinkPolicy::EntryReachable).unwrap();
    let nir = crate::nir::optimize_program(&crate::nir::lower_program(&linked)).unwrap();
    mir6502::select_image(
        &nir,
        0x3000,
        &Mir6502Config::optimized(),
        rt,
        &Trace::disabled(),
    )
    .unwrap()
}
fn neutral() -> Executable {
    static BASE: std::sync::OnceLock<Executable> = std::sync::OnceLock::new();
    BASE.get_or_init(|| image(SOURCE, Runtime::ActionCart))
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
            let x = image(file, rt);
            assert_eq!(shape(&x.program), [("Compare", 8), ("Swap", 3)]);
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
