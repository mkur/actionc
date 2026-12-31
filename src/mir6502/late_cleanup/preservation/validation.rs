//! Request-local work ledger. History owners carry the observer through
//! disabled child traces. Measurements never authorize a validation.
use super::{Family, Preservation, Trace};
use crate::mir6502::selection::{
    planning::Policy,
    revisions::{DecisionId, LateIds, LateSnapshotId},
};
use std::{
    panic::Location,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::mir6502) enum Mode {
    Fresh,
    Shadow,
    Reuse,
}

impl Default for Mode {
    fn default() -> Self {
        match option_env!("ACTIONC_MIR6502_VALIDATION") {
            Some("shadow") => Self::Shadow,
            // Only Strict and Estimated attach a validation history.
            None | Some("reuse") => Self::Reuse,
            _ => Self::Fresh,
        }
    }
}

pub(in crate::mir6502) struct Validation {
    pub exact: bool,
    pub reads: bool,
    pub shared: bool,
    snapshots: Arc<super::snapshot::Counts>,
    pub mode: Mode,
    #[cfg(test)]
    pub fixed: Mutex<Option<super::fixed::Observations>>,
    histories: AtomicUsize,
    rows: Mutex<Vec<Row>>,
}

impl Default for Validation {
    fn default() -> Self {
        // The study build can time all variants with one executable.
        // Ordinary compilers never consult a runtime override.
        let mut mode = Mode::default();
        let mut shared = match option_env!("ACTIONC_MIR6502_HISTORY") {
            None => mode != Mode::Fresh,
            Some(setting) => setting == "shared",
        };
        let mut exact = option_env!("ACTIONC_MIR6502_MAPS") == Some("exact");
        let mut reads = option_env!("ACTIONC_MIR6502_MAPS") == Some("reads");
        if option_env!("ACTIONC_MIR6502_VALIDATION") == Some("study") {
            let study = std::env::var("ACTIONC_VALIDATION_RUN").unwrap_or_default();
            shared = matches!(
                study.as_str(),
                "shared" | "pointer-shared" | "exact" | "reads"
            );
            exact = study == "exact";
            reads = study == "reads";
            mode = match study.as_str() {
                "pointer" | "pointer-shared" | "exact" | "reads" => Mode::Reuse,
                "fresh" | "shared" | "" => Mode::Fresh,
                _ => panic!("unknown validation study"),
            };
        }
        Self {
            shared,
            exact,
            reads,
            mode,
            snapshots: Default::default(),
            #[cfg(test)]
            fixed: Default::default(),
            histories: Default::default(),
            rows: Default::default(),
        }
    }
}

#[derive(Clone)]
pub(super) struct History {
    ids: LateIds,
    policy: Policy,
    pub request: Arc<Validation>,
    pub(super) number: usize,
    timing: bool,
}

#[derive(Debug)]
pub(super) struct Row {
    caller: &'static Location<'static>,
    edit: Option<crate::mir6502::selection::transaction::Edit>,
    history: usize,
    position: usize,
    family: Family,
    probe: super::records::Probe,
    valid: bool,
    lookup: u128,
    replay: u128,
    capture: u128,
    bytes: usize,
}

impl Preservation {
    pub(in crate::mir6502) fn start_history(&mut self, trace: &Trace) {
        if let Some(tx) = &trace.transaction
            && trace.policy.procedures()
        {
            let request = tx.validation.clone();
            let number = request.histories.fetch_add(1, Ordering::Relaxed) + 1;
            self.history = Some(History {
                ids: tx.revisions.late.clone(),
                policy: trace.policy,
                request,
                number,
                timing: trace.counting(),
            });
        }
    }
}

/// Unique within a request. Only admission can construct this witness.
/// Its two immutable programs and routine set are owned by SelectedDecision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    decision: DecisionId,
    history: usize,
    policy: Policy,
    family: Family,
    pub(super) before: LateSnapshotId,
    pub(super) selected: LateSnapshotId,
}

impl History {
    pub(super) fn admit(&self, family: Family, previous: Option<Identity>) -> Identity {
        Identity {
            decision: self.ids.decision(),
            history: self.number,
            policy: self.policy,
            family,
            before: previous.map_or_else(|| self.ids.snapshot(), |p| p.selected),
            selected: self.ids.snapshot(),
        }
    }
}

impl History {
    pub(super) fn counts(&self) -> Option<Arc<super::snapshot::Counts>> {
        self.timing.then(|| self.request.snapshots.clone())
    }
    pub(super) fn owns(&self, t: &Trace) -> bool {
        t.policy == self.policy
            && t.transaction
                .as_ref()
                .is_some_and(|tx| Arc::ptr_eq(&tx.validation, &self.request))
    }
    pub(super) fn start(&self) -> Option<std::time::Instant> {
        self.timing.then(std::time::Instant::now)
    }
    pub(super) fn checked(
        &self,
        caller: &'static Location<'static>,
        trace: &Trace,
        position: usize,
        family: Family,
        probe: super::records::Probe,
        valid: bool,
        lookup: u128,
        replay: u128,
        capture: u128,
        bytes: usize,
    ) {
        if !self.timing {
            return;
        }
        self.request.rows.lock().unwrap().push(Row {
            caller,
            edit: trace.edit,
            history: self.number,
            position,
            family,
            probe,
            valid,
            lookup,
            replay,
            capture,
            bytes,
        });
    }
}

pub(in crate::mir6502) struct Report<'a>(pub(in crate::mir6502) &'a Trace);
impl Drop for Report<'_> {
    fn drop(&mut self) {
        let t = self.0;
        if let Some(tx) = &t.transaction
            && t.policy.procedures()
        {
            let snapshots = &tx.validation.snapshots;
            t.count(
                "rewrite_validation_copies",
                snapshots.copies.load(Ordering::Relaxed),
            );
            t.count(
                "rewrite_validation_peak_snapshots",
                snapshots.peak.load(Ordering::Relaxed),
            );
            for r in tx.validation.rows.lock().unwrap().iter() {
                t.count("rewrite_validation_checks", 1);
                t.count(
                    if r.probe == super::records::Probe::Hit {
                        "rewrite_validation_hits"
                    } else {
                        "rewrite_validation_fresh"
                    },
                    1,
                );
                t.event("rewrite-validation", || serde_json::json!({
                    "file":r.caller.file(), "line":r.caller.line(), "edit":format!("{:?}",r.edit),
                    "mode":format!("{:?}",tx.validation.mode),"history":r.history,"position":r.position,"family":format!("{:?}",r.family),
                    "probe":format!("{:?}",r.probe),"valid":r.valid,"lookup_us":r.lookup,"replay_us":r.replay,"capture_us":r.capture,"record_bytes":r.bytes,
                }));
            }
        }
    }
}
