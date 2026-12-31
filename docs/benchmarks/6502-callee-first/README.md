# Callee-first standalone measurements

[Qualification and decision](#standalone-qualification)
· [Implementation plan](../../MIR6502_CALLEE_FIRST_COMPILATION_IMPLEMENTATION_PLAN.md)
· [Previous qualification](../6502-decision-order/README.md#standalone-qualification)

**The release default stays in place.** On the M4 Pro, callee-first
compilation reduces median time from 660 to 575 ms for TN and from
1,483 to 1,001 ms for the full game. The resulting programs still cost
200 and 151 extra bytes respectively. In practice play, `TakeItem`
accounts for most of the additional cycles. See [execution](#execution)
and [host cost](#host-cost) for the controls and sample ranges.

## Replaying rejected placements

Run `cargo test --lib standalone_compiled_callee_study -- --ignored --nocapture`
from the repository root with the original game inputs prepared. The
[test](../../../src/mir6502/parameter_homes/initial/study.rs) selects
the private ordered route in memory and disables recovery. It compares
the complete output with observation on and off, then reproduces the
assigned frames from the captured typed program.

The second replay keeps the typed caller operations, requests and
liveness. It answers call queries from the lowered control. A query
record includes the retained caller, block, operation, target and first
failure. Removed and ambiguous sites have no corresponding instruction
claim. The blocker records include the individual storage objects.
Frame records distinguish the original assignment, its final installed
bytes and the alternative proposal.

| Standalone `-O2` | TN | Full Mr. Robot |
|---|---:|---:|
| Unbounded normal-return dependencies before → after | 48 → 1 | 27 → 2 |
| Extra entry-register rejections before → after | 17 → 0 | 6 → 0 |
| Routines with changed frame proposals | 24 | 9 |
| Of those, previously without resident bytes | 21 | 7 |
| Remaining unbounded indirect write dependencies | 15 | 4 |

The first two rows count the same trace events as the
[previous study](../6502-decision-order/work.csv). A more precise answer
can expose another blocker. For example, TN's `Strcpy` still has an
unresolved forwarded destination. No alternative proposal contributes
to the control image. Each one needs independent verification.

## Installing one caller frame

The study reruns the same decisions and replaces only the caller's frame.
It verifies the other bindings, the final home and independent residence
checks. A synthetic store inserted in either the callee or the caller's
setup must break the reduced example's lifetime proof.

| Routine | Recovered byte | XEX before → after | VM cycles before → after |
|---|---|---:|---:|
| Reduced `Keep` at `$41C7` | `saved` in `$A2` | 50 → 49 | 98 → 99 |
| TN `Inv` at `$2C00` | `cnt` in `$E4` | 9,590 → 9,587 | 757 → 755 |

The TN control equals the private `order` XEX built from `d7c09108`.
The reduced case costs a cycle despite being smaller. The original
workload improves on both measures. The [VM test](../../../tools/vm-runtime-tests/tests/callee_first.rs)
calls TN's initializer before timing one invocation. Both measurements
include the same call stub. It checks call arguments, stack, cursor and
the entire 960-byte screen for TN.

```sh
export ACTIONC_CALLEE_STUDY="$PWD/build/callee/cases"
cargo test --lib standalone_compiled_callee_ -- --include-ignored --nocapture
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml --test callee_first standalone_single_caller_placement -- --ignored --nocapture
```

## Named placements

Revision `f092dae2` assigns each caller using the already compiled
callees. All three applications pass the standalone VM checks. Each
has one program scan, one lowering per routine (97, 101 and 99), one
layout solve, one encoding and no recovery.

| Standalone `-O2` | `order` XEX | Named XEX | Selected cycles, `order` → named |
|---|---:|---:|---|
| TN | 9,590 | 9,393 | Large copy 235,837 → 235,763 |
| Full game | 25,489 | 25,351 | Play 3,849 → 3,819 |
| Practice | 16,014 | 15,876 | Four-actor play 231,786 → 230,393 |

The global tail still makes block-local spill decisions after the
caller is bound. For example, `TileAt` uses `$E0–$E1` there and
`MoveEnemy` must keep its values elsewhere. Reserve the lowest free
lanes up to the number of uncolored spills. The physical checks still
apply. A reviewed buffer write that depends on a staged temporary can
also lose its destination proof. Leave that caller value in ordinary
storage when the required evidence depends on staging.

## Standalone qualification

Callee-first compilation recovers
about half the size loss from early allocation. It still produces larger
programs than release and slows down several measured game paths. The
private selector remains available for further experiments.

### Placement and code size

The [comparison test](../../../src/mir6502/parameter_homes/initial/study.rs)
checks equality of the complete typed MIR, including call sites, after
structural selection and before allocation. It also checks the configuration,
shared pool and both CLI images. The [changed frames](placements.csv) count
each logical byte in its owner once. The same address can serve many owners.

| Standalone `-O2` | Routines with homes, `order` → candidate | Resident bytes | Added / lost / moved | XEX, release → `order` → candidate | Inclusive end |
|---|---:|---:|---:|---:|---|
| TN | 23 → 40 | 43 → 91 | 48 / 0 / 0 | 9,193 → 9,590 → 9,393 | $4FDC → $5169 → $50A4 |
| Full game | 29 → 33 | 82 → 105 | 23 / 0 / 5 | 25,200 → 25,489 → 25,351 | $9263 → $9384 → $92FA |
| Practice | 27 → 31 | 79 → 102 | 23 / 0 / 5 | 15,690 → 16,014 → 15,876 | $6D3D → $6E81 → $6DF7 |

The [listing ranges](ranges.csv) account for every byte. The end moves
by the exact XEX difference. TN saves 159 procedure bytes and 38 bytes
outside procedures compared with `order`. The two largest savings are
`MoveMenuBar` (35) and `InputLine` (32). Both game builds save 118
procedure bytes and 20 outside. `MoveEnemy` saves 68 bytes and
`Unpack` saves 48. `Walk` grows four bytes because its new pointer
home adds two entry stores before the original scratch copy.

The [work counters](work.csv) distinguish proposals from final frames.
Relative to release, TN loses five proposal owners and gains 14. Full
Mr. Robot and practice each lose seven and gain six. Extra entry-register
rejections fall to zero. Unbounded normal-return dependencies change
from 48 to 30 in TN, 27 to 26 in the game and 27 to 27 in practice.
The earlier study has more information because it can inspect a whole
resolved program. During allocation, one incomplete dependency can
still block a chain. A dead value can also make a placement legal despite
an unknown return effect.

Matching the [first blocking operations](blockers.csv) by routine,
block and operation index at publication accounts for all 83 unbounded
normal-return queries. In 82 cases the first blocker is a `Compare`.
One is a `CompareIndirectBytes`. Multiple queries can reach the same
producer. Both operations still define a temporary at this boundary.
[Write analysis](../../../src/mir6502/analysis/known_callees.rs#L1206-L1220)
correctly treats an unplaced temporary as unknown. The shared cleanup
can later turn a branch-only comparison into a flags producer.

An additional study moved [existing compare fusion](../../../src/mir6502/materialize/temps.rs#L1365-L1473)
just before publication. It considered only an adjacent compare and
branch and kept the usual global cleanup. It produced 9,373 / 25,294 /
15,819 bytes. [Independent lowering](../../../src/mir6502/parameter_homes/initial.rs#L218-L239)
found different instructions with identical bindings in `PLAY.Contact`
(block 5) and `ARTWORK.Player` (block 41). The experiment failed that
check and was discarded. Treat those sizes as diagnostic only. A safer
follow-up is to establish the physical write effect of the branch
condition without rewriting its producer before structural cleanup.

The remaining gaps have several causes.

- TN's `Range` still costs 44 extra bytes. Its wide capture has no
  resolved `SArgs` contract at admission. The release listing reads
  through a resident pointer, while the candidate copies the pointer
  to scratch. `DrawMenu` loses its pointer home across `Print` and
  grows 18 bytes. `PopUp` also grows 18. Even a resident pointer can
  be a loss. `Key` keeps redundant entry stores and grows 12 bytes.
- In the game, `TakeItem` cannot prove preservation across `Covered`
  and grows 29 bytes. `IndexMarkers` has 18 more absolute operations
  and `TitleRobot` has 16 more. Both lose short zero-page accesses.
  The candidate still stores `Ladder`'s incoming argument before
  comparing it. The release version compares the register directly.

### Spills and late edits

The [spill check](../../../src/mir6502/parameter_homes/spills.rs)
runs once after shared coloring and helper resolution. At that point
the physical IDs, active helper contracts and occupants of every
already-bound frame are available. Earlier publications reserve space
for remaining spills. A promotion must survive a fresh interference
check with those frames and the actual final layout. It cannot change
a named binding or initiate another lowering.

The loop fixture promotes one byte. Assembly that writes the whole
pool prevents promotion. In the three applications there are **zero**
promotions or displaced homes. The named-only and complete candidates
have identical [hashes](images.csv) and [cycles](vm.csv).

The candidate performs one shared scan, one binding and lowering per
retained routine (97 / 101 / 99), one layout solve and one encoding.
It makes no early linked comparisons, binding replays or recovery attempts.
Late optimization still needs 7 / 5 / 5 regional relinks. All 6 / 4 / 4
changed proposals checked for caller preservation passed. The two
core summary builds remain. The measured callee analysis visit counts
for release, `order` and candidate are 5,871 / 5,136 / 6,666 for TN,
5,146 / 4,446 / 4,777 for the full game and 5,214 / 4,544 / 4,862 for
practice. The same runtime helpers are bound in each comparison
(2 / 7 / 9 helpers respectively).

### Execution

All 36 [standalone loader cases](vm.csv) pass, including the state,
stack, pixel and cycle-budget checks in the applicable tests. All
`-Os` and `-O3` images match release exactly. Diagnostics agree across
selectors. The values below are 6502 cycles at `-O2`.

| Path | Release | `order` | Candidate |
|---|---:|---:|---:|
| TN panel initialization | 639,458 | 638,357 | 639,076 |
| Swap window, either direction | 874 | 882 | 882 |
| Small / large copy | 35,791 / 234,339 | 36,172 / 235,837 | 36,156 / 235,763 |
| Full game play / draw | 3,669 / 9,206 | 3,849 / 9,228 | 3,819 / 9,214 |
| Walk, three ladder paths | 250 / 256 / 427 | 253 / 256 / 433 | 259 / 262 / 439 |
| Jump, three ladder paths | 147 / 132 / 79 | 154 / 138 / 83 | 151 / 136 / 80 |
| Practice play, zero / four enemies | 175,922 / 220,937 | 185,010 / 231,786 | 185,330 / 230,393 |
| Practice draw, zero / four enemies | 119,266 / 482,875 | 119,370 / 483,537 | 119,266 / 482,721 |
| Practice peak | 6,493 / 12,203 | 6,645 / 12,390 | 6,637 / 12,346 |

The [per-routine practice measurements](practice.csv) isolate the
biggest loss. Over 64 ticks, `TakeItem` costs 45,312 cycles against
36,608 in release. That accounts for 8,704 of the 9,456 extra gameplay
cycles with four enemies. The first blocker is [`Covered`](../../../samples/mr-robot/play.act#L238-L250),
block 2, operation 8, a byte comparison against zero. The call to
`Change` also reports an incomplete write set.

More placements help the large game routines but can add work on hot
paths. The two extra `Walk` stores alone cost six cycles on every
invocation, matching the six-cycle increase on all three paths over
`order`. `Jump` now accesses one argument in zero page. The measured
frame costs include callees and page crossings. These totals do not
isolate the cycle contribution of each individual byte.

### Decision quality

The [controlled admissions](admission.csv) change the estimate gate
before the same allocator. Forcing Jump costs eight bytes and saves
19 and 22 cycles on the first two jump paths. Walk costs nine bytes and
saves 20 cycles on the play sample. Admitting both costs 17 bytes.
Both are missed opportunities to trade size for speed. No normally
accepted game inline group supplied a false-win sample. Omitting
motion saves three bytes with unchanged sampled cycles. Omitting
captured comparisons costs 11 bytes in the game and [14 in TN](tn-compares.csv).

All four [focused checks](focused.csv) from the planning study pass
with `order` and the candidate. At both origins the distant-edge test
uses 269 bytes and 122,239 cycles with inlining, versus 264 bytes and
127,872 cycles without. Cycles cover all 256 inputs at each origin. The release control fails the expected speedup.
The original `d7c09108` release also takes 127,872 cycles either way.

The additional [reverse copy case](../../../tools/vm-runtime-tests/tests/parameter_pointer_homes.rs)
exposes a placement failure in both private selectors. `CopyBytes`
takes five argument bytes. The [admission check](../../../src/mir6502/parameter_homes/admission.rs)
requires a reviewed capture beyond the four direct bytes. Both private
selectors leave `src` at $3002. Release meets the zero-page expectation.
The independent checks of overlapping and empty copies, write order
and returned pointers pass for all three builds. Keep the placement
assertion and the conservative capture requirement.

### Host cost

Apple M4 Pro, arm64, macOS 15.8.5, rustc 1.99.0 (`b940084d7`).
Each comparison has six [serial pairs](pairs.csv), alternating which
binary goes first, after warming each build. These are untraced release
CLI invocations with mimalloc, including startup and writing the XEX.
Each launch must reproduce its reference image and diagnostics.
The last column reports the median of the individual differences and
their full range. Negative savings mean slower compilation.

| Application | Control | Control median, ms | Candidate median, ms | Paired savings, ms (min to max) |
|---|---|---:|---:|---:|
| TN | Release | 660.0 | 575.3 | 84.8 (73.0 to 101.3) |
| TN | `order` | 471.2 | 565.5 | −94.6 (−98.1 to −92.8) |
| Full game | Release | 1,483.5 | 1,000.8 | 482.5 (466.6 to 494.2) |
| Full game | `order` | 981.7 | 1,000.2 | −19.1 (−21.8 to −6.1) |
| Practice | Release | 1,323.4 | 906.8 | 415.5 (401.3 to 425.3) |
| Practice | `order` | 881.7 | 899.1 | −17.9 (−23.3 to −4.4) |

The candidate beats release in every pair and meets the 0.8 s TN
and 3.0 s full-game limits. The earlier `order` build wins every pair
against the candidate. [Allocation and peak memory measurements](allocations.csv)
ran separately from the wall clock comparisons.

| Application | Allocation requests, millions, release / `order` / named / candidate | Peak RSS, MiB, same order |
|---|---|---|
| TN | 10.38 / 7.23 / 7.57 / 8.46 | 77.9 / 70.5 / 72.4 / 72.3 |
| Full game | 24.98 / 15.19 / 14.63 / 15.53 | 135.5 / 134.4 / 134.4 / 134.2 |
| Practice | 21.68 / 13.31 / 12.88 / 13.64 | 115.3 / 114.5 / 114.5 / 114.4 |

[Instrumented stage medians](phases.csv) explain the tradeoff. The
release spends 50 / 375 ms on core trials and 115 / 231 ms on binding
in TN / full game. The scheduled walk combines binding, local lowering
and publication in 58 / 118 ms. Separate spill discovery costs 15 / 29 ms
without improving these images. Checking changed late proposals against
the resident bytes costs 50 / 47 ms. Late selection and cleanup still
consume 346 / 455 ms excluding that extra check. These stage measurements
come from instrumented binaries and have their own timing overhead.

### Reproduction

Run at repository root with the original Mr. Robot graphics and packed
levels prepared. The [driver](qualify_callees.py) pins release, `order`
and `callee-first` at `5fa9ced2` and the named-only comparison at
`3b3428a8`. The latter has the same compiler sources as `f092dae2`.
Release and `order` also reproduce the original `d7c09108` standalone
`-O2` images. TN uses `samples/tn/modern/TN.ACT` at $2C00. Both game
builds use `samples/mr-robot/main.act` at $3000 with the original or
practice module paths. The shared [CLI and VM driver](../6502-decision-order/qualify.py)
supplies the same arguments and loaders for each build. All CSV outputs
go to this directory. Use a fresh work directory.

```sh
export CALLEE_WORK="$PWD/build/callee-reproduction"
q=docs/benchmarks/6502-callee-first
python3 "$q/qualify_callees.py" build-base build-order build-named build-candidate
python3 "$q/qualify_callees.py" images replay work placements allocations focused
python3 "$q/ranges.py"
python3 "$q/estimates.py"
for build in base order candidate
do
    python3 "$q/probes.py" "$build"
done
python3 "$q/probes.py" report
python3 "$q/qualify_callees.py" timed
```

[Procedure sizes and practice cycles](ranges.py) come from matching
listings and VM logs. [Admission overrides](estimates.py) and
[stage probes](probes.py) use disposable source trees. The focused
driver records the observed quality failures described above and fails
on additional failures. The individual tests keep their original
quality requirements.
