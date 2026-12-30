//! Count work in the two standalone captures without enabling the trace.
use crate::{mir6502, runtime::Runtime};
use std::cell::Cell;

thread_local! {
    pub(super) static QUERIES: Cell<usize> = const { Cell::new(0) };
    pub(super) static HITS: Cell<usize> = const { Cell::new(0) };
    pub(super) static SOLVES: Cell<usize> = const { Cell::new(0) };
}

#[test]
#[ignore = "uses the two standalone captures and original packed graphics"]
fn standalone_reaching_workloads() {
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
            "{name},{size},{queries},{hits},{},{}",
            queries - hits,
            SOLVES.get()
        );
    });
}
