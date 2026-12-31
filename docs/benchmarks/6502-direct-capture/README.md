# Direct Action captures on standalone MIR6502

31 December 2026 · [Implementation plan](../../MIR6502_DIRECT_CAPTURE_IMPLEMENTATION_PLAN.md)
· [Previous qualification](../6502-helper-storage/README.md)
· [Original capture audit](../6502-branch-storage/RELEASE_GAP.md#1-capturing-arguments-that-release-can-discard)

Keep the change in the private `callee-first` selector. It removes all the
redundant entry stores identified by the audit. TN is now four bytes above
release. Both Mr. Robot images are smaller than release. The public default
stays unchanged.

## Complete standalone images

All sizes are linked `-O2` XEX bytes. The control includes helper-aware
storage placement. The next three columns show cumulative changes.

| Application | Release | Control | Remove stores | Forward arguments | Reuse lanes | vs control | vs release |
|---|---:|---:|---:|---:|---:|---:|---:|
| TN | 9,193 | 9,272 | 9,224 | 9,204 | 9,197 | −75 | +4 |
| Full Mr. Robot | 25,200 | 25,216 | 25,200 | 25,196 | 25,196 | −20 | −4 |
| Practice | 15,690 | 15,704 | 15,688 | 15,684 | 15,684 | −20 | −6 |

The [image hashes](images.csv) match release for the default selector at
all three goals and for scheduled `-O3` and `-Os`. Diagnostics match.
The [procedure lengths](ranges.csv) account for every changed byte,
including the total outside procedure bodies.

### Where the bytes went

- **Write-only cells.** The compiler removes 15 parameter cells in TN and
  seven in each game. A parameter with no remaining reads can lose its
  stores, including subsequent private assignments such as the pointer
  update in `Key`. A physical read of either byte keeps the whole word.
  A result store can still use a fixed return lane.
- **Forwarding.** In TN, `PrintE` passes A/X directly to `Print`.
  `PrintB`, `IsDirectory` and `IsProtected` pass A directly. In each game,
  `ROOM.Load` saves four bytes. Choosing registers at entry avoids a
  physical reload that would otherwise make the cell necessary.
  The [capture table](captures.csv) identifies each parameter, the former
  start of its cell or the registers that carry the argument.
- **Reuse.** In TN, `Window.dx` and `InputLine.maxlen` both fit at
  `$EE`. This saves five instruction bytes and two data bytes. The remaining
  difference from release is exactly `PopUp.d`. Three absolute instructions
  each cost one extra byte and the cell costs one. Release uses `$EF`.
  The [PopUp audit](POPUP.md) isolates two causes in `Range`. The
  allocator loses track of the pointer to `c` and reserves `$EF` for
  temporary storage that the generated code never uses.
- **Game totals.** The prior audit attributed a net 17 bytes to captures
  in each game. Removing only the store of `ROOM.TileAt.y` keeps `x` in
  zero page. Two shorter accesses and one fewer data byte save three more
  bytes relative to the release placement.

## Execution

The [VM comparisons](vm.csv) replayed the exact linked images. All screen,
state and stack checks passed. Figures are CPU cycles.

| Workload | Release | Control | Candidate |
|---|---:|---:|---:|
| TN panel setup, 64 files | 639,458 | 638,398 | 639,384 |
| TN window swap | 874 | 874 | 874 |
| TN copies | 35,791 / 234,339 | 36,034 / 235,430 | 35,791 / 234,355 |
| Full game play / draw | 3,669 / 9,206 | 3,683 / 9,206 | 3,659 / 9,206 |
| Four enemies, play / draw | 220,937 / 482,875 | 221,689 / 481,617 | 220,393 / 481,697 |
| Four enemies, peak frame | 12,203 | 12,196 | 12,172 |

In the [four-enemy profile](practice.csv), `PLAY.Ladder` and `PLAY.Walk`
each save 384 cycles and `ROOM.TileAt` saves 528. This accounts for all
1,296 play cycles saved against control. `PLAY.TakeItem` stays at 36,608.

Two measured paths slow down against control. Both still beat release.
A separate replay recorded the instruction addresses charged by the
[panel timer](../../../tools/vm-runtime-tests/tests/support/tn_directory.rs)
and the [game profiler](../../../tools/vm-runtime-tests/tests/mr_robot.rs).

- TN panel setup costs 986 more cycles. The timer charged 114 taken
  branches crossing a page in control, all in `Sort`. The candidate
  incurred 906 in `Sort` (642 at `$3AFB`, 264 at `$3AF5`), 256 in
  `FormatDirectoryRow` and two in `TagAll`. That adds 1,050 cycles.
  The rest of the execution saves 64.
- Four-enemy drawing costs 80 more cycles. In `MACHINE.DrawRow`, adding
  24 to the shape pointer carries 16 more times. The branch at offset
  65 costs 16 fewer cycles, while the high-byte increment at offset 67
  costs 96 more. The routine remains 362 bytes long.

## Compiler work

The [work counters](work.csv) show one shared zero-page scan, one
lowering per routine, one materialization, one layout solve, one encoding
and no recovery. TN lowers 97 routines, full Mr. Robot 101 and practice
99. Callee analysis visits increase from 6,667 to 6,677 in TN and stay
unchanged in the games. No binding trials or replays were added.

## Host time

The [timings](timing.csv) use six warmed pairs per comparison on an
Apple M4 Pro running macOS 15.8.5 and Rust 1.99.0. The order alternates.
Each run reproduced the expected bytes and diagnostics. Times include
CLI startup and file I/O. The two comparisons use separate candidate
runs. Changes below compare the medians of wall time in milliseconds.

| Application | Control | Candidate | Change | Release | Candidate | Change |
|---|---:|---:|---:|---:|---:|---:|
| TN | 593.7 | 581.3 | −2.1% | 654.6 | 587.5 | −10.3% |
| Full Mr. Robot | 1,035.7 | 1,013.2 | −2.2% | 1,463.3 | 991.1 | −32.3% |
| Practice | 895.6 | 893.3 | −0.3% | 1,301.3 | 892.6 | −31.4% |

The scheduled compiler beats release in all 18 pairs. Most of the
difference predates this change. Against the scheduled control, TN wins
all six pairs. The game timings vary in both directions. The median
paired difference in the full game is under one millisecond. The
clearest benefit of this change is smaller code and faster play.

## Reproduction

Run from the repository root with the original Mr. Robot assets and
generated graphics prepared. The [driver](qualify_captures.py) builds
release `a33860a2`, the scheduled control `28c3f18e`, store removal
`3ed4f9c4`, forwarding `17cd4e87` and the candidate `357e95d8`. It
also builds the candidate revision with the selector unset. The two
intermediate builds contribute size data only. Timing runs separately
from trace collection and VM replay.

```sh
export CAPTURE_WORK="$PWD/build/direct-capture-reproduction"
python3 -B docs/benchmarks/6502-direct-capture/qualify_captures.py
cargo test --locked --lib -- standalone_direct_capture_ standalone_callee_first_
cargo test --locked --lib -- --ignored standalone_callee_first_fixed_workloads standalone_callee_first_compare_placements standalone_callee_first_range_capture
```

The [focused checks](focused.csv) cover standalone argument order,
pointer relocation, call lifetimes, scratch, cleanup and layout.
The independent compiler replay starts from the same provisional
bindings and reruns the removal proof before checking the callers.
It compares the entire lowered program with the scheduled result.

To inspect the two timing differences, record `step.pc` when the
directory timer charges a page crossing. For four enemies, compare
the existing `cycles` arrays at each offset from the listed start of
`MACHINE.DrawRow`. These per-instruction diagnostics are separate
from the driver’s routine totals.
