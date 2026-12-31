//! Two verifiers can borrow one source-home solve while the caller owns
//! the same resolved program. Neither verdict nor an entry query is shared.
use super::{
    MirCalleeEntryStage as Stage, MirKnownCalleeSummaries as Facts, MirProgram, ResidenceCalls,
};
use crate::mir6502::{
    analysis::known_callees::census, selection::persistent::Strategy, trace::Trace,
};
use std::cell::OnceCell;

pub(in crate::mir6502) struct BoundHomes<'a> {
    program: &'a MirProgram,
    origin: u16,
    mode: Strategy,
    facts: OnceCell<Facts>,
}

impl<'a> BoundHomes<'a> {
    pub fn new(program: &'a MirProgram, origin: u16, trace: &Trace) -> Option<Box<Self>> {
        let mode = trace.persistence().homes;
        (mode != Strategy::Off).then(|| {
            Box::new(Self {
                program,
                origin,
                mode,
                facts: OnceCell::new(),
            })
        })
    }

    pub fn calls<'b>(&'b self, p: &'b MirProgram, stage: Stage, origin: u16) -> ResidenceCalls<'b> {
        if stage != Stage::ActualEntry || origin != self.origin || !std::ptr::eq(p, self.program) {
            return ResidenceCalls::at_origin(p, stage, origin);
        }
        if let Some(old) = self.facts.get() {
            if self.mode == Strategy::Shadow {
                let fresh = ResidenceCalls::at_origin(p, stage, origin);
                assert!(old == fresh.known.as_ref(), "stale source-home facts");
                return fresh;
            }
            census::record(
                "source-homes",
                census::Work {
                    requests: 1,
                    ..Default::default()
                },
            );
        }
        let facts = self
            .facts
            .get_or_init(|| Facts::analyze_for_source_homes(p, origin));
        ResidenceCalls::with_facts(p, stage, Some(origin), std::borrow::Cow::Borrowed(facts))
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_persistent_homes_require_same_borrow_origin_and_entry() {
    use crate::mir6502::{
        lower_program,
        selection::{planning::Policy, transaction_tests::source},
    };
    let p = lower_program(&source("BYTE x=$0600 PROC Main() x=7 RETURN")).unwrap();
    let mut t = Trace::disabled();
    t.transaction = Some(Default::default());
    std::rc::Rc::get_mut(t.transaction.as_mut().unwrap())
        .unwrap()
        .persistence
        .homes = Strategy::Reuse;
    t.policy = Policy::Established;
    assert!(BoundHomes::new(&p, 0x3000, &t).is_none());
    t.policy = Policy::Strict;
    let bound = BoundHomes::new(&p, 0x3000, &t).unwrap();
    let first = bound.calls(&p, Stage::ActualEntry, 0x3000);
    let same = bound.calls(&p, Stage::ActualEntry, 0x3000);
    assert!(std::ptr::eq(first.known.as_ref(), same.known.as_ref()));
    let mut other = p.clone();
    other.globals[0].backing = crate::mir6502::ir::MirGlobalBacking::Absolute(0x700);
    for (program, stage, origin) in [
        (&p, Stage::PlannedCapture, 0x3000),
        (&p, Stage::ActualEntry, 0x4100),
        (&other, Stage::ActualEntry, 0x3000),
    ] {
        let a = bound.calls(program, stage, origin);
        assert!(matches!(a.known, std::borrow::Cow::Owned(_)));
        assert_eq!(
            a.known.as_ref(),
            &Facts::analyze_for_source_homes(program, origin)
        );
    }
}
