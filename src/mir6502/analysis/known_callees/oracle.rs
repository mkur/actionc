//! Test-only differential checks run before a result can influence admission.
//! Reconstruction starts at the typed MIR, including on rejected trials.
use super::*;

fn difference(
    a: &MirKnownCalleeSummaries,
    b: &MirKnownCalleeSummaries,
) -> Option<(Option<RoutineId>, &'static str)> {
    for &id in a.routines.keys().chain(b.routines.keys()) {
        let (Some(x), Some(y)) = (a.get(id), b.get(id)) else {
            return Some((Some(id), "missing exit"));
        };
        if x != y {
            let field = if x.preserves != y.preserves {
                "preserves"
            } else if x.accumulator != y.accumulator {
                "accumulator"
            } else if x.zn != y.zn {
                "zn"
            } else if x.reads != y.reads {
                "reads"
            } else if x.writes != y.writes {
                "writes"
            } else {
                "reviewed"
            };
            return Some((Some(id), field));
        }
    }
    for &id in a.entry_flags.keys().chain(b.entry_flags.keys()) {
        if a.entry_flags.get(&id) != b.entry_flags.get(&id) {
            return Some((Some(id), "entry flags"));
        }
    }
    for (x, y, field) in [
        (
            &a.scalar_entries_ignoring_flags,
            &b.scalar_entries_ignoring_flags,
            "scalar entry",
        ),
        (
            &a.indexed_cell_writers,
            &b.indexed_cell_writers,
            "indexed writer",
        ),
        (
            &a.direct_call_targets,
            &b.direct_call_targets,
            "direct target",
        ),
    ] {
        if let Some(&id) = x.symmetric_difference(y).next() {
            return Some((Some(id), field));
        }
    }
    if a == b {
        return None;
    }
    Some((
        None,
        if a.fixed_storage != b.fixed_storage {
            "fixed backing"
        } else if a.handlers != b.handlers {
            "handlers"
        } else {
            "publication policy"
        },
    ))
}

pub(super) fn check(
    trial: usize,
    actual: &MirKnownCalleeSummaries,
    fresh: &MirKnownCalleeSummaries,
) {
    if let Some((id, field)) = difference(actual, fresh) {
        panic!("analysis {trial}, routine {id:?}: {field} differs from fresh analysis");
    }
}

pub(in crate::mir6502) fn cached(program: &MirProgram, actual: &MirKnownCalleeSummaries) {
    census::independent(|trial| {
        let fresh = MirKnownCalleeSummaries::analyze_for_rewriting(program);
        check(trial, actual, &fresh);
    });
}

pub(in crate::mir6502) fn comparison(
    before: &MirProgram,
    old: &MirKnownCalleeSummaries,
    after: &MirProgram,
    new: &MirKnownCalleeSummaries,
) {
    census::independent(|trial| {
        let a = MirKnownCalleeSummaries::analyze_for_rewriting(before);
        let b = MirKnownCalleeSummaries::analyze_for_rewriting(after);
        check(trial, old, &a);
        check(trial, new, &b);
        assert_eq!(
            old.contracts_preserved_by(after, new),
            a.contracts_preserved_by(after, &b),
            "analysis {trial}"
        );
        assert_eq!(
            old.entry_inputs_preserved_by(after, new),
            a.entry_inputs_preserved_by(after, &b),
            "entry {trial}"
        );
    });
}

#[atari_test::case]
fn standalone_oracle_identifies_stale_effect_and_missing_entry() {
    let n =
        crate::mir6502::selection::transaction_tests::source("BYTE x=$600 PROC Main() x=7 RETURN");
    let p = crate::mir6502::lower_program(&n).unwrap();
    let id = p.routines[0].id;
    let a = MirKnownCalleeSummaries::analyze_for_rewriting(&p)
        .with_precise_entry_flags(&p, &BTreeSet::from([id]));
    let mut b = a.clone();
    let x = &mut b.routines.get_mut(&id).unwrap().preserves.x;
    *x = !*x;
    assert_eq!(difference(&a, &b), Some((Some(id), "preserves")));
    b = a.clone();
    b.entry_flags.clear();
    assert_eq!(difference(&a, &b), Some((Some(id), "entry flags")));
}
