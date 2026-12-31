# MIR6502 inline profitability on matching paths

29 December 2026 · Standalone · [Plan](../../MIR6502_INLINE_PROFITABILITY_IMPLEMENTATION_PLAN.md)
· [Inline contract](../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#costed-scalar-leaf-inlining)
· [Trace fields](../../MIR6502_PHASE_TRACING.md#scalar-inlining)

At `-O2` and `-O3` the final compiler expands all six calls to
`PLAY.Ladder` in both game variants. At `-Os` it expands only the call in
`Jump`. **The final size build grows by six bytes** even though that
proposal saves one byte at the inline decision. Later parameter placement
explains the difference. All nine TN outputs match the baseline.

## Controls

| Build | Compiler | Purpose |
|---|---|---|
| A | `dfc294b8` | Rebuild of [the preceding study's C](../6502-direct-returns/README.md) |
| B | `a6292a0e` | Fixed branch pricing, unchanged regions and paired mask outcomes |
| C | `88adfa71` | Register-transfer elimination and path balances |

All nine A hashes match the prior standalone results. The [42 inputs](inputs.csv)
match across A, B and C. Four source hashes differ from the
[earlier manifest](../6502-bounded-selection/inputs.csv). They are
`samples/demoscene/plasma.act`, `samples/demoscene/unlimited-bobs.act`,
`samples/toolkit/modern/KALSCOPE.DEM` and `samples/mr-robot/room.act`.
Only the last participates in these builds. No cartridge builds or tests
are included.

## Decisions at the inline selector

The [group records](decisions.csv) contain all 54 comparisons, including
signed proposed and committed changes, exclusive allocation ends, budget
charges, outcome and final caller size. [Exit costs](costs.csv) retain
each recorded exit, its ordered calls, proof kind and credited saving.
Blank bounds in A were unavailable in that trace. A and B can stop at
the first balanced miss. C checks all exits. Both variants have the
same group decisions.

| Caller | Sites | A and B proposal, caller / image | C proposal, caller / image | C minimum site saving | C decision |
|---|---:|---:|---:|---:|---|
| TryClimb | 4 | +60 / +59 | +60 / +59 | 9 per pair | Expand except at size |
| Jump | 1 | +6 / +5 | 0 / −1 | 14 on complete paths | Expand at all goals |
| Walk | 1 | +9 / +9 | +9 / +9 | 13 | Expand except at size |

A retains every call. B expands `TryClimb` and `Walk` at balanced and
speed. At size, every growing proposal increases the occupied end and
declines. Each accepted group becomes the next comparison's baseline.
The pre-placement occupied end includes tentative homes. Final font
clearance is checked against the selected allocation below.

- **Walk.** Pairing the decrement at b5 → b6 gives 19 → 19 without
  borrow and 24 → 24 with borrow. A compared 19 with 24. The same
  proof covers both signed exits from b8, the generated join in b11,
  and the word updates in b19 and b22. No other local loss remains.
- **TryClimb.** The b1 decrement costs 13 or 18 on both sides.
  The b2 stick test has two routes separated by two cycles. Comparing
  each arm with itself raises both lower bounds from seven to nine,
  clearing the balanced requirement of eight. Each pair still computes
  both results in order, first the floor and then the adjacent tile.
  All four original result stores survive the expansion.
- **Jump.** In B, b7 → b8 costs one extra cycle and b7 → b9 saves one.
  The phase bypass has separate losses. C removes six repeated TXAs at
  b12, b14, b15, b17, b19 and b22. The transfers before the chain and
  after the coordinate updates remain. The local saving at b4 is 13
  on either exit. [Complete path balances](balances.csv) show a minimum
  of 14 cycles saved on site paths, ten after the balanced charge.
  The limiting bypass b0 → b11 → b14 → b17 → b19 → b20 → b21 → b24
  saves one cycle even after charging eight at b20 → b21. It receives
  no credit from b4.

## Executing the linked proposals

The [private observer](observe.py) keeps both byte arrays, block IDs,
origins and materialized MIR under the work directory. Its selected
`-O3` XEX files must match the unmodified compilers. [Sweeps](sweeps.csv)
compare each proposal to its own call version before subsequent selectors.
Counts are matched input pairs per build and variant. Savings below
include real branch crossings. Each row in the CSV separates the old
and new page costs.

| C comparison | Pairs | Practice cycles saved | Full game cycles saved |
|---|---:|---:|---:|
| TryClimb b0 | 131,072 | 17–21 | 17–21 |
| TryClimb b2 | 131,072 | 17–21 | 17–21 |
| Jump, eligible floor and phases 0–14 | 3,810 | 22–27 | 22–26 |
| Jump, phases 15–22 | 2,048 | 6–9 | 7–9 |
| Jump, phases 23–30 | 2,048 | 9 | 10 |
| Jump, phases 31–255 | 57,600 | 11 | 11 |
| Walk b5 | 256 | 0 | 0 |
| Walk b27 | 256 | 16–17 | 16–17 |

The [sweep](sweep.py) checks successor, stack, coordinates, motion,
stick and public byte at the next boundary. For the spring check it
stops before the selected action or the final transfer. For phases
15–255 no calls execute. The original discarded full-game proposal
reproduces savings of one and six cycles for the first two phase ranges
and a loss of one for the third. Phase 31 changes from **69 → 70** in
A to **69 → 58** in C. The same test on the final selected full-game
images gives **64 → 57** at balanced and speed, **63 → 57** at size.
The two comparisons use different parameter homes.

## Final images and execution

[Images and counters](images.csv) include SHA-256, XEX length, loaded
end and bytes free between the end of the 128-byte `MACHINE.bitmap`
allocation and `$9800`. Each listing reconstructs the complete main
segment and RUNAD vector with both LF and CRLF input.

| Standalone case | Goal | A bytes | B bytes | C bytes | C font clearance |
|---|---|---:|---:|---:|---:|
| Practice | `-O2`, `-O3` | 15,664 | 15,732 | 15,738 | 10,214 |
| Full game | `-O2`, `-O3` | 25,095 | 25,164 | 25,170 | 1,106 |
| Practice | `-Os` | 15,571 | 15,571 | 15,577 | 10,375 |
| Full game | `-Os` | 24,993 | 24,993 | 24,999 | 1,277 |
| TN | `-O2`, `-O3` | 9,182 | 9,182 | 9,182 | |
| TN | `-Os` | 8,846 | 8,846 | 8,846 | |

At the selector both `Jump` bodies cost 188 bytes and dropping the phase
home saves one image byte. Later, the call version falls to 180 bytes
when the parameters move to zero page. The expansion already keeps phase
in X. Only the stick moves, leaving 186 bytes. The original phase storage
also ceases to occupy an image byte in the call version. This accounts
for the six-byte difference between B and C at every goal. The selector
does one comparison before those changes and offers no guarantee about
the final whole-program size relative to an earlier compiler.

The retained `Ladder` entry returns the correct byte in `$A0` for all
256 inputs in all 18 game images. Size builds can jump to shared return
sequences. [Paired paths](paths.csv) check 7,953 executions each for
A → B and A → C. Glyph writes, room loads, movement, public results
and stack checks pass. `PublishSlot` keeps LDX #0, INX and CPX #8.
The path table uses **new minus old** for cycle deltas. An extra replay
with only branch page penalties disabled separates placement from other
work. No C path in this matrix is slower with those penalties disabled.

In the full game at `-O2` and `-O3`, `TryClimb` saves 17–43 cycles and
`Jump` saves 1–7. The three portal paths through `Walk` bypass the
site and cost one extra cycle. `Present` adds 2–6 cycles and `ROOM.Load`
adds up to 40. These increases all come from taken branch page crossings.

The [64-frame probe](frames.csv) measures from `PlayTick` to the next
`Sample`, including audio, drawing and actual NMOS crossings. It excludes
waiting and ANTIC contention. Practice remains within the
[VM limits](../../../tools/vm-runtime-tests/tests/mr_robot.rs#L754).
Balanced and speed give byte-identical images within each build.

| Replay | Goal | Total cycles A → C | Peak frame A → C |
|---|---|---:|---:|
| Practice | `-O2`, `-O3` | 295,244 → 295,029 | 6,495 → 6,499 |
| Four actors | `-O2`, `-O3` | 702,808 → 702,121 | 12,190 → 12,193 |
| Full room 1 | `-O2`, `-O3` | 852,628 → 849,116 | 14,581 → 14,530 |
| Practice | `-Os` | 297,428 → 296,132 | 6,531 → 6,511 |
| Four actors | `-Os` | 705,650 → 704,242 | 12,230 → 12,210 |
| Full room 1 | `-Os` | 851,624 → 850,818 | 14,557 → 14,547 |

## Compiler work

Each game has three automatic trials in the same order, zero estimated
declines, zero inline placement alternatives, ten materializations and
zero callee retries. No later group is newly reached. Two ordinary
parameter-placement evaluations remain. Each game uses 44 emissions
at balanced and speed and 45 at size. Internal probes stay at 352 / 376
for practice / full, or 354 / 382 at size. TN has zero inline trials,
three materializations and 24 emissions with 144 probes, or 25 and
150 at size. Its listings and bytes match across all builds.

C charges 84 instruction pairs across the three proposals. Only `Jump`
uses the graph fallback, with 38 edges. The caps are 1,024 instruction
pairs and 4,096 graph edges per comparison. No extra emission is needed.

[CLI timings](timing.csv) use serial release processes. Rotate A/B/C
after warm-up and take the median of three measured rounds. Validate each
XEX against the listing build. Times include process startup and writing
the executable. The last column uses the shared collector's source line
counts of 1,897 for practice, 2,323 for the full game and 2,356 for TN.

| Case | Goal | A seconds | B seconds | C seconds | C lines/s |
|---|---|---:|---:|---:|---:|
| Practice | `-O2` | 7.715 | 7.975 | 7.645 | 248.1 |
| Practice | `-O3` | 7.762 | 7.834 | 7.782 | 243.8 |
| Practice | `-Os` | 7.668 | 7.746 | 7.788 | 243.6 |
| Full game | `-O2` | 8.253 | 8.347 | 8.373 | 277.4 |
| Full game | `-O3` | 8.339 | 8.265 | 8.421 | 275.9 |
| Full game | `-Os` | 8.485 | 8.575 | 8.525 | 272.5 |
| TN | `-O2` | 2.339 | 2.341 | 2.336 | 1,008.4 |
| TN | `-O3` | 2.340 | 2.339 | 2.336 | 1,008.4 |
| TN | `-Os` | 2.561 | 2.572 | 2.562 | 919.7 |

The [repeat rule](repeat.py) rechecks A and C if a build's range exceeds
5% of its minimum or C's median exceeds A by more than 2%. Practice
`-O2` had individual times over 20 seconds, and full-game `-O3` exceeded
the spread threshold. The table keeps the first run, including outliers.
On the repeats the A → C medians were 7.254 → 7.364 seconds for practice
and 8.073 → 8.172 for the full game, increases of 1.5% and 1.2%.
The largest median increase across the initial and repeated pairs was
1.6%. Game builds do the new paired and graph work without extra inline
trials. The results show a small compile-time cost on these games.
All 124 launches, including warm-ups, matched the listing builds.

## Requested helper controls

[Atari and VBXE measurements](helpers.csv) use the same two requested
groups at `-O2`. C accepts both `SqrWide` sites and `MulFloor` at each
origin. A keeps the `MulFloor` call in the Atari build. No later group is
exposed by removing the placement retries.

| Sample | Origin | Placement trials A → C | Inline prices A → C | Emissions A → C |
|---|---|---:|---:|---:|
| Atari | `$2000` | 3 → 0 | 5 → 2 | 12 → 15 |
| Atari | `$30EB` | 2 → 0 | 4 → 2 | 17 → 15 |
| VBXE | `$2000` | 9 → 0 | 11 → 2 | 18 → 15 |
| VBXE | `$30EB` | 7 → 0 | 9 → 2 | 16 → 15 |

The Atari `$2000` winner changes later work. A has three materializations
and no parameter trial. C has four materializations and a parameter trial
with a cross-call home comparison. Six downstream emissions offset the
three removed inline retries. Both VBXE builds gain the same later
trial and remove more retries, reducing total emissions. The Atari
`$30EB` comparison already reached the parameter trial in A.

## Focused checks

The standalone runs passed 112 unit, 32 integration and 68 VM tests.

- The linked-cost and graph tests cover branch relaxation, helper
  identity and fault targets, unchanged regions, mask outcomes and
  exhausted budgets. Small graph results agree with exhaustive paths.
  Machine-value and reload tests cover joins, live flags and clobbers.
- The inliner and selection tests include ordinary and requested sites,
  disabled controls, retained bodies, winner replay and unpruned search.
  Integration targets cover the leaf CLI, phase traces, direct comparisons,
  register-value reuse, late register reuse and register-copy forwarding.
- The VM checks cover `inline_scalar`, `call_predicates`, `comparison_values`,
  `callee_facts`, `fixed_q4_12`, the three register targets and `mr_robot`.
  Q4.12 arithmetic and nonreturning division faults ran at `$2000` and
  `$30EB`. The two Mandelbrot recurrence checks at each origin compared
  inlining enabled and disabled. All nine enabled standalone MIR6502
  Mandelbrot VM tests passed, including both full framebuffer oracles.
- Tests with mixed or implicit runtimes ran from isolated copies using
  the standalone runtime explicitly. The repository test matrix is unchanged.
  Optional external MADS relocation and ignored audit runs are excluded.

## Reproduction

Use macOS or another host with `os.wait4`, Rust 1.99, Python 3.12 and
py65 1.2.0. Generate the two [full game modules](../../../samples/mr-robot/README.md#build-and-test)
from the local disk first. Run from the repository root in a fresh work
directory. The four short source files are inputs to the shared matrix
manifest. The timed builds cover only the two game variants and standalone TN.

```sh
set -eu
work=build/inline-profit
study=docs/benchmarks/6502-inline-profitability
mkdir -p "$work"
PYTHONPATH=docs/benchmarks/6502-address-across-calls python3 \
    -c 'from focused import cases; list(cases())' "$work"
for pair in A:dfc294b8 B:a6292a0e C:88adfa71
do
    build=${pair%:*}
    tree="$work/source-$build"
    mkdir -p "$work/$build" "$tree"
    git archive "${pair#*:}" | tar -xf - -C "$tree"
    cargo build --locked --manifest-path "$tree/Cargo.toml" --release \
        --bin actionc --bin actionc-emit
    cp "$tree/target/release/actionc" "$tree/target/release/actionc-emit" "$work/$build/"
    python3 "$study/collect.py" "$work" "$build"
    python3 "$study/observe.py" "$work" "$build" "$tree"
done
python3 "$study/helpers.py" "$work" "$work"
python3 "$study/sweep.py" "$work" ABC > "$work/sweeps.csv"
python3 docs/benchmarks/6502-bounded-selection/measure.py "$work" \
    --builds ABC --cases robot-standalone robot-full tn-standalone \
    --goals O2 O3 Os --output "$work/timing.jsonl"
python3 "$study/repeat.py" "$work"
python3 "$study/report.py" "$work" "$work"
```

The [collector](collect.py) reuses the listing jobs and the earlier
decision reader. The [reporter](report.py) checks the selected XEX against
its listing independently of the observer, then checks every timing hash.
Keep the [observer](observe.py) in a disposable copy. It never participates
in timing. The sweep and [final path checks](linked.py) correct py65
1.2.0's three-cycle table entry for absolute DEC (`$CE`) to six.
The extra branch replay keeps the two-versus-three cycle distinction.

For the frame and final path report, build the existing
[frame test](../6502-loop-registers/frames.rs) beside `mr_robot.rs` in
a temporary VM test tree, with the same pinned VM dependency. Pass its
compiled test executable as the third argument. The runner selects only
`paired_frames` and supplies each standalone stem via `IMAGE`.

```sh
python3 "$study/linked.py" "$work" "$work" "$frame_test_executable"
```

Keep full PAL progression and the broader release matrix in
[release qualification](../../MIR6502_GENERALIZED_BOOLEAN_LOWERING_IMPLEMENTATION_PLAN.md#consolidated-release-qualification).
