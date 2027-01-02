//! Discovery records mandatory storage before optional homes are proposed.
//! Only the allocator and the lifetime and relocation checks authorize reuse.
use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(in crate::mir6502) struct Reservations {
    source: BTreeSet<u8>,
    fixed: BTreeMap<RoutineId, BTreeSet<u8>>,
    scratch: BTreeMap<RoutineId, Vec<MirZpAllocation>>,
}

impl Reservations {
    pub fn collect(p: &MirProgram, source: &[MirFixedZpSlot]) -> Self {
        let mut result = Self::default();
        result.source.extend(source.iter().map(|b| b.0));
        for r in &p.routines {
            result.fixed.insert(
                r.id,
                r.frame
                    .fixed_zero_page
                    .iter()
                    .filter(|b| !r.frame.named_zp_reservations.contains(b))
                    .map(|b| b.0)
                    .collect(),
            );
            result
                .scratch
                .insert(r.id, r.frame.zero_page_allocations.clone());
        }
        result
    }

    pub fn allows(&self, r: &MirRoutine) -> bool {
        let Some(fixed) = self.fixed.get(&r.id) else {
            return false;
        };
        // A fixed-sharing witness is validated by its own selector.
        r.frame
            .named_zp_reservations
            .iter()
            .all(|slot| !self.source.contains(&slot.0) && !fixed.contains(&slot.0))
    }

    pub fn scratch_bytes(&self) -> usize {
        self.scratch
            .values()
            .flatten()
            .map(|slot| usize::from(slot.size))
            .sum()
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_mandatory_reservations_exclude_split_pairs_and_fixed_lanes() {
    let mut r = Reservations::default();
    let id = RoutineId(0);
    r.fixed.insert(id, [0x81].into());
    r.source.insert(0x84);
    let mut body =
        crate::mir6502::lower_program(&crate::mir6502::selection::transaction_tests::source(
            "BYTE output=$0680 PROC Main() output=1 RETURN",
        ))
        .unwrap()
        .routines
        .remove(0);
    body.id = id;
    for (lo, ok) in [(0x80, false), (0x82, true), (0x83, false)] {
        body.frame.named_zp_reservations = vec![MirFixedZpSlot(lo), MirFixedZpSlot(lo + 1)];
        assert_eq!(r.allows(&body), ok);
    }
}

// All private bytes are conservatively live over nested calls. Sequential
// children share a maximum, never a sum. Unknown paths provide no credit.
use crate::mir6502::selection::graph::Calls;
fn peak(calls: &Calls, demand: &BTreeMap<RoutineId, usize>) -> Option<usize> {
    let mut peaks = BTreeMap::new();
    for component in &calls.components {
        let [id] = component.as_slice() else {
            return None;
        };
        if calls.open.contains(id) {
            return None;
        }
        let mut child = 0;
        for target in &calls.callees[id] {
            child = child.max(*peaks.get(target)?);
        }
        peaks.insert(*id, demand.get(id)?.checked_add(child)?);
    }
    peaks.values().max().copied()
}

pub(super) fn estimate(p: &MirProgram) -> Option<usize> {
    with_assignment(p, None)
}

pub(super) fn with_assignment(p: &MirProgram, replace: Option<&MirRoutine>) -> Option<usize> {
    let calls = Calls::collect(p);
    let mut demand = BTreeMap::new();
    for r in &p.routines {
        let r = replace.filter(|other| other.id == r.id).unwrap_or(r);
        if !matches!(r.abi, MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry) {
            return None;
        }
        let slots = &r.frame.zero_page_allocations;
        let scratch = slots.iter().map(|s| usize::from(s.size)).sum::<usize>();
        demand.insert(r.id, r.frame.named_zp_reservations.len() + scratch);
    }
    peak(&calls, &demand)
}

#[cfg(test)]
#[atari_test::case]
fn standalone_peak_demand_counts_nested_and_sequential_calls() {
    let n = crate::mir6502::selection::transaction_tests::source(
        "BYTE x=$0600
        PROC A() x=1 RETURN PROC B() x=2 RETURN PROC Main() A() B() RETURN",
    );
    let p = crate::mir6502::lower_program(&n).unwrap();
    let mut calls = Calls::collect(&p);
    let ids = p.routines.iter().map(|r| r.id).collect::<Vec<_>>();
    let test = |calls: &Calls, a, b| {
        peak(
            calls,
            &BTreeMap::from([(ids[0], a), (ids[1], b), (ids[2], 2)]),
        )
    };
    assert_eq!(test(&calls, 4, 2), Some(6));
    assert_eq!(test(&calls, 4, 4), Some(6));
    assert_eq!(test(&calls, 6, 2), Some(8));
    calls.open.insert(ids[0]);
    assert_eq!(test(&calls, 4, 2), None);
    calls.open.clear();
    calls.callees.get_mut(&ids[0]).unwrap().insert(ids[0]);
    assert_eq!(test(&calls, 4, 2), None);
}
