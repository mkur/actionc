//! Count work in the two standalone captures without enabling the trace.
use crate::{mir6502, runtime::Runtime};
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Solver,
    Compare,
    Local,
}

thread_local! {
    pub(super) static MODE: Cell<Option<Mode>> = const { Cell::new(None) };
    static QUERIES: Cell<usize> = const { Cell::new(0) };
    static HITS: Cell<usize> = const { Cell::new(0) };
    pub(super) static SOLVES: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn query(default: bool) -> bool {
    QUERIES.update(|n| n + 1);
    MODE.get().map_or(default, |mode| mode != Mode::Solver)
}

pub(super) fn compare_hit() -> bool {
    HITS.update(|n| n + 1);
    MODE.get() == Some(Mode::Compare)
}

#[test]
#[ignore = "uses the two standalone captures and original packed graphics"]
fn standalone_reaching_workloads() {
    let policy = std::env::var("ACTIONC_REACHING_STUDY").unwrap_or_else(|_| "local".into());
    MODE.set(Some(match policy.as_str() {
        "solver" => Mode::Solver,
        "compare" => Mode::Compare,
        "local" => Mode::Local,
        _ => panic!("unknown study mode {policy}"),
    }));
    mir6502::selection::fixed::workload::applications(|name, input, config, origin| {
        QUERIES.set(0);
        HITS.set(0);
        SOLVES.set(0);
        let output = mir6502::generate_output_with_config_and_runtime(
            input,
            origin,
            config,
            Runtime::Standalone,
        )
        .unwrap();
        let size = crate::codegen::format_load_file(&output).len();
        let (queries, hits) = (QUERIES.get(), HITS.get());
        println!(
            "{name},{policy},{size},{queries},{hits},{},{}",
            queries - hits,
            SOLVES.get()
        );
    });
}
