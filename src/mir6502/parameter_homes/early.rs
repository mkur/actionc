//! Private standalone observations. A selected core has no ordinary map.
//! Compare it with the same late program both before and after supplying
//! the map to separate rewrite dependencies from layout dependencies.
use super::*;
use crate::mir6502::{Mir6502Config, trace::Trace};
use std::collections::BTreeMap;

fn observer() -> Trace {
    let mut trace = Trace::disabled();
    trace.planned = true;
    trace.policy = super::super::selection::planning::Policy::Estimated;
    trace
}

pub(in crate::mir6502) fn dependencies(
    ordinary: &SelectedPlacement,
    resolved: &MirProgram,
    cfg: &Mir6502Config,
    origin: u16,
) -> serde_json::Value {
    let input = &ordinary.input;
    let late = &ordinary.executable.program;
    let map = &ordinary.executable.memory;
    let trace = observer();
    let shares = fixed_sharing::Candidates::default();
    let inventory =
        |p, m| inventory::Requests::collect_from(input, p, m, cfg, &shares, origin, &trace, None);
    let initial = inventory(resolved, None);
    let finished = inventory(late, None);
    let mapped = inventory(late, Some(map));
    let changes = |old: &inventory::Requests, new: &inventory::Requests| {
        let changed: Vec<_> = input
            .routines
            .iter()
            .filter(|r| {
                old.frames.get(&r.id) != new.frames.get(&r.id)
                    || old.cross.contains(&r.id) != new.cross.contains(&r.id)
            })
            .map(|r| r.id.0)
            .collect();
        changed
    };
    let facts = |program: &MirProgram, memory| {
        let missing: Vec<_> = indirect_subtraction::unproven(program, memory)
            .iter()
            .map(|r| r.0)
            .collect();
        let observations = physical::numeric_observations(program, memory)
            .ok()
            .map(|ranges| ranges.len());
        serde_json::json!({
            "pending_indirect":missing, "numeric_ranges":observations,
            "restored_writes":cross_call::resumed_captures(program).values().map(BTreeSet::len).sum::<usize>(),
            "spills":spills::discover_at(program,cfg.enable_multiple_leaf_call_homes,origin).len(),
            "pressure":pressure::estimate(program)
        })
    };
    let helpers = |r: &MirRoutine| {
        r.blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter_map(|op| match op {
                MirOp::RuntimeHelper { helper, .. } => Some(*helper),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let captures = |r: &MirRoutine| {
        r.blocks
            .first()
            .into_iter()
            .flat_map(|b| &b.ops)
            .filter_map(|op| match op {
                MirOp::Store {
                    dst: MirAddr::Direct(MirMem::Param { id, offset }),
                    ..
                } => Some((*id, *offset)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let by_id: BTreeMap<_, _> = late.routines.iter().map(|r| (r.id, r)).collect();
    let mut changed = [0usize; 5];
    for r in &resolved.routines {
        let other = by_id[&r.id];
        for (total, different) in changed.iter_mut().zip([
            r != other,
            helpers(r) != helpers(other),
            captures(r) != captures(other),
            r.frame.spills != other.frame.spills,
            r.frame.zero_page_allocations != other.frame.zero_page_allocations,
        ]) {
            *total += usize::from(different);
        }
    }
    serde_json::json!({
        "core":facts(resolved,None),"late":facts(late,None),"mapped":facts(late,Some(map)),
        "changed":changed,"rewritten_requests":changes(&initial,&finished),
        "mapped_requests":changes(&finished,&mapped),"fixed_sharing":cfg.enable_fixed_local_parameter_sharing,
    })
}

#[test]
fn standalone_early_placement_removed_capture_remains_a_write() {
    let n = crate::mir6502::selection::transaction_tests::source(
        "BYTE out=$600 PROC Take(BYTE x) out=x RETURN PROC Main() Take(2) RETURN",
    );
    let mut p = crate::mir6502::lower_program(&n).unwrap();
    let r = p
        .routines
        .iter_mut()
        .find(|r| !r.frame.params.is_empty())
        .unwrap();
    let id = r.id;
    let MirStorageBase::Param(param) = r.frame.params[0].base else {
        panic!()
    };
    install_bindings(
        r,
        vec![MirParamBinding {
            param,
            home: MirParamHome::ZeroPage(MirFixedZpSlot(0xe4)),
        }],
    );
    let stores = crate::mir6502::abi::direct_param_capture(r);
    assert!(!stores.is_empty());
    assert_eq!(
        cross_call::resumed_captures(&p)[&id],
        BTreeSet::from([0xe4])
    );
    let r = p.routines.iter_mut().find(|r| r.id == id).unwrap();
    r.blocks[0].ops.splice(0..0, stores);
    assert!(cross_call::resumed_captures(&p).is_empty());
}

#[test]
fn standalone_early_placement_missing_observer_is_unknown() {
    let n = crate::mir6502::selection::transaction_tests::source(
        "PROC Probe=*()\nASM\n lda $0680\n rts\nENDASM\nPROC Main() Probe() RETURN",
    );
    let mut p = crate::mir6502::lower_program(&n).unwrap();
    assert!(physical::numeric_observations(&p, None).is_ok());
    p.machine_blocks.clear();
    assert!(physical::numeric_observations(&p, None).is_err());
}

// Only the current checkpoint is available here. Never infer a final map
// from provisional addresses. Any observation still needs both validations.
pub(in crate::mir6502) fn predict(
    cp: &super::super::preparation::Checkpoint,
    cfg: &Mir6502Config,
    origin: u16,
) -> Result<Option<MirProgram>, &'static str> {
    let input = &cp.input.program;
    let core = &cp.input.config;
    let trace = observer();
    let _scope = super::super::analysis::known_callees::census::observe(&trace);
    if !cfg.enable_peepholes
        || !cfg.enable_parameter_home_selection
        || !cfg.enable_cross_call_home_selection
        || !core.acyclic_call_homes_enabled()
        || !core.enable_zp_home_lifetimes
    {
        return Ok(None);
    }
    if !super::super::analysis::storage_ownership::local_aliases_bounded(input)
        || cfg.enable_fixed_local_parameter_sharing
        || abi_only::propose(input, origin).is_some()
    {
        return Err("unsupported joint inventory");
    }
    Ok(inventory::joint_candidate(
        input,
        cp.resolved(),
        None,
        cfg,
        core,
        &Default::default(),
        origin,
        &trace,
        cp.input.pool.as_deref(),
    ))
}

pub(in crate::mir6502) fn explain(
    cp: &super::super::preparation::Checkpoint,
    cfg: &Mir6502Config,
    origin: u16,
    ordinary: &SelectedPlacement,
    predicted: &MirProgram,
    expected: &MirProgram,
    bound: &Executable,
) -> serde_json::Value {
    let input = &cp.input.program;
    let program = &ordinary.executable.program;
    let trace = observer();
    let unmapped = inventory::joint_candidate(
        input,
        program,
        None,
        cfg,
        &cp.input.config,
        &Default::default(),
        origin,
        &trace,
        cp.input.pool.as_deref(),
    );
    let differing: Vec<_> = predicted
        .routines
        .iter()
        .zip(&expected.routines)
        .filter_map(|(a, b)| (a != b).then_some(a.id.0))
        .collect();
    let scores = |source: &MirProgram, candidate: &MirProgram| {
        candidate
            .routines
            .iter()
            .filter_map(|r| {
                let old = source.routines.iter().find(|x| x.id == r.id)?;
                if !differing.contains(&r.id.0) {
                    return None;
                }
                let score = price::estimate(input, old, r, None);
                Some((
                    r.id.0,
                    inventory::benefit(input, old, r, None),
                    score.bytes,
                    score.cycles,
                    score.unknown,
                ))
            })
            .collect::<Vec<_>>()
    };
    serde_json::json!({"old":physical::obligations(ordinary,expected,bound),"different":differing,"late_without_map_matches":unmapped.as_ref()==Some(expected),
        "core_predicted":scores(cp.resolved(),predicted),"core_winner":scores(cp.resolved(),expected),
        "late_predicted":scores(program,predicted),"late_winner":scores(program,expected),
        "entering":physical::check_entering_homes(ordinary,predicted).is_ok()})
}
