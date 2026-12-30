# Early parameter placement on standalone MIR6502

30 December 2026 · [Design](../../MIR6502_EARLY_PARAMETER_PLACEMENT_DESIGN.md)
· [Plan](../../MIR6502_EARLY_PARAMETER_PLACEMENT_IMPLEMENTATION_PLAN.md)

## Known assignments

The [replay harness](../../../src/mir6502/selection/early.rs) captures one
surviving joint choice from an independent Estimated request. Both replays
recompute the selected core, match the complete typed checkpoint and apply
the same binding. Fixed late finishes the ordinary image first. Fixed early
revises the selected core directly. Each rebind refreshes callees, resolves
helpers, validates the staged link and completes the bound program once.

### Timing decision

| Case and batch | Fixed late | Fixed early | Paired saving | Noise | Interval saving | Estimated minus early |
|---|---:|---:|---:|---:|---:|---:|
| TN 1 | 1634.1 ms | 1379.7 ms | 254.3 ms | 7.5 ms | 253.5 ms | 323.2 ms |
| TN 2 | 1641.6 ms | 1373.8 ms | 267.7 ms | 23.4 ms | 259.6 ms | 330.1 ms |
| Full game 1 | 3194.6 ms | 2604.5 ms | 568.7 ms | 17.5 ms | 574.5 ms | 661.7 ms |
| Full game 2 | 3207.4 ms | 2631.8 ms | 578.9 ms | 8.0 ms | 581.5 ms | 657.9 ms |

**Proceed to shadow discovery.** Both whole-request medians cleared the
noise threshold in both orders. The shorter interval accounts for nearly
all of the saving. The table numbers batches from 1, the CSV files from 0.
Control capture took a median 1.683 s on TN and 3.258 s on the game.
Independent checking took 112 ms and 280 ms respectively. The largest
remaining question is whether the compiler can choose and prove an
assignment without finishing the ordinary layout.

### Correctness

The [audit](../../../src/mir6502/selection/early/audit.rs) compared typed
decisions up to core selection and from assignment through all winning
links. The ordinary pass accounted for the only omitted decisions. The
untimed fresh run replayed every recorded input through independent
expansion and linking. Disabled, truncated and complete journals gave
the same result. All three paths agreed on the bound core, final MIR,
storage, block ranges, terminators, occupied end, relocations and output.
The whole-file harness also compared every compiled program, including
warnings, proofs, maps, source listings and exact XEX bytes.

| Standalone -O2 | Ordinary → placed bytes | Steps, Estimated / late / early | XEX FNV-1a 64 |
|---|---:|---:|---|
| TN at `$2C00` | 9,750 → 9,193 | 22 / 22 / 15 | `b9bedc8bcc16e6a2` |
| Full Mr. Robot at `$3000` | 26,149 → 25,200 | 21 / 21 / 15 | `9977de9d52542e68` |

The [VM loader](../../../tools/vm-runtime-tests/tests/support/selection.rs)
independently compiled and compared each distinct image with the same
capture. TN passed directory, panel, copy and menu checks. Initialization
with 64 files took 639,458 cycles. The game ended at `$9263` and passed
the first frame with 3,669 play cycles, 9,206 draw cycles and state
`[4, 109, 10, 4]`.

### Method

Apple M4 Pro, macOS 15.8.5, rustc 1.99.0. Compiler revision `285bd94c`.
The [isolated build](build.py) invokes [one private harness](measure.rs)
in release mode. Every whole-request measurement calls `compile_file`
from source with fresh request state, including optimized NIR construction
and packaging. The shorter interval starts at the selected core and
ends when the bound continuation returns. Wall time uses `Instant` and
CPU time uses the process clock. All [raw values](raw.csv) are in µs.
[Separate CLI measurements](cli.csv) include process startup and writing
the XEX. Their three-run medians were 1.705 s and 3.282 s respectively.

Each of two serial batches captures a new control, warms all three arms
and runs three paired rounds. The first measured order is repeat, early,
late, Estimated. Each round reverses that order and the second batch
reverses the first. Repeat is a second identical fixed-late request.
[Paired differences](paired.csv) subtract early from late. Noise is
the absolute difference between late and repeat. The [decision](medians.csv)
uses the median of each series within each batch. Estimated minus early
also omits discovery and some validation and is an optimistic comparison.

The capture column repeats the cost of the same single control request
for all rows in a batch. All measured arms retain one copy of the actual
placement for checking. Only capture retains the ordinary image and the
bound core. After each request the [checker](../../../src/mir6502/selection/early/replay.rs)
repeats discovery on the independent ordinary reference, checks both
layouts and strict packaged improvement, then compares outputs. This
cost is separate. Neither an ordinary map nor an acceptance result
crosses into the replay builder.

### Work

[Counts](work.csv) use separate invocations. The allocator build counts
successful Rust allocation and reallocation requests. Peak bytes are
the maximum live requested bytes above the pre-request baseline.
The work build collects counters separately from allocation and timing.
The retained candidate copy, harness and test configuration affect absolute
allocation counts. Within-study differences use identical instrumentation.

| Input and path | Requests | Peak bytes | Regional expansions | Block selections | Relinks | Callee visits | Preservation replays |
|---|---:|---:|---:|---:|---:|---:|---:|
| TN Estimated | 18,736,587 | 58,534,759 | 56 | 589 | 18 | 8,643 | 30 |
| TN fixed late | 18,023,033 | 57,722,821 | 56 | 589 | 18 | 8,424 | 30 |
| TN fixed early | 15,828,731 | 50,433,165 | 56 | 510 | 11 | 6,235 | 18 |
| Full Estimated | 34,959,529 | 108,532,249 | 75 | 1,689 | 15 | 7,668 | 25 |
| Full fixed late | 34,014,867 | 107,264,351 | 75 | 1,689 | 15 | 7,456 | 25 |
| Full fixed early | 29,412,485 | 101,181,586 | 75 | 1,321 | 9 | 5,567 | 10 |

Each request had one full materialization, form pass, layout solve,
placement and encoding, with zero sizing walks, fallbacks or full-coverage
denials. Unique and repeat charges add up to all selected blocks and
expanded routines. Accepted and rejected regional attempts plus the binding
account for every relink. No new regional attempt was admitted. TN lost
one rejection and six accepted trials. The game lost six accepted trials
and kept one rejection. Superseded block revisions fell from 34 to 11
and 109 to 37. The retained counts stayed at 31 and 50 respectively.
The fixed paths check relocation outside the request. Work on discovery
and proofs must be charged before considering adoption.

### Reproduce

Run from the repository root with the [standalone inputs and captures](../6502-procedure-compilation/README.md#procedure-builds)
available. Use a new work directory. The private executables run with
the repository root as the current directory. The report checks both
captures against the [original control digests](../6502-standalone-cost/work.csv).

```sh
export ACTIONC_PROCEDURE_CAPTURES="$PWD/build/procedure"
p=docs/benchmarks/6502-early-parameter-placement
w=$(mktemp -d)
cargo test --locked --release --lib -- standalone_early_placement --include-ignored --test-threads=1 --nocapture
python3 "$p/build.py" "$w/timed"
python3 "$p/build.py" "$w/alloc" --alloc
ACTIONC_MIR6502_SELECTION=estimated cargo build --locked --release --lib --bin actionc --target-dir "$w/target"
python3 "$p/cli.py" "$w/target/release/actionc" "$ACTIONC_PROCEDURE_CAPTURES" "$w/cli.csv"
for mode in work alloc time
do
  exe="$w/timed/probe"
  if test "$mode" = alloc
  then
    exe="$w/alloc/probe"
  fi
  PLACEMENT_MODE="$mode" "$exe" standalone_early_placement_measure --ignored --nocapture --test-threads=1 >"$w/$mode.log" 2>&1 || exit 1
done
python3 "$p/test_report.py"
python3 "$p/report.py" "$w" "$ACTIONC_PROCEDURE_CAPTURES" "$w"
```

For the two VM checks link the release library as in the
[standalone cost study](../6502-standalone-cost/study.py). Run
`standalone_selected_directory_panels_and_copy` and
`standalone_selected_full_frame` with `--ignored --exact --nocapture`,
`ACTIONC_TN_HOME_CYCLES=1` and `ACTIONC_SELECTION_IMAGE` pointing to the
corresponding `Forecast/O2` case directory.

## Inputs to discovery

The [dependency comparison](../../../src/mir6502/parameter_homes/early.rs)
uses the selected core without a map, the finished ordinary program without
a map and the same finished program with its real map. It runs after
selection with its own observer. A truncated journal and a disabled
journal gave identical decisions, counts of observed differences and
outputs. Reading these facts left the original journal unchanged.

| Fact | Available at selection | What may still change |
|---|---|---|
| Identity and exposure | Checkpoint input, ABI, typed slots, aliases, helper set, source reservations and address control | A selected input must still match its checkpoint exactly. |
| Captures and handoffs | Canonical stores and terminal consumption on the retained input | Late cleanup can erase an entry store which rebinding must restore. A proved handoff ends its lifetime at consumption. |
| Calls and scratch | Resolved helper invocations, actual entry writes, spill accesses, live lanes and callee summaries | Rewrites change call sites and conflicts. Score accesses and displaced scratch on the actual program being queried. An unknown peak gives no tie break. |
| Machine and numeric observations | Fixed addresses, decoded operands and known buffers | Symbolic operands, code locations and old inline addresses can require a physical map. Unknown indirect subtraction destinations are excluded. |
| Fixed-local sharing | Source identities and fixed lanes | Sharing checks both expansions and residual ranges. Defer when this option is enabled. |
| Cost and safety | Relative price estimates and preliminary placement | Entering homes, relocation, residence, total layout and strict savings still require evidence. |

Late rewrites changed 13 routines on TN and 24 on the game. Neither
application changed its entry parameter stores, helper calls, spill
inventory or zero-page allocation lists. Neither needed a restored
write, spill-only placement or unresolved indirect subtraction exclusion.
Fixed sharing was disabled. The whole-program pressure estimate was
unknown in both cases. TN had 500 numeric ranges before supplying the
ordinary map and 514 afterwards. The game had 460 in all three views.
These are counts including duplicates. Neither transition changed any
leaf request, handoff request or cross-call admission. Final assignment
and ranking are separate checks.

## Discovery before late rewriting

The [shadow test](../../../src/mir6502/selection/early/shadow.rs) runs
the joint allocator on the current resolved core, with the original
checkpoint input and **no map**. It has a separate observer, no placement
history, no access to the winning trial and no way to modify the live
transaction. The normal selector receives none of its results.
The test seals one complete proposed input and compares it with the
surviving input after ordinary Estimated finishes. This includes every
binding, displaced local, reserved lane, handoff and removed store.
A score estimate never authorizes placement.

The standalone release test repeats each observation on six fresh requests
after a warmup. The discovery interval includes eligibility, inventory and
assignment. The paired replay saving already excludes both discovery and
two-layout validation. To estimate time available for proofs and recovery,
subtract the median discovery cost from the paired saving on exact matches.
On misses charge discovery with no credit. The repeated invocations test
stability for each input. They are two distinct programs in total.

| Program | Exact winners | Median discovery | Remaining time in batch 1 | Remaining time in batch 2 |
|---|---:|---:|---:|---:|
| TN | 6 / 6 | 29.2 ms | 225.1 ms | 238.5 ms |
| Full game | 6 / 6 | 38.3 ms | 530.4 ms | 540.6 ms |

The [raw observations](shadow.csv) contain zero different assignments,
lost predictions, missed wins, missing prediction inputs or empty cases.
There is no miss cost on these controls. Running the same assignment
rules on the late program without its map also produced the same
proposal in each case. No admission or ranking change altered a winning
binding. The small standalone controls also checked a program without
an opportunity and unchanged work with and without a journal.

### What still requires the ordinary layout

The independent checker applies the following tests to typed storage.
Every reference to the old program includes the retained input and
its finished expansion. Each pair uses its own real map.

* [Entering homes](../../../src/mir6502/parameter_homes/physical.rs#L176)
  resolves the previous location of each protected object and checks
  numeric observations and other declarations for overlap.
* [Relocation](../../../src/mir6502/parameter_homes/physical.rs#L196)
  rechecks shared fixed lanes and indirect subtraction destinations.
  It combines numeric buffer observations from both pairs, checks
  disappearing ABI slots and matches previous records by owner, storage
  identity and byte offset. Changed bindings require address control on
  all four programs and a check of each location.
* [Numeric buffers](../../../src/mir6502/analysis/known_callees/native_writes/observations.rs#L37)
  include writes which can alias the image containing a reloaded
  pointer. Image extent and symbolic machine operands depend on final
  layout. An absent address supplies no exclusion.
* The ordinary routine inventory and packaged length are independently
  needed by the exact size comparison. A matched input or a favorable
  local ranking proves neither.

The diagnostic removes the previous source-storage inventory from a
copy of the ordinary map and reruns the real relocation check against
the bound candidate. It also counts ranges reaching the possible old
inline region at or above the load origin. These counts diagnose proof
obligations. They never select a binding or authorize a move.

| Observation at the ordinary placement boundary | TN | Full game |
|---|---:|---:|
| Storage records changing binding after expansion | 81 | 104 |
| Records needing old-location checks | 38 | 76 |
| Retained / expanded named ranges | 477 / 512 | 157 / 432 |
| Buffer ranges from the two old sources | 5 | 0 |
| Known retained ranges reaching the load origin or higher | 9 | 115 |
| Named ranges touching the actual ordinary image | 28 | 0 |
| Removed inline slots through ABI-only conversion | 0 | 0 |

Counts of ranges include repeats. The diagnostic compares frames on
**both expanded programs** because the input proposal can omit generated
helper routines. It never uses the bound image to resolve an ordinary
address.

### Decision after discovery

**Stop at milestone 2.** Both predictions matched, and both controls
still need the ordinary layout under the existing safety rules. The
remaining time estimates how much additional proof and recovery work
the experiment could afford. Production selection remains unchanged.

* TN failed relocation without the previous storage inventory. Moving
  bindings requires checking old inline addresses against buffer ranges.
  Named observations also reach into the actual image. No single exclusion
  of the load region can cover them.
* Full Mr. Robot first failed to resolve global `SymbolId(16)` in
  routine `r2`. The [indexed access check](../../../src/mir6502/parameter_homes/physical.rs#L531)
  covers both loads and stores. It uses the relocated base, the maximum
  X or Y index of 255 and the access width to detect a direct zero-page
  overlap or wraparound past `$FFFF`. The diagnostic uses `m0` as a
  placeholder here. The test identified this first missing fact. It did
  not establish which further checks would require exact addresses.

These are two concrete dependencies of the current validator. The
experiment does not rule out a more precise proof. Reopen placement
when a layout-independent storage and address-range proof can handle a
useful class, or when an inexpensive way to establish the required old
locations and image extent exists. Any such proof must still be checked
against fresh complete pairs. No provisional map, winner cache, extra
layout solve or relaxed comparison is enabled. Estimated still finishes
both images when it makes a placement trial.

To repeat discovery alone use the captures above and run

```sh
cargo test --locked --release --lib -- standalone_early_placement_shadow --include-ignored --test-threads=1 --nocapture
```

The `comparison` records report physical obligations. The `discovery`
records list the outcome and elapsed microseconds in request order.
