//! Only in the temporary measurement tree. Keep exact routine versions in
//! the untimed census. A timed call reads a thread-local None and returns.
use super::{MaterializeLayout, Mir6502Config, MirKnownCalleeSummaries, MirProgram, RoutineId};
use crate::mir6502::ir::MirRoutine;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Write};

struct Census {
    log: BufWriter<File>,
    versions: BTreeMap<RoutineId, Vec<MirRoutine>>,
    contexts: BTreeMap<
        &'static str,
        Vec<(
            usize,
            MaterializeLayout,
            Mir6502Config,
            MirKnownCalleeSummaries,
        )>,
    >,
    homes: BTreeMap<&'static str, Vec<(usize, BTreeMap<RoutineId, super::HomeFateTracker>)>>,
    stats: BTreeMap<RoutineId, Vec<(usize, super::MirPeepholeStats)>>,
}

thread_local! {
    static DATA: RefCell<Option<Census>> = RefCell::new(
        std::env::var_os("ACTIONC_TAIL_CENSUS").map(|path| Census {
            log: BufWriter::new(File::create(path).unwrap()),
            versions: BTreeMap::new(),
            contexts: BTreeMap::new(), homes: BTreeMap::new(), stats: BTreeMap::new(),
        })
    );
}

pub(super) fn observe(event: usize, side: char, routines: &[MirRoutine]) {
    DATA.with_borrow_mut(|state| {
        let Some(c) = state else { return };
        write!(c.log, "{event},{side}").unwrap();
        for r in routines {
            let versions = c.versions.entry(r.id).or_default();
            let version = versions
                .iter()
                .rposition(|old| old == r)
                .unwrap_or_else(|| {
                    versions.push(r.clone());
                    versions.len() - 1
                });
            write!(c.log, ",{}.{}", r.id.0, version).unwrap();
        }
        writeln!(c.log).unwrap();
    });
}

pub(super) fn context(
    event: usize,
    phase: &'static str,
    program: &MirProgram,
    config: &Mir6502Config,
    layout: &MaterializeLayout,
    facts: &MirKnownCalleeSummaries,
) {
    DATA.with_borrow_mut(|state| {
        let Some(c) = state else { return };
        let history = c.contexts.entry(phase).or_default();
        for (reference, old, settings, summaries) in history.iter() {
            write!(
                c.log,
                "{event},{phase},{reference},{},{},{}",
                settings == config,
                old == layout,
                summaries == facts
            )
            .unwrap();
            for r in &program.routines {
                if old.matches_for(layout, r.id) {
                    write!(c.log, ",{}", r.id.0).unwrap();
                }
            }
            writeln!(c.log).unwrap();
        }
        history.push((event, layout.detached(), config.clone(), facts.clone()));
    });
}

pub(super) fn homes(
    event: usize,
    phase: &'static str,
    current: &BTreeMap<RoutineId, super::HomeFateTracker>,
) {
    DATA.with_borrow_mut(|state| {
        let Some(c) = state else { return };
        let history = c.homes.entry(phase).or_default();
        for (reference, old) in history.iter() {
            write!(c.log, "{event},{phase},{reference}").unwrap();
            for (id, tracker) in current {
                if old.get(id) == Some(tracker) {
                    write!(c.log, ",{}", id.0).unwrap();
                }
            }
            writeln!(c.log).unwrap();
        }
        history.push((event, current.clone()));
    });
}

use super::MirPeepholeStats;

pub(super) fn start(stats: &MirPeepholeStats) -> Option<MirPeepholeStats> {
    DATA.with_borrow(|s| s.as_ref().map(|_| stats.clone()))
}

pub(super) fn finish(
    event: usize,
    id: RoutineId,
    before: Option<MirPeepholeStats>,
    stats: &MirPeepholeStats,
) {
    let Some(before) = before else { return };
    DATA.with_borrow_mut(|state| {
        let c = state.as_mut().unwrap();
        let delta = stats.delta(&before);
        let history = c.stats.entry(id).or_default();
        for (reference, old) in history.iter() {
            writeln!(
                c.log,
                "{event},stats,{reference},{},{}",
                id.0,
                old.same_records(&delta)
            )
            .unwrap();
        }
        history.push((event, delta));
    });
}
