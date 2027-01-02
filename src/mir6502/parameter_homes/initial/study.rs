//! Test-only observation of the exact ordered input and finished frames.
//! All counterfactual queries run after the original request has returned.
use super::*;
use mir::analysis::sites::MirSite;
use mir::selection::{planning::Policy, transaction::Transaction};
use mir::trace::Mir6502Trace;
use std::cell::OnceCell;

#[derive(Default)]
pub(in crate::mir6502) struct Capture {
    case: Option<String>,
    pub(in crate::mir6502) without_branch_writes: bool,
    pub(in crate::mir6502) without_capture_plan: bool,
    pub(super) replace: Option<(MirRoutine, MirRoutine)>,
    pub(super) input: OnceCell<(MirProgram, Mir6502Config, Pool)>,
    pub(in crate::mir6502) lowered: OnceCell<MirProgram>,
    pub(super) final_program: OnceCell<MirProgram>,
}

impl Capture {
    // Read the blocker in its original body. Operation indices do not survive
    // helper resolution, coloring or late cleanup.
    pub(in crate::mir6502) fn blockers(
        &self,
        p: &MirProgram,
        facts: &mir::selection::interface::compiled::Published,
    ) {
        let Some(case) = &self.case else { return };
        for r in &p.routines {
            let Some((id, site, reason)) = facts.exits.get(r.id).and_then(|s| s.write_blocker)
            else {
                continue;
            };
            let MirSite::Op { block, op_index } = site else {
                continue;
            };
            if id != r.id {
                continue;
            }
            let b = r.blocks.iter().find(|b| b.id == block).unwrap();
            let op = &b.ops[op_index];
            eprintln!(
                "blocking {}",
                serde_json::json!({
                    "case": case, "id": id.0, "name": r.name, "block": block.0,
                    "index": op_index, "reason": reason, "operation": format!("{op:?}"),
                })
            );
        }
    }
}

fn ordered(mut trace: Trace, homes: Option<Capture>) -> Trace {
    trace.initial_zp = true;
    trace.ordered = true;
    trace.planned = true;
    trace.policy = Policy::Estimated;
    let mut tx = Transaction::default();
    tx.homes = homes;
    trace.transaction = Some(std::rc::Rc::new(tx));
    trace
}

fn compare_sites(input: &MirProgram, lowered: &MirProgram, origin: u16) {
    let mut before = ResidenceCalls::at_origin(input, MirCalleeEntryStage::ActualEntry, origin);
    let mut after = ResidenceCalls::at_origin(lowered, MirCalleeEntryStage::ActualEntry, origin);
    let query = |facts: &mut ResidenceCalls<'_>, r: &MirRoutine, site, call: &MirOp| {
        let inputs = facts.inputs_at(r, site, call)?;
        let writes = facts.home_writes_at(r, site, call)?;
        let fixed = facts.fixed_storage();
        Ok::<_, &'static str>((
            inputs,
            zero_page::pool_bytes()
                .filter(|&b| !writes.preserves_private_fixed_byte(MirFixedZpSlot(b), &fixed))
                .collect::<BTreeSet<_>>(),
        ))
    };
    for r in &input.routines {
        let actual = lowered.routines.iter().find(|other| other.id == r.id);
        for b in &r.blocks {
            for (op_index, call) in b.ops.iter().enumerate() {
                let MirOp::Call {
                    target: MirCallTarget::Routine(id),
                    ..
                } = call
                else {
                    continue;
                };
                let site = MirSite::Op {
                    block: b.id,
                    op_index,
                };
                let old = query(&mut before, r, site, call);
                if old.is_ok() {
                    continue;
                }
                let matched = actual.and_then(|a| {
                    [None, Some(b.id)].into_iter().find_map(|scope| {
                        let (original, _) = calls::unique_call(r, *id, scope)?;
                        let (new, _) = calls::unique_call(a, *id, scope)?;
                        (original == site).then_some(new)
                    })
                });
                let status = if matched.is_some() {
                    "unique"
                } else if actual.is_some_and(|a| a.blocks.iter().flat_map(|b| &b.ops).any(|op|
                    matches!(op, MirOp::Call { target: MirCallTarget::Routine(other), .. } if other == id))) {
                    "ambiguous"
                } else {
                    "removed"
                };
                // Query the retained operation. A non-unique match conveys
                // no information about any particular lowered site.
                let answer = query(&mut after, r, site, call);
                eprintln!(
                    "query {:?} {} {site:?} -> {id:?} match={status} {matched:?} {old:?} => {answer:02x?} cause={:?}",
                    r.id,
                    r.name,
                    before.write_blocker(call)
                );
            }
        }
    }
}

fn study(
    pair: Option<(&str, &str, &str)>,
    nir: &crate::nir::NirProgram,
    cfg: &Mir6502Config,
    origin: u16,
) {
    let run = |t: &Trace| {
        mir::run_request(nir, origin, cfg, crate::runtime::Runtime::Standalone, t).unwrap()
    };
    let control = run(&ordered(Trace::disabled(), None));
    let t = ordered(Trace::disabled(), Some(Capture::default()));
    assert!(
        control == run(&t),
        "observation changed ordered compilation"
    );
    let tx = t.transaction.as_ref().unwrap();
    let capture = tx.homes.as_ref().unwrap();
    let (input, config, pool) = capture.input.get().unwrap();
    let lowered = capture.lowered.get().unwrap();
    let final_program = capture.final_program.get().unwrap();
    let assigned = tx
        .assignment
        .get()
        .unwrap()
        .input
        .as_deref()
        .unwrap_or(input);
    compare_sites(input, lowered, origin);
    for expanded in [false, true] {
        let session = Mir6502Trace::default();
        let trace = ordered(
            session.context(),
            expanded.then(|| {
                let study = Capture::default();
                assert!(study.lowered.set(lowered.clone()).is_ok());
                study
            }),
        );
        let requests = inventory::Requests::collect_from(
            input,
            input,
            None,
            config,
            &Default::default(),
            origin,
            &trace,
            Some(pool),
        );
        let proposal =
            cross_call::assign(input, input, None, config, origin, &trace, Some(&requests));
        let proposal = proposal.as_ref().unwrap_or(input);
        if !expanded {
            assert!(proposal == assigned);
        }
        if expanded && let Some((label, name, callee)) = pair {
            let new = proposal.routines.iter().find(|r| r.name == name).unwrap();
            let old = assigned.routines.iter().find(|r| r.id == new.id).unwrap();
            assert!(old.frame.resident_bytes().is_empty());
            assert_eq!(new.frame.resident_bytes().len(), 1);
            let experiment = ordered(
                Trace::disabled(),
                Some(Capture {
                    replace: Some((old.clone(), new.clone())),
                    ..Default::default()
                }),
            );
            let changed = run(&experiment);
            let tx = experiment.transaction.as_ref().unwrap();
            let actual = tx.homes.as_ref().unwrap().final_program.get().unwrap();
            let installed = actual.routines.iter().find(|r| r.id == new.id).unwrap();
            assert_eq!(installed.frame.resident_bytes(), new.frame.resident_bytes());
            if label == "byte" {
                assert_eq!(installed.frame.resident_bytes()[0].1.0, 0xa2);
                check_conflicts(actual, installed.id, callee, origin);
                // Compare the caller directly. Scheduled lowering can remove
                // the callee's two redundant entry stores and move the caller.
                let mut automatic = ordered(Trace::disabled(), Some(Capture::default()));
                automatic.callee_first = true;
                run(&automatic);
                let tx = automatic.transaction.as_ref().unwrap();
                let program = tx.homes.as_ref().unwrap().final_program.get().unwrap();
                let caller = program.routines.iter().find(|r| r.id == installed.id).unwrap();
                assert_eq!(caller, installed);
                check_conflicts(program, caller.id, callee, origin);
            }
            let chosen = tx.assignment.get().unwrap().input.as_ref().unwrap();
            for (r, other) in assigned.routines.iter().zip(&chosen.routines) {
                if r.id != new.id {
                    assert!(r == other);
                }
            }
            eprintln!(
                "installed {label} {:?} {} -> {}",
                installed.frame.resident_bytes(),
                control.bytes.len(),
                changed.bytes.len()
            );
            if let Some(dir) = std::env::var_os("ACTIONC_CALLEE_STUDY") {
                let dir = std::path::Path::new(&dir);
                std::fs::create_dir_all(dir).unwrap();
                for (kind, out) in [("before", &control), ("after", &changed)] {
                    let addr = |n| {
                        out.routine_addresses
                            .iter()
                            .find(|r| r.name == n)
                            .unwrap()
                            .address
                    };
                    let file = dir.join(format!("{label}-{kind}"));
                    std::fs::write(
                        file.with_extension("xex"),
                        crate::codegen::format_load_file(out),
                    )
                    .unwrap();
                    std::fs::write(
                        file.with_extension("entry"),
                        format!(
                            "{} {} {}",
                            addr(name),
                            addr(callee),
                            if label == "tn" { addr("Init") } else { 0 }
                        ),
                    )
                    .unwrap();
                }
            }
        }
        for event in session.events() {
            if matches!(
                event.kind,
                "cross-call-home-ineligible"
                    | "cross-call-dependency"
                    | "source-home-inline"
                    | "cross-call-candidate"
            ) && event.data["reason"].is_string()
            {
                eprintln!("blocker {expanded} {} {}", event.kind, event.data);
            }
        }
        for r in &proposal.routines {
            let old = assigned.routines.iter().find(|a| a.id == r.id).unwrap();
            let installed = final_program
                .routines
                .iter()
                .find(|a| a.id == r.id)
                .map(|a| a.frame.resident_bytes());
            if r.frame != old.frame || installed.as_ref() != Some(&old.frame.resident_bytes()) {
                eprintln!(
                    "frame {expanded} {:?} {} old={:02x?} final={installed:02x?} proposal={:02x?}",
                    r.id,
                    r.name,
                    old.frame.resident_bytes(),
                    r.frame.resident_bytes()
                );
            }
        }
    }
}

#[test]
#[ignore = "uses both standalone applications and original packed graphics"]
fn standalone_compiled_callee_study() {
    mir::selection::fixed::workload::applications(|name, nir, cfg, origin| {
        eprintln!("case {name}");
        study(
            (name == "tn-standalone").then_some(("tn", "Inv", "Relpos")),
            nir,
            cfg,
            origin,
        );
    });
}

#[atari_test::case]
fn standalone_compiled_callee_byte() {
    let n = mir::selection::transaction_tests::source(
        "BYTE dx=$5A,dy=$5B,xx=$FF,yy=$FE
        PROC Shift(BYTE x,y) xx=x+dx yy=y+dy RETURN
        PROC Keep(BYTE saved) Shift(saved,1) Shift(3,saved) RETURN
        PROC Main() Keep(5) RETURN",
    );
    study(
        Some(("byte", "Keep", "Shift")),
        &n,
        &Mir6502Config::optimized(),
        0x41c7,
    );
}

// Keep the logical uses intact. A physical write cannot end their lifetime.
fn check_conflicts(actual: &MirProgram, caller: RoutineId, callee: &str, origin: u16) {
    let check = |program: &MirProgram| {
        let r = program.routines.iter().find(|r| r.id == caller).unwrap();
        let mut calls =
            ResidenceCalls::at_origin(program, MirCalleeEntryStage::ActualEntry, origin);
        lifetimes::verify(r, Some(&mut calls))
    };
    assert!(check(actual).is_empty());
    for staging in [false, true] {
        let mut p = actual.clone();
        let r = p
            .routines
            .iter_mut()
            .find(|r| {
                if staging {
                    r.id == caller
                } else {
                    r.name == callee
                }
            })
            .unwrap();
        let ops = &mut r.blocks[0].ops;
        let pos = if staging {
            ops.iter()
                .position(|o| matches!(o, MirOp::Call { .. }))
                .unwrap()
        } else {
            0
        };
        ops.insert(
            pos,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xa2))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        );
        assert!(!check(&p).is_empty(), "missed clobber, staging={staging}");
    }
}

#[atari_test::case]
fn standalone_callee_first_nested_siblings() {
    // All four ABI prefix bytes are fixed. The first free pair is E0/E1.
    let n = mir::selection::transaction_tests::source(
        "BYTE a0=$a0,a1=$a1,a2=$a2,a3=$a3,src=$680,out=$681
         PROC PlotPair(BYTE a,b) out=src-a-b RETURN
         PROC Draw(BYTE saved) PlotPair(2,3) out=saved RETURN
         PROC Update(BYTE x) out=src-x RETURN
         PROC Caller(BYTE across) BYTE later
            Draw(5) later=src Update(9) out=across+later RETURN
         PROC Main() Caller(src) RETURN",
    );
    let mut t = ordered(Trace::disabled(), Some(Capture::default()));
    t.callee_first = true;
    mir::run_request(
        &n,
        0x3000,
        &Mir6502Config::optimized(),
        crate::runtime::Runtime::Standalone,
        &t,
    )
    .unwrap();
    let tx = t.transaction.as_ref().unwrap();
    let p = tx.homes.as_ref().unwrap().final_program.get().unwrap();
    let slots = |name: &str| {
        p.routines
            .iter()
            .find(|r| r.name == name)
            .unwrap()
            .frame
            .resident_bytes()
            .into_iter()
            .map(|(_, slot)| slot.0)
            .collect::<Vec<_>>()
    };
    assert_eq!(slots("PlotPair"), [0xe0, 0xe1]);
    assert_eq!(slots("Draw"), [0xe2]);
    assert_eq!(slots("Update"), [0xe0]);
    assert_eq!(slots("Caller"), [0xe3, 0xe1]);
}

#[atari_test::case]
fn standalone_callee_first_wide_setup_and_unknown_destination() {
    let n = mir::selection::transaction_tests::source(
        "BYTE src=$680,out=$681 BYTE POINTER ptr=$690
         PROC Four(BYTE a,b,c,d) out=a+b+c+d RETURN
         PROC PokeValue(BYTE POINTER toCell) toCell^=4 RETURN
         PROC WideCall(BYTE saved) Four(1,2,3,4) out=saved RETURN
         PROC UnknownCall(BYTE saved BYTE POINTER destination) PokeValue(destination) out=saved RETURN
         PROC Main() WideCall(src) UnknownCall(src,ptr) RETURN",
    );
    let mut t = ordered(Trace::disabled(), Some(Capture::default()));
    t.callee_first = true;
    mir::run_request(
        &n,
        0x3000,
        &Mir6502Config::optimized(),
        crate::runtime::Runtime::Standalone,
        &t,
    )
    .unwrap();
    let tx = t.transaction.as_ref().unwrap();
    let p = tx.homes.as_ref().unwrap().final_program.get().unwrap();
    let bytes = |name: &str| {
        p.routines
            .iter()
            .find(|r| r.name == name)
            .unwrap()
            .frame
            .resident_bytes()
    };
    assert!(
        bytes("WideCall")
            .iter()
            .all(|(_, slot)| !(0xa0..=0xa3).contains(&slot.0))
    );
    let saved = p
        .routines
        .iter()
        .find(|r| r.name == "UnknownCall")
        .unwrap()
        .frame
        .params[0]
        .base
        .clone();
    let MirStorageBase::Param(id) = saved else {
        panic!("missing saved byte")
    };
    assert!(
        bytes("UnknownCall")
            .iter()
            .all(|(m, _)| !matches!(m,MirMem::Param{id:other,..} if id==*other))
    );
    assert!(!bytes("WideCall").is_empty());
}

#[atari_test::case]
fn standalone_callee_first_spill_placement() {
    for (source, expected) in [
        (
            include_str!("../../../../fixtures/runtime/cross_call_spills.act"),
            1,
        ),
        (
            include_str!("../../../../fixtures/runtime/block_local_spill_calls.act"),
            0,
        ),
    ] {
        let n = mir::selection::transaction_tests::source(source);
        let mut t = ordered(Trace::disabled(), Some(Capture::default()));
        t.callee_first = true;
        let config = Mir6502Config {
            enable_small_leaf_inlining: false,
            ..Mir6502Config::optimized()
        };
        mir::run_request(&n, 0x41c7, &config, crate::runtime::Runtime::Standalone, &t).unwrap();
        let tx = t.transaction.as_ref().unwrap();
        let p = tx.homes.as_ref().unwrap().final_program.get().unwrap();
        assert_eq!(
            p.routines
                .iter()
                .map(|r| r.frame.spill_zp_slots.len())
                .sum::<usize>(),
            expected
        );
        if expected != 0 {
            let image = mir::finalize_output(
                &n,
                p.clone(),
                0x41c7,
                crate::runtime::Runtime::Standalone,
                &Trace::disabled(),
            )
            .unwrap();
            let valid =
                |trial: &MirProgram| preserves_bindings(p, trial, &image.memory, 0x41c7, &t);
            assert!(valid(p));
            let slot = p
                .routines
                .iter()
                .find_map(|r| {
                    r.frame
                        .zero_page_allocations
                        .iter()
                        .find(|a| r.frame.spill_zp_slots.contains(&a.slot))
                })
                .unwrap()
                .start;
            let mut changed = p.clone();
            let callee = changed
                .routines
                .iter_mut()
                .find(|r| r.name == "TouchByte")
                .unwrap();
            callee.blocks[0].ops.insert(
                0,
                MirOp::Store {
                    dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            );
            assert!(!valid(&changed));
        }
    }
}

#[atari_test::case]
fn standalone_callee_first_late_edit_checks_the_consumed_byte() {
    let n = mir::selection::transaction_tests::source(
        "BYTE dx=$5A,dy=$5B,xx=$FF,yy=$FE
        PROC Shift(BYTE x,y) xx=x+dx yy=y+dy RETURN
        PROC Keep(BYTE saved) Shift(saved,1) Shift(3,saved) RETURN
        PROC Main() Keep(5) RETURN",
    );
    let mut trace = ordered(Trace::disabled(), Some(Capture::default()));
    trace.callee_first = true;
    mir::run_request(
        &n,
        0x41c7,
        &Mir6502Config::optimized(),
        crate::runtime::Runtime::Standalone,
        &trace,
    )
    .unwrap();
    let tx = trace.transaction.as_ref().unwrap();
    let before = tx.homes.as_ref().unwrap().lowered.get().unwrap();
    let keep = before
        .routines
        .iter()
        .position(|r| r.name == "Keep")
        .unwrap();
    let byte = before.routines[keep].frame.resident_bytes()[0].1;
    let valid = |p: &MirProgram| {
        preserves_bindings(before, p, &MirPhysicalMemory::default(), 0x41c7, &trace)
    };

    // Reuse the same IDs and frame. A stale exit summary would accept both.
    for (slot, expected) in [(MirFixedZpSlot(0x68), true), (byte, false)] {
        let mut trial = before.clone();
        let callee = trial
            .routines
            .iter_mut()
            .find(|r| r.name == "Shift")
            .unwrap();
        callee.blocks[0].ops.insert(
            0,
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
        );
        assert_eq!(valid(&trial), expected);
    }
    // A newly introduced helper without a matching runtime contract cannot
    // borrow Shift's original preservation guarantee.
    let helper = mir::selection::transaction_tests::source(
        "LONGCARD input=$700,result=$900 PROC Run(BYTE count) result=input RSH count RETURN",
    );
    let op = mir::lower_program(&helper)
        .unwrap()
        .routines
        .into_iter()
        .flat_map(|r| r.blocks)
        .flat_map(|b| b.ops)
        .find(|op| matches!(op, MirOp::RuntimeHelper { .. }))
        .unwrap();
    let mut changed = before.clone();
    changed
        .routines
        .iter_mut()
        .find(|r| r.name == "Shift")
        .unwrap()
        .blocks[0]
        .ops
        .insert(0, op);
    assert!(!valid(&changed));

    let mut moved = before.clone();
    moved.routines[keep].frame.parameter_homes = None;
    assert!(!valid(&moved));
    assert!(valid(before));
}

#[test]
#[ignore = "compares three complete standalone applications"]
fn standalone_callee_first_compare_placements() {
    mir::selection::fixed::workload::application_inputs(true, |case, nir, cfg, origin| {
        let storage = std::env::var_os("ACTIONC_STORAGE_IMAGES");
        let capture = |mode: &str| {
            let mut t = ordered(
                Trace::disabled(),
                Some(Capture {
                    case: Some(if storage.is_some() { format!("{mode}/{case}") } else { case.to_owned() }),
                    without_branch_writes: matches!(mode, "control" | "capture"),
                    without_capture_plan: mode == "control",
                    ..Default::default()
                }),
            );
            t.callee_first = mode != "order";
            let out = mir::run_request(nir, origin, cfg, crate::runtime::Runtime::Standalone, &t)
                .unwrap();
            let tx = t.transaction.as_ref().unwrap();
            let saved = tx.homes.as_ref().unwrap();
            let image = crate::codegen::format_load_file(&out);
            if let Some(dir) = storage.clone().or_else(|| std::env::var_os("ACTIONC_CALLEE_IMAGES")) {
                let xex = std::path::Path::new(&dir)
                    .join(mode)
                    .join("O2")
                    .join(case)
                    .join("xex");
                assert!(
                    image == std::fs::read(xex).unwrap(),
                    "{case} {mode} CLI mismatch"
                );
            }
            (
                saved.input.get().unwrap().clone(),
                saved.final_program.get().unwrap().clone(),
            )
        };
        let (old_input, old) = capture(if storage.is_some() { "control" } else { "order" });
        let (new_input, new) = capture("candidate");
        if storage.is_some() {
            let (middle_input, middle) = capture("capture");
            assert!(old_input == middle_input, "{case} capture changed the input");
            assert!(old_input == new_input, "{case} branches changed the input");
            for (mode, image) in [("control", old), ("capture", middle), ("candidate", new)] {
                for r in image.routines {
                    let slots = r.frame.resident_bytes().into_iter()
                        .map(|(mem, slot)| format!("{mem:?}=${:02X}", slot.0)).collect::<Vec<_>>();
                    eprintln!("storage {}", serde_json::json!({
                        "case": case, "mode": mode, "id": r.id.0, "name": r.name,
                        "homes": slots, "spills": r.frame.spill_zp_slots.len(),
                    }));
                }
            }
            return;
        }
        assert!(
            old_input == new_input,
            "{case} entering MIR, options or pool changed"
        );
        assert_eq!(old.routines.len(), new.routines.len());
        for (a, b) in old.routines.iter().zip(&new.routines) {
            assert_eq!(a.id, b.id);
            let slots = |r: &MirRoutine| {
                r.frame
                    .resident_bytes()
                    .into_iter()
                    .map(|(mem, slot)| format!("{mem:?}=${:02X}", slot.0))
                    .collect::<Vec<_>>()
            };
            eprintln!(
                "homes {}",
                serde_json::json!({
                    "case": case, "id": a.id.0, "name": a.name,
                    "order": slots(a), "candidate": slots(b),
                    "spills_before": a.frame.spill_zp_slots.len(),
                    "spills_after": b.frame.spill_zp_slots.len()
                })
            );
        }
    });
}

mod wide;

mod branches;
mod size;

fn keep_across_helper(statement: &str) {
    let n = mir::selection::transaction_tests::source(&format!(
        "CARD w=$700,v=$702,out=$704,answer=$706 BYTE a=$710,b=$711
        INT x=$720,y=$722,s=$724 LONGCARD m=$730,n=$734,wide=$738 LONGINT u=$740,t=$744,big=$748
        CARD FUNC Hold(CARD keep) {statement} RETURN(keep+1)
        PROC Main() answer=Hold(w) RETURN"));
    let mut t = ordered(Trace::disabled(), Some(Capture::default()));
    t.callee_first = true;
    mir::run_request(&n, 0x3000, &Mir6502Config::optimized(), crate::runtime::Runtime::Standalone, &t).unwrap();
    let tx = t.transaction.as_ref().unwrap();
    let assignment = tx.assignment.get().unwrap();
    let image = tx.homes.as_ref().unwrap().final_program.get().unwrap();
    let r = &image.routines[0];
    assert!(r.frame.parameter_homes.is_some(), "{statement}");
    assert!(assignment.arithmetic.contains_key(&r.id), "{statement}");
}

#[atari_test::case]
fn standalone_callee_first_multiply_and_shift_homes() {
    for s in ["out=a*b", "out=w*v", "out=w LSH b", "out=w RSH b", "out=w RSH 5", "out=w RSH 2", "out=w/8"] {
        keep_across_helper(s);
    }
}

#[atari_test::case]
fn standalone_callee_first_division_homes() {
    for s in ["s=x/y", "s=x MOD y", "out=w/v", "out=w MOD v", "out=a/b", "out=a MOD b",
        "out=w/b", "out=w MOD b"] {
        keep_across_helper(s);
    }
}

#[atari_test::case]
fn standalone_callee_first_wide_helper_homes() {
    for s in ["wide=m*n", "wide=m LSH b", "wide=m RSH b", "big=u/t", "big=u MOD t",
        "wide=m/n", "wide=m MOD n"] {
        keep_across_helper(s);
    }
}

#[atari_test::case]
fn standalone_callee_first_arithmetic_descendants() {
    let n = mir::selection::transaction_tests::source(
        "CARD w=$700,v=$702,out=$704,answer=$706
         PROC Product() out=w*v RETURN
         PROC Shift() out=out RSH 5 RETURN
         PROC Both() Product() Shift() RETURN
         CARD FUNC Hold(CARD keep) Both() Product() RETURN(keep+1)
         PROC Main() answer=Hold(w) RETURN",
    );
    let mut t = ordered(Trace::disabled(), Some(Capture::default()));
    t.callee_first = true;
    mir::run_request(&n, 0x3000, &Mir6502Config::optimized(), crate::runtime::Runtime::Standalone, &t).unwrap();
    let tx = t.transaction.as_ref().unwrap();
    let image = tx.homes.as_ref().unwrap().final_program.get().unwrap();
    let plan = tx.assignment.get().unwrap();
    for r in &image.routines[0..2] {
        assert!(plan.arithmetic.contains_key(&r.id));
        assert!(r.frame.parameter_homes.is_none());
    }
    let keep = &image.routines[3];
    assert!(keep.frame.parameter_homes.is_some());
    let slot = keep.frame.resident_bytes()[0].1;
    let valid = |p: &MirProgram| {
        preserves_bindings(image, p, &MirPhysicalMemory::default(), 0x3000, &t)
    };
    assert!(valid(image));
    for (byte, allowed) in [(0x68, true), (slot.0, false)] {
        let mut trial = image.clone();
        trial.routines[0].blocks[0].ops.insert(0, MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(byte))),
            src: MirValue::ConstU8(0), width: MirWidth::Byte,
        });
        assert_eq!(valid(&trial), allowed);
    }
    let mut stale = image.clone();
    stale.runtime_helpers.iter_mut().find(|d| d.helper == MirRuntimeHelper::Mul).unwrap().binding = None;
    assert!(!valid(&stale));
    assert!(valid(image));
}

#[atari_test::case]
fn standalone_callee_first_forward_direct_arguments() {
    let n = mir::selection::transaction_tests::source(
        "BYTE src=$680,out=$681 CARD ptr=$682,dst=$684
         PROC Put(BYTE a,b) out=a+b RETURN
         PROC Save(CARD q) dst=q RETURN
         PROC Small(BYTE x) Put(x,7) RETURN
         PROC Wide(CARD x) Save(x) RETURN
         PROC Keep(BYTE x) Put(x,7) out=x RETURN
         PROC Second(BYTE x) Put(1,x) RETURN
         PROC Main() Small(src) Wide(ptr) Keep(src) Second(src) RETURN",
    );
    let mut trace = ordered(Trace::disabled(), Some(Capture::default()));
    trace.callee_first = true;
    mir::run_request(
        &n, 0x3000, &Mir6502Config::optimized(), crate::runtime::Runtime::Standalone, &trace,
    ).unwrap();
    let tx = trace.transaction.as_ref().unwrap();
    let p = tx.homes.as_ref().unwrap().lowered.get().unwrap();
    let routine = |name| p.routines.iter().find(|r| r.name == name).unwrap();
    for (name, regs) in [("Small", vec![MirReg::A]), ("Wide", vec![MirReg::A, MirReg::X])] {
        let r = routine(name);
        assert_eq!(r.frame.parameter_homes.as_ref().unwrap()[0].home, MirParamHome::Registers(regs));
        assert!(r.frame.resident_bytes().is_empty());
        assert!(!r.blocks[0].ops.iter().take_while(|op| !matches!(op, MirOp::Call { .. }))
            .any(|op| matches!(op, MirOp::Store { .. } | MirOp::Load { .. })));
    }
    assert_eq!(routine("Keep").frame.resident_bytes().len(), 1);
    assert!(!matches!(routine("Second").frame.parameter_homes.as_deref(),
        Some([MirParamBinding { home: MirParamHome::Registers(_), .. }])));
}

#[atari_test::case]
fn standalone_callee_first_reuses_elided_lane_across_call() {
    let n = mir::selection::transaction_tests::source(
        "BYTE a0=$a0,a1=$a1,a2=$a2,a3=$a3,src=$680,out=$681
         PROC Add(BYTE a,b) out=a+b RETURN
         PROC Hold(BYTE saved) Add(2,3) out=saved RETURN
         PROC Main() Hold(src) RETURN",
    );
    let mut trace = ordered(Trace::disabled(), Some(Capture::default()));
    trace.callee_first = true;
    mir::run_request(
        &n, 0x3000, &Mir6502Config::optimized(), crate::runtime::Runtime::Standalone, &trace,
    ).unwrap();
    let tx = trace.transaction.as_ref().unwrap();
    let assignment = tx.assignment.get().unwrap();
    let planned = assignment.input.as_ref().unwrap();
    let study = tx.homes.as_ref().unwrap();
    let lowered = study.lowered.get().unwrap();
    for p in [planned.as_ref(), lowered, study.final_program.get().unwrap()] {
        let frame = |name| &p.routines.iter().find(|r| r.name == name).unwrap().frame;
        assert_eq!(frame("Add").resident_bytes()[0].1, MirFixedZpSlot(0xe1));
        assert_eq!(frame("Add").named_zp_reservations, [MirFixedZpSlot(0xe1)]);
        assert!(!frame("Add").fixed_zero_page.contains(&MirFixedZpSlot(0xe0)));
        assert_eq!(frame("Hold").resident_bytes()[0].1, MirFixedZpSlot(0xe0));
    }
    let mut clobber = lowered.clone();
    let add = clobber.routines.iter_mut().find(|r| r.name == "Add").unwrap();
    add.blocks[0].ops.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xe0))),
        src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte,
    });
    assert!(!preserves_bindings(lowered, &clobber, &MirPhysicalMemory::default(), 0x3000, &trace));
}
