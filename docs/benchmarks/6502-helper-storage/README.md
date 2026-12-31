# Helper storage on standalone MIR6502

31 December 2026 · [Design](../../MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md#runtime-helper-storage)
· [Implementation plan](../../MIR6502_HELPER_STORAGE_IMPLEMENTATION_PLAN.md)
· [Previous release gap](../6502-branch-storage/RELEASE_GAP.md)
· [Lander and Printf `-Os` fallback audit](LAYOUT.md)

**Keep helper-aware placement in the private callee-first selector.**
Every arithmetic case that lost a live word now keeps it in zero page.
The three applications save 52, 78 and 65 bytes with the same helper
calls and one lowering per routine. All three are still larger than
release. The public default stays unchanged.

## Complete standalone images

All figures are `-O2` XEX bytes. The control already includes branch
placement and the local SArgs frame plan. Each column adds one feature.

| Application | Release | Control | Local arithmetic | Arithmetic in callees | With SArgs in callees | Saved vs control | Above release |
|---|---:|---:|---:|---:|---:|---:|---:|
| TN | 9,193 | 9,324 | 9,305 | 9,291 | 9,272 | 52 | 79 |
| Full Mr. Robot | 25,200 | 25,294 | 25,216 | 25,216 | 25,216 | 78 | 16 |
| Practice | 15,690 | 15,769 | 15,704 | 15,704 | 15,704 | 65 | 14 |

The [image hashes](images.csv) match release for the unset selector at
all three goals and for scheduled `-O3` and `-Os`. The final candidate
matches the combined build at `-O2`. Diagnostics are identical.
[Procedure lengths](ranges.csv) and [storage locations](homes.csv) account
for the differences. A dollar sign denotes a zero-page address and a
suffix of B denotes bytes reserved in the image.

### Where the savings came from

- **TN, local arithmetic.** `Window` recovers 13 instruction bytes and
  six data bytes. The allocator fits `x`, `y`, `dy`, `buf` and `h`.
  Once it accounts for live conflicts and existing reservations, no
  free byte remains for `dx`. That costs two instruction bytes and
  one data byte compared with release.
- **TN, arithmetic in callees.** At call 8 of 12, `SetWin` can use
  `DrawWinFrame`'s completed entry even though that routine cannot
  place its own parameters. The byte product has A/X inputs.
  `n`, `drvnum` and `panelDataOld` occupy `$E2–$E5`. This recovers
  ten instruction bytes and four data bytes. The earlier unresolved
  write through `Sort` remains.
- **TN, SArgs in callees.** Call 6 of 13 in `PopUp` now sees `Range`'s
  five-byte destination at `$EA–$EE`. The generic reverse copy remains
  in use. `spc`, `ch` and `item` recover four storage bytes and twelve
  instruction bytes. The backward branch now fits exactly at −128,
  saving a further three bytes. The store through the pointer in
  `Range` still lacks a bounded destination at block 5, operation 12.
  `d` is live across it and stays in memory, costing four bytes.
- **Full game.** `ROOM.IndexMarkers` saves 18 instruction bytes.
  `ARTWORK.DrawEnding`, `DrawLogo` and `TitleRobot` save 17, 11 and 16.
  Sixteen data bytes disappear.
- **Practice.** `ROOM.IndexMarkers` saves the same 18 instruction bytes.
  `ARTWORK.PrepareSparks` keeps seven locals through its word multiply,
  byte multiply and right shift, saving 27 instruction bytes.
  `ARTWORK.Mask` saves five more. Data shrinks by 15 bytes.

No procedure grew against the scheduled control. The prior
[argument capture accounting](../6502-branch-storage/RELEASE_GAP.md#1-capturing-arguments-that-release-can-discard)
still explains 68 TN bytes and 17 bytes in each game. Together with
`Window` (+3), `PopUp` (+4) and `InputLine` (+4), that accounts for
TN's 79 bytes. The [smaller game differences](../6502-branch-storage/RELEASE_GAP.md#4-smaller-offsets-in-the-games)
net to −1 and −3 bytes. Eliminating redundant incoming stores is a
separate problem.

## Calls and compiler work

All [22 probes](probes.csv) produced identical measurements with LF
and CRLF. Each of the 20 helper cases recovers four instruction bytes
and two storage bytes. The two native controls still make no call,
including the power-of-two division. Each traced run matched its CLI
image. The application [site comparison](sites.csv) checks the incoming
typed bodies and each routine's final helper sequence against control.
The two admission columns show the first reason for declining a routine.
Empty cells mean no admission failure was reported.

| Candidate | Retained arithmetic sites | Planned calls | Unmatched calls | Validated SArgs entries | Routines | Analysis visits | Late relinks |
|---|---:|---:|---:|---:|---:|---:|---:|
| TN | 7 | 3 | 0 | 1 | 97 | 6,667 | 7 |
| Full game | 40 | 12 | 6 | 0 | 101 | 4,778 | 5 |
| Practice | 42 | 9 | 5 | 1 | 99 | 4,864 | 5 |

Sites include native reductions. The unmatched calls are all
`InvalidVariantTag` faults, which have no successful continuation.
The arithmetic plan cannot authorize a placement across other unknown
operations. For example, both game builds still decline
`MACHINE.LoadError` on operation effects.

The [work counters](work.csv) show one shared ZP scan, one binding and
one lowering per routine, one materialization, one layout solve, one
encoding and zero recovery. No early linked trials or binding replays
were needed. Analysis visits and late relinks match control.

## Execution

The [VM comparisons](vm.csv) replayed all six builds. The screen,
state and stack checks passed. Figures below are cycles.

| Workload | Release | Control | Candidate |
|---|---:|---:|---:|
| TN panel setup, 64 files | 639,458 | 639,239 | 638,398 |
| TN window swap | 874 | 882 | 874 |
| TN copies | 35,791 / 234,339 | 36,165 / 235,784 | 36,034 / 235,430 |
| Full game play / draw | 3,669 / 9,206 | 3,683 / 9,206 | 3,683 / 9,206 |
| Four enemies, play / draw | 220,937 / 482,875 | 221,689 / 482,081 | 221,689 / 481,617 |
| Four enemies, `PLAY.TakeItem` | 36,608 | 36,608 | 36,608 |

In [practice](practice.csv), `ARTWORK.Mask` accounts for 384 of the
464 draw cycles saved and `MACHINE.DrawRow` for the other 80. The
full game's ladder measurements and practice play still trail release.
No measured execution path regressed against the scheduled control.

## Host time

The [timings](timing.csv) use six warmed pairs for each comparison on
an Apple M4 Pro running macOS 15.8.5 and Rust 1.99.0. The order alternates.
The table reports median CLI wall time in milliseconds. Each comparison
has its own candidate measurements. Each invocation reproduced its
expected image and diagnostics. Tracing and VM replay ran separately.

| Application | Control → candidate | Change | Release → candidate | Change |
|---|---:|---:|---:|---:|
| TN | 572.1 → 592.2 | +3.5% | 653.9 → 590.1 | −9.8% |
| Full game | 1,010.9 → 1,013.0 | +0.2% | 1,485.4 → 1,015.4 | −31.6% |
| Practice | 909.5 → 914.5 | +0.5% | 1,322.1 → 910.6 | −31.1% |

TN took longer than the scheduled control in all six pairs. The game
builds varied in both directions. The measured speed advantage over
release comes from the earlier work on compilation order. This change
recovers storage at a measurable compile-time cost for TN.

## Verification and reproduction

The [driver](qualify_helpers.py) pins each compiler and reuses the
[standalone setup](../6502-branch-storage/README.md#verification-and-reproduction).
The release baseline is `a33860a2` and the scheduled control is
`646af162`. The local, arithmetic caller and combined revisions are
`d9864008`, `1fab1b71` and `f7262876`. The final compiler is
`28c3f18e`, built with the selector unset and with
`ACTIONC_MIR6502_SELECTION=callee-first` at build time. An immediate
pre-change build at `b98ea7c2` and the shared selection build at
`cc79e2d2` matched the scheduled control.

Prepare the [game assets](../6502-callee-first/README.md#reproduction).
From the repository root use a fresh work directory. The script writes
the CSVs here and uses locked release builds with the default allocator.

```sh
export HELPER_WORK="$PWD/build/helper-storage-reproduction"
python3 -B docs/benchmarks/6502-helper-storage/qualify_helpers.py
cargo test --locked --lib -- standalone_callee_first_ standalone_scheduled_helper_selection divmod_fusion_rejects
cargo test --locked --lib -- --ignored standalone_callee_first_fixed_workloads standalone_callee_first_compare_placements standalone_callee_first_range_capture
```

The untraced, full and truncated trace comparisons exercise fresh
lowering at identical bindings. They compare the published facts with
independently resolved bodies. Injecting a stale binding forces one
clean recovery. A conflicting optional write fails locally. A write to
an unrelated byte passes.

The [caller tests](focused.csv) include generic reverse copying and
pointer buffers. The [arithmetic checks](arithmetic.csv) use temporary
standalone copies of the three mixed-runtime suites. One existing
listing assertion in `a_second_byte_load_preserves_word_results_across_consumers`
expects `MultB`. Balanced builds of release, control and candidate
select `MultI` and pass the numerical checks when run separately.
The driver exercises the original `MultB` assertion and all its value
checks with the speed goal for this one case. The upstream test and
public optimization defaults are unchanged.
