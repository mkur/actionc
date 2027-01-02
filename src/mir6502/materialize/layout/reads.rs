//! Only frame addresses may differ. All other answers are guarded by
//! equality of the declarations, representation and ordinary bounds.
//! Record every frame byte requested by local lowering, including misses.
use super::{MaterializeLayout, MaterializeRoutineStorage, MirMem, RoutineId};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
pub(in crate::mir6502::materialize) struct Reads {
    bytes: Vec<(MirMem, Option<u16>)>,
    open: bool,
}

#[derive(Clone)]
pub(super) struct Capture {
    owner: RoutineId,
    log: Rc<RefCell<Reads>>,
}

impl MaterializeRoutineStorage {
    fn same_shape(&self, next: &Self) -> bool {
        let Self {
            params,
            param_lanes,
            locals,
            spills,
            descriptor_params,
            descriptor_locals,
        } = self;
        param_lanes == &next.param_lanes
            && descriptor_params == &next.descriptor_params
            && descriptor_locals == &next.descriptor_locals
            && params
                .iter()
                .map(|(i, _, n, w)| (i, n, w))
                .eq(next.params.iter().map(|(i, _, n, w)| (i, n, w)))
            && locals
                .iter()
                .map(|(i, _, n, w)| (i, n, w))
                .eq(next.locals.iter().map(|(i, _, n, w)| (i, n, w)))
            && spills
                .iter()
                .map(|(i, _, n)| (i, n))
                .eq(next.spills.iter().map(|(i, _, n)| (i, n)))
    }
}

impl Reads {
    pub(in crate::mir6502::materialize) fn valid(
        &self,
        old: &MaterializeLayout,
        new: &MaterializeLayout,
        id: RoutineId,
    ) -> bool {
        !self.open
            && old.origin == new.origin
            && old.globals == new.globals
            && old.statics == new.statics
            && old
                .ordinary_bounds
                .matches_for(&new.ordinary_bounds, old.origin, id)
            && old
                .routine_storage(id)
                .zip(new.routine_storage(id))
                .is_some_and(|(a, b)| a.same_shape(b))
            && self
                .bytes
                .iter()
                .all(|(m, addr)| new.mem_address(id, m) == *addr)
    }
}

impl MaterializeLayout {
    // One observer for the complete initial expansion. A clone used by a
    // subpass must see the same log. Never attach it to the retained layout.
    pub(in crate::mir6502::materialize) fn record_frame(&mut self, owner: RoutineId) {
        let capture = self.capture.get_or_insert_with(|| Capture {
            owner,
            log: Default::default(),
        });
        capture.owner = owner;
    }

    pub(in crate::mir6502::materialize) fn finish_frame(&self) -> Option<Reads> {
        self.capture.as_ref().map(|c| c.log.take())
    }

    pub(super) fn check_owner(&self, id: RoutineId) {
        if let Some(c) = &self.capture
            && c.owner != id
        {
            c.log.borrow_mut().open = true;
        }
    }

    pub(super) fn observe_address(&self, m: &MirMem, address: Option<u16>) {
        if let Some(c) = &self.capture
            && matches!(
                m,
                MirMem::Param { .. } | MirMem::Local { .. } | MirMem::Spill { .. }
            )
        {
            let mut reads = c.log.borrow_mut();
            if !reads.bytes.iter().any(|(old, _)| old == m) {
                reads.bytes.push((m.clone(), address));
            }
        }
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_persistent_frame_guard_checks_consumed_bytes_and_absence() {
    use crate::mir6502::{MirSpillId, lower_program, selection::transaction_tests::source};
    let mut p = lower_program(&source("PROC Main() RETURN")).unwrap();
    let r = &mut p.routines[0];
    r.frame.spills.extend([MirSpillId(1), MirSpillId(2)]);
    let id = r.id;
    let mem = |n| MirMem::Spill {
        id: MirSpillId(n),
        offset: 0,
    };
    let old = MaterializeLayout::new(&p, 0x3000);
    let mut observed = old.clone();
    observed.record_frame(id);
    assert!(observed.mem_address(id, &mem(1)).is_some());
    assert_eq!(observed.mem_address(id, &mem(3)), None);
    let reads = observed.finish_frame().unwrap();
    assert_eq!(reads.bytes.len(), 2);
    let mut moved = old.clone();
    moved.routine_storage[0].1.spills[1].1 += 20;
    assert!(!old.matches_for(&moved, id));
    assert!(reads.valid(&old, &moved, id));
    moved.routine_storage[0].1.spills[0].1 += 20;
    assert!(!reads.valid(&old, &moved, id));
    let mut added = old.clone();
    added.routine_storage[0]
        .1
        .spills
        .push((MirSpillId(3), 0x6500, 1));
    assert!(!reads.valid(&old, &added, id));
    observed.mem_address(RoutineId(id.0 + 1), &mem(3));
    assert!(!observed.finish_frame().unwrap().valid(&old, &old, id));
}
