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

#[test]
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
