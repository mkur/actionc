# Branch conditions and SArgs placement on standalone MIR6502

31 December 2026 · [Design](../../MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md)
· [Implementation plan](../../MIR6502_BRANCH_CONDITION_STORAGE_IMPLEMENTATION_PLAN.md#combined-results)
· [Capture alone](../6502-sargs-placement/README.md)
· [Callee-first baseline](../6502-callee-first/README.md)

**The full game recovered 57 bytes and the lost `TakeItem` performance.**
The scheduled allocator now has enough information to keep the loop's
five locals in zero page across calls. It still lowers each routine once.
The release selector stays in place. All three experimental images remain
larger than release. The [release gap audit](RELEASE_GAP.md) traces the
remaining bytes to individual procedures and storage decisions.

## Linked sizes

The columns are complete standalone `-O2` XEX files in bytes.
“Saved” measures the combined change against the original callee-first
control. The last column compares both changes with the release compiler.

| Application | Release | Control | SArgs only | Both | Saved | Above release |
|---|---:|---:|---:|---:|---:|---:|
| TN | 9,193 | 9,393 | 9,344 | 9,324 | 69 | 131 |
| Full Mr. Robot | 25,200 | 25,351 | 25,351 | 25,294 | 57 | 94 |
| Mr. Robot practice | 15,690 | 15,876 | 15,826 | 15,769 | 107 | 79 |

The [installed homes](placements.csv) explain the changes in the
[procedure ranges](ranges.csv). The [image hashes](images.csv) match
release for every `-O3` and `-Os` combination. Building the final sources
with the selector unset reproduced all nine release images.

| Change | Procedure | Code saved | Storage saved |
|---|---|---:|---:|
| TN, SArgs | `Range` | 44 | 5 |
| TN, branches | `DrawMenu` | 18 | 2 |
| Practice, SArgs | `ARTWORK.Letter` | 40 | 10 |
| Each game, branches | `PLAY.TakeItem` | 29 | 6 |
| Each game, branches | `MACHINE.Footprint` | 9 | 3 |
| Each game, branches | `MACHINE.TitleMenu` | 5 | 2 |
| Each game, branches | `PLAY.Jump` | 2 | 1 |

The SArgs change places the frame before generating the copy. Both
affected entries retain the generic helper. The full game has no generic
copy. See the [descriptor measurements](../6502-sargs-placement/listings.csv).

## What the caller gained

In [`TakeItem`](../../../samples/mr-robot/play.act#L253-L276), one call
was blocked by a comparison in [`Covered`](../../../samples/mr-robot/play.act#L238-L250).
Another was blocked by a comparison in [`Mark`, called by `Change`](../../../samples/mr-robot/room.act#L30-L56).
Both comparisons feed a branch directly. The normal-return write scan
can exclude the Boolean stores and continue checking the other operations.
`Covered` and `Change` retain their original code sizes.

The resulting layout puts `y`, `x` and `bottom` at `$E6–$E8`, the pointer
`line` at `$E9–$EA` and `tile` at `$EB`. This removes a ten-byte pointer
copy and shortens 19 accesses. `TakeItem` returns from 246 to 217 bytes.
In TN, [`DrawMenu`](../../../samples/tn/modern/LIB.ACT#L890-L900) can
keep `menu` at `$EA–$EB` across the call to `Print`.

### Remaining unknown writes

The [query records](queries.csv) identify the first blocker for each
caller and callee. Several callers can reach the same operation. The
first three numeric columns describe the SArgs-only input before the
branch decision affects placement.

| Application | Blocked queries | Distinct first blockers | Eligible blockers | Queries reaching eligible blockers | Blocked after |
|---|---:|---:|---:|---:|---:|
| TN | 30 | 15 | 14 | 29 | 3 |
| Full game | 26 | 13 | 13 | 26 | 1 |
| Practice | 27 | 14 | 14 | 27 | 1 |

Of the 83 queries, 82 reached an eligible comparison. Five queries still
end in unknown writes. Later operations and transitive effects explain
why removing a first blocker need not make a whole routine precise.

- In TN, `Sort` calls `Fnamecmp` and `SetWin` calls `Sort`. Both reach an
  indirect comparison in `Fnamecmp`. `Attrib` calls [`Xloop`](../../../samples/tn/modern/TN.ACT#L611-L634),
  which reaches the assembly routine `Xio`.
- In each game, `Travel` reaches the indexed decrement of `fuse(i)` in
  [`Fuses`](../../../samples/mr-robot/play.act#L88-L105). This is a real write.

These counts exclude other reasons for rejecting a placement. In particular,
`PopUp` still encounters an unresolved entry at its call to `Range`.
A frame plan alone grants no preservation guarantee to a caller. The
[Getchar audit](../../BACKLOG.md#mir6502-tn-assembly-audit-for-sargs-specialization)
for replacing the generic helper is also deferred.

## Execution

All 12 [application and compiler combinations](vm.csv) passed the standalone
loader checks, including game state, stack, screen and cycle budgets.
The [practice profile](practice.csv) attributes cycles to the executing
procedure over 64 ticks. Each pair below uses the same workload.

| Cycles | Release | Control | SArgs only | Both |
|---|---:|---:|---:|---:|
| Full game play | 3,669 | 3,819 | 3,819 | 3,683 |
| Full game draw | 9,206 | 9,214 | 9,214 | 9,206 |
| Practice play, four enemies | 220,937 | 230,393 | 230,393 | 221,689 |
| Practice draw, four enemies | 482,875 | 482,721 | 482,641 | 482,081 |
| Practice `TakeItem`, four enemies | 36,608 | 45,312 | 45,312 | 36,608 |
| TN panel setup | 639,458 | 639,076 | 638,791 | 639,239 |
| TN large copy | 234,339 | 235,763 | 235,768 | 235,784 |

The 8,704 cycles recovered in `TakeItem` account for the entire reduction
in four-enemy play relative to the control. TN is mixed. Compared with
SArgs alone, panel setup costs 448 more cycles and the two copies cost
four and 16 more. The swaps stay at 882 cycles.

## Compile work

The [work counters](work.csv) show one shared ZP scan, one placement
decision, one binding and lowering per routine, one materialization,
one layout solve and one encoding on each scheduled build. There were
no binding replays, early linked trials or recoveries. The structural
and inline counts matched across the three scheduled builds.

| Application | Routines | Analysis visits, control → SArgs → both | Late relinks in each |
|---|---:|---:|---:|
| TN | 97 | 6,666 → 6,667 → 6,667 | 7 |
| Full game | 101 | 4,777 → 4,777 → 4,778 | 5 |
| Practice | 99 | 4,862 → 4,863 → 4,864 | 5 |

The observation build counts all eligible pairs before publication.
The combined build counts pairs only in bodies that use the MIR write scan.
In TN, `Handle`, `Quit` and `NavError` use the machine-code summary path,
accounting for 38 fewer recorded pairs. The five remaining queries use
the same conservative handling as before.

### Host time

The [timings](timing.csv) are six warmed pairs for each comparison,
alternating which compiler ran first. Each column gives median CLI wall
time in milliseconds, reference → combined, with a separate set of
combined runs for each reference. Tracing, VM execution and replay were
outside timed invocations. Every run reproduced the expected bytes and
diagnostics.

| Application | SArgs only → both | Control → both | Release → both | Change vs release |
|---|---:|---:|---:|---:|
| TN | 574.5 → 572.5 | 576.3 → 578.3 | 671.9 → 589.2 | −12.3% |
| Full game | 1,010.1 → 1,019.8 | 1,019.0 → 1,023.2 | 1,502.5 → 1,028.7 | −31.5% |
| Practice | 884.6 → 887.7 | 883.2 → 886.3 | 1,299.8 → 887.6 | −31.7% |

The speed advantage comes from the earlier change in compilation order.
Relative to the original callee-first control, both changes together
cost 0.3–0.4% on the medians. Practice was slower in all six pairs
against each scheduled reference. The other two cases varied in sign.

## Verification and reproduction

The [placement comparison](../../../src/mir6502/parameter_homes/initial/study.rs#L600-L644)
checks equality of the entering typed MIR, including calls, options and
pool in all scheduled variants. It also checks each XEX against the
corresponding CLI build. A [separate replay](../../../src/mir6502/selection/fixed/workload.rs#L552)
compares fresh lowering at identical bindings with normal execution
and both full and truncated tracing. This includes `PLAY.Contact` and
`ARTWORK.Player`. A test-only copy applies ordinary branch selection
to the eligible pairs to check published writes. The other summaries
are checked against the original body.

All [28 focused checks](focused.csv) passed for the two new builds,
including the unchanged reverse-copy placement assertion. The
[caller tests](../../../src/mir6502/parameter_homes/initial/study/branches.rs)
also check a live byte, clobbers in a callee and its descendant,
outgoing arguments, late edit rejection and single recovery.

| CSV label | Compiler revision | Build-time selector |
|---|---|---|
| `base` | `a33860a2` | unset |
| `control` | `a33860a2` | `callee-first` |
| `capture` | `55ed70d6` | `callee-first` |
| `observe` (trace only) | `dfb0dda6` | `callee-first` |
| `candidate` | `646af162` | `callee-first` |
| `repeat/base` | `2afb1ec7` with the comparison tests | unset |

Run the [driver](qualify_storage.py) from the repository root with the
original Mr. Robot assets prepared as in the
[previous study](../6502-callee-first/README.md#reproduction).
It uses isolated worktrees, locked release builds with the default
allocator, and `ACTIONC_MIR6502_SELECTION` at build time. The measurement
host was an Apple M4 Pro running macOS 15.8.5 and Rust 1.99.0.

The [shared CLI options](../6502-decision-order/qualify.py) use modern
standalone MIR6502. TN uses `samples/tn/modern/TN.ACT` at `$2C00`.
Both game builds use `samples/mr-robot/main.act` at `$3000`.
Full-game module paths are `build/mr-robot/original`,
`samples/mr-robot/atari` and `build/mr-robot/graphics` in that order.
Practice uses `samples/mr-robot/practice`. Set `STORAGE_WORK` to choose
the build directory. Commands regenerate the tables in this directory.

```sh
q=docs/benchmarks/6502-branch-storage/qualify_storage.py
python3 -B "$q" build images procedures vm focused
python3 -B "$q" placements work
cargo test --lib -- standalone_callee_first_
cargo test --lib -- --ignored standalone_callee_first_fixed_workloads
python3 -B "$q" timing
```
