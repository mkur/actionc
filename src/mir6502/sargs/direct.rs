//! A physical entry fact describes a routine's incoming bytes. It cannot
//! rule out observing a changed capture executed inside that routine.
use super::*;
use crate::mir6502::analysis::sites::MirSite;
use crate::mir6502::runtime_contracts::observations;
use std::collections::BTreeSet;
mod reads;

const LANES: [u16; 3] = [0xa0, 0xa1, 0xa2];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Read {
    owner: RoutineId,
    // A missing site denotes a promised result on normal return.
    site: Option<MirSite>,
    byte: u8,
}

#[derive(Debug)]
pub(super) struct Refusal {
    reason: &'static str,
    read: Option<Read>,
}

impl From<&'static str> for Refusal {
    fn from(reason: &'static str) -> Self {
        Self { reason, read: None }
    }
}

impl Read {
    fn refuse(self, reason: &'static str) -> Refusal {
        Refusal {
            reason,
            read: Some(self),
        }
    }
}

fn affected_from(
    mut pending: Vec<RoutineId>,
    p: &MirProgram,
    providers: &BTreeSet<RoutineId>,
) -> Result<BTreeSet<RoutineId>, &'static str> {
    let callers = observations::native_callers(p, providers).ok_or("alternate-entry")?;
    for r in &p.routines {
        if providers.contains(&r.id) {
            continue;
        }
        if !matches!(r.abi, MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry) {
            return Err("observable-entry");
        }
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            match op {
                MirOp::Call {
                    target: MirCallTarget::Routine(id),
                    abi,
                    ..
                } if abi.library.is_none() && !providers.contains(id) => {}
                MirOp::Call {
                    target: MirCallTarget::AtariFpp(_),
                    ..
                } if MirAtariFppService::from_canonical_call(op).is_some() => {}
                MirOp::Call { .. }
                    if crate::mir6502::runtime_contracts::library_invocation(p, op).is_some() => {}
                // A compiler fence emits no call. Its volatile accesses are
                // separate MIR operations and still participate in the read proof.
                MirOp::Call { .. } | MirOp::MachineBlock { .. } => {
                    return Err("unknown-edge");
                }
                _ => {}
            }
        }
    }
    let mut affected = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if affected.insert(id)
            && let Some(users) = callers.get(&id)
        {
            pending.extend(users);
        }
    }
    Ok(affected)
}

#[cfg(test)]
fn affected(
    p: &MirProgram,
    providers: &BTreeSet<RoutineId>,
) -> Result<BTreeSet<RoutineId>, &'static str> {
    affected_from(direct_owners(p).collect(), p, providers)
}

/// All proof dependencies are borrowed from this candidate and rebuilt for
/// each replay. Entry composition already checks incoming call lanes before
/// applying a callee's guaranteed definitions.
pub(super) fn prove(
    rows: &crate::mir6502::late_cleanup::row_reads::RowReads<'_>,
) -> Result<(), Refusal> {
    prove_removed(rows, &LANES, direct_owners(rows.program).collect())
}

/// Check the full candidate after removing captures. Each owner and its
/// returning callers must remain independent of the affected bytes.
fn prove_removed(
    rows: &crate::mir6502::late_cleanup::row_reads::RowReads<'_>,
    lanes: &[u16],
    owners: Vec<RoutineId>,
) -> Result<(), Refusal> {
    use crate::mir6502::analysis::known_callees::MirAcyclicEntryAnalysis;
    let p = rows.program;
    let providers = rows.checked_bodies(lanes)?;
    let callers = affected_from(owners, p, &providers)?;
    let mut entries = MirAcyclicEntryAnalysis::new(p);
    for read in reads::collect(rows, &providers, lanes)? {
        if callers.contains(&read.owner) {
            return Err(read.refuse("caller-read"));
        }
        let fact = entries
            .analyze(read.owner)
            .ok_or_else(|| read.refuse("missing-entry"))?;
        if fact.observed_zp().any(|a| a == read.byte) {
            return Err(read.refuse("incoming-read"));
        }
        if read.site.is_none() && !fact.defined_results.contains(&read.byte) {
            return Err(read.refuse("missing-result"));
        }
    }
    Ok(())
}

/// A refusal of the shared test only selects which proof to try. The
/// narrower proof inventories every observer again on the bound candidate.
pub(super) fn validate(
    rows: &crate::mir6502::late_cleanup::row_reads::RowReads<'_>,
    trace: &Trace,
) -> Result<(), &'static str> {
    let reason = match rows.prove_lanes(&LANES) {
        Ok(()) => {
            trace.event("sargs-direct", || serde_json::json!({"outcome":"fast"}));
            return Ok(());
        }
        Err(reason) => reason,
    };
    let result = match reason {
        "entry-or-return" | "physical-alias" => prove(rows),
        _ => Err(Refusal::from(reason)),
    };
    trace.event("sargs-direct", || match &result {
        Ok(()) => serde_json::json!({"outcome":"joint","initial":reason}),
        Err(e) => serde_json::json!({
            "outcome":"staged", "initial":reason, "refused":e.reason,
            "owner":e.read.map(|r| r.owner.0), "byte":e.read.map(|r| r.byte),
            "site":e.read.map(|r| r.site.map_or_else(||"return".into(), |site|format!("{site:?}"))),
        }),
    });
    result.map_err(|e| e.reason)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(in crate::mir6502) fn unobserved_capture(
    rows: &crate::mir6502::late_cleanup::row_reads::RowReads<'_>,
    byte: u8,
    owners: Vec<RoutineId>,
) -> Result<(), &'static str> {
    prove_removed(rows, &[u16::from(byte)], owners).map_err(|error| error.reason)
}

#[cfg(test)]
pub(in crate::mir6502) fn private_capture(
    rows: &crate::mir6502::late_cleanup::row_reads::RowReads<'_>,
    byte: u8,
) -> bool {
    reads::private_homes(rows.program, rows.memory, &[u16::from(byte)]).is_ok()
}
