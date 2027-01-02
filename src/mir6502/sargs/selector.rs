//! One decision for all entries. A surviving generic user
//! earns no body credit, so even the smallest replacement cannot pay for itself.
use super::*;
use crate::mir6502::{
    LateProgram, Mir6502Config, MirDiagnostic, RewriteInput,
    analysis::record_bases::MirPhysicalMemory,
    late_cleanup::preservation::Preservation,
    parameter_homes,
    runtime_contracts::observations::{Consumer, Observations},
};
type Decision<T> = Result<T, &'static str>;

use super::cost::BODY;

pub(in crate::mir6502) fn possible(p: &MirProgram) -> bool {
    p.runtime_helpers.iter().any(|h| {
        h.helper == MirRuntimeHelper::SArgs
            && matches!(h.target, MirRuntimeHelperTarget::Routine(_))
    })
}

struct Group {
    body: RoutineId,
    machine: MirMachineBlockId,
    owners: Vec<usize>,
}

fn body_machine(p: &MirProgram, body: RoutineId) -> Decision<MirMachineBlockId> {
    let helper = p
        .routines
        .iter()
        .find(|r| r.id == body)
        .ok_or("missing-body")?;
    let [b] = helper.blocks.as_slice() else {
        return Err("body-shape");
    };
    let [MirOp::MachineBlock { id: machine, .. }] = b.ops.as_slice() else {
        return Err("body-shape");
    };
    Ok(*machine)
}

// Check the exact inventory delta of bind_plan against the frozen input.
// The selector owns the use, cost and physical proofs, including replay.
pub(in crate::mir6502) fn retired_body(old: &MirProgram, new: &MirProgram) -> Option<RoutineId> {
    let binding = crate::mir6502::runtime_contracts::selected_helper(old, MirRuntimeHelper::SArgs)?;
    let MirRuntimeHelperTarget::Routine(body) = binding.target else {
        return None;
    };
    let machine = body_machine(old, body).ok()?;
    let helpers = old
        .runtime_helpers
        .iter()
        .filter(|h| h.helper != MirRuntimeHelper::SArgs);
    let machines = old.machine_blocks.iter().filter(|m| m.id != machine);
    (old.routines.len() == new.routines.len() + 1
        && old.runtime_helpers.len() == new.runtime_helpers.len() + 1
        && old.machine_blocks.len() == new.machine_blocks.len() + 1
        && helpers.eq(&new.runtime_helpers)
        && machines.eq(&new.machine_blocks))
    .then_some(body)
}

fn group(p: &MirProgram, trace: &Trace) -> Decision<Group> {
    let obs = Observations::collect(p, Consumer::CaptureOnly, trace);
    let body = obs.capture_body.ok_or("pinned-or-unbound")?;
    let machine = body_machine(p, body)?;
    let mut owners = vec![];
    for (index, r) in p.routines.iter().enumerate() {
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            match op {
                MirOp::MachineBlock { id, .. } if *id == machine && r.id != body => {
                    return Err("shared-machine");
                }
                MirOp::RuntimeHelper {
                    helper: MirRuntimeHelper::SArgs,
                    ..
                } => return Err("other-use"),
                MirOp::SArgsCapture {
                    generated: None, ..
                } if r.blocks[0].ops.first() == Some(op) => owners.push(index),
                MirOp::SArgsCapture { .. } => return Err("other-use"),
                _ => {}
            }
        }
    }
    owners.sort_by_key(|&i| p.routines[i].id);
    if owners.is_empty() || owners.windows(2).any(|w| w[0] == w[1]) {
        return Err("owner");
    }
    if !cost::possible(owners.len()) {
        return Err("size-bound");
    }
    Ok(Group {
        body,
        machine,
        owners,
    })
}

fn proposal(
    p: &MirProgram,
    group: &Group,
    map: &MirPhysicalMemory,
    config: &Mir6502Config,
    trace: &Trace,
) -> Decision<MirProgram> {
    proof::check(p, map, trace)?;
    // Bind before proving the three staging lanes so a second direct
    // entry cannot supply a definition which it also removes.
    let mut rows = choices(p, group, map, config, config.enable_direct_sargs)?;
    let mut plan = cost::choose(&rows).ok_or("cost")?;
    let mut trial = bind_plan(p, group, &plan)?;
    if direct_owners(&trial).next().is_some() && proof::direct(&trial, map, trace).is_err() {
        for row in &mut rows {
            row.retain(|c| c.form != Form::Direct);
        }
        plan = cost::choose(&rows).ok_or("cost")?;
        trial = bind_plan(p, group, &plan)?;
    }
    if trace.enabled() {
        for (&i, choice) in group.owners.iter().zip(plan) {
            let r = &p.routines[i];
            let n = usize::from(r.frame.abi_parameter_bytes().ok_or("extent")?);
            let restore = continuation(r, choice.form).ok_or("liveness")?.bytes();
            trace.event("sargs-entry", || {
                serde_json::json!({
                    "owner":r.id.0, "form":choice.form.name(), "old_min":cost::generic(n),
                    "new_max":choice.cycles, "copy_bytes":choice.bytes, "restore_bytes":restore
                })
            });
        }
    }
    Ok(trial)
}

fn choices(
    p: &MirProgram,
    group: &Group,
    map: &MirPhysicalMemory,
    config: &Mir6502Config,
    direct: bool,
) -> Decision<Vec<Vec<cost::Choice>>> {
    group
        .owners
        .iter()
        .map(|&i| {
            let frame = &p.routines[i].frame;
            let n = usize::from(frame.abi_parameter_bytes().ok_or("extent")?);
            let restore = continuation(&p.routines[i], Form::Loop).ok_or("liveness")?;
            if !restore.supported(map.program_image.as_ref().ok_or("image")?) {
                return Err("descriptor-overflow");
            }
            Ok(cost::choices(
                n,
                frame.parameter_homes.is_some(),
                direct && continuation(&p.routines[i], Form::Direct).is_some(),
                config.enable_unrolled_sargs,
                restore.bytes(),
            ))
        })
        .collect()
}

fn bind_plan(p: &MirProgram, group: &Group, plan: &[cost::Choice]) -> Decision<MirProgram> {
    if plan.len() != group.owners.len() {
        return Err("incomplete-plan");
    }
    let mut trial = p.clone();
    for (&i, choice) in group.owners.iter().zip(plan) {
        let r = &p.routines[i];
        let capture = bind(p, r, choice.form).ok_or("binding")?;
        let MirOp::SArgsCapture { generated, .. } = &mut trial.routines[i].blocks[0].ops[0] else {
            return Err("entry");
        };
        *generated = Some(capture);
    }
    trial
        .runtime_helpers
        .retain(|d| d.helper != MirRuntimeHelper::SArgs);
    trial.routines.retain(|r| r.id != group.body);
    trial.machine_blocks.retain(|m| m.id != group.machine);
    Ok(trial)
}

pub(in crate::mir6502) fn current(
    p: &MirProgram,
    map: &MirPhysicalMemory,
    _config: &Mir6502Config,
) -> bool {
    proof::check(p, map, &Trace::disabled()).is_ok()
        && parameter_homes::verify_physical(p, map).is_ok()
}

pub(in crate::mir6502) fn replay(
    a: &MirProgram,
    b: &MirProgram,
    map: &MirPhysicalMemory,
    config: &Mir6502Config,
) -> bool {
    let t = Trace::disabled();
    group(a, &t)
        .and_then(|g| proposal(a, &g, map, config, &t))
        .as_ref()
        == Ok(b)
        && current(b, map, config)
}

fn attempt(
    input: &LateProgram,
    config: &Mir6502Config,
    t: &Trace,
    h: &Preservation,
) -> Decision<LateProgram> {
    let p = input.program();
    if !h.covers(p) {
        return Err("history");
    }
    let g = group(p, t)?;
    let view = input.view();
    let m = view.measure(t).ok_or("baseline")?;
    if m.block_ranges()
        .iter()
        .filter(|(id, _, _)| *id == g.body)
        .map(|(_, _, r)| r.len())
        .sum::<usize>()
        != BODY
    {
        return Err("body-length");
    }
    let map = m.protected_memory(&[p], t);
    let trial = input.proposal(proposal(p, &g, &map, config, t)?);
    let candidate = trial.view();
    candidate.verify().map_err(|_| "verification")?;
    t.count("sargs_trials", 1);
    let result = candidate.measure(t).ok_or("emission")?;
    let old = crate::codegen::load_file_len(m.bytes());
    let new = crate::codegen::load_file_len(result.bytes());
    t.event(
        "sargs-size",
        || serde_json::json!({"before":old,"after":new,"removed":g.body.0}),
    );
    if new >= old {
        return Err("linked-size");
    }
    let q = trial.program();
    let mut refs = h.references(p);
    refs.push(q);
    let map = result.protected_memory(&refs, t);
    h.validate(&map, None, config, input.origin(), t)
        .map_err(|_| "earlier-decision")?;
    if !replay(p, q, &map, config) {
        return Err("layout");
    }
    let a = RewriteInput::new(p);
    let b = RewriteInput::new(q);
    a.summaries()
        .clone()
        .without_retired_body(g.body)
        .contracts_preserved_by(q, b.summaries())
        .map_err(|change| change.fact)?;
    Ok(trial)
}

pub(in crate::mir6502) fn select(
    input: LateProgram,
    config: &Mir6502Config,
    trace: &Trace,
    h: &Preservation,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    trace.run("sargs", |t| {
        let result = attempt(&input, config, t, h);
        t.event("sargs-link", || {
            let helper = input
                .program()
                .runtime_helpers
                .iter()
                .find(|h| h.helper == MirRuntimeHelper::SArgs);
            serde_json::json!({
                "target": format!("{:?}", helper.map(|h| &h.target)),
                "outcome": result.as_ref().err().copied().unwrap_or("accepted"),
                "retained": result.is_err(),
            })
        });
        t.decision(
            "sargs",
            input.program().routines.iter().filter_map(|r| {
                matches!(r.blocks.first()?.ops.first()?, MirOp::SArgsCapture { .. }).then_some(r.id)
            }),
            |_| result.is_ok(),
        );
        Ok(result.unwrap_or(input))
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{SOURCE, program};
    use super::*;
    use crate::runtime::Runtime;

    const TWO: &str = "BYTE out=$900
PROC Receive(BYTE a CARD b BYTE c,d) out=a+d RETURN
PROC Second(BYTE a CARD b BYTE c,d,e) out=a+e RETURN
PROC Main() Receive(1,2,3,4) Second(1,2,3,4,5) RETURN";

    #[atari_test::case]
    fn sargs_bound_group_uses_only_the_selected_direct_owners() {
        let t = Trace::disabled();
        let config = Mir6502Config {
            enable_unrolled_sargs: false,
            ..Mir6502Config::optimized()
        };
        for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
            let input = LateProgram::new(program(TWO, runtime), 0x3000);
            let map = input
                .view()
                .measure(&t)
                .unwrap()
                .protected_memory(&[input.program()], &t);
            let mut p = input.program().clone();
            let g = group(&p, &t).unwrap();
            let ids: Vec<_> = g.owners.iter().map(|&i| p.routines[i].id).collect();
            assert_eq!(ids.len(), 2);
            for count in [2, 1] {
                if count == 1 {
                    p.routines[g.owners[1]].blocks[0].ops.insert(
                        1,
                        MirOp::Store {
                            dst: MirAddr::Direct(MirMem::Absolute(0x900)),
                            src: MirValue::Def(MirDef::Reg(MirReg::A)),
                            width: MirWidth::Byte,
                        },
                    );
                }
                let plan = cost::choose(&choices(&p, &g, &map, &config, true).unwrap()).unwrap();
                assert!(bind_plan(&p, &g, &plan[..1]).is_err());
                let q = bind_plan(&p, &g, &plan).unwrap();
                assert!(!q.routines.iter().any(|r| r.id == g.body));
                assert_eq!(direct_owners(&q).collect::<Vec<_>>(), ids[..count]);
                for (i, id) in ids.iter().enumerate() {
                    let r = q.routines.iter().find(|r| r.id == *id).unwrap();
                    let op = &r.blocks[0].ops[0];
                    let contract =
                        crate::mir6502::runtime_contracts::invocation(&q, r, op).unwrap();
                    assert_eq!(
                        plan[i].form,
                        if i < count { Form::Direct } else { Form::Loop }
                    );
                    for byte in 0xa0..=0xa2 {
                        let mem = MirMem::FixedZeroPage(MirFixedZpSlot(byte));
                        assert_eq!(contract.writes.contains(&mem), i >= count);
                        assert!(!contract.definitions.contains(&mem));
                    }
                }
            }
        }
    }

    fn test_case(source: &str, count: usize) {
        for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
            test_runtime(source, count, runtime);
        }
    }

    fn test_runtime(source: &str, count: usize, runtime: Runtime) {
        let input = LateProgram::new(program(source, runtime), 0x3000);
        let config = Mir6502Config {
            initial_error_handler_exits: true,
            enable_sargs_specialization: true,
            enable_direct_sargs: false,
            enable_unrolled_sargs: false,
            ..Mir6502Config::optimized()
        };
        let mut h = Preservation::new(true);
        h.begin(input.program());
        let t = Trace::disabled();
        if count == 5 {
            assert!(matches!(
                attempt(&input, &config, &t, &h),
                Err("size-bound")
            ));
            let before = input.program().clone();
            let kept = select(input, &config, &t, &h).unwrap();
            assert_eq!(kept.program(), &before);
            assert!(!kept.view().measured());
            return;
        }
        let trial = attempt(&input, &config, &t, &h).unwrap();
        let p = trial.program();
        assert!(!possible(p));
        assert_eq!(input.program().routines.len(), p.routines.len() + 1);
        assert_eq!(
            input.view().measure(&t).unwrap().bytes() - trial.view().measure(&t).unwrap().bytes(),
            BODY + 6 * count - 17 * count
        );
        let view = trial.view();
        let mut map = view.measure(&t).unwrap().protected_memory(&[p], &t);
        assert!(replay(input.program(), p, &map, &config));
        map.program_image = None;
        assert!(!replay(input.program(), p, &map, &config));
    }

    #[atari_test::case]
    fn sargs_one_and_two_entries_retire_only_the_generic_body() {
        test_case(SOURCE, 1);
        test_case(TWO, 2);
    }

    #[atari_test::case]
    fn sargs_four_loops_save_one_byte_and_five_keep_the_helper() {
        for count in [4, 5] {
            let mut source = String::from("BYTE out=$900\n");
            let mut main = String::from("PROC Main() ");
            for i in 0..count {
                source.push_str(&format!(
                    "PROC P{i}(BYTE a CARD b BYTE c,d) out=a+d RETURN\n"
                ));
                main.push_str(&format!("P{i}(1,2,3,4) "));
            }
            test_case(&format!("{source}{main}RETURN"), count);
        }
    }

    #[atari_test::case]
    fn sargs_untracked_history_and_missing_proof_preserve_the_input() {
        let t = Trace::disabled();
        for tracked in [false, true] {
            let observed = SOURCE.replace("BYTE out", "BYTE alias=$83\nBYTE out");
            let input = LateProgram::new(
                program(
                    if tracked { &observed } else { SOURCE },
                    Runtime::Standalone,
                ),
                0x3000,
            );
            let before = input.program().clone();
            let config = Mir6502Config {
                initial_error_handler_exits: !tracked,
                ..Mir6502Config::optimized()
            };
            let mut h = Preservation::new(tracked);
            h.begin(input.program());
            let trial = select(input, &config, &t, &h).unwrap();
            assert_eq!(trial.program(), &before);
            if !tracked {
                assert!(!trial.view().measured())
            }
        }
    }

    #[atari_test::case]
    fn sargs_an_interior_assembly_reference_pins_the_helper() {
        let t = Trace::disabled();
        let mut p = program(SOURCE, Runtime::Standalone);
        let g = group(&p, &t).unwrap();
        let mut machine = p
            .machine_blocks
            .iter()
            .find(|m| m.id == g.machine)
            .unwrap()
            .clone();
        machine.items = vec![MirMachineItem::Relocation {
            target: MirInlineAsmTarget::Routine(g.body),
            addend: 1,
            kind: crate::asm6502::InlineAsmRelocationKind::Absolute16,
            requires_zero_page: false,
            symbol_use: None,
            span: crate::source::Span::new(0, 0),
        }];
        machine.id = MirMachineBlockId(9876);
        let mut other = p.routines.iter().find(|r| r.id == g.body).unwrap().clone();
        other.id = RoutineId(9876);
        let MirOp::MachineBlock { id, .. } = &mut other.blocks[0].ops[0] else {
            unreachable!()
        };
        *id = machine.id;
        p.routines.push(other);
        p.machine_blocks.push(machine);
        assert!(matches!(group(&p, &t), Err("pinned-or-unbound")));
    }

    #[atari_test::case]
    fn sargs_a_staged_byte_read_blocks_only_direct_stores() {
        for observation in [false, true] {
            let source = if observation {
                SOURCE
                    .replace("BYTE out", "BYTE alias=$A1\nBYTE out")
                    .replace("out=a+d", "out=alias+d")
            } else {
                SOURCE.into()
            };
            let input = LateProgram::new(program(&source, Runtime::Standalone), 0x3000);
            let config = Mir6502Config {
                enable_direct_sargs: true,
                enable_unrolled_sargs: false,
                initial_error_handler_exits: true,
                ..Mir6502Config::optimized()
            };
            let mut h = Preservation::new(true);
            h.begin(input.program());
            let t = Trace::disabled();
            if !observation {
                let view = input.view();
                let map = view
                    .measure(&t)
                    .unwrap()
                    .protected_memory(&[input.program()], &t);
                assert_eq!(proof::direct(input.program(), &map, &t), Ok(()));
            }
            let trial = attempt(&input, &config, &t, &h).unwrap();
            let p = trial.program();
            let r = p.routines.iter().find(|r| r.name == "Receive").unwrap();
            let op = &r.blocks[0].ops[0];
            let MirOp::SArgsCapture {
                generated: Some(g), ..
            } = op
            else {
                unreachable!()
            };
            assert_eq!(
                g.form,
                if observation {
                    Form::Loop
                } else {
                    Form::Direct
                }
            );
            assert_eq!(
                sargs_capture(p, r, op).unwrap().scratch.len(),
                if observation { 3 } else { 0 }
            );
        }
    }

    #[atari_test::case]
    fn sargs_failed_preservation_keeps_the_measured_generic_image() {
        use crate::mir6502::{
            late_cleanup::preservation::Family,
            trace::{Mir6502Trace, TraceOptions},
        };
        let p = program(SOURCE, Runtime::Standalone);
        let mut h = Preservation::new(true);
        // A prior range-dependent decision cannot be replayed without
        // its ranges. This failure occurs after measuring the proposal.
        let mut before = p.clone();
        before.routines[0].name.push('_');
        h.select(Family::CheckedRanges, before, |_| Ok(p.clone()))
            .unwrap();
        let input = LateProgram::new(p.clone(), 0x3000);
        let session = Mir6502Trace::new(TraceOptions::default());
        let t = session.context();
        let bytes = input.view().measure(&t).unwrap().bytes();
        let result = select(input, &Mir6502Config::optimized(), &t, &h).unwrap();
        assert_eq!(result.program(), &p);
        assert!(result.view().measured());
        assert_eq!(result.view().measure(&t).unwrap().bytes(), bytes);
        assert_eq!(session.manifest()["work"]["sargs_trials"], 1);
        assert!(
            session
                .events()
                .iter()
                .any(|e| e.kind == "sargs-link" && e.data["outcome"] == "earlier-decision")
        );
    }

    #[atari_test::case]
    fn sargs_joint_selection_and_fallback_measure_one_plan_and_recheck_observers() {
        use crate::mir6502::trace::{Mir6502Trace, TraceOptions};
        let source = "BYTE out=$900
PROC Receive(BYTE a,b,c,d,e) out=a+e RETURN
BYTE FUNC Value() RETURN (out)
PROC Reader() out=Value()+1 RETURN
PROC Main() Receive(1,2,3,4,5) Reader() RETURN";
        for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
            for blocked in [false, true] {
                let p = if blocked {
                    let with_read = source
                        .replace("BYTE out", "BYTE alias=$A1\nBYTE out")
                        .replace("Reader() RETURN", "Reader() out=alias RETURN");
                    program(&with_read, runtime)
                } else {
                    program(source, runtime)
                };
                let observe = MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xa1))),
                    width: MirWidth::Byte,
                };
                let input = LateProgram::new(p, 0x3000);
                input.view().verify().unwrap();
                let mut h = Preservation::new(true);
                h.begin(input.program());
                let session = Mir6502Trace::new(TraceOptions::default());
                let t = session.context();
                let config = Mir6502Config {
                    initial_error_handler_exits: true,
                    ..Mir6502Config::optimized()
                };
                let selected = attempt(&input, &config, &t, &h).unwrap();
                let q = selected.program();
                let map = selected
                    .view()
                    .measure(&t)
                    .unwrap()
                    .protected_memory(&[input.program(), q], &t);
                assert_eq!(session.manifest()["work"]["sargs_trials"], 1);
                assert_eq!(
                    session
                        .events()
                        .iter()
                        .filter(|e| e.kind == "sargs-entry")
                        .count(),
                    1
                );
                assert_eq!(direct_owners(q).count(), usize::from(!blocked));
                assert!(session.events().iter().any(|e| e.kind == "sargs-direct"
                    && e.data["outcome"] == if blocked { "staged" } else { "joint" }));
                assert!(replay(input.program(), q, &map, &config));
                let untraced = Mir6502Config {
                    enable_direct_sargs: !blocked,
                    ..config.clone()
                };
                let control = attempt(&input, &untraced, &Trace::disabled(), &h).unwrap();
                assert_eq!(q, control.program());
                if !blocked {
                    let mut changed = q.clone();
                    changed
                        .routines
                        .iter_mut()
                        .find(|r| r.name == "Main")
                        .unwrap()
                        .blocks[0]
                        .ops
                        .push(observe);
                    assert!(!current(&changed, &map, &config));
                    let mut stale = q.clone();
                    let entry = direct_owners(q).next().unwrap();
                    let mut edge = q.clone();
                    let call = q.routines.iter().flat_map(|r| &r.blocks)
                        .flat_map(|b| &b.ops)
                        .find(|op| matches!(op, MirOp::Call { target: MirCallTarget::Routine(id), .. } if *id == entry))
                        .unwrap();
                    edge.routines
                        .iter_mut()
                        .find(|r| r.name == "Value")
                        .unwrap()
                        .blocks[0]
                        .ops
                        .push(call.clone());
                    assert!(!current(&edge, &map, &config));
                    let op = &mut stale
                        .routines
                        .iter_mut()
                        .find(|r| r.id == entry)
                        .unwrap()
                        .blocks[0]
                        .ops[0];
                    let MirOp::SArgsCapture {
                        generated: Some(g), ..
                    } = op
                    else {
                        unreachable!()
                    };
                    Arc::make_mut(g).owner = RoutineId(999);
                    assert!(!current(&stale, &map, &config));
                    let mut other = map.clone();
                    other.protect_execution_ranges(vec![(0xa0, 0xa3)]);
                    assert!(!replay(input.program(), q, &other, &config));
                }
            }
        }
    }
}
