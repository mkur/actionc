//! Choose private storage from the retained input and its resolved core.
//! No ordinary executable, address map or recorded choice is an input.
use super::*;
use crate::mir6502::{Mir6502Config, preparation::Checkpoint, trace::Trace};

pub(in crate::mir6502) fn discover(
    cp: &Checkpoint, cfg: &Mir6502Config, origin: u16, trace: &Trace,
) -> Result<Option<MirProgram>, &'static str> {
    let input = &cp.input.program;
    let core = &cp.input.config;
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
    if trace.initial_zp {
        let pool = cp.input.pool.as_deref().ok_or("missing retained reservations")?;
        let tx = trace.transaction.as_ref().ok_or("missing transaction")?;
        if !matches!(tx.plans.borrow().as_slice(), [p] if p.input() == (cp.resolved(), origin)) {
            return Err("stale placement input");
        }
        if pool.missing.is_some() {
            return Err("unresolved program observation");
        }
    }
    Ok(inventory::joint_candidate(
        input,
        cp.resolved(),
        None,
        cfg,
        core,
        &Default::default(),
        origin,
        trace,
        cp.input.pool.as_deref(),
    ))
}
