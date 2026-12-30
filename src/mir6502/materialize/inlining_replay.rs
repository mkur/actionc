//! Keep the original call image, including its original frame and helpers.
//! Recheck paths against the staged link before permitting a new assignment.
use super::*;
use super::super::inlining_cost::{Evidence, inspect};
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

impl Proof {
    #[cfg(test)]
    pub(in crate::mir6502) fn invalidate_abi(&mut self) {
        self.callee.abi = MirRoutineAbi::ExternalInterface;
    }

    fn check(
        &self,
        p: &MirProgram,
        after: &Image,
        price: bool,
        t: &Trace,
    ) -> Result<Evidence, &'static str> {
        let id = self.caller.id;
        let replacement = p
            .routines
            .iter()
            .find(|r| r.id == id)
            .ok_or("missing-caller")?;
        if !p
            .routines
            .iter()
            .any(|r| r.id == self.callee.id && r.abi == self.callee.abi)
            || replacement.abi != self.replacement.abi
        {
            return Err("abi");
        }
        if replacement
            .blocks
            .iter()
            .map(|b| b.id)
            .ne(self.replacement.blocks.iter().map(|b| b.id))
        {
            return Err("blocks");
        }
        if after
            .routine_bytes(id)
            .saturating_sub(self.before.routine_bytes(id))
            > self.charge
        {
            return Err("growth");
        }
        // Keep the original call's independently legal bindings. Its storage
        // may no longer be legal on the graph after removing this edge.
        inspect(
            &self.before,
            after,
            &self.caller,
            replacement,
            self.callee.id,
            &self.origins,
            &self.sites,
            self.direct,
            price.then_some(self.goal == OptimizationGoal::Balanced),
            t,
        )
        .ok_or("unverified-path")
    }
}

pub(in crate::mir6502) fn validate(p: &MirProgram, origin: u16, t: &Trace) -> bool {
    validate_with(p, origin, t, !t.independent_placement())
}

pub(in crate::mir6502) fn validate_with(
    p: &MirProgram,
    origin: u16,
    t: &Trace,
    price: bool,
) -> bool {
    let Some(tx) = &t.transaction else {
        return true;
    };
    let proofs = tx.inline.borrow();
    if proofs.is_empty() {
        return true;
    }
    if !tx
        .plans
        .borrow()
        .iter()
        .any(|plan| plan.input() == (p, origin))
    {
        t.count("inline_stale_binding", 1);
        return false;
    }
    let Some(after) = Image::build_traced(p, origin, t) else {
        return false;
    };
    proofs.iter().all(|proof| {
        t.count("procedure_inline_replays", 1);
        let checked = proof.check(p, &after, price, t);
        let timing = match checked {
            Ok(Evidence::Priced(cost)) => Some(cost),
            _ => None,
        };
        let result = checked.and_then(|e| match e {
            Evidence::Corresponding => Ok(()),
            Evidence::Priced(cost) => {
                proof
                    .change
                    .decide(proof.goal, cost, matches!(cost, Timing::Faster(_)), true)
            }
        });
        t.event("procedure-inline-replay", || {
            serde_json::json!({
                "caller": proof.caller.id.0, "accepted":result.is_ok(),
                "timing":format!("{timing:?}"), "failure":result.err(),
            })
        });
        result.is_ok()
    })
}
