//! A revision belongs to an immutable, helper-resolved output in one request.
//! Handles survive cloning. Only this allocator can issue a new identity.
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
pub(in crate::mir6502) struct Revisions {
    owner: Rc<()>,
    next: Cell<u64>,
}

#[derive(Debug)]
pub(in crate::mir6502) struct Revision {
    owner: Rc<()>,
    origin: u16,
    serial: u64,
}

impl Revisions {
    pub(in crate::mir6502) fn issue(&self, origin: u16) -> Rc<Revision> {
        let serial = self
            .next
            .get()
            .checked_add(1)
            .expect("procedure revision overflow");
        self.next.set(serial);
        Rc::new(Revision {
            owner: self.owner.clone(),
            origin,
            serial,
        })
    }
    pub(in crate::mir6502) fn owns(&self, r: &Revision, origin: u16) -> bool {
        Rc::ptr_eq(&self.owner, &r.owner) && origin == r.origin && r.serial <= self.next.get()
    }
}

#[test]
fn standalone_revision_is_immutable_and_request_local() {
    use super::{PreparedProgram, Trace, planning::Policy, transaction_tests::source};
    let n = source("PROC Main() RETURN");
    let make = || {
        let mut t = Trace::disabled();
        t.policy = Policy::Strict;
        t.transaction = Some(Default::default());
        t
    };
    let t = make();
    let mut p = PreparedProgram::new(crate::mir6502::lower_program(&n).unwrap(), None);
    p.identify(&t, 0x3000);
    let initial = p.revision(&t, 0x3000).unwrap();
    assert!(p.revision(&make(), 0x3000).is_none());
    assert!(p.revision(&t, 0x4000).is_none());
    let mut other = t.clone();
    other.policy = Policy::Established;
    assert!(p.revision(&other, 0x3000).is_none());
    let mut last = initial.serial;
    for edit in 0..3 {
        let mut candidate = p.clone();
        assert_eq!(
            candidate.revision(&t, 0x3000).unwrap().serial,
            initial.serial
        );
        match edit {
            0 => candidate.routines[0]
                .frame
                .fixed_zero_page
                .push(crate::mir6502::ir::MirFixedZpSlot(0xe0)),
            1 => candidate.runtime_helpers.clear(),
            _ => candidate.adopt_refinement(PreparedProgram::new(p.clone().into_program(), None)),
        }
        assert!(candidate.revision(&t, 0x3000).is_none());
        candidate.identify(&t, 0x3000);
        let id = candidate.revision(&t, 0x3000).unwrap().serial;
        assert!(id > last);
        last = id;
    }
}
