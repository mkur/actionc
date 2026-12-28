use crate::mir6502::ir::{MirProgram, RoutineId};
use crate::mir6502::passes::{Mir6502Config, MirPeepholeReportMode};
use std::collections::BTreeMap;

#[derive(Default, Clone)]
pub(super) struct MirPeepholeStats {
    pub(in crate::mir6502) trace: crate::mir6502::trace::Trace,
    counts: BTreeMap<(RoutineId, String), usize>,
    sites: Vec<MirPeepholeSite>,
}

#[derive(Clone, PartialEq, Eq)]
struct MirPeepholeSite {
    routine: RoutineId,
    rule: &'static str,
    detail: String,
}

impl MirPeepholeStats {
    #[cfg(test)]
    pub(super) fn same_records(&self, other: &Self) -> bool {
        self.counts == other.counts && self.sites == other.sites
    }

    /// Counts are additive. Preserve site order and the destination trace.
    pub(super) fn merge(&mut self, local: Self) {
        for (key, n) in local.counts {
            *self.counts.entry(key).or_default() += n;
        }
        self.sites.extend(local.sites);
    }

    pub(super) fn with_trace(trace: &crate::mir6502::trace::Trace) -> Self {
        Self { trace: trace.clone(), ..Self::default() }
    }

    pub(super) fn record(&mut self, routine: RoutineId, name: &'static str) {
        self.record_dynamic(routine, name);
    }

    pub(super) fn record_many(&mut self, routine: RoutineId, name: &'static str, count: usize) {
        self.record_many_dynamic(routine, name, count);
    }

    pub(super) fn record_dynamic(&mut self, routine: RoutineId, name: impl Into<String>) {
        *self.counts.entry((routine, name.into())).or_default() += 1;
    }

    pub(super) fn record_many_dynamic(
        &mut self,
        routine: RoutineId,
        name: impl Into<String>,
        count: usize,
    ) {
        if count > 0 {
            *self.counts.entry((routine, name.into())).or_default() += count;
        }
    }

    pub(super) fn record_site(
        &mut self,
        routine: RoutineId,
        rule: &'static str,
        detail: impl Into<String>,
    ) {
        self.sites.push(MirPeepholeSite {
            routine,
            rule,
            detail: detail.into(),
        });
    }

    fn is_empty(&self) -> bool {
        self.counts.is_empty() && self.sites.is_empty()
    }

    pub(super) fn aggregate_counts(&self) -> BTreeMap<String, usize> {
        let mut aggregate = BTreeMap::new();
        for ((_routine, name), count) in &self.counts {
            *aggregate.entry(name.clone()).or_default() += *count;
        }
        aggregate
    }

    pub(super) fn count_for(&self, routine: RoutineId, name: &'static str) -> usize {
        self.counts
            .get(&(routine, name.to_string()))
            .copied()
            .unwrap_or(0)
    }

    fn per_routine_counts(&self) -> BTreeMap<RoutineId, BTreeMap<String, usize>> {
        let mut per_routine = BTreeMap::new();
        for ((routine, name), count) in &self.counts {
            *per_routine
                .entry(*routine)
                .or_insert_with(BTreeMap::new)
                .entry(name.clone())
                .or_default() += *count;
        }
        per_routine
    }
}

pub(super) fn maybe_report_peepholes(
    program: &MirProgram,
    stats: &MirPeepholeStats,
    config: &Mir6502Config,
) {
    let mode = env_peephole_report_mode().unwrap_or(config.peephole_report);
    if mode == MirPeepholeReportMode::Off {
        return;
    }
    publish(&format_peephole_report(program, stats, mode));
}

pub(in crate::mir6502) fn reporting_enabled(config: &Mir6502Config) -> bool {
    env_peephole_report_mode().unwrap_or(config.peephole_report) != MirPeepholeReportMode::Off
}

// This sink carries only rendered diagnostics. It never contains executable
// state and cannot influence eligibility or selection. Nested trials buffer
// independently, and unwind restores the previous destination.
pub(in crate::mir6502) fn capture<T>(enabled: bool, f: impl FnOnce() -> T) -> (T, String) {
    if !enabled {
        return (f(), String::new());
    }
    struct Restore(Option<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            BUFFER.replace(self.0.take());
        }
    }
    let _restore = Restore(BUFFER.replace(Some(String::new())));
    let result = f();
    (result, BUFFER.take().unwrap())
}

pub(in crate::mir6502) fn publish(message: &str) {
    if message.is_empty() { return; }
    BUFFER.with_borrow_mut(|buffer| match buffer {
        Some(s) => s.push_str(message),
        None => eprint!("{message}"),
    });
}

thread_local! {
    static BUFFER: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static SKIP_ENV_REPORT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Speculative linked images set the configuration to Off. Do not let an
/// environment override print them before the winning input is replayed.
pub(super) fn without_env_report<T>(f: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            SKIP_ENV_REPORT.set(self.0);
        }
    }
    let _restore = Restore(SKIP_ENV_REPORT.replace(true));
    f()
}

fn env_peephole_report_mode() -> Option<MirPeepholeReportMode> {
    if SKIP_ENV_REPORT.get() {
        return None;
    }
    let value = std::env::var("ACTIONC_MIR6502_PEEPHOLES").ok()?;
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "0" | "false" | "off" | "none" => Some(MirPeepholeReportMode::Off),
        "aggregate" | "summary" => Some(MirPeepholeReportMode::Aggregate),
        "1" | "true" | "on" | "full" | "routine" | "routines" | "per-routine" => {
            Some(MirPeepholeReportMode::PerRoutine)
        }
        "site" | "sites" | "detail" | "details" | "verbose" | "debug" => {
            Some(MirPeepholeReportMode::Sites)
        }
        _ => Some(MirPeepholeReportMode::PerRoutine),
    }
}

pub(super) fn format_peephole_report(
    program: &MirProgram,
    stats: &MirPeepholeStats,
    mode: MirPeepholeReportMode,
) -> String {
    let mut report = String::new();
    report.push_str("mir6502 peepholes:\n");
    if stats.is_empty() {
        report.push_str("  none\n");
        return report;
    }

    report.push_str("  aggregate:\n");
    for (name, count) in stats.aggregate_counts() {
        report.push_str(&format!("    {name}: {count}\n"));
    }

    if mode < MirPeepholeReportMode::PerRoutine {
        return report;
    }

    let routine_names = program
        .routines
        .iter()
        .map(|routine| (routine.id, routine.name.as_str()))
        .collect::<BTreeMap<_, _>>();
    report.push_str("  per-routine:\n");
    for (routine, counts) in stats.per_routine_counts() {
        let name = routine_names.get(&routine).copied().unwrap_or("<unknown>");
        report.push_str(&format!("    {name}:\n"));
        for (rule, count) in counts {
            report.push_str(&format!("      {rule}: {count}\n"));
        }
    }
    if mode < MirPeepholeReportMode::Sites {
        return report;
    }

    if !stats.sites.is_empty() {
        report.push_str("  sites:\n");
        for site in &stats.sites {
            let name = routine_names
                .get(&site.routine)
                .copied()
                .unwrap_or("<unknown>");
            report.push_str(&format!("    {name}: {}: {}\n", site.rule, site.detail));
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::ir::MirEffects;
    use crate::mir6502::{MirFrame, MirRoutine, MirRoutineAbi};

    #[test]
    fn peephole_report_includes_aggregate_and_per_routine_counts() {
        let program = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![
                MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(0),
                    name: "Cold".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: Vec::new(),
                    effects: MirEffects::default(),
                },
                MirRoutine {
                    direct_result_abi: None,
                    scalar_signature: None,
                    inline: Default::default(),
                    id: RoutineId(1),
                    name: "Hot".to_string(),
                    abi: MirRoutineAbi::Action,
                    frame: MirFrame::default(),
                    temps: Vec::new(),
                    blocks: Vec::new(),
                    effects: MirEffects::default(),
                },
            ],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };
        let mut stats = MirPeepholeStats::default();
        stats.record(RoutineId(1), "fold-a");
        stats.record(RoutineId(1), "fold-a");
        stats.record(RoutineId(0), "fold-b");
        stats.record_site(RoutineId(1), "fold-a", "block=b0 op=#1");

        let report = format_peephole_report(&program, &stats, MirPeepholeReportMode::Sites);

        assert!(report.contains("mir6502 peepholes:\n"));
        assert!(report.contains("  aggregate:\n"));
        assert!(report.contains("    fold-a: 2\n"));
        assert!(report.contains("    fold-b: 1\n"));
        assert!(report.contains("  per-routine:\n"));
        assert!(report.contains("    Cold:\n      fold-b: 1\n"));
        assert!(report.contains("    Hot:\n      fold-a: 2\n"));
        assert!(report.contains("  sites:\n"));
        assert!(report.contains("    Hot: fold-a: block=b0 op=#1\n"));
    }
}
