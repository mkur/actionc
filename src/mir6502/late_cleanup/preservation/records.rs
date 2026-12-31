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
    Changed,
    Shadow,
    Hit,
}

/// Layout-independent by construction. The frozen subset and both complete
/// programs are the only semantic inputs to this validator.
pub(super) fn pointer_replay(d: &SelectedDecision, trace: &Trace) -> bool {
    materialize::pointer_byte_plus_one::replay_selected(&d.before, &d.selected, &d.routines, trace)
}

impl Preservation {
    #[cfg(test)]
    pub(super) fn probe(&self, d: &SelectedDecision, t: &Trace) -> Probe {
        self.lookup(d, t, &mut Context::new(&Default::default(), 0))
    }
    pub(super) fn lookup(&self, d: &SelectedDecision, t: &Trace, ctx: &mut Context<'_>) -> Probe {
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
            Family::RegisterCopies if h.request.exact || h.request.reads => (),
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
        match (&record.evidence, d.family) {
            (Evidence::Pointer, Family::PointerBytePlusOne) => (),
            (Evidence::Reads { inputs, origin }, Family::RegisterCopies) => {
                if *origin != ctx.origin || !inputs.matches(ctx.current) {
                    return Probe::Changed;
                }
            }
            (Evidence::Physical { map, origin }, Family::RegisterCopies) => {
                if *origin != ctx.origin || !ctx.same(map) {
                    return Probe::Changed;
                }
            }
            _ => return Probe::Incomplete,
        }
        match h.request.mode {
            Mode::Shadow => Probe::Shadow,
            Mode::Reuse => Probe::Hit,
            Mode::Fresh => unreachable!(),
        }
    }
}

use super::MirPhysicalMemory;

#[derive(Clone)]
pub(super) enum Evidence {
    Pointer,
    Reads {
        origin: u16,
        inputs: Arc<materialize::register_copies::Observations>,
    },
    Physical {
        origin: u16,
        map: Arc<MirPhysicalMemory>,
    },
}

impl Evidence {
    pub fn bytes(&self) -> usize {
        size_of::<Record>()
            + match self {
                Self::Reads { inputs, .. } => inputs.storage(),
                Self::Physical { map, .. } => map.proof_payload_bytes(),
                Self::Pointer => 0,
            }
    }
}

/// The caller has already protected this map. One copy per walk, and
/// at most one comparison against each previously retained map.
pub(super) struct Context<'a> {
    current: &'a MirPhysicalMemory,
    origin: u16,
    saved: Option<Arc<MirPhysicalMemory>>,
    compared: Vec<(Arc<MirPhysicalMemory>, bool)>,
}

impl<'a> Context<'a> {
    pub fn new(current: &'a MirPhysicalMemory, origin: u16) -> Self {
        Self {
            current,
            origin,
            saved: None,
            compared: vec![],
        }
    }

    fn same(&mut self, old: &Arc<MirPhysicalMemory>) -> bool {
        if let Some((_, same)) = self.compared.iter().find(|(m, _)| Arc::ptr_eq(old, m)) {
            return *same;
        }
        let same = self.current == old.as_ref();
        self.compared.push((old.clone(), same));
        same
    }

    pub fn capture(&mut self, family: Family) -> Evidence {
        match family {
            Family::PointerBytePlusOne => Evidence::Pointer,
            Family::RegisterCopies => Evidence::Physical {
                origin: self.origin,
                map: self
                    .saved
                    .get_or_insert_with(|| Arc::new(self.current.clone()))
                    .clone(),
            },
            _ => unreachable!("no validation record for this family"),
        }
    }
}

#[derive(Clone)]
pub(super) struct Record {
    pub owner: Arc<Validation>,
    pub identity: Identity,
    pub evidence: Evidence,
}

#[derive(Default)]
pub(super) struct Updates {
    pub proofs: Vec<(usize, Record)>,
    pub bundles: Vec<super::summaries::Bundle>,
}

impl Updates {
    pub fn publish(self, target: &mut Preservation) {
        let Some(h) = &target.history else { return };
        if target.untracked {
            return;
        }
        for bundle in self.bundles {
            if bundle.belongs_to(target) {
                target.bundles.push(bundle);
            }
        }
        for (position, record) in self.proofs {
            if let Some(d) = target.decisions.get_mut(position)
                && Arc::ptr_eq(&record.owner, &h.request)
                && d.identity == Some(record.identity)
            {
                d.record = Some(record);
            }
        }
    }
}
