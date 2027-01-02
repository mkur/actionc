//! Only a current decision on the initial standalone placement path can
//! participate. The ordinary validator remains the control on all retries.
use super::{
    Family, Mir6502Config, MirPhysicalMemory, MirProgram, Preservation, Trace, validation::Identity,
};
use crate::mir6502::{MirDiagnostic, pre_emission::LateProgram, selection::planning::Policy};

// A changed winner owns the protected map from its own measurement.
// Replacing that map is safe only while every winner remains provisional.
#[derive(Clone)]
pub(super) struct Deferred {
    pub(super) identity: Identity,
    pub(super) memory: Option<Box<MirPhysicalMemory>>,
}

#[derive(Clone, Copy)]
pub(super) enum Checks {
    All,
    Except(Identity),
    Only(Identity),
}

impl Preservation {
    pub(super) fn defer_for(&self, family: Family) -> Option<Identity> {
        use Family::*;
        match family {
            PointerBytePlusOne | PointerLoadSharing | ArgumentXForwarding | WordLoadSharing => {
                self.deferred.as_ref().map(|d| d.identity)
            }
            _ => None,
        }
    }

    pub(in crate::mir6502) fn pending_pointer(&self) -> bool {
        self.deferred.as_ref().is_some_and(|d| d.memory.is_some())
    }

    // Only the accepted cleanup has passed full validation on its own map.
    pub(in crate::mir6502) fn cleanup_accepted(&mut self, trace: &Trace) {
        if self.pending_pointer() {
            trace.count("pointer_cleanup_checks", 1);
        }
        self.deferred = None;
    }

    pub(in crate::mir6502) fn settle_pointer(
        &mut self,
        program: &MirProgram,
        config: &Mir6502Config,
        origin: u16,
        trace: &Trace,
    ) -> Result<(), Vec<MirDiagnostic>> {
        let Some(deferred) = self.deferred.take() else {
            return Ok(());
        };
        if self.pointer_decision(program, trace) != Some(deferred.identity) {
            return Err(Self::retry_pointer());
        }
        if let Some(memory) = deferred.memory {
            trace.count("pointer_retained_checks", 1);
            let result = self.check_scope(
                &memory,
                None,
                config,
                origin,
                trace,
                Checks::Only(deferred.identity),
            );
            trace.event(
                "pointer-retained-result",
                || serde_json::json!({"accepted":result.is_ok()}),
            );
            result.map_err(|_| Self::retry_pointer())?.publish(self);
        }
        Ok(())
    }

    // Consumed by with_pointer_trial. Only diagnostics from the ordered
    // path may leave this group.
    pub(in crate::mir6502) fn retry_pointer() -> Vec<MirDiagnostic> {
        vec![MirDiagnostic::routine(
            "pointer retention",
            "retry late edits in order",
        )]
    }

    pub(in crate::mir6502) fn with_pointer_trial(
        &mut self,
        input: LateProgram,
        trace: &Trace,
        run: impl Fn(LateProgram, &mut Self) -> Result<LateProgram, Vec<MirDiagnostic>>,
    ) -> Result<LateProgram, Vec<MirDiagnostic>> {
        let origin = input.origin();
        let Some(identity) = trace
            .try_pointer()
            .then(|| self.pointer_decision(input.program(), trace))
            .flatten()
        else {
            return run(input, self);
        };
        if !trace.begin_pointer_trial(input.program(), origin) {
            return run(input, self);
        }
        // The shared history already owns the entering MIR. Rebuild the
        // mutable input only on failure, without any speculative evidence.
        let mut branch = self.clone();
        branch.deferred = Some(Deferred {
            identity,
            memory: None,
        });
        let result = run(input, &mut branch);
        if let Ok(program) = result
            && branch.deferred.is_none()
            && !branch.untracked
            && option_env!("ACTIONC_LATE_POINTER") != Some("retry")
        {
            trace.finish_pointer_trial(true);
            *self = branch;
            return Ok(program);
        }
        trace.finish_pointer_trial(false);
        drop(branch);
        let entering = self.selected().unwrap().clone();
        run(LateProgram::new(entering, origin), self)
    }

    #[cfg(test)]
    pub(in crate::mir6502) fn compare_pointer_layouts(
        &self,
        selected: &MirProgram,
        alias: &MirPhysicalMemory,
        safe: &MirPhysicalMemory,
        config: &Mir6502Config,
        trace: &Trace,
    ) {
        let identity = self.pointer_decision(selected, trace).unwrap();
        // An intermediate placement overlaps the screen. The immediate
        // selector declines that edit. A provisional group may continue
        // only if its final layout removes the overlap.
        assert_eq!(
            self.validate(alias, None, config, 0x3000, trace),
            Err(Family::PointerRetention)
        );
        self.validate(safe, None, config, 0x3000, trace).unwrap();
        for (last, valid) in [(alias, false), (safe, true)] {
            let mut group = self.clone();
            for map in [alias, last] {
                group
                    .check_scope(map, None, config, 0x3000, trace, Checks::Except(identity))
                    .unwrap()
                    .publish(&mut group);
                group.deferred = Some(Deferred {
                    identity,
                    memory: Some(Box::new(map.clone())),
                });
            }
            assert_eq!(
                group
                    .settle_pointer(selected, config, 0x3000, trace)
                    .is_ok(),
                valid
            );
        }
    }

    fn pointer_decision(&self, input: &MirProgram, trace: &Trace) -> Option<Identity> {
        if !trace.initial_zp
            || trace.policy != Policy::Estimated
            || trace.retrying()
            || trace.replaying_late()
            || !self.history.as_ref()?.owns(trace)
            || !self.covers(input)
        {
            return None;
        }
        self.decisions
            .iter()
            .find(|d| d.family == Family::PointerRetention)?
            .identity
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{
        late_cleanup::preservation::standalone::baseline, selection::transaction::Transaction,
    };

    #[atari_test::case]
    fn standalone_validation_pointer_trial_requires_a_current_choice() {
        let mut trace = Trace::disabled();
        trace.planned = true;
        trace.policy = Policy::Estimated;
        trace.initial_zp = true;
        trace.transaction = Some(Default::default());
        let mut h = Preservation::new(true);
        let input = baseline();
        h.start_history(&trace);
        h.begin(&input);
        assert!(h.pointer_decision(&input, &trace).is_none());
        let selected = h
            .select(Family::PointerRetention, input.clone(), |mut p| {
                p.routines[0].name.push('X');
                Ok(p)
            })
            .unwrap();
        assert!(h.pointer_decision(&selected, &trace).is_some());
        assert!(h.pointer_decision(&input, &trace).is_none());
        trace.initial_zp = false;
        assert!(h.pointer_decision(&selected, &trace).is_none());
        trace.initial_zp = true;
        let mut other = trace.clone();
        other.transaction = Some(std::rc::Rc::new(Transaction::default()));
        assert!(h.pointer_decision(&selected, &other).is_none());
        h.select(Family::WordLoadSharing, input, |_| Ok(selected.clone()))
            .unwrap();
        assert!(h.pointer_decision(&selected, &trace).is_none());
    }
}
