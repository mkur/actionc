//! One decision for all entries. A surviving generic user or ROM provider
//! earns no body credit, so even the smallest replacement cannot pay for itself.
use super::*;
use crate::{
    mir6502::{
        LateProgram, Mir6502Config, MirDiagnostic, RewriteInput,
        analysis::record_bases::MirPhysicalMemory,
        late_cleanup::preservation::Preservation,
        parameter_homes,
        runtime_contracts::observations::{Consumer, Observations},
    },
    runtime::Runtime,
};
type Decision<T> = Result<T, &'static str>;

const BODY: usize = 64;
const TAIL: usize = 12;
const DESCRIPTOR: usize = 3;
const TRANSFER: usize = 3;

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

fn group(p: &MirProgram, trace: &Trace) -> Decision<Group> {
    let obs = Observations::collect(p, Consumer::CaptureOnly, trace);
    let body = obs.capture_body.ok_or("pinned-or-unbound")?;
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
    let mut owners = vec![];
    for (index, r) in p.routines.iter().enumerate() {
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            match op {
                MirOp::MachineBlock { id, .. } if id == machine && r.id != body => {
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
    // Include a JMP on every copy except the last one.
    if 17 * owners.len() + TAIL + TRANSFER * (owners.len() - 1) >= BODY + DESCRIPTOR * owners.len()
    {
        return Err("size-bound");
    }
    Ok(Group {
        body,
        machine: *machine,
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
    proof::check(p, map, config, Runtime::Standalone, trace)?;
    let mut trial = p.clone();
    for &i in &group.owners {
        let r = &p.routines[i];
        let n = usize::from(r.frame.abi_parameter_bytes().ok_or("extent")?);
        // Best generic vs worst new, including both JSRs, taken branches
        // crossing a page and the optional JMP to the common tail.
        let old = 85 + 15 * n;
        let new = 32 + 14 * n + (n - 1) + 1 + 3;
        if new >= old {
            return Err("cycles");
        }
        let form = Form::Loop;
        let capture = bind(p, r, form).ok_or("binding")?;
        let MirOp::SArgsCapture { generated, .. } = &mut trial.routines[i].blocks[0].ops[0] else {
            return Err("entry");
        };
        *generated = Some(capture);
        trace.event("sargs-entry",||serde_json::json!({"owner":r.id.0,"form":form.name(),"old_min":old,"new_max":new,"copy_bytes":17}));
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
    config: &Mir6502Config,
) -> bool {
    proof::check(p, map, config, Runtime::Standalone, &Trace::disabled()).is_ok()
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
    trace.run("sargs",|t|{
        let result=attempt(&input,config,t,h);
        t.event("sargs-link",||serde_json::json!({"outcome":result.as_ref().err().copied().unwrap_or("accepted"),"retained":result.is_err()}));
        t.decision("sargs",input.program().routines.iter().filter_map(|r| matches!(r.blocks.first()?.ops.first()?,MirOp::SArgsCapture{..}).then_some(r.id)),|_|result.is_ok());
        Ok(result.unwrap_or(input))
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{SOURCE, program};
    use super::*;

    fn test_case(source: &str, count: usize) {
        let input = LateProgram::new(program(source, Runtime::Standalone), 0x3000);
        let config = Mir6502Config {
            initial_error_handler_exits: true,
            enable_sargs_specialization: true,
            ..Mir6502Config::optimized()
        };
        let mut h = Preservation::new(true);
        h.begin(input.program());
        let t = Trace::disabled();
        let trial = attempt(&input, &config, &t, &h).unwrap();
        let p = trial.program();
        assert!(!possible(p));
        assert_eq!(input.program().routines.len(), p.routines.len() + 1);
        assert_eq!(
            input.view().measure(&t).unwrap().bytes() - trial.view().measure(&t).unwrap().bytes(),
            55 - 17 * count
        );
        let view = trial.view();
        let mut map = view.measure(&t).unwrap().protected_memory(&[p], &t);
        assert!(replay(input.program(), p, &map, &config));
        map.program_image = Some(0x3000..0x8002);
        assert!(!replay(input.program(), p, &map, &config));
    }

    #[test]
    fn sargs_one_and_two_entries_retire_only_the_generic_body() {
        test_case(SOURCE, 1);
        test_case(
            "BYTE out=$900
PROC Receive(BYTE a CARD b BYTE c,d) out=a+d RETURN
PROC Second(BYTE a CARD b BYTE c,d,e) out=a+e RETURN
PROC Main() Receive(1,2,3,4) Second(1,2,3,4,5) RETURN",
            2,
        );
    }

    #[test]
    fn sargs_untracked_history_and_missing_proof_preserve_the_input() {
        let t = Trace::disabled();
        for tracked in [false, true] {
            let input = LateProgram::new(program(SOURCE, Runtime::Standalone), 0x3000);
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

    #[test]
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
        let mut reference = machine
            .items
            .iter()
            .find(|item| matches!(item, MirMachineItem::Relocation { .. }))
            .unwrap()
            .clone();
        let MirMachineItem::Relocation { target, addend, .. } = &mut reference else {
            unreachable!()
        };
        *target = MirInlineAsmTarget::Routine(g.body);
        *addend = 1;
        machine.items = vec![reference];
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
}
