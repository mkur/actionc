# Branching tail calls on MIR6502

**Optimized builds save 46 bytes on cartridge and 44 bytes standalone
in both SORT demos.** The [neutral control](../../../fixtures/runtime/branching_tail_calls.act)
shrinks from 278 to 250 bytes on both runtimes. Only SORT changes in the
[28-image comparison](matrix.csv). This is a MIR6502 cleanup. The calling
convention, parameter placement, frames and source programs stay the same.

| Image | XEX before → after | Sort cycles before → after | Saved cycles | Reduction |
|---|---:|---:|---:|---:|
| DM1 cartridge | 3,900 → 3,854 | 3,156,669 → 3,056,517 | 100,152 | 3.17% |
| DM1 standalone | 4,689 → 4,645 | 3,207,387 → 3,113,661 | 93,726 | 2.92% |
| DM2 cartridge | 2,250 → 2,204 | 201,528 → 198,942 | 2,586 | 1.28% |
| DM2 standalone | 2,663 → 2,619 | 203,154 → 200,772 | 2,382 | 1.17% |

DM1 totals combine both 500-byte sorts. DM2 times the 40-string sort
without disk I/O. [Individual clocks](cycles.csv) run from routine entry
to the instruction following the caller's JSR.

## What survived final selection

Each of the eight Compare and three Swap exits loses two loads, LDX
and LDY, saving four bytes per exit and six cycles per visit.
Compare shrinks from 111 to 79 bytes. Swap shrinks from 43 to 29
bytes on cartridge and 59 to 47 standalone.
The separate A load and the fourth argument transfers remain intact.
The 15,621 DM1 visits and 397 DM2 visits explain all reload savings.
Cartridge Swap also loses STY, saving another three cycles for each of
2,142 or 68 swaps. The measured deltas need no branch or alignment
adjustment.

The [audit's xy experiment](../6502-sort/README.md#1-preserve-x-and-y-through-tail-calls)
deleted all four stores by hand. Its 52-byte target assumes that no other
code observes those saved bytes. The [production proof](../../MIR6502_LATE_CLEANUP_DESIGN.md#branching-tail-calls)
keeps the following limits.

* SORT uses runtime providers outside the whole-program read proof
  (`unbound-provider`). Both Compare and Swap keep X at `$E1` because
  the overlapping homes lack a complete privacy proof. Standalone
  Swap also keeps Y at `$E2` for that reason.
* Compare's `$A2` is private, but some comparison targets use other
  homes. They provide no guaranteed overwrite of that byte on every arm.
* Every cartridge Swap target writes Y to `$A2` in its initial stores.
  No earlier operation can see the saved byte, so this one store can go.
  Both neutral dispatchers qualify for the full read proof on both runtimes.

The [before](before.csv) and [after](after.csv) rows record hashes,
selected snapshots, per-routine counts and total compiler work. The
`capture_attempts` field lists distinct routine ID, byte, outcome,
private-home proof and unexposed-range proof across attempts. A 0
denotes insufficient evidence. Final capture counts show which stores
remain. Each of the six images requires two additional cleanup emissions
and eight additional inner probes. Materializations and placement trials
stay fixed.

## Compile time

All 24 other images retain their hashes and work counts. TN uses three
materializations, 22 emissions and 132 probes on each runtime. Mr. Robot
uses five materializations, 39 emissions and 312 probes. Each SORT image
moves from eight emissions to ten and from 32 probes to 40.

The full matrix includes single wall times collected while the test
suites ran. After those workers exited, I repeated the untraced release
command twice per compiler, reversing the order in the second pair.
These are the means in seconds from the [paired runs](timings.csv).
Each output matched its saved XEX. Two runs give only an estimate on
this host. Small differences can be noise.

| Source | Cartridge before → after | Standalone before → after |
|---|---:|---:|
| SORT DM1 | 0.839 → 0.986 | 0.909 → 1.025 |
| SORT DM2 | 0.420 → 0.507 | 0.462 → 0.541 |
| TN | 2.835 → 2.830 | 2.756 → 2.763 |
| Mr. Robot | 7.134 → 7.136 | 7.336 → 7.505 |

## Execution checks

The [ABI test](../../../tools/vm-runtime-tests/tests/branching_tail_calls.rs)
checks all five neutral exits with carry clear and set, two origins
(`$3000` and `$41C7`), and both runtimes. Each configuration makes
280 calls. It checks the destination, incoming A/X/Y and `$A3`, SP,
return byte, memory effects and continuation.

Both sets of unmodified SORT images passed the full DM1 random-output
test. Each of the eight images passed 96 byte or string boundary cases,
including empty input, page crossings, duplicates, stack and memory
guards, and string pointer permutations. Four more calls per image enter
QuickSort with the same globals that SortC and SortI would set. This
covers both orders on CARD and INT values across the sign boundary in
the linked code, even though linking omitted those two public wrappers.

## Reproduction

The [before measurements](before.csv) use the clean compiler at
`139b610b` and the [neutral fixture](../../../fixtures/runtime/branching_tail_calls.act).
This isolates the pending local compiler changes from the experiment.
The four Toolkit SORT hashes also match the earlier
[audit controls](../6502-sort/matrix.csv). The six controls use the modern
optimized entry-reachable link at `$3000` with the default error handler.

Run [measure.py](measure.py) from the root with a release compiler directory
and a fresh output directory. It compares tracing on and off, selects the
final MIR snapshot, and assembles both LF and CRLF listings with MADS.
Counts for each dispatcher come from that snapshot. Compiler work counts
include discarded trials. XEX, entry and label files feed the ignored
[placement tests](../../../tools/vm-runtime-tests/tests/placement_trials.rs).

```sh
cargo build --locked --release --bin actionc --bin actionc-emit
work=$(mktemp -d)
python3 docs/benchmarks/6502-branching-tail-calls/measure.py target/release "$work/images" > "$work/results.csv"
ACTIONC_PLACEMENT_IMAGES="$work/images" cargo test --locked --release \
  --manifest-path tools/vm-runtime-tests/Cargo.toml --test placement_trials --test branching_tail_calls \
  -- --ignored --nocapture --test-threads=1
```

For the baseline use the compiler at `139b610b` and the neutral fixture
added in `aa9fcd77`. The optimized compiler is `81c79731` with
`enable_branching_tail_call_forwarding` enabled in
[`Mir6502Config::optimized`](../../../src/mir6502/passes.rs).
Use this directory's driver for both compilers. The MADS labels accompany
the XEX files so the word tests follow each image's actual addresses.
The ignored [SORT inventory](../../../src/mir6502/late_cleanup/branching/tests.rs)
also compares the selected dispatchers against the independent edit on
the control program.

Run the following in each compiler checkout for the broader comparison,
setting `out` to a fresh absolute directory. Use the same toolchain and
leave `ACTIONC_MIR6502_PEEPHOLES` unset.

```sh
cargo build --locked --release --bin actionc --bin actionc-emit
python3 docs/benchmarks/6502-codegen-refresh/images.py "$out"
cp target/release/actionc-emit "$out/"
```

Pass the two directories to the [comparison driver](../6502-sargs-joint/measure.py)
from the root of the optimized checkout. It checks every traced and
untraced compile against its linked image. The `generic_bytes` column
identifies the older [generic SArgs control](../6502-break/matrix.csv).
Compare the `before` and `after` rows for this change.

```sh
python3 docs/benchmarks/6502-sargs-joint/measure.py "$before" "$after" > matrix.csv
cargo test --locked --release --lib sort_dispatch_inventory -- --ignored
```
