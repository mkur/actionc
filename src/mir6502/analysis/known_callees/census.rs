//! Observations only. Solves below a disabled inner trace are still charged
//! to the enclosing output request. No IR or analysis results live here.
use crate::mir6502::trace::Trace;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    panic::Location,
    rc::Rc,
};

#[derive(Default, Debug, PartialEq, Eq, Clone, serde::Serialize)]
pub(in crate::mir6502) struct Work {
    pub requests: usize,
    pub builds: usize,
    pub rounds: usize,
    pub visits: usize,
    pub updates: usize,
    pub body: usize,
    pub dependency: usize,
    pub equal: usize,
    pub retained: usize,
    pub rebuilds: BTreeMap<&'static str, usize>,
}

impl Work {
    pub(super) fn rebuild(&mut self, reason: &'static str) {
        *self.rebuilds.entry(reason).or_default() += 1;
    }
    fn add(&mut self, work: &Self) {
        self.requests += work.requests;
        self.builds += work.builds;
        self.rounds += work.rounds;
        self.visits += work.visits;
        self.updates += work.updates;
        self.body += work.body;
        self.dependency += work.dependency;
        self.equal += work.equal;
        self.retained += work.retained;
        for (&reason, &count) in &work.rebuilds {
            *self.rebuilds.entry(reason).or_default() += count;
        }
    }
}

type Site = (&'static str, &'static str, &'static str, &'static str, u32);
#[derive(Default)]
pub(in crate::mir6502) struct Census(
    RefCell<BTreeMap<Site, Work>>,
    #[cfg(test)] pub(in crate::mir6502) Cell<bool>,
    #[cfg(test)] Cell<usize>,
);

#[cfg(test)]
impl Census {
    pub(in crate::mir6502) fn totals(&self) -> Work {
        let mut total = Work::default();
        for row in self.0.borrow().values() {
            total.add(row);
            total.rounds += row.rounds;
        }
        total
    }
}

thread_local! {
    static OBSERVER: Cell<Option<Rc<Census>>> = const { Cell::new(None) };
    static PATH: Cell<&'static str> = const { Cell::new("request") };
    #[cfg(test)]
    pub(super) static VISITS: Cell<usize> = const {Cell::new(0)};
    static PHASE: Cell<&'static str> = const { Cell::new("other") };
}

pub(in crate::mir6502) struct Request<'a> {
    trace: &'a Trace,
    previous: Option<Rc<Census>>,
    phase: &'static str,
}

pub(in crate::mir6502) fn observe(trace: &Trace) -> Request<'_> {
    let owner = trace
        .transaction
        .as_ref()
        .filter(|_| trace.policy.procedures())
        .map(|t| t.census.clone());
    Request {
        trace,
        previous: OBSERVER.replace(owner),
        phase: PHASE.replace("other"),
    }
}

impl Drop for Request<'_> {
    fn drop(&mut self) {
        PHASE.set(self.phase);
        if let Some(owner) = OBSERVER.replace(self.previous.take()) {
            for (&(path, phase, policy, file, line), item) in owner.0.borrow().iter() {
                self.trace.event("callee-analysis", || {
                    serde_json::json!({
                        "path":path,"phase":phase,"policy":policy,"file":file,"line":line,"work":item
                    })
                });
                if phase != "diagnostic" {
                    self.trace.count("callee_analysis_requests", item.requests);
                    self.trace.count("callee_analysis_builds", item.builds);
                    self.trace.count("callee_analysis_rounds", item.rounds);
                    self.trace.count("callee_analysis_visits", item.visits);
                    self.trace.count("callee_analysis_updates", item.updates);
                }
            }
        }
    }
}

pub(in crate::mir6502) struct Expansion(&'static str);
impl Drop for Expansion {
    fn drop(&mut self) {
        PATH.set(self.0)
    }
}

pub(in crate::mir6502) fn expansion(owner: &Trace, regional: bool, binding: bool) -> Expansion {
    let path = match (owner.policy.procedures(), regional, binding) {
        (false, _, _) => "independent",
        (_, false, _) => "core",
        (_, true, false) => "regional",
        (_, true, true) => "binding",
    };
    Expansion(PATH.replace(path))
}

pub(in crate::mir6502) struct Phase(&'static str);
impl Drop for Phase {
    fn drop(&mut self) {
        PHASE.set(self.0)
    }
}
pub(in crate::mir6502) fn phase(name: &'static str) -> Phase {
    Phase(PHASE.replace(name))
}

#[track_caller]
pub(in crate::mir6502) fn record(policy: &'static str, work: Work) {
    let loc = Location::caller();
    if let Some(owner) = OBSERVER.take() {
        let key = (PATH.get(), PHASE.get(), policy, loc.file(), loc.line());
        {
            let mut rows = owner.0.borrow_mut();
            let row = rows.entry(key).or_default();
            row.add(&work);
        }
        OBSERVER.set(Some(owner));
    }
}

#[cfg(test)]
pub(in crate::mir6502) fn independent(check: impl FnOnce(usize)) {
    // Remove the observer while recomputing. No request handles, counters,
    // revision tables or decisions are visible to the reference.
    struct Restore(Rc<Census>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OBSERVER.set(Some(self.0.clone()));
        }
    }
    if let Some(owner) = OBSERVER.take() {
        let saved = Restore(owner);
        if saved.0.1.get() {
            let trial = saved.0.2.get() + 1;
            saved.0.2.set(trial);
            check(trial);
        }
    }
}

#[cfg(test)]
pub(super) fn diagnostic() -> bool {
    PHASE.get() == "diagnostic"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{
        self as mir,
        selection::{planning::Policy, transaction_tests::source},
        trace::{Mir6502Trace, TraceOptions},
    };

    #[atari_test::case]
    fn standalone_callee_work_survives_disabled_and_truncated_journals() {
        let n = source(
            "BYTE index=$E0,result=$0680
            PROC Observe() result=9 RETURN
            PROC Keep(BYTE POINTER p) IF index<=p^ THEN Observe() ELSE result=29 FI RETURN
            PROC Main() Keep($4567) RETURN",
        );
        let run = |mut t: Trace| {
            t.planned = true;
            t.policy = Policy::Strict;
            t.transaction = Some(Default::default());
            VISITS.set(0);
            let output = mir::generate_request(
                &n,
                0x3000,
                &mir::Mir6502Config::optimized(),
                crate::runtime::Runtime::Standalone,
                &t,
            )
            .unwrap();
            let tx = t.transaction.as_ref().unwrap();
            let mut counts = tx.census.0.borrow().clone();
            counts.retain(|(_, phase, ..), _| *phase != "diagnostic");
            assert!(counts.values().any(|w| w.visits > 0));
            assert_eq!(
                VISITS.get(),
                counts.values().map(|w| w.visits).sum::<usize>()
            );
            (output, counts)
        };
        let expected = run(Trace::disabled());
        for max_bytes in [0, 32 << 20] {
            let session = Mir6502Trace::new(TraceOptions {
                max_bytes,
                ..Default::default()
            });
            let actual = run(session.context());
            assert_eq!(expected.1, actual.1);
            assert_eq!(expected.0, actual.0);
            let sum = actual.1.values().map(|w| w.visits).sum::<usize>();
            assert_eq!(session.manifest()["work"]["callee_analysis_visits"], sum);
        }
    }
}

#[cfg(test)]
pub(in crate::mir6502) mod homes;
