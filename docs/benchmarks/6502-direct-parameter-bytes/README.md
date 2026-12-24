# Direct use of incoming parameter bytes on MIR6502

**Both SORT demos save 45 bytes on cartridge and 27 bytes standalone.**
The [neutral fixture](../../../fixtures/runtime/direct_parameter_bytes.act)
shrinks from 456 to 418 bytes on both runtimes. The optimization changes
the operands of existing full-pointer address calculations and removes
only those entry stores that pass a separate observation check. The
[cleanup design](../../MIR6502_LATE_CLEANUP_DESIGN.md#direct-parameter-bytes-in-index-calculations)
describes the proofs. The ABI, frames and source programs stay the same.

| Image at `$3000` | XEX before → after | Sort cycles before → after | Cycles saved | Reduction |
|---|---:|---:|---:|---:|
| DM1 cartridge | 3,854 → 3,809 | 3,056,517 → 2,940,117 | 116,400 | 3.81% |
| DM1 standalone | 4,645 → 4,618 | 3,113,661 → 3,044,124 | 69,537 | 2.23% |
| DM2 cartridge | 2,204 → 2,159 | 198,942 → 198,341 | 601 | 0.30% |
| DM2 standalone | 2,619 → 2,592 | 200,772 → 200,375 | 397 | 0.20% |

The [individual clocks](cycles.csv) cover the two 500-byte sorts in
DM1 and the 40-string sort in DM2. Timing runs from the Sort entry
through its return and excludes disk I/O. The [before images](before.csv)
match the [branching controls](../6502-branching-tail-calls/after.csv).
All 22 dispatcher reload savings survive in the [after images](after.csv).

## What the comparison and swap bodies use

The [before](sites-before.csv) and [after](sites-after.csv) inventories
come from final pre-emission MIR and assembled procedure ranges. Each
number below is the saving per body and per invocation.

| Bodies | First index | Second index | Cartridge bytes / cycles | Standalone bytes / cycles |
|---|---|---|---:|---:|
| BYTE and CARD comparisons, both directions | A / X | Y / memory | 6 / 8 | 4 / 5 |
| INT comparisons, both directions | A / X | memory | 5 / 7 | 3 / 4 |
| String comparisons, both directions | memory / X | memory | 1 / 1 | 1 / 1 |
| BYTE, CARD and INT swap bodies | A / X on cartridge, memory / X standalone | memory | 3 / 4 | 1 / 1 |

A avoids an LDA. TXA and TYA replace zero-page loads without changing
carry. Both indirect reads in a sequential word load use Y, so the next
index needs the saved low byte. In the swap bodies later calculations
still need the original parameters. The separate Swap dispatcher keeps
its fourth-byte setup.

For DM1, 13,479 BYTE comparisons and 2,142 swaps explain the full change
on both runtimes. DM2 uses 329 string comparisons and 68 word swaps.
There is no residual cycle difference from layout or branch crossings.

## Why some stores remain

* Only the cartridge BYTE, CARD and INT comparisons can drop the six
  `$A0` stores. The complete read inventory encounters `unbound-provider`
  in both demos. The local proof closes both result paths at an
  independent write to `$A0`. Standalone has explicit machine reads of
  that byte in the linked runtime. DM1 includes PrintCD and PF2, and
  DM2 includes InS. The local check declines these even though the
  overlapping declarations pass the privacy check.
* `$A1` and `$A2` have no guaranteed replacement on every path. Keep the
  captures even where the register supplies the index. The INT bodies
  still read `$A2`. Swap bodies also need the saved indexes later.
* The string bodies and standalone swap bodies copy `$A3` to `$E3` via A.
  The overlapping `$E0`, `$E1` and `$E3` homes lack a complete privacy
  proof. Restoring the pair restores the original memory operands and
  leaves X available. The subsequent SCompare call receives the new
  outgoing high byte. The neutral Matching routine passes the proof,
  so it drops the pair, consumes A and X, and reads `$A3` directly.
  Its later call receives all four original argument lanes.
* The [neutral case](../../../tools/vm-runtime-tests/tests/direct_parameter_bytes.rs)
  removes 11 entry stores including the fourth-byte destination. Ten
  register substitutions save 14 bytes, the stores save 22, and the
  deleted fourth-byte load saves two. The two compiler settings, two
  runtimes, two origins, two carry states and input cases cover 1,536
  calls. The measured SORT images also passed the full DM1 output check,
  768 boundary cases and 32 CARD and INT sorts across both builds.

## Cost and placement

[Control](trials-before.csv) and [candidate](trials-after.csv) rows show
each cleanup decision. An accepted edit can belong to a placement that
later loses. The cross-call placement wins for all six images.

The initial program has no opportunity. The parameter-home placement now
has useful register operands even before a dispatcher qualifies. For
example, DM1 cartridge uses 22 register bytes in that placement and
shrinks from 4,024 to 3,981 bytes. The winning placement uses 24 and
shrinks from 3,900 to 3,809 bytes including dispatcher savings. The new
pass shares the measurement pair in the winning placement. The earlier
placement costs one additional pair, so SORT rises from 10 to 12
emissions and 40 to 48 layout probes. Neutral rises from 9 to 13
emissions because neither placement previously paid for cleanup.
No site, rejected store subset or final proof replay triggers its own
emission. Materializations and placement counts stay fixed.

The [28-image comparison](matrix.csv) found only the four SORT hash
changes. Each other build also keeps its emission and probe counts.
The matrix includes elapsed times recorded during qualification. Use
[paired untraced compiles](timings.csv) for timing comparisons. The
table gives means of two runs per compiler, reversing the compiler order
and checking the entire XEX each time.

| Program | Cartridge seconds before → after | Standalone seconds before → after |
|---|---:|---:|
| SORT DM1 | 0.982 → 1.438 | 1.042 → 1.482 |
| SORT DM2 | 0.502 → 0.774 | 0.534 → 0.796 |
| TN | 2.778 → 2.767 | 2.745 → 2.761 |
| Mr. Robot | 7.230 → 7.402 | 7.383 → 7.356 |

SORT takes about 0.44–0.46 seconds longer to compile for DM1 and
0.26–0.27 seconds longer for DM2. The extra placement measurement and
the alias and capture checks run in both demos. The timings include
rechecking the proposed edits after restoring a refused fourth-byte
copy and replaying the chosen edits on the final layout. These runs
do not isolate the cost of each analysis. Two pairs provide little
evidence for a timing change in TN or Mr. Robot.

## Placement regression found during qualification

A [repeated indexed store](../../../tools/vm-runtime-tests/tests/home_admission/indexed.rs#L113)
exposed a difference between the selected callee and the one rebuilt
for a placement trial. Cleanup removed the stores of the first word to
`$A0/$A1` in Write. The planner then offered those two bytes to a caller
that had to keep a word live across Write. Resuming the trial expanded
the stores again, so the verifier correctly refused that placement. The
fallback grew the BYTE and CARD examples by one byte.

[Cross-call planning](../../../src/mir6502/parameter_homes/cross_call.rs)
now includes the destinations of missing canonical captures in each
callee's planned writes. The [regression test](../../../tests/mir6502_direct_parameter_bytes.rs)
checks the original caller address, the new register operands, a smaller
image and the same number of cross-call trials. The existing VM test
checks both stores and the live word on both runtimes.

## Qualification

The MIR6502 unit, integration and Atari VM suites exposed the placement
failure above. After the fix, the affected compiler and VM checks passed
with the original home-admission expectation. The final compiler passed
all 170 emission and load cases and the MADS oracle's 73 cases and 284
assembled listings. The four measured images, routine labels and timings
remain valid after the placement fix. TN and TNDBG also match their
pre-change images in both runtimes.

## Reproduction

Use the compiler at `abc2d908` for the baseline and the optimized build
with `enable_direct_parameter_byte_consumption` enabled for the candidate.
The fixture and [driver](measure.py) come from this checkout for both.
Keep `ACTIONC_MIR6502_PEEPHOLES` unset. Build each compiler in its own
checkout. Set `out` to a fresh absolute directory for each build.

```sh
cargo build --locked --release --bin actionc --bin actionc-emit
python3 docs/benchmarks/6502-codegen-refresh/images.py "$out"
cp target/release/actionc target/release/actionc-emit "$out/"
```

Set `before` and `after` to those directories. From the candidate checkout
use the same MADS installation for the controls and the candidate. The
driver compares traced output to untraced output and assembles LF and
CRLF listings. It saves live entry points and labels for the
[Sort clocks](../../../tools/vm-runtime-tests/tests/placement_trials.rs)
and [boundary tests](../../../tools/vm-runtime-tests/tests/branching_tail_calls.rs).

```sh
b=docs/benchmarks/6502-direct-parameter-bytes
work=$(mktemp -d)
for build in before after
do
  if [ "$build" = before ]
  then tools="$before"
  else tools="$after"
  fi
  python3 "$b/measure.py" "$tools" "$work/$build"
  ACTIONC_PLACEMENT_IMAGES="$work/$build" cargo test --locked --release \
    --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --test placement_trials --test branching_tail_calls \
    -- --ignored --nocapture --test-threads=1
done
python3 docs/benchmarks/6502-sargs-joint/measure.py "$before" "$after" > "$work/matrix.csv"
python3 "$b/timings.py" "$before" "$after" > "$work/timings.csv"
```

Each `images.csv` supplies the corresponding `before.csv` or `after.csv`.
The other receipts come from `sites.csv`, `trials.csv` and the per-order
Sort clocks. Snapshot numbers are local to the routine filters. The
[comparison driver](../6502-sargs-joint/measure.py) uses the historical
generic SArgs size for `generic_bytes`. Compare the before and after rows
for this change. Run the separate [timing pairs](timings.py) after other
builds and tests have finished.
