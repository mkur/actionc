//! Keep the original call image, including its original frame and helpers.
//! Recheck paths against the staged link before permitting a new assignment.
use super::*;
use crate::mir6502::trace::Trace;

pub(in crate::mir6502) struct Proof {
    pub(super) before: Image,
    pub(super) caller: MirRoutine,
    pub(super) replacement: MirRoutine,
    pub(super) callee: MirRoutine,
    pub(super) origins: BTreeMap<MirBlockId, MirBlockId>,
    pub(super) sites: BTreeMap<MirBlockId, usize>,
    pub(super) direct: bool,
    pub(super) goal: OptimizationGoal,
    pub(super) charge: usize,
    pub(super) change: Change,
}

pub(in crate::mir6502) fn validate(p: &MirProgram, origin: u16, t: &Trace) -> bool {
    let Some(tx) = &t.transaction else {
        return true;
    };
    let proofs = tx.inline.borrow();
    if proofs.is_empty() {
        return true;
    }
    // No implicit solve if this is not the already staged placement.
    if !tx
        .plans
        .borrow()
        .iter()
        .any(|plan| plan.input() == (p, origin))
    {
        return false;
    }
    let Some(after) = Image::build_traced(p, origin, t) else {
        return false;
    };
    proofs.iter().all(|proof| {
        t.count("procedure_inline_replays", 1);
        let id = proof.caller.id;
        // The original call keeps its original, independently legal bindings.
        // Price every path through the new caller under its actual assignment.
        let Some(replacement) = p.routines.iter().find(|r| r.id == id) else {
            return false;
        };
        if !p
            .routines
            .iter()
            .any(|r| r.id == proof.callee.id && r.abi == proof.callee.abi)
            || replacement.abi != proof.replacement.abi
            || replacement.blocks.iter().map(|b| b.id).ne(proof
                .replacement
                .blocks
                .iter()
                .map(|b| b.id))
            || after
                .routine_bytes(id)
                .saturating_sub(proof.before.routine_bytes(id))
                > proof.charge
        {
            return false;
        }
        let timing = saving(
            &proof.before,
            &after,
            &proof.caller,
            replacement,
            proof.callee.id,
            &proof.origins,
            &proof.sites,
            proof.direct,
            proof.goal == OptimizationGoal::Balanced,
            t,
        );
        // Never subsidize a path with the unrelated storage saving.
        let valid = timing.is_some_and(|cost| {
            proof
                .change
                .decide(proof.goal, cost, matches!(cost, Timing::Faster(_)), true)
                .is_ok()
        });
        t.event(
            "procedure-inline-replay",
            || serde_json::json!({"caller":id.0,"accepted":valid,"timing":format!("{timing:?}")}),
        );
        valid
    })
}
