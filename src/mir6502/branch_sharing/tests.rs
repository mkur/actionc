use super::*;
use crate::{
    mir6502::{Mir6502Config, select_image, trace::Trace},
    runtime::Runtime,
};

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

fn sample() -> crate::nir::NirProgram {
    nir(&format!(
        "BYTE k=$600, a=$601
    PROC Main()
      IF k#1 AND k#2 THEN {} FI
      a==+3
    RETURN",
        "a==+1 ".repeat(56)
    ))
}

fn control() -> Executable {
    select_image(
        &sample(),
        0x3000,
        &Mir6502Config::optimized(),
        Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap()
}

#[test]
fn identify_actual_branch_skips_and_jump_operands() {
    let image = control();
    let inventory = Inventory::discover(&image, None).unwrap();
    assert_eq!(inventory.sources.len(), 2, "{:?}", image.output.bytes);
    let s = inventory.sources[0];
    assert_eq!(s.form, Form::Single);
    assert!(!s.jump.unconditional);
    assert_eq!(s.opcode, image.output.bytes[s.pc]);
    let jumps = &inventory.jumps[&(s.jump.edge.owner.0, s.jump.edge.to)];
    assert_eq!(jumps.len(), 2);
    assert_ne!(jumps[0].edge, jumps[1].edge);
    assert_eq!(jumps[0].dest, jumps[1].dest);
    let mut broken = image.clone();
    let fix = broken
        .output
        .relocations
        .iter_mut()
        .find(|f| f.value_offset as usize == s.jump.pc + 1)
        .unwrap();
    fix.addend = 1;
    let duplicate = *fix;
    assert_eq!(Inventory::discover(&broken, None).unwrap().sources.len(), 1);
    broken.output.relocations.push(duplicate);
    assert!(Inventory::discover(&broken, None).is_none());
    for at in [s.pc + 1, s.jump.pc, s.jump.pc + 1, s.jump.pc + 2] {
        let mut broken = image.clone();
        broken.output.run_address = image.output.origin + at as u16;
        assert_eq!(Inventory::discover(&broken, None).unwrap().sources.len(), 1);
    }
}

#[test]
fn separate_jump_block_and_unsupported_conditions_are_excluded() {
    let image = control();
    let s = Inventory::discover(&image, None).unwrap().sources[0];
    let mut broken = control();
    let layout = std::sync::Arc::get_mut(broken.layout.as_mut().unwrap()).unwrap();
    let ((_, _, span), _) = layout
        .blocks
        .iter_mut()
        .zip(&layout.terminators)
        .find(|(_, t)| **t == Some(s.pc))
        .unwrap();
    span.end = s.pc + 2;
    assert_eq!(Inventory::discover(&broken, None).unwrap().sources.len(), 1);
    let mut broken = image.clone();
    let b = broken
        .program
        .routines
        .iter_mut()
        .find(|r| r.id == s.jump.edge.owner.0)
        .unwrap()
        .blocks
        .iter_mut()
        .find(|b| b.id == s.jump.edge.owner.1)
        .unwrap();
    let MirTerminator::Branch { cond, .. } = &mut b.terminator else {
        panic!()
    };
    *cond = MirCond::AnyFlagTest([MirFlagTest::ZSet, MirFlagTest::CSet]);
    assert_eq!(Inventory::discover(&broken, None).unwrap().sources.len(), 1);
}

#[test]
fn mutual_sources_retain_the_second_jump_and_match_by_block() {
    let image = control();
    let mut inv = Inventory::discover(&image, None).unwrap();
    inv.sources.reverse();
    let plan = inv.select().unwrap();
    assert_eq!(plan.bindings.len(), 1);
    let b = plan.bindings.values().next().unwrap();
    assert!(b.kept.pc > b.source.pc);
    let mut inv = Inventory::discover(&image, None).unwrap();
    // Even two entries at exactly the same address cannot substitute for each other.
    let mut alias = inv
        .jumps
        .values_mut()
        .find(|j| j.len() == 2)
        .unwrap()
        .pop()
        .unwrap();
    alias.edge.to = MirBlockId(77);
    inv.jumps
        .insert((alias.edge.owner.0, alias.edge.to), vec![alias]);
    inv.sources.truncate(1);
    assert!(inv.select().is_none());
}

#[test]
fn signed_reach_includes_the_forward_deletion_only() {
    let cuts = Cuts {
        removed: vec![202],
        ..Default::default()
    };
    assert_eq!(cuts.distance(200, 332), Some(127));
    assert_eq!(cuts.distance(200, 333), None);
    assert_eq!(cuts.distance(200, 74), Some(-128));
    assert_eq!(cuts.distance(200, 73), None);
    assert_eq!(
        Cuts {
            removed: vec![40, 202],
            ..Default::default()
        }
        .distance(200, 332),
        Some(127)
    );
}

fn add(inv: &mut Inventory, pc: usize, form: Option<Form>, to: u32) -> Jump {
    let j = Jump {
        edge: Edge {
            owner: (RoutineId(0), MirBlockId(pc as u32)),
            to: MirBlockId(to),
        },
        pc: pc
            + match form {
                None => 0,
                Some(Form::Second) => 5,
                _ => 2,
            },
        dest: 500 + to as usize,
        unconditional: form.is_none(),
    };
    inv.jumps
        .entry((RoutineId(0), j.edge.to))
        .or_default()
        .push(j);
    if let Some(form) = form {
        inv.sources.push(Source {
            pc,
            opcode: 0xd0,
            form,
            jump: j,
        });
    }
    j
}

#[test]
fn one_arm_can_be_pinned_while_its_sibling_is_removed() {
    let mut inv = Inventory::default();
    let a = add(&mut inv, 10, Some(Form::Single), 71);
    let first = add(&mut inv, 84, Some(Form::First), 71);
    let second = add(&mut inv, 84, Some(Form::Second), 41);
    let kept = add(&mut inv, 130, None, 41);
    let c = add(&mut inv, 165, Some(Form::Single), 41);
    let plan = inv.select().unwrap();
    assert_eq!(plan.bindings.len(), 3);
    assert_eq!(plan.bindings[&a.edge.owner].kept.edge, first.edge);
    assert_eq!(
        plan.bindings[&first.edge.owner].source.jump.edge,
        second.edge
    );
    assert_eq!(plan.bindings[&c.edge.owner].kept.edge, kept.edge);
    assert_eq!(plan.pinned, BTreeSet::from([first.edge, kept.edge]));
}

#[test]
fn prefer_direct_targets_and_break_equal_distances_by_original_order() {
    let mut inv = Inventory::default();
    add(&mut inv, 100, Some(Form::Single), 1);
    let a = add(&mut inv, 90, None, 1);
    add(&mut inv, 117, None, 1);
    let jumps = inv.jumps.values_mut().next().unwrap();
    jumps.reverse();
    // A closer conditional arm loses to either unconditional jump.
    add(&mut inv, 109, Some(Form::Single), 1);
    inv.sources.pop();
    let plan = inv.select().unwrap();
    assert_eq!(plan.pinned, BTreeSet::from([a.edge]));
    let mut direct = Inventory::default();
    add(&mut direct, 369, Some(Form::Single), 1);
    add(&mut direct, 380, None, 1);
    assert!(direct.select().is_none());
}

fn paired(first: bool) -> Executable {
    let n = sample();
    let mut image = control();
    let inv = Inventory::discover(&image, None).unwrap();
    let [a, b] = inv.sources[..] else { panic!() };
    let r = image
        .program
        .routines
        .iter_mut()
        .find(|r| r.id == a.jump.edge.owner.0)
        .unwrap();
    // Two distant destinations. The first branch must keep the sibling of
    // the deleted jump. Its other destination has a separate local jump.
    let original = a.jump.edge.to;
    let mut other = r.blocks.iter().find(|b| b.id == original).unwrap().clone();
    other.id = MirBlockId(900);
    other.label = "test_other".into();
    let index = r
        .blocks
        .iter()
        .position(|block| block.id == b.jump.edge.owner.1)
        .unwrap();
    let MirTerminator::Branch {
        then_edge,
        else_edge,
        ..
    } = &mut r.blocks[index].terminator
    else {
        panic!()
    };
    then_edge.target = if first { other.id } else { original };
    else_edge.target = if first { original } else { other.id };
    let mut stub = other.clone();
    stub.id = MirBlockId(901);
    stub.label = "test_jump".into();
    stub.ops.clear();
    stub.terminator = MirTerminator::Jump(MirEdge::plain(other.id));
    r.blocks.insert(index + 1, stub);
    r.blocks.push(other);
    crate::mir6502::finalize_output(
        &n,
        image.program,
        0x3000,
        Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap()
}

fn trial(image: &Executable, plan: Plan) -> Result<Executable, Vec<crate::mir6502::MirDiagnostic>> {
    crate::mir6502::finalize_image(
        &sample(),
        image.program.clone(),
        image.output.origin,
        Runtime::Standalone,
        &Trace::disabled(),
        crate::mir6502::FinalImage::Branches {
            plan: &std::sync::Arc::new(plan),
            outline: None,
            references: vec![],
        },
    )
}

// Execute just the branch and its optional JMP, stopping at the first MIR successor.
fn transfer(bytes: &[u8], pc: usize, status: u8, jumps: &[usize]) -> usize {
    let op = bytes[pc];
    let mask = [0x80, 0x40, 1, 2][usize::from(op >> 6)];
    let taken = (status & mask != 0) == (op & 0x20 != 0);
    let at = if taken {
        (pc + 2)
            .checked_add_signed(bytes[pc + 1] as i8 as isize)
            .unwrap()
    } else {
        pc + 2
    };
    if !jumps.contains(&at) {
        return at;
    }
    assert_eq!(bytes[at], 0x4c);
    usize::from(u16::from_le_bytes([bytes[at + 1], bytes[at + 2]]) - 0x3000)
}

#[test]
fn rebind_pinned_siblings_and_preserve_both_paths() {
    for first in [true, false] {
        let image = paired(first);
        let plan = Inventory::discover(&image, None).unwrap().select().unwrap();
        assert_eq!(plan.bindings.len(), 2, "{plan:?}");
        let double = plan
            .bindings
            .values()
            .find(|b| b.source.form != Form::Single)
            .unwrap();
        assert_eq!(
            double.source.form,
            if first { Form::First } else { Form::Second }
        );
        let mut cuts = Cuts {
            removed: plan.bindings.values().map(|b| b.source.jump.pc).collect(),
            ..Default::default()
        };
        cuts.removed.sort();
        let new = trial(&image, plan.clone()).unwrap();
        plan.realized(&image, &new).unwrap();
        assert_eq!(new.output.bytes.len() + 6, image.output.bytes.len());
        for b in plan.bindings.values() {
            let from = b.source.pc;
            let to = cuts.project(from).unwrap();
            let kept = cuts.project(b.kept.pc).unwrap();
            let mut before = vec![from + 2];
            let mut after = vec![kept];
            if b.source.form != Form::Single {
                before.push(from + 5);
                after.push(to + 2);
            }
            for status in 0..=255 {
                let old = transfer(&image.output.bytes, from, status, &before);
                assert_eq!(
                    transfer(&new.output.bytes, to, status, &after),
                    cuts.project(old).unwrap()
                );
            }
        }
        let mut stale = plan;
        stale.bindings.values_mut().next().unwrap().source.opcode ^= 0x20;
        assert!(trial(&image, stale).is_err());
    }
}

#[test]
fn invert_only_the_original_skip_path_for_each_condition() {
    use MirFlagTest::*;
    let image = control();
    let mut plan = Inventory::discover(&image, None).unwrap().select().unwrap();
    let owner = *plan.bindings.keys().next().unwrap();
    let dest = MirEdge::plain(plan.bindings[&owner].source.jump.edge.to);
    let other = MirEdge::plain(MirBlockId(200));
    for (flag, op) in [
        (ZSet, 0xf0),
        (ZClear, 0xd0),
        (CSet, 0xb0),
        (CClear, 0x90),
        (NSet, 0x30),
        (NClear, 0x10),
        (VSet, 0x70),
        (VClear, 0x50),
    ] {
        for (yes, no, expected) in [(&dest, &other, op), (&other, &dest, op ^ 0x20)] {
            plan.bindings.get_mut(&owner).unwrap().source.opcode = expected ^ 0x20;
            let action = plan
                .redirect(
                    owner,
                    &MirCond::FlagTest(flag.clone()),
                    yes,
                    no,
                    Some(other.target),
                )
                .unwrap()
                .unwrap();
            assert_eq!(action.opcode, expected);
            assert!(action.remaining.is_none());
        }
    }
}

fn size() -> Mir6502Config {
    Mir6502Config {
        optimization_goal: OptimizationGoal::Size,
        enable_address_outlining: false,
        ..Mir6502Config::optimized()
    }
}

#[atari_test::case]
fn one_linked_trial_without_outlining_and_atomic_rollback() {
    let n = sample();
    for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
        let config = size();
        let base = select_image(&n, 0x30f7, &config, runtime, &Trace::disabled()).unwrap();
        assert!(base.layout.as_ref().unwrap().sharing.is_none());
        let counts = std::rc::Rc::new(std::cell::RefCell::new(BTreeMap::new()));
        let t = Trace::with_counts(counts.clone());
        let mut missing = base.clone();
        missing.outline_proof = None;
        let (unchanged, choice) = select(missing, None, &n, &config, runtime, &t);
        assert!(choice.is_none());
        assert_eq!(unchanged.output, base.output);
        drop(unchanged);
        assert!(counts.borrow().get("emission_invocations").is_none());
        let (winner, choice) = select(base.clone(), None, &n, &config, runtime, &t);
        let choice = choice.expect("shared jump");
        assert_eq!(winner.output.bytes.len() + 3, base.output.bytes.len());
        assert_eq!(counts.borrow()["emission_invocations"], 1);
        assert_eq!(counts.borrow()["branch_sharing_trials"], 1);
        assert!(counts.borrow().get("materializations").is_none());
        assert_eq!(choice.plan.realized(&base, &base), Err("load-file-size"));
        let mut bad = winner.clone();
        bad.output.bytes[0] ^= 1;
        assert_eq!(choice.plan.realized(&base, &bad), Err("bytes-or-fixups"));
        let mut bad = winner.clone();
        bad.output.relocations[0].addend = 1;
        assert_eq!(choice.plan.realized(&base, &bad), Err("bytes-or-fixups"));
        let mut bad = winner.clone();
        bad.output.run_address += 1;
        assert_eq!(choice.plan.realized(&base, &bad), Err("map"));
        let mut bad = base;
        std::sync::Arc::get_mut(bad.layout.as_mut().unwrap())
            .unwrap()
            .occupied_end = None;
        let expected = bad.output.clone();
        let (rejected, decision) = select(bad, None, &n, &config, runtime, &t);
        assert!(decision.is_none());
        assert_eq!(rejected.output, expected);
        assert_eq!(counts.borrow()["branch_sharing_trials"], 2);
        assert_eq!(counts.borrow()["emission_invocations"], 2);
    }
}

#[atari_test::case]
fn size_only_and_independent_of_trace_budget() {
    use crate::mir6502::{
        generate_output_with_config_and_runtime, generate_output_with_trace,
        trace::{Mir6502Trace, TraceOptions},
    };
    let n = sample();
    for rt in atari_test::runtimes!(Runtime).into_iter().rev() {
        let cfg = size();
        let winner = generate_output_with_config_and_runtime(&n, 0x3000, &cfg, rt).unwrap();
        for options in [
            TraceOptions::default(),
            TraceOptions {
                routines: vec!["Main".into()],
                ..Default::default()
            },
            TraceOptions {
                max_bytes: 32,
                ..Default::default()
            },
        ] {
            let mut session = Mir6502Trace::new(options);
            let actual = generate_output_with_trace(&n, 0x3000, &cfg, rt, &mut session).unwrap();
            assert_eq!(actual, winner);
            let work = &session.manifest()["work"];
            assert_eq!(work["branch_sharing_trials"], 1);
            assert_eq!(work["branch_sharing_bytes"], 3);
        }
        for config in [
            Mir6502Config::optimized(),
            Mir6502Config {
                optimization_goal: OptimizationGoal::Speed,
                ..Mir6502Config::optimized()
            },
            Mir6502Config {
                enable_peepholes: false,
                ..size()
            },
        ] {
            // With peepholes disabled, abstract conditions can fail preparation.
            // Compare those diagnostics as well as successful outputs.
            let base = select_image(&n, 0x3000, &config, rt, &Trace::disabled()).map(|i| i.output);
            let mut session = Mir6502Trace::default();
            let out = generate_output_with_trace(&n, 0x3000, &config, rt, &mut session);
            assert!(session.manifest()["work"]["branch_sharing_trials"].is_null());
            assert_eq!(out, base);
            let prepared = select_image(&n, 0x3000, &cfg, rt, &Trace::disabled()).unwrap();
            let (unmodified, chosen) =
                select(prepared.clone(), None, &n, &config, rt, &Trace::disabled());
            assert!(chosen.is_none());
            assert_eq!(unmodified.output, prepared.output);
        }
    }
}

#[atari_test::case]
fn independent_loop_rotation_preserves_the_group_or_rolls_back_to_it() {
    use crate::mir6502::{finalize_image, loop_layout};
    let n = nir(&format!(
        "BYTE ARRAY flags(8192)=$8000
        CARD first=$0608, stride=$060A, cursor=$E4
        CARD POINTER table, names
        BYTE k=$600, a=$601, idx=$602 CARD out=$604, other=$606
        PROC Consume=*(CARD x,y) out=x other=y RETURN
        PROC Read=*() Consume(table(k),names(k+1)) k==+1 RETURN
        PROC Main() table=$70F1 names=$75F0 Read() out=table(k) other=names(k)
        IF k#1 AND k#2 THEN {} FI a==+3
        FOR idx=1 TO k DO flags(idx)=idx OD
        cursor=first
        WHILE cursor<=8191 DO flags(cursor)=0 cursor==+stride OD RETURN",
        "a==+1 ".repeat(56)
    ));
    for enabled in [false, true] {
        let cfg = Mir6502Config {
            enable_address_outlining: enabled,
            ..size()
        };
        let rt = Runtime::Standalone;
        let t = Trace::disabled();
        let control = select_image(&n, 0x3000, &cfg, rt, &t).unwrap();
        let (control, outline) = outline::select(control, &n, &cfg, rt, &t);
        assert_eq!(outline.is_some(), enabled);
        let (shared, choice) = select(control, outline.as_ref(), &n, &cfg, rt, &t);
        let group = choice.expect("accepted branch group");
        assert_eq!(group.plan.carries.len(), 1);
        for corrupt in [false, true] {
            let mut attempted = false;
            let result = loop_layout::select(
                shared.clone(),
                cfg.optimization_goal,
                &t,
                outline.as_ref().map(|o| o.plan.as_ref()),
                Some(&group.plan),
                |p, trace| {
                    attempted = true;
                    let mut trial = finalize_image(
                        &n,
                        p,
                        0x3000,
                        rt,
                        trace,
                        group.final_image(outline.as_ref()),
                    )?;
                    if corrupt {
                        // Simulate stale evidence without touching the actual bytes.
                        let layout = Arc::get_mut(trial.layout.as_mut().unwrap()).unwrap();
                        let key = group.plan.pinned.first().unwrap().owner;
                        let i = layout
                            .blocks
                            .iter()
                            .position(|(r, b, _)| (*r, *b) == key)
                            .unwrap();
                        layout.terminators[i] = None;
                    }
                    Ok(trial)
                },
            );
            assert!(attempted);
            assert_eq!(shared.output == result.output, corrupt);
            group.plan.check_image(&result).unwrap();
        }
    }
}

fn counted() -> crate::nir::NirProgram {
    nir("BYTE i=$600, n=$602 BYTE ARRAY tab=$70FF PROC Main() FOR i=1 TO n DO tab(i)=i OD RETURN")
}

pub(super) fn counted_image() -> Executable {
    select_image(
        &counted(),
        0x3000,
        &size(),
        Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap()
}

#[test]
fn carry_requires_the_actual_fallthrough_and_an_exclusive_native_update() {
    let image = counted_image();
    let discover = |img: &Executable| Inventory::discover(img, None).unwrap().carries;
    let sites = discover(&image);
    assert_eq!(sites.len(), 1);
    let s = sites[0];
    assert_eq!(s.opcode, 0x90);
    let pc = s.jump.pc;
    for at in pc - 4..pc + 3 {
        let mut bad = image.clone();
        bad.output.run_address = bad.output.origin + at as u16;
        assert!(discover(&bad).is_empty());
    }
    for at in [pc - 5, pc - 3, pc, pc + 1] {
        let mut bad = image.clone();
        bad.output.bytes[at] ^= 1;
        assert!(discover(&bad).is_empty());
    }
    let mut reversed = image.clone();
    let r = reversed
        .program
        .routines
        .iter_mut()
        .find(|r| r.id == s.jump.edge.owner.0)
        .unwrap();
    let g = r.blocks.iter_mut().find(|b| b.id == s.guard).unwrap();
    let MirTerminator::Branch {
        cond,
        then_edge,
        else_edge,
    } = &mut g.terminator
    else {
        panic!()
    };
    std::mem::swap(then_edge, else_edge);
    *cond = MirCond::FlagTest(if then_edge.target == s.exit {
        MirFlagTest::CSet
    } else {
        MirFlagTest::CClear
    });
    assert_eq!(discover(&reversed).len(), 1);
    for two_arms in [true, false] {
        let mut bad = image.clone();
        let r = bad
            .program
            .routines
            .iter_mut()
            .find(|r| r.id == s.jump.edge.owner.0)
            .unwrap();
        let b = r
            .blocks
            .iter_mut()
            .find(|b| b.id == if two_arms { s.guard } else { s.exit })
            .unwrap();
        let u = MirEdge::plain(s.jump.edge.owner.1);
        b.terminator = if two_arms {
            MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::CSet),
                then_edge: u.clone(),
                else_edge: u,
            }
        } else {
            MirTerminator::Jump(u)
        };
        assert!(discover(&bad).is_empty());
    }
}

#[test]
fn mixed_cuts_extend_reach_but_a_shared_jump_stays_absolute() {
    let image = counted_image();
    let mut site = Inventory::discover(&image, None).unwrap().carries[0];
    let mut inv = Inventory::default();
    let source = add(&mut inv, 100, Some(Form::Single), 5);
    let pinned = add(&mut inv, 120, None, 5);
    let mut conflict = site;
    conflict.jump = Jump { dest: 10, ..pinned };
    site.jump.pc = 200;
    site.jump.dest = 71; // -131, now -128
    inv.carries.extend([site, conflict]);
    let plan = inv.select().unwrap();
    assert!(plan.bindings.contains_key(&source.edge.owner));
    assert_eq!(plan.carries.len(), 1);
    assert!(plan.carries.contains_key(&site.jump.edge.owner));
    let cuts = Cuts {
        removed: vec![102],
        shortened: vec![202],
    };
    assert_eq!(cuts.distance(200, 71), Some(-128));
    assert_eq!(cuts.distance(200, 70), None);
    assert_eq!(cuts.project(203), Some(199));
    assert_eq!(cuts.distance(200, 330), Some(127));
}

fn carry_trial(image: &Executable, plan: Plan) -> Executable {
    crate::mir6502::finalize_image(
        &counted(),
        image.program.clone(),
        image.output.origin,
        Runtime::Standalone,
        &Trace::disabled(),
        crate::mir6502::FinalImage::Branches {
            plan: &Arc::new(plan),
            outline: None,
            references: vec![],
        },
    )
    .unwrap()
}

#[test]
fn carry_only_probe_and_final_emission_keep_the_logical_jump() {
    let image = counted_image();
    let plan = Inventory::discover(&image, None).unwrap().select().unwrap();
    assert!(plan.bindings.is_empty());
    let site = *plan.carries.values().next().unwrap();
    let new = carry_trial(&image, plan);
    assert_eq!(image.program, new.program);
    assert_eq!(new.output.bytes.len() + 1, image.output.bytes.len());
    assert!(
        TransferIndex::new(&new)
            .unwrap()
            .relative(site.jump.pc, site.opcode, site.jump.dest)
    );
}

#[test]
fn earlier_carry_cuts_can_move_either_end_across_the_page() {
    let image = counted_image();
    let mut first = Inventory::discover(&image, None).unwrap().carries[0];
    first.jump.pc = 100;
    first.jump.dest = 80;
    // At $30FE the post-fetch PC moves from $3100 to $30FF. Conversely,
    // a target at $3100 can slide back a page while the PC stays on $31.
    for (pc, dest, accepted) in [(254, 200, true), (300, 256, false)] {
        let mut later = first;
        later.jump.edge.owner.1 = MirBlockId(99);
        later.jump.pc = pc;
        later.jump.dest = dest;
        let plan = Inventory {
            same_page_origin: Some(0x3000),
            carries: vec![later, first],
            ..Default::default()
        }
        .select()
        .unwrap();
        assert!(plan.carries.contains_key(&first.jump.edge.owner));
        assert_eq!(plan.carries.contains_key(&later.jump.edge.owner), accepted);
    }
}

#[atari_test::case]
fn same_page_selection_and_replay_use_the_linked_post_fetch_pc() {
    let image = counted_image();
    let plan = Inventory::inspect(&image, None, Scan::SamePage)
        .unwrap()
        .select()
        .unwrap();
    let site = plan.carries.values().next().unwrap();
    let boundary = 0x3100 - (site.jump.pc as u16 + 2);
    let n = counted();
    let rt = Runtime::Standalone;
    for origin in [boundary - 1, boundary] {
        let base = select_image(&n, origin, &size(), rt, &Trace::disabled()).unwrap();
        let new = carry_trial(&base, plan.clone());
        let crossing = origin == boundary;
        assert_eq!(
            plan.check_image(&new),
            if crossing { Err("carry-page") } else { Ok(()) }
        );
        for goal in [
            OptimizationGoal::Balanced,
            OptimizationGoal::Speed,
            OptimizationGoal::Size,
        ] {
            let cfg = Mir6502Config {
                optimization_goal: goal,
                ..size()
            };
            let counts = std::rc::Rc::new(std::cell::RefCell::new(BTreeMap::new()));
            let t = Trace::with_counts(counts.clone());
            let (winner, selection) = select(base.clone(), None, &n, &cfg, rt, &t);
            let shorten = !crossing || goal == OptimizationGoal::Size;
            assert_eq!(selection.is_some(), shorten);
            assert_eq!(
                &winner.output,
                if shorten { &new.output } else { &base.output }
            );
            let work = counts.borrow();
            assert_eq!(work.contains_key("branch_sharing_trials"), shorten);
            assert_eq!(work.contains_key("branch_carry_page"), !shorten);
        }
    }
}

#[test]
fn verify_the_shortened_opcode_guard_entries_and_each_fixup() {
    let image = counted_image();
    let plan = Inventory::discover(&image, None).unwrap().select().unwrap();
    let site = *plan.carries.values().next().unwrap();
    let pc = site.jump.pc;
    let new = carry_trial(&image, plan.clone());
    plan.realized(&image, &new).unwrap();
    for at in [pc - 5, pc - 3, pc - 1, pc, pc + 1] {
        let mut bad = new.clone();
        bad.output.bytes[at] ^= 0x20;
        assert_eq!(plan.realized(&image, &bad), Err("bytes-or-fixups"));
    }
    for kind in [true, false] {
        let mut bad = new.clone();
        let f = bad
            .output
            .relocations
            .iter_mut()
            .find(|f| f.value_offset as usize == pc + 1)
            .unwrap();
        if kind {
            f.kind = crate::codegen::CodegenRelocationKind::Low8;
        } else {
            f.target_offset += 1;
        }
        assert_eq!(plan.realized(&image, &bad), Err("bytes-or-fixups"));
    }
    let mut stale = new.clone();
    stale.output.run_address = stale.output.origin + pc as u16;
    assert_eq!(plan.check_image(&stale), Err("carry-binding"));
    let mut alias = plan.clone();
    alias.carries.values_mut().next().unwrap().jump.edge.to = MirBlockId(998);
    assert_eq!(alias.check_image(&new), Err("carry-binding"));
}

fn mixed() -> crate::nir::NirProgram {
    nir(&format!(
        "BYTE k=$600, a=$601, i=$602 BYTE ARRAY tab=$70FF
         PROC Main() IF k#1 AND k#2 THEN {} FI a==+3
         FOR i=1 TO k DO tab(i)=i OD RETURN",
        "a==+1 ".repeat(56)
    ))
}

#[atari_test::case]
fn mixed_group_is_verified_or_discarded_in_one_trial() {
    let n = mixed();
    let cfg = size();
    let rt = Runtime::Standalone;
    for corrupt in [false, true] {
        let mut base = select_image(&n, 0x3000, &cfg, rt, &Trace::disabled()).unwrap();
        if corrupt {
            Arc::get_mut(base.layout.as_mut().unwrap())
                .unwrap()
                .occupied_end = None;
        }
        let counts = std::rc::Rc::new(std::cell::RefCell::new(BTreeMap::new()));
        let t = Trace::with_counts(counts.clone());
        let (winner, choice) = select(base.clone(), None, &n, &cfg, rt, &t);
        assert_eq!(counts.borrow()["branch_sharing_trials"], 1);
        assert_eq!(counts.borrow()["emission_invocations"], 1);
        if corrupt {
            assert!(choice.is_none());
            assert_eq!(winner.output, base.output);
            assert!(!counts.borrow().contains_key("branch_sharing_bytes"));
        } else {
            let plan = choice.unwrap().plan;
            assert_eq!((plan.bindings.len(), plan.carries.len()), (1, 1));
            assert_eq!(winner.output.bytes.len() + 4, base.output.bytes.len());
            plan.realized(&base, &winner).unwrap();
        }
    }
}

#[atari_test::case]
fn balanced_and_speed_only_shorten_carries_in_mixed_groups() {
    let n = mixed();
    let rt = Runtime::Standalone;
    let t = Trace::disabled();
    for optimization_goal in [OptimizationGoal::Balanced, OptimizationGoal::Speed] {
        let cfg = Mir6502Config {
            optimization_goal,
            ..Mir6502Config::optimized()
        };
        let base = select_image(&n, 0x3000, &cfg, rt, &t).unwrap();
        let (winner, choice) = select(base.clone(), None, &n, &cfg, rt, &t);
        let plan = choice.unwrap().plan;
        assert!(plan.bindings.is_empty() && plan.pinned.is_empty());
        assert_eq!(plan.carries.len(), 1);
        assert_eq!(winner.output.bytes.len() + 1, base.output.bytes.len());
        plan.realized(&base, &winner).unwrap();
    }
}

#[atari_test::case]
fn carry_and_mixed_trials_are_independent_of_trace_budget() {
    use crate::mir6502::{
        generate_output_with_config_and_runtime, generate_output_with_trace,
        trace::{Mir6502Trace, TraceOptions},
    };
    for (n, shared) in [(counted(), 0), (mixed(), 3)] {
        for rt in atari_test::runtimes!(Runtime).into_iter().rev() {
            let cfg = size();
            let winner = generate_output_with_config_and_runtime(&n, 0x3000, &cfg, rt).unwrap();
            for options in [
                TraceOptions::default(),
                TraceOptions {
                    routines: vec!["Main".into()],
                    ..Default::default()
                },
                TraceOptions {
                    max_bytes: 32,
                    ..Default::default()
                },
            ] {
                let mut session = Mir6502Trace::new(options);
                let actual =
                    generate_output_with_trace(&n, 0x3000, &cfg, rt, &mut session).unwrap();
                assert_eq!(actual, winner);
                let work = &session.manifest()["work"];
                assert_eq!(work["branch_sharing_trials"], 1);
                assert_eq!(work["branch_carry_bytes"], 1);
                assert_eq!(work["branch_sharing_bytes"], shared);
            }
        }
    }
}

#[test]
fn the_guard_and_update_are_both_protected_from_rotation() {
    let image = counted_image();
    let plan = Inventory::discover(&image, None).unwrap().select().unwrap();
    let site = plan.carries.values().next().unwrap();
    let (rid, block) = site.jump.edge.owner;
    for id in [site.guard, block] {
        assert!(plan.protects(rid, [MirBlockId(998), id, MirBlockId(999)]));
    }
    assert!(!plan.protects(rid, [MirBlockId(999); 3]));
    assert!(potential(&Mir6502Config::optimized(), &image.program));
    assert!(!potential(&Mir6502Config::default(), &image.program));
    assert!(!potential(&Mir6502Config::optimized(), &control().program));
    assert!(!potential(
        &Mir6502Config {
            enable_peepholes: false,
            ..size()
        },
        &image.program
    ));
    assert!(potential(&size(), &image.program));
}
