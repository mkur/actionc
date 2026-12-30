//! Only a current decision on the initial standalone placement path can
//! participate. The ordinary validator remains the control on all retries.
use super::{Family, MirProgram, Preservation, Trace, validation::Identity};
use crate::mir6502::selection::planning::Policy;

use crate::mir6502::{MirDiagnostic, pre_emission::LateProgram};

impl Preservation {
    pub(in crate::mir6502) fn with_pointer_trial(
        &mut self,
        input: LateProgram,
        trace: &Trace,
        run: impl Fn(LateProgram, &mut Self) -> Result<MirProgram, Vec<MirDiagnostic>>,
    ) -> Result<MirProgram, Vec<MirDiagnostic>> {
        let origin = input.origin();
        if !trace.try_pointer()
            || self.pointer_decision(input.program(), trace).is_none()
            || !trace.begin_pointer_trial(input.program(), origin)
        {
            return run(input, self);
        }
        // The shared history already owns the entering MIR. Rebuild the
        // mutable input only on failure, without any speculative evidence.
        let mut branch = self.clone();
        let result = run(input, &mut branch);
        if let Ok(program) = result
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

    #[test]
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
