//! Proposed records are local to one ordered walk. A failure drops the
//! entire set. A read-only caller never publishes a replacement.
use super::{
    Family, Preservation, SelectedDecision, Trace, materialize,
    validation::{Identity, Validation},
};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Probe {
    Fresh,
    Unqualified,
    Incomplete,
    Cold,
    Shadow,
    Hit,
}

/// Layout-independent by construction. The frozen subset and both complete
/// programs are the only semantic inputs to this validator.
pub(super) fn pointer_replay(d: &SelectedDecision, trace: &Trace) -> bool {
    materialize::pointer_byte_plus_one::replay_selected(&d.before, &d.selected, &d.routines, trace)
}

impl Preservation {
    pub(super) fn probe(&self, d: &SelectedDecision, t: &Trace) -> Probe {
        use super::validation::Mode;
        let Some(h) = &self.history else {
            return Probe::Fresh;
        };
        if h.request.mode == Mode::Fresh {
            return Probe::Fresh;
        }
        if self.untracked || !h.owns(t) || d.identity.is_none() {
            return Probe::Incomplete;
        }
        match d.family {
            Family::PointerBytePlusOne => (),
            Family::RecordBases
            | Family::RegisterCopies
            | Family::PointerRetention
            | Family::PointerPromotion
            | Family::ArgumentStaging
            | Family::PointerLoadSharing
            | Family::ArgumentXForwarding
            | Family::WordLoadSharing
            | Family::ConstantSelection
            | Family::RowAddress
            | Family::SArgs
            | Family::CheckedRanges => return Probe::Unqualified,
        }
        let Some(record) = &d.record else {
            return Probe::Cold;
        };
        if !Arc::ptr_eq(&record.owner, &h.request) || Some(record.identity) != d.identity {
            return Probe::Incomplete;
        }
        match h.request.mode {
            Mode::Shadow => Probe::Shadow,
            Mode::Reuse => Probe::Hit,
            Mode::Fresh => unreachable!(),
        }
    }
}

#[derive(Clone)]
pub(super) struct Record {
    pub owner: Arc<Validation>,
    pub identity: Identity,
}

#[derive(Default)]
pub(super) struct Updates(pub Vec<(usize, Record)>);

impl Updates {
    pub fn publish(self, target: &mut Preservation) {
        let Some(h) = &target.history else { return };
        if target.untracked {
            return;
        }
        for (position, record) in self.0 {
            if let Some(d) = target.decisions.get_mut(position)
                && Arc::ptr_eq(&record.owner, &h.request)
                && d.identity == Some(record.identity)
            {
                d.record = Some(record);
            }
        }
    }
}
