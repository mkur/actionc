# MIR6502 register-value reuse qualification

24 December 2026 · [Design](../../MIR6502_REGISTER_VALUE_REUSE_DESIGN.md)
· [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_REGISTER_VALUE_REUSE_IMPLEMENTATION_PLAN.md)
· [30 paired images](images.csv) · [Linked executions](linked.csv)
· [Compiler timings](timing.csv)

**Enable register-value reuse in `Mir6502Config::optimized()` on both
runtimes.** Five edits saved nine bytes in each benchmark image.
Standalone fell from 5,717 to 5,708 bytes and cartridge from 5,003
to 4,994. BSORT and both sieves ran faster at both tested origins.
The other 28 images were byte-identical. The default configuration
leaves the extension off, as does disabling any of its three parent
switches for peepholes, late private-store cleanup and late register reuse.

## Linked execution

The [VM runner](../6502-loop-layout/measure.rs) measured the linked
procedure in each listing. Local cycles include the JSR to a fill helper
and exclude its body. The runner adds taken-branch page penalties omitted
by the pinned VM. [py65](../6502-loop-layout/check_cycles.py) checks this
total independently. These are CPU cycles without DMA or interrupts.

| Routine at `$2000` | Runtime | Bytes | Control | Selected | Saved |
|---|---|---:|---:|---:|---:|
| BSORT | Standalone | 72 → 69 | 1,919,387 | 1,789,847 | 129,540 (6.75%) |
| BSORT | Cartridge | 72 → 69 | 1,983,903 | 1,886,494 | 97,409 (4.91%) |
| SIEVE1028 | Standalone | 159 → 156 | 7,443,326 | 7,003,856 | 439,470 (5.90%) |
| SIEVE1028 | Cartridge | 159 → 156 | 7,443,986 | 7,004,516 | 439,470 (5.90%) |
| SIEVE1899 | Standalone | 177 → 174 | 13,749,666 | 13,299,606 | 450,060 (3.27%) |
| SIEVE1899 | Cartridge | 177 → 174 | 13,536,716 | 13,086,656 | 450,060 (3.32%) |

* **BSORT** keeps the compared left byte in A on the swap path.
  Removing the indexed reload saves four cycles on 32,385 swaps.
  The cartridge build saves the full 129,540 cycles in isolation.
  The two shorter sieves move its no-swap branch from `$2FFE` to
  `$2FF8` in the combined build. The next PC `$2FFA` and target
  `$3007` span a page, costing one cycle on each of 32,131 taken
  branches. With either sieve rule alone or both together, the
  unchanged BSORT pays this cost without the swap saving. All 36
  results at this origin agree with the [listing experiment](../6502-loop-layout/register-reuse.csv).
* **SIEVE1028 and SIEVE1899** each eliminate `LDA #0` after paged-Y
  setup and use `TYA` in place of a low-byte read. SIEVE1028 consumes
  Y inside the word addition. SIEVE1899 uses an explicit transfer.
  Two cycles for the immediate and one for the low byte give three
  cycles per mark. The VM checked 146,490 and 150,020 marking writes,
  the bitmaps after each pass and the counts. It also checked the
  65,025 BSORT writes in order, guards and stack balance.
  SIEVE1899 retained its 11,790 empty marking entries.

| Routine at `$20F2` | Standalone cycles | Cartridge cycles |
|---|---:|---:|
| BSORT | 1,919,387 → 1,789,847 | 2,016,034 → 1,789,847 |
| SIEVE1028 | 7,444,226 → 7,004,756 | 7,882,076 → 7,442,606 |
| SIEVE1899 | 14,079,826 → 13,479,746 | 13,536,716 → 13,086,656 |

Each side selected layout again at `$20F2`. The smaller image removes
96,647 taken-branch page penalties in cartridge BSORT and 150,020 in
standalone SIEVE1899. The other four savings match the removed reads.

## Workloads outside the three kernels

The [graphics checks](../6502-codegen-refresh/graphics.py) found one
small regression. Standalone `BENCH.LIPSUM.WriteGraphics8` row 23
rose from 116,541 to 116,548 cycles. The nine-byte shift moves the
`SYSLIB::MultB` loop branch from `$3608` to `$35FF`. Its next PC is
`$3601` and its target is `$35F7`, adding seven cycles for seven taken
branches. Row 0 and both cartridge rows tied. All four bitmaps matched.
We accept the seven cycles here given the measured savings in the
same image. A different origin can change the tradeoff.

* Standalone Mr. Robot practice matched all 320,576 state bytes for
  each 64-tick run. Play and draw totaled 293,753 cycles with an empty
  room and 664,656 with four enemies. Peaks stayed at 5,639 and 11,518.
* Boing and Lander matched the first frame and next 119 updates on both
  runtimes. Lander's two drawing probes matched their expected pixels.
  TN `SwapWin` stayed at 1,020 cycles on cartridge and 874 standalone.
* [Other probes](../6502-loop-layout/workloads.py) matched TN startup
  and padding, KALSCOPE graphics setup, Plasma display lists and Bobs
  row offsets, shifted images and display lists. They use the
  [loop-layout measurement conventions](../6502-loop-layout/qualification.md).

## Compiler work

The 30 traced builds went from **432 to 444 emissions** and from
2,362 to 2,410 inner probes. All extra work came from the two suite
images, with four inner probes per additional emission.

| Runtime | Cleanup measurements | All emissions | Inner probes |
|---|---:|---:|---:|
| Cartridge | 0 → 8 | 13 → 21 | 52 → 84 |
| Standalone | 4 → 8 | 21 → 25 | 84 → 100 |

Four existing selection attempts per runtime reached cleanup. Cartridge
previously found no dead definitions. Standalone previously measured
the control then rejected the deletion proposal before pricing it.
Both now measure a control and a grouped proposal per attempt. Each
selected image contains five edits, regardless of how often the group
was measured or replayed. Materializations, home and product trials
and layout trial counts stayed fixed. The same loop headers were
selected at the matrix origins. Repricing changed the predicted
standalone SIEVE1899 saving for header 6 from two to three cycles per
trip.

[Trace events](../../../src/mir6502/late_cleanup/register_reuse/values.rs)
separate site proofs and refusals from applied edits. In [images.csv](images.csv),
`proposed_sites` counts distinct physical edits by routine, rule and
sites. `trials` counts physical proposals, excluding replay.
`selected` counts only edits that reached the selected program.
`layout_changed` compares the ordered list of selected routine and
header IDs.

## Warm release timings

| Program | Runtime | Emissions | Inner probes | Median wall seconds | Median CPU seconds |
|---|---|---:|---:|---:|---:|
| TN | Cartridge | 23 | 138 | 3.012 → 3.000 | 3.006 → 2.997 |
| TN | Standalone | 23 | 138 | 2.950 → 2.972 | 2.946 → 2.960 |
| Mr. Robot | Cartridge | 39 | 312 | 7.327 → 7.311 | 7.302 → 7.290 |
| Mr. Robot | Standalone | 39 | 312 | 7.532 → 7.470 | 7.468 → 7.432 |

Each release compiler ran one warm-up and four measured runs per
case, alternating order. Two workers compiled without tracing and
checked every XEX against its release matrix image. We repeated the
timings after concurrent builds finished to reduce scheduling noise.
VM tests were still running. The short, overlapping timing samples and unchanged work
counts give no clear evidence of a compile-time change.

## Limits

The [range proof](../../../src/mir6502/late_cleanup/register_reuse/ranges.rs)
requires declared storage and a checked repeatable read. An immediate
predecessor can supply a bound for the first operation. Forwarding Y
requires a fixed page-aligned base and proof that neither pointer setup
nor the store can clobber the index. Direct volatile transfers exclude
their resolved bytes. An unresolved volatile footprint blocks read
reuse. A nonzero base low byte still permits the immediate deletion.

During this qualification, the earlier reload fold removed the first
load in block 4 of `BENCH.LIPSUM.WriteGraphics8` and left its fused
branch referring to the old slot. Grouped cleanup skipped such blocks
to avoid invalidating the proposal. The [subsequent repair](../../archive/implementation-plans/mir6502/MIR6502_FUSED_COMPARE_REPAIR_IMPLEMENTATION_PLAN.md)
updates the producer where the operations change, verifies the source
of the tested flag and removes that workaround. The tables here retain
the original qualification measurements.

## Verification

The [focused tests](../../../tests/mir6502_register_value_reuse.rs)
and [VM tests](../../../tools/vm-runtime-tests/tests/register_value_reuse.rs)
exercise both runtimes, including an actual store into the reloaded
byte and carry-dependent high writes. An isolated CRLF checkout passed
the new compiler, trace and VM tests. Converting the two selected
`$2000` listings to CRLF preserved reassembly, relocation and VM results.

MADS reproduced all 24 test images. For the control and combined builds
it also matched fresh CLI links at `+$0200` from each origin. The VM
and py65 agreed on all 72 local cycle totals.

The scoped release checks passed 2,768 library tests, 224 integration
tests and 663 VM tests. Eighteen additional MADS checks covered
reconstruction or relocation. The SORT composition test passed, as
did the TN and TNDBG panel and file-copy checks at `$3000` in both
runtimes.
A clean checkout of the staged compiler and tests, without the pending
work described below, passed eight focused checks and reproduced both
qualified `$2000` XEX files byte-for-byte.

## Reproduction

The control used the working tree at `dde9658f`, including pending
callee, placement, verifier and runtime-contract changes. The same
pending changes and sample sources were present for the final build.
All 30 control hashes match the [qualified loop-layout images](../6502-loop-layout/images.csv).
Use the modern MIR6502 profile and the runtimes and origins in the
[case list](../6502-constant-scaling/images.csv).

Use a fresh directory, a POSIX host, Python with assertions and py65,
MADS on PATH and the [VM dependencies and ROMs](../6502-loop-layout/README.md#reproduction).
To isolate the switch, build the release binaries with
`enable_register_value_reuse` set to false in `Mir6502Config::optimized()`
for `base` and true for `final`. Keep the remaining options fixed.
From the repository root, run the following with the switch off.
Restore the optimized setting and run `build_register_reuse_matrix final`.

```sh
a=docs/benchmarks/6502-loop-layout
b=docs/benchmarks/6502-register-value-reuse
d=build/register-value-qualification
build_register_reuse_matrix() {
    cargo build --locked --release --bin actionc --bin actionc-emit &&
    mkdir -p "$d/$1/bin" &&
    cp target/release/actionc target/release/actionc-emit "$d/$1/bin/" &&
    python3 "$b/qualify_reuse.py" "$d" --build "$1"
}
build_register_reuse_matrix base
```

With the final configuration restored, run the comparison, isolated rule
builds, independent VM check, workload probes and timings.

```sh
python3 "$b/qualify_reuse.py" "$d"
ACTIONC_REUSE_QUALIFY="$d/modes" cargo test --locked --release --lib -- --ignored register_reuse_matrix
cargo build --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --target-dir "$d/target" -p actionc-vm
rustc --edition 2024 -O -L "dependency=$d/target/release/deps" \
    --extern "actionc_vm=$d/target/release/libactionc_vm.rlib" "$a/measure.rs" -o "$d/measure"
python3 "$b/qualify_reuse.py" "$d" --measure "$d/measure"
python3 "$a/workloads.py" "$d/base" "$d/final"
python3 docs/benchmarks/6502-codegen-refresh/graphics.py "$d/base/mir6502" "$d/final/mir6502"
python3 "$b/timing.py" "$d"
```

[qualify_reuse.py](qualify_reuse.py) writes `images.csv` and `linked.csv`.
The [test-only mask](../../../src/mir6502/late_cleanup/register_reuse/values/qualification.rs)
isolates `control`, `a`, `zero`, `y`, `zero-y` and `all`. The last
mode and the control must match the corresponding release binaries
byte-for-byte in both runtimes at both origins. [timing.py](timing.py)
writes `timing.csv`. The [plan](../../archive/implementation-plans/mir6502/MIR6502_REGISTER_VALUE_REUSE_IMPLEMENTATION_PLAN.md#8-qualify-linked-builds-and-decide-the-default)
lists the backend test commands.
