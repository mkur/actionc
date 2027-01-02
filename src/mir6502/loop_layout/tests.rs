use crate::compiler::OptimizationGoal::{Balanced, Size, Speed};
use crate::mir6502::{preparation::Executable, trace::Trace, *};
use crate::runtime::Runtime;

fn nir(text: &str) -> crate::nir::NirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    crate::nir::optimize_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap()
}

const MARK: &str = r#"
BYTE ARRAY flags(8192)=$8000
CARD first=$0600, stride=$0602, k=$E4
PROC Main()
  k=first
  WHILE k<=8191 DO
    flags(k)=0
    k==+stride
  OD
RETURN
"#;

fn control(nir: &crate::nir::NirProgram, origin: u16) -> Executable {
    select_image(
        nir,
        origin,
        &Mir6502Config::optimized(),
        Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap()
}

#[test]
fn linked_layout_tracks_final_transfers_at_each_origin() {
    let n = nir(MARK);
    for origin in [0x3000, 0x30f7] {
        let image = control(&n, origin);
        let facts = image.layout.as_ref().unwrap();
        assert_eq!(facts.blocks.len(), facts.terminators.len());
        let mut branches = 0;
        let mut jumps = 0;
        for ((r, b, range), term) in facts.blocks.iter().zip(&facts.terminators) {
            let routine = image.program.routines.iter().find(|f| f.id == *r).unwrap();
            let block = routine.blocks.iter().find(|x| x.id == *b).unwrap();
            let start = term.unwrap();
            assert!(range.start <= start && start <= range.end);
            let dest = |id| {
                facts
                    .blocks
                    .iter()
                    .find(|(rid, bid, _)| rid == r && *bid == id)
                    .unwrap()
                    .2
                    .start
            };
            let bytes = &image.output.bytes[start..range.end];
            match &block.terminator {
                MirTerminator::Jump(e) if bytes.is_empty() => assert_eq!(range.end, dest(e.target)),
                MirTerminator::Jump(e) if bytes.len() == 3 => {
                    assert_eq!(bytes[0], 0x4c);
                    assert_eq!(
                        u16::from_le_bytes([bytes[1], bytes[2]]),
                        origin + dest(e.target) as u16
                    );
                    jumps += 1;
                }
                MirTerminator::Branch {
                    then_edge,
                    else_edge,
                    ..
                } => {
                    let mut expected = [dest(then_edge.target), dest(else_edge.target)];
                    let mut actual = [
                        start + 2,
                        (start + 2)
                            .checked_add_signed(bytes[1] as i8 as isize)
                            .unwrap(),
                    ];
                    expected.sort();
                    actual.sort();
                    assert_eq!(expected, actual);
                    branches += 1;
                }
                MirTerminator::Return | MirTerminator::Exit => assert_eq!(bytes, [0x60]),
                _ => {}
            }
        }
        assert!(branches > 0 && jumps > 0);
    }
}

#[atari_test::case]
fn tail_call_and_empty_fallthrough_have_distinct_evidence() {
    let n = nir("BYTE result=$0600\nPROC Leaf() result==+1 RETURN\nPROC Main() Leaf() RETURN\n");
    let config = Mir6502Config {
        enable_small_leaf_inlining: false,
        ..Mir6502Config::optimized()
    };
    let mut image =
        select_image(&n, 0x3100, &config, Runtime::Standalone, &Trace::disabled()).unwrap();
    let facts = image.layout.as_ref().unwrap();
    assert!(facts.terminators.contains(&None));
    let routine = &mut image.program.routines[0];
    let first = routine.blocks[0].id;
    routine.blocks.insert(
        0,
        MirBlock {
            id: MirBlockId(77),
            label: "empty".into(),
            params: vec![],
            ops: vec![],
            terminator: MirTerminator::Jump(MirEdge::plain(first)),
        },
    );
    let second = finalize_output(
        &n,
        image.program,
        0x3100,
        Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap();
    let other = second.layout.unwrap();
    assert_eq!(other.storage, facts.storage);
    assert!(other.blocks[0].2.is_empty());
    assert_eq!(other.terminators[0], Some(other.blocks[0].2.start));
    assert_eq!(image.output.bytes, second.output.bytes);
}

fn jump(id: u32) -> MirTerminator {
    MirTerminator::Jump(MirEdge::plain(MirBlockId(id)))
}
fn branch(a: u32, b: u32) -> MirTerminator {
    MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::CClear),
        then_edge: MirEdge::plain(MirBlockId(a)),
        else_edge: MirEdge::plain(MirBlockId(b)),
    }
}
fn graph(edges: Vec<(u32, MirTerminator)>) -> MirRoutine {
    let mut r = lower_program(&nir(MARK)).unwrap().routines.remove(0);
    r.blocks = edges
        .into_iter()
        .map(|(id, terminator)| MirBlock {
            id: MirBlockId(id),
            label: format!("b{id}"),
            params: vec![],
            ops: vec![],
            terminator,
        })
        .collect();
    r
}

#[test]
fn orders_keep_block_identity_and_shared_exit_edges() {
    for (mut r, order) in [
        (
            graph(vec![
                (0, jump(8)),
                (8, branch(3, 10)),
                (3, branch(5, 7)),
                (5, jump(7)),
                (7, jump(8)),
                (10, MirTerminator::Return),
            ]),
            vec![0, 3, 5, 7, 8, 10],
        ),
        (
            graph(vec![
                (0, branch(3, 9)),
                (3, jump(8)),
                (8, branch(7, 6)),
                (6, jump(9)),
                (9, MirTerminator::Return),
                (7, jump(8)),
            ]),
            vec![0, 3, 7, 8, 6, 9],
        ),
    ] {
        let old = r.clone();
        let plans = super::discover(&r);
        assert_eq!(plans.len(), 1);
        assert!(plans[0].apply(&mut r));
        assert_eq!(r.blocks.iter().map(|b| b.id.0).collect::<Vec<_>>(), order);
        for b in &old.blocks {
            assert!(r.blocks.contains(b));
        }
        assert!(!plans[0].apply(&mut r));
        assert!(super::discover(&r).is_empty());
    }
}

#[test]
fn refuse_unmodeled_effects_side_entries_early_exits_and_cycles() {
    let r = graph(vec![
        (0, jump(1)),
        (1, jump(2)),
        (2, branch(3, 6)),
        (3, branch(4, 5)),
        (4, jump(5)),
        (5, jump(2)),
        (6, MirTerminator::Exit),
    ]);
    assert_eq!(super::discover(&r).len(), 1);
    for (idx, change) in [
        (0, branch(1, 4)),
        (3, branch(4, 6)),
        (4, MirTerminator::Return),
        (4, jump(2)),
        (4, jump(3)),
        (5, branch(2, 6)),
    ] {
        let mut changed = r.clone();
        changed.blocks[idx].terminator = change;
        assert!(super::discover(&changed).is_empty(), "{idx}");
    }
    let mut barrier = r.clone();
    barrier.blocks[4].ops.push(MirOp::Barrier {
        effects: MirEffects::default(),
    });
    assert!(super::discover(&barrier).is_empty());
    let mut composite = r;
    let MirTerminator::Branch { cond, .. } = &mut composite.blocks[2].terminator else {
        panic!()
    };
    *cond = MirCond::AnyFlagTest([MirFlagTest::CSet, MirFlagTest::ZSet]);
    assert!(super::discover(&composite).is_empty());
}

const SWAP: &str = r#"
BYTE ARRAY data(255)=$8000
BYTE i=$F0, tmp=$F1
PROC Main()
  FOR i=0 TO 253 DO
    IF data(i+1)<data(i) THEN
      tmp=data(i+1)
      data(i+1)=data(i)
      data(i)=tmp
    FI
  OD
RETURN
"#;

fn priced(image: &Executable) -> Vec<super::cost::Change> {
    let facts = super::cost::Image::new(image).unwrap();
    let mut result = Vec::new();
    for r in &image.program.routines {
        for plan in super::discover(r) {
            result.push(super::cost::price(&facts, r, plan, Balanced).unwrap());
        }
    }
    result
}

#[test]
fn actual_headers_keep_the_first_test_for_register_and_word_loops() {
    for source in [MARK, SWAP] {
        let control = control(&nir(source), 0x3000);
        let plans = priced(&control);
        assert_eq!(plans.len(), 1, "{source}");
        let c = &plans[0];
        assert_eq!(c.cost.trips, if source == SWAP { Some(254) } else { None });
        let expected = if c.rotation.invert { 2 } else { 3 };
        assert_eq!((c.cost.entry, c.cost.saving), (expected, expected));
        assert_eq!(c.rotation.position(c.rotation.jump), c.rotation.head);
        assert_eq!(
            c.rotation.target(c.rotation.body, c.rotation.jump),
            c.rotation.position(c.rotation.head)
        );
    }
}

#[test]
fn projected_swap_costs_account_for_both_sides_of_page_boundaries() {
    let mut image = control(&nir(SWAP), 0x3000);
    let initial = priced(&image).remove(0).rotation;
    let internal = *super::cost::Image::new(&image)
        .unwrap()
        .branches
        .range(initial.body..initial.jump)
        .next()
        .unwrap()
        .0;
    let target = internal + 2 + image.output.bytes[internal + 1] as usize;
    for offset in 0..256 {
        let origin = 0x3000 + offset;
        image.output.origin = origin;
        let addr = (origin + initial.head as u16).to_le_bytes();
        image.output.bytes[initial.jump + 1..initial.jump + 3].copy_from_slice(&addr);
        let facts = super::cost::Image::new(&image).unwrap();
        let r = &image.program.routines[0];
        let plan = super::discover(r).remove(0);
        let cost = super::cost::price(&facts, r, plan, Balanced);
        let page = |a: usize, b: usize| {
            i32::from(((origin as usize + a + 2) & !255) != ((origin as usize + b) & !255))
        };
        let g = 2
            - page(
                initial.position(initial.test),
                initial.position(initial.body),
            )
            - (page(initial.position(internal), initial.position(target)) - page(internal, target))
                .max(0);
        let f = 2 - page(initial.test, initial.jump + 3);
        if g > 0 {
            let c = cost.unwrap();
            assert_eq!((c.cost.saving, c.cost.entry), (g, f));
        } else {
            assert_eq!(cost.unwrap_err(), "profitability");
        }
    }
}

fn proposed(
    n: &crate::nir::NirProgram,
    image: &Executable,
    changes: &[super::cost::Change],
) -> Executable {
    let mut program = image.program.clone();
    for c in changes {
        assert!(
            c.plan.apply(
                program
                    .routines
                    .iter_mut()
                    .find(|r| r.id == c.plan.routine)
                    .unwrap()
            )
        );
    }
    finalize_output(
        n,
        program,
        image.output.origin,
        Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap()
}

#[test]
fn validate_real_permutations_and_refuse_bad_fixups_or_unrelated_changes() {
    for source in [MARK, SWAP] {
        let n = nir(source);
        let image = control(&n, 0x3000);
        let facts = super::cost::Image::new(&image).unwrap();
        let changes = priced(&image);
        let trial = proposed(&n, &image, &changes);
        let check = |t: &Executable| super::validation::check(&facts, t, &changes);
        check(&trial).unwrap();
        assert!(check(&image).is_err());
        let mut bad = trial.clone();
        let rot = &changes[0].rotation;
        bad.output.bytes[rot.position(rot.test)] ^= 0x20;
        assert!(check(&bad).is_err());
        bad = trial.clone();
        bad.output.bytes[rot.position(rot.test) + 1] ^= 1;
        assert!(check(&bad).is_err());
        bad = trial.clone();
        bad.output.relocations.pop();
        assert!(check(&bad).is_err());
        bad = trial.clone();
        bad.output.bytes[0] ^= 1;
        assert!(check(&bad).is_err());
        bad = trial.clone();
        bad.output.bytes.push(0);
        assert!(check(&bad).is_err());
        bad = trial.clone();
        bad.program.routines[0].blocks[0].ops.clear();
        assert!(check(&bad).is_err());
        bad = trial.clone();
        bad.memory.own_data(0x7000, 17);
        assert!(check(&bad).is_err());
    }
}

#[atari_test::case]
fn one_attempt_for_two_loops_and_exact_rollback_on_failure() {
    let n = nir(r#"
BYTE ARRAY flags(8192)=$8000
CARD first=$0600, stride=$0602, k=$E4
PROC Main()
  k=first
  WHILE k<=8191 DO
    flags(k)=0
    k==+stride
  OD
  k=first
  WHILE k<=4095 DO
    flags(k)=1
    k==+stride
  OD
RETURN
"#);
    for failure in 0..3 {
        let session = trace::Mir6502Trace::default();
        let trace = session.context();
        let image = select_image(
            &n,
            0x3000,
            &Mir6502Config::optimized(),
            Runtime::Standalone,
            &trace,
        )
        .unwrap();
        let changes = priced(&image);
        assert_eq!(changes.len(), 2);
        let before = session.manifest()["work"]["emission_invocations"]
            .as_u64()
            .unwrap();
        let selected = super::select(image.clone(), Balanced, &trace, None, None, |program, t| {
            let mut trial = finalize_output(&n, program, 0x3000, Runtime::Standalone, t)?;
            if failure == 1 {
                return Err(vec![]);
            }
            if failure == 2 {
                trial.output.bytes[changes[1].rotation.head] ^= 1;
            }
            Ok(trial)
        });
        trace.select_final_artifact(selected.trace_snapshot);
        session.finish(&Ok(selected.output.clone()));
        let manifest = session.manifest();
        assert_eq!(manifest["work"]["emission_invocations"], before + 1);
        assert_eq!(manifest["work"]["loop_layout_trials"], 1);
        assert_eq!(manifest["final_snapshot"], selected.trace_snapshot.unwrap());
        let events = session.events();
        let group = events
            .iter()
            .find(|e| e.kind == "loop-layout-group")
            .unwrap();
        assert_eq!(group.data["sites"].as_array().unwrap().len(), 2);
        if failure == 0 {
            assert_eq!(group.data["outcome"], "accepted");
            assert_ne!(selected.trace_snapshot, image.trace_snapshot);
            assert_ne!(selected.output.bytes, image.output.bytes);
            assert!(
                selected
                    .program
                    .routines
                    .iter()
                    .flat_map(super::discover)
                    .next()
                    .is_none()
            );
        } else {
            assert_eq!(selected.output, image.output);
            assert_eq!(selected.program, image.program);
            assert_eq!(group.data["outcome"], "rejected");
            assert_eq!(selected.trace_snapshot, image.trace_snapshot);
            assert!(events.iter().any(|e| e.kind == "final-layout"
                && e.data["snapshot"] == manifest["final_snapshot"]
                && e.id == manifest["final_layout"]));
        }
    }
    let n = nir("BYTE result=$0600\nPROC Main() result=7 RETURN");
    super::select(
        control(&n, 0x3000),
        Balanced,
        &Trace::disabled(),
        None,
        None,
        |_, _| panic!("unnecessary trial"),
    );
}

#[test]
fn interacting_candidates_are_both_excluded() {
    let image = control(&nir(MARK), 0x3000);
    let plan = super::discover(&image.program.routines[0]).remove(0);
    assert!(
        super::proposals(
            &super::cost::Image::new(&image).unwrap(),
            vec![plan.clone(), plan],
            Balanced,
            &Trace::disabled()
        )
        .is_empty()
    );
}

#[test]
fn unknown_scalar_trip_counts_keep_the_control_without_a_trial() {
    let n = nir("CARD input=$0600, remaining=$E2
         BYTE count=$E4
         PROC Main()
           count=0 remaining=input
           WHILE remaining>=100 DO remaining==-100 count==+1 OD
         RETURN");
    let image = control(&n, 0x3000);
    let r = &image.program.routines[0];
    let plan = super::discover(r).remove(0);
    let facts = super::cost::Image::new(&image).unwrap();
    assert_eq!(
        super::cost::price(&facts, r, plan, Balanced).unwrap_err(),
        "unknown-scalar"
    );
    super::select(image, Balanced, &Trace::disabled(), None, None, |_, _| {
        panic!("unnecessary trial")
    });
}

#[test]
fn only_speed_can_price_one_guard_over_a_moved_loop_exit() {
    let n = nir(include_str!(
        "../../../fixtures/runtime/guarded_indexed_loop.act"
    ));
    let image = control(&n, 0x30b0);
    let mut facts = super::cost::Image::new(&image).unwrap();
    let r = &image.program.routines[0];
    let plan = super::discover(r).remove(0);
    for goal in [Balanced, Size] {
        assert_eq!(
            super::cost::price(&facts, r, plan.clone(), goal).unwrap_err(),
            "outside-page"
        );
    }
    let change = super::cost::price(&facts, r, plan.clone(), Speed).unwrap();
    let pc = change.bypass.unwrap();
    let target = facts.branches[&pc];
    let trial = proposed(&n, &image, std::slice::from_ref(&change));
    let moved = super::cost::Image::new(&trial).unwrap().branches[&pc];
    assert_eq!(super::cost::taken(0x30b0, pc, target), 3);
    assert_eq!(super::cost::taken(0x30b0, pc, moved), 4);
    assert_eq!((change.cost.entry, change.cost.saving), (3, 2));
    let mut changes = [change];
    super::validation::check(&facts, &trial, &changes).unwrap();
    changes[0].bypass = None;
    assert_eq!(
        super::validation::check(&facts, &trial, &changes),
        Err("actual-cost")
    );

    // Even an identical new penalty on an unrelated incoming edge
    // disqualifies this rotation. It can execute independently of the guard.
    facts.branches.insert(pc - 2, target);
    assert_eq!(
        super::cost::price(&facts, r, plan, Speed).unwrap_err(),
        "outside-page"
    );
}

#[test]
fn a_newly_long_incoming_branch_disqualifies_a_local_win() {
    // Model an external branch just in reach of a moved header. Prepend
    // enough stationary code for the incoming PC to be outside the loop.
    let mut image = control(&nir(MARK), 0x3000);
    let old = priced(&image).remove(0).rotation;
    let prefix = 160;
    let mut payload = vec![0xea; prefix];
    payload.extend_from_slice(&image.output.bytes);
    image.output.bytes = payload;
    for fix in &mut image.output.relocations {
        fix.value_offset += prefix as u16;
        fix.target_offset += prefix as u16;
    }
    let head = old.head + prefix;
    let jump = old.jump + prefix;
    image.output.bytes[jump + 1..jump + 3].copy_from_slice(&(0x3000 + head as u16).to_le_bytes());
    let layout = std::sync::Arc::get_mut(image.layout.as_mut().unwrap()).unwrap();
    for (_, _, block) in &mut layout.blocks {
        block.start += prefix;
        block.end += prefix;
    }
    for term in layout.terminators.iter_mut().flatten() {
        *term += prefix;
    }
    let mut facts = super::cost::Image::new(&image).unwrap();
    let r = &image.program.routines[0];
    let plan = super::discover(r).remove(0);
    assert!(super::cost::price(&facts, r, plan.clone(), Speed).is_ok());
    facts.branches.insert(head - 129, head);
    assert_eq!(
        super::cost::price(&facts, r, plan, Speed).unwrap_err(),
        "branch-reach"
    );
}

#[test]
fn preheader_increment_skip_still_reaches_the_entry_jump() {
    let n = nir("BYTE ARRAY flags(8192)=$8000
         CARD k=$E4, stride=$0602
         PROC Main()
           k==+1
           WHILE k<=8191 DO flags(k)=0 k==+stride OD
         RETURN");
    let image = control(&n, 0x3000);
    let facts = super::cost::Image::new(&image).unwrap();
    let changes = priced(&image);
    let rot = &changes[0].rotation;
    let (&skip, &target) = facts.branches.range(..rot.head).next_back().unwrap();
    assert_eq!(target, rot.head);
    assert_eq!(rot.target(skip, target), target);
    let trial = proposed(&n, &image, &changes);
    super::validation::check(&facts, &trial, &changes).unwrap();
}
