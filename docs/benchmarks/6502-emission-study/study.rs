// Single-compilation CLI probe, installed only in a disposable tree.
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Mode {
    Base,
    Plain,
    Joint,
    Count,
    Record,
}
thread_local! {
    static MODE: Mode = match std::env::var("MIR_STUDY").as_deref().unwrap_or("base") {
        "base"=>Mode::Base,"plain"=>Mode::Plain,"joint"=>Mode::Joint,
        "count"=>Mode::Count,"record"=>Mode::Record,_=>panic!("invalid MIR_STUDY")
    };
    static REF: Cell<bool> = const { Cell::new(false) };
    static LOG: bool = std::env::var_os("MIR_LOG").is_some();
    static CHECK: bool = std::env::var_os("MIR_CHECK").is_some();
    static DATA: RefCell<Data> = RefCell::new(Data::default());
}
#[derive(Default)]
struct Data {
    events: Vec<Value>,
    totals: [u64; 13],
    selector: bool,
    serial: usize,
}
pub(crate) const VERIFY: usize = 0;
pub(crate) const LAYOUT: usize = 1;
pub(crate) const MAP: usize = 2;
pub(crate) const WRITE: usize = 3;
pub(crate) const FINISH: usize = 4;
pub(crate) const PACK: usize = 5;
pub(crate) const ITER: usize = 6;
pub(crate) const PROBES: usize = 7;
pub(crate) const REPLAYS: usize = 8;
pub(crate) const FINISHES: usize = 9;
pub(crate) const PACKS: usize = 10;
pub(crate) const VISITS: usize = 11;
pub(crate) const BRANCHES: usize = 12;
pub(crate) fn mode() -> Mode {
    if REF.get() {
        Mode::Base
    } else {
        MODE.with(|m| *m)
    }
}
pub(crate) fn log() -> bool {
    LOG.with(|v| *v) && !REF.get()
}
pub(crate) fn check() -> bool {
    CHECK.with(|v| *v) && !REF.get()
}
pub(crate) fn reference<T>(run: impl FnOnce() -> T) -> T {
    let old = REF.replace(true);
    let r = run();
    REF.set(old);
    r
}
pub(crate) fn add(k: usize, n: u64) {
    if log() {
        DATA.with_borrow_mut(|v| v.totals[k] += n)
    }
}
pub(crate) fn now() -> Option<Instant> {
    log().then(Instant::now)
}
pub(crate) fn stop(k: usize, t: Option<Instant>) {
    if let Some(t) = t {
        add(k, t.elapsed().as_nanos() as u64)
    }
}
pub(crate) fn event(make: impl FnOnce() -> Value) {
    if log() {
        let value = make();
        DATA.with_borrow_mut(|v| v.events.push(value))
    }
}
pub(crate) fn totals() -> [u64; 13] {
    DATA.with_borrow(|v| v.totals)
}
pub(crate) fn owner() -> usize {
    if !log() {
        return 0;
    }
    DATA.with_borrow_mut(|v| {
        v.serial += 1;
        v.serial
    })
}
pub(crate) fn local() -> bool {
    DATA.with_borrow(|v| v.selector)
}
pub(crate) fn enter(family: &str) {
    DATA.with_borrow_mut(|v| {
        assert!(!v.selector);
        v.selector = true;
    });
    event(|| json!(["enter", family, totals()]));
}
pub(crate) fn leave(t: Option<Instant>, ok: bool) {
    DATA.with_borrow_mut(|v| v.selector = false);
    event(|| json!(["leave", t.unwrap().elapsed().as_nanos(), ok, totals()]));
}
pub(crate) fn done(output: &crate::codegen::CodegenOutput) {
    if let Some(path) = std::env::var_os("MIR_OUTPUT") {
        std::fs::write(path, format!("{output:?}")).unwrap()
    }
    if log() {
        event(|| json!(["end", totals()]));
        DATA.with_borrow(|v| {
            std::fs::write(
                std::env::var_os("MIR_LOG").unwrap(),
                serde_json::to_vec(&v.events).unwrap(),
            )
            .unwrap()
        });
    }
}
