//! Request-wide coverage. Giving each local attempt a new counter would
//! allow two disjoint half-program edits to evade the comparison limit.
use super::{MirProgram, Trace, transaction::Edit};
use crate::mir6502::ir::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(in crate::mir6502) struct Work {
    selected: BTreeSet<(RoutineId, MirBlockId)>,
    expanded: BTreeSet<RoutineId>,
    pub(super) commits: Vec<(Edit, RoutineId, MirBlock)>,
}

impl Work {
    pub fn expand(&mut self, r: RoutineId, program: &MirProgram, trace: &Trace) -> bool {
        if self.expanded.contains(&r) {
            trace.count("procedure_repeat_expansions", 1);
            return true;
        }
        if program
            .routines
            .iter()
            .all(|other| other.id == r || self.expanded.contains(&other.id))
        {
            trace.count("procedure_full_expansion_denied", 1);
            return false;
        }
        self.expanded.insert(r);
        trace.count("procedure_unique_expansions", 1);
        true
    }

    pub fn select(
        &mut self,
        id: RoutineId,
        b: &MirBlock,
        program: &MirProgram,
        trace: &Trace,
    ) -> bool {
        let key = (id, b.id);
        if self.selected.contains(&key) {
            trace.count("procedure_repeat_blocks", 1);
        } else {
            if program.routines.iter().all(|r| {
                r.blocks
                    .iter()
                    .all(|x| key == (r.id, x.id) || self.selected.contains(&(r.id, x.id)))
            }) {
                trace.count("procedure_full_selection_denied", 1);
                return false;
            }
            self.selected.insert(key);
            trace.count("procedure_unique_blocks", 1);
        }
        trace.count("procedure_selected_ops", b.ops.len());
        true
    }

    // Only diagnostics retain block snapshots. Untraced requests still
    // use exactly the same coverage checks.
    pub fn accepted(&mut self, edit: Edit, before: &MirProgram, after: &MirProgram, trace: &Trace) {
        if !trace.counting() {
            return;
        }
        let old: BTreeMap<_, _> = before.routines.iter().map(|r| (r.id, r)).collect();
        for r in &after.routines {
            for b in &r.blocks {
                if old.get(&r.id).is_none_or(|a| !a.blocks.contains(b)) {
                    self.commits.push((edit, r.id, b.clone()));
                    trace.count("procedure_block_revisions", 1);
                }
            }
        }
    }

    pub fn finish(&self, p: &MirProgram, trace: &Trace) {
        let mut seen = BTreeSet::new();
        for (edit, r, b) in self.commits.iter().rev() {
            let retained = seen.insert((*r, b.id))
                && p.routines
                    .iter()
                    .any(|a| a.id == *r && a.blocks.contains(b));
            trace.count(
                if retained {
                    "procedure_retained_blocks"
                } else {
                    "procedure_superseded_blocks"
                },
                1,
            );
            trace.event("procedure-outcome",||serde_json::json!({"family":format!("{edit:?}"),"routine":r.0,"block":b.id.0,"retained":retained}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{
        lower_program,
        trace::{Mir6502Trace, TraceOptions},
    };
    #[atari_test::case]
    fn standalone_work_distinguishes_repeats_and_split_passes() {
        let n = super::super::transaction_tests::source(
            "BYTE a=$0680 PROC One() a=1 RETURN PROC Main() One() RETURN",
        );
        let p = lower_program(&n).unwrap();
        let a = &p.routines[0];
        let b = &p.routines[1];
        for limit in [0, usize::MAX] {
            let session = Mir6502Trace::new(TraceOptions {
                max_bytes: limit,
                ..Default::default()
            });
            let t = session.context();
            for trace in [&t, &Trace::disabled()] {
                let mut w = Work::default();
                for _ in 0..3 {
                    assert!(w.expand(a.id, &p, trace));
                    assert!(w.select(a.id, &a.blocks[0], &p, trace));
                }
                assert!(!w.expand(b.id, &p, trace));
                let mut denied = 0;
                for r in &p.routines {
                    for block in &r.blocks {
                        denied += usize::from(!w.select(r.id, block, &p, trace));
                    }
                }
                assert_eq!(denied, 1);
                let mut other = p.clone();
                other.routines[0].blocks[0].ops.clear();
                w.accepted(Edit::Cleanup, &p, &other, trace);
                w.accepted(Edit::Cleanup, &other, &p, trace);
                w.finish(&p, trace);
            }
            let work = &session.manifest()["work"];
            assert_eq!(work["procedure_repeat_expansions"], 2);
            assert_eq!(work["procedure_full_selection_denied"], 1);
            assert_eq!(work["procedure_retained_blocks"], 1);
            assert_eq!(work["procedure_superseded_blocks"], 1);
        }
    }
}
