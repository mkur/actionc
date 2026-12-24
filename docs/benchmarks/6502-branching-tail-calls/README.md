# Branching tail calls on MIR6502

The [before measurements](before.csv) use the clean compiler at
`139b610b` and the [neutral fixture](../../../fixtures/runtime/branching_tail_calls.act).
This isolates the pending local compiler changes from the experiment.
The four Toolkit SORT hashes also match the earlier
[audit controls](../6502-sort/matrix.csv). All measurements use the modern
optimized entry-reachable link at `$3000` with the default error handler.

Run [measure.py](measure.py) from the root with a release compiler directory
and a fresh output directory. It compares tracing on and off, selects the
final MIR snapshot, and assembles both LF and CRLF listings with MADS.
Counts for each dispatcher come from that snapshot. Compiler work counts
include discarded trials. XEX and entry files feed the ignored
[placement tests](../../../tools/vm-runtime-tests/tests/placement_trials.rs).

```sh
cargo build --locked --release --bin actionc --bin actionc-emit
work=$(mktemp -d)
python3 docs/benchmarks/6502-branching-tail-calls/measure.py target/release "$work/images" > "$work/results.csv"
ACTIONC_PLACEMENT_IMAGES="$work/images" cargo test --locked --release \
  --manifest-path tools/vm-runtime-tests/Cargo.toml --test placement_trials \
  -- --ignored --nocapture --test-threads=1
```
