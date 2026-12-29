# MIR6502 direct branches on known return bytes

29 December 2026 · [Design](../../MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md)
· [Six implementation slices](../../MIR6502_DIRECT_PREDICATE_INLINING_IMPLEMENTATION_PLAN.md)

**Keep both direct branching and the bounded overwrite proof.** The byte
and enum examples each save six bytes and six cycles versus ordinary
inlining. A guaranteed overwrite saves another 11 bytes in the Boolean
examples that have one. All 24 new Mr. Robot and TN images match their
controls. Mr. Robot still falls short of 250 source lines per second.

| Build | Compiler | Purpose |
|---|---|---|
| A | `71bf4eca` | Ordinary inlining, [previous build B](../6502-loop-registers/README.md) |
| B | `11e9cf9d` | Direct branches with every public result write |
| C | `56e9016f` | Direct branches with bounded observation checks |

## Selected code in small programs

[Disassembly and measurements](probes.csv) cover 256 inputs per
program, build and runtime. All 10,240 executions checked the result,
`$A0`, side effects, input and stack. Cartridge and standalone agreed.
Each cell gives **bytes in Main / cycles for inputs 3, 9 and all others**.
Cycles start at the linked entry and include the final `RTS`. The call
control uses C with scalar leaf inlining disabled.

| `Pick` test at `-O2`, origin `$3000` | Call | A | B | C |
|---|---|---|---|---|
| Byte, 3 or 9 | 16 / 41,37,37 | 28 / 32,25,25 | 22 / 26,19,19 | 22 / 26,19,19 |
| Enum, Red=3 or Blue=9 | 16 / 41,37,37 | 28 / 32,25,25 | 22 / 26,19,19 | 22 / 26,19,19 |
| `x=3 OR x=9` | 16 / 42,45,41 | 28 / 28,32,29 | 26 / 26,30,23 | 26 / 26,30,23 |
| Same, then overwrite `$A0` | 20 / 47,50,46 | 32 / 33,37,34 | 32 / 31,35,31 | 21 / 26,29,24 |
| Same, call `Pass` before overwrite | 23 / 65,68,64 | 35 / 51,55,52 | 35 / 49,53,49 | 24 / 44,47,42 |

For byte and enum returns the compiler removes a second `CMP #3` and
the jump to it. Each path still publishes the exact byte. A local `RTS`
makes this two bytes smaller than the [hand estimate](../../MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md#a-byte-or-enum-example).
The function remains callable. Its 14 bytes are common to all four
versions, so the linked program still grows six bytes versus the call.
The other programs likewise have identical segment sizes outside `Main`.

In the last two rows the program stores 77 unconditionally. Only C can
skip both earlier writes and their transfers. `Pass` writes a distinct
address and returns. Its side effect was checked in every run. Omitting
the writes saves five to seven cycles versus B. `writes_a0` counts
static `STA $A0` instructions in `Main`, including the final overwrite.

## Why Mr. Robot still calls Ladder

The [group decisions](decisions.csv) include both game variants.
Both have the same `-O2` deltas against the image entering inlining.
The charge is the larger of positive caller growth and positive image
growth. No group committed a charge. A predates the caller-size trace.

| Caller | Sites | Form in B and C | Charge A → B = C | Image delta A → B = C |
|---|---:|---|---:|---:|
| `TryClimb` (r30) | 4 | Value, results feed eager OR and AND | +60 → +60 | +59 → +59 |
| `Jump` (r34) | 1 | Direct Boolean | +9 → +6 | +8 → +5 |
| `Walk` (r37) | 1 | Direct Boolean | +12 → +9 | +12 → +9 |

[Linked exit costs](costs.csv) compare the old minimum with the proposed
maximum for the same destination and ordered calls. Balanced selection
requires four cycles saved per site and zero loss elsewhere. It can stop
at the first failure. The speed walk reaches all the sites. Both report
`Uncertain` for each group. Size selection rejects the occupied extent.

| Caller | Site exits, old minimum → new maximum in cycles | First failed balanced check, outside the sites |
|---|---|---|
| `TryClimb` | b0 → b1/b2 gives 88 → 80 and 87 → 78. At `-O3` b2 → b3/b4 gives 93 → 86 and 92 → 85. | b1 → b5, 13 → 18 |
| `Jump` | b4 → b5/b11 gives 26 → 13 and 27 → 14. | b7 → b8, 8 → 9 |
| `Walk` | At `-O3` b27 → b28/b29 gives 30 → 17 and 31 → 18. | b5 → b6, 19 → 24, before reaching b27 |

Each direct site saves **at least 13 cycles** on either exit in the
linked trial. The local estimates in the design use different boundaries.
The selector counts from the original block entry to its successor.
A negative lower bound on saving alone cannot establish a slowdown.
The [actual linked instructions and both bounds](trials.csv) distinguish
three cases in the full `-O3` trials. Each bounds entry lists the exit
block, minimum cycles and maximum cycles. Addresses here are those of
the inliner's images, before later layout choices.

- `Walk` loads the tile at `$6EF8`. The two direct comparisons replace
  `JSR`, `CMP #0` and `BNE`. Both exits still execute `STA $A0`.
  The earlier word decrement moves from `$6F31` to `$6F3A`. Its
  instructions and costs match on each path, 19 cycles without borrow
  and 24 with borrow. Comparing 19 to 24 loses that correspondence.
- `TryClimb` has the same issue at a 13–18 cycle decrement. Its
  second pair of calls also saves only seven guaranteed cycles per
  exit, one short of the balanced threshold for two sites.
- `Jump` changes the spring test from `BNE` to `BEQ`. The path to b8
  costs one extra cycle and the path to b9 saves one. Preserving the
  original branch layout would address this particular cost.

A more precise comparison of unchanged regions could resolve the two
decrement checks. Other regions also fail the bound in the full walk.
These measurements do not establish that any entire expansion would win.

Running all 256 tile values through those same linked site regions in
py65 gives **16–17 cycles saved** for equal inputs. Each execution
checked the stack, destination consistency and exact byte at `$A0`.
The cost proof above allows more combinations of inputs and exits.

| Site | Tile 22, call → trial | Tile 23 | Other 254 tiles |
|---|---:|---:|---:|
| `Jump` b4 | 27 → 10 | 30 → 14 | 30 → 13 |
| `Walk` b27 | 31 → 15 | 34 → 18 | 34 → 17 |

[Per-exit observation evidence](routes.csv) explains why C retains
both writes at both sites. Block and operation numbers refer to the
typed MIR before placement.

- `Jump`, byte 0, reaches address preparation in `FlexSpring`
  (r33 b0 op1). Byte 1 returns through `PlayTick` and reaches a
  variable shift in `Resolve` (r18 b7 op1). Both precede computed
  accesses outside the proved effects.
- Both `Walk` paths can reach the return at r37 b29 op0 with the byte
  still live. `MoveAcross` can return early. The proof cannot validate
  every incoming call through `PlayTick` with its `TickInput` record
  argument. The diagnostic marks the return whose continuations need
  that evidence.

## Application controls

[Images and work](images.csv) compare SHA-256, listings and counters
for all three compilers. Both games start at `$3000`. Font clearance
is measured after the last 128-byte `MACHINE.bitmap` allocation, up to
`$9800`. TN starts at `$2C00`. Identical images and listings preserve
every loaded segment, storage assignment and occupied extent.

| Case | XEX bytes `-O2` / `-O3` | XEX bytes `-Os` | Font clearance, same order |
|---|---:|---:|---:|
| Practice | 15,664 | 15,571 | 10,288 / 10,381 |
| Full game | 25,095 | 24,993 | 1,181 / 1,283 |
| TN cartridge | 9,168 | 8,832 | |
| TN standalone | 9,182 | 8,846 | |

The [7,953 paired paths](paths.csv) checked A against B across all
goals, including glyphs, rooms and movement. All states and cycles
matched. C produced identical executables. `MACHINE.PublishSlot` kept
`LDX #0`, `INX`, `CPX #8` and 698 cycles on all four tested paths.
The game retained ten early X selections across ten materializations,
with zero callee retries.

The [frame harness](../6502-loop-registers/frames.rs) also compared
A and C directly. These are identical totals over 64 frames and the
peak for one frame, from `PlayTick` through drawing to the next `Sample`.
The harness accounts for NMOS page crossings, excluding input wait
and ANTIC contention. `-O3` images equal `-O2`.

| Case | Goal | Logic | Draw | Peak |
|---|---|---:|---:|---:|
| Practice | `-O2` | 175,834 | 119,410 | 6,495 |
| Practice with four actors | `-O2` | 220,876 | 481,932 | 12,190 |
| Full room 1 | `-O2` | 219,780 | 632,848 | 14,581 |
| Practice | `-Os` | 176,626 | 120,802 | 6,531 |
| Practice with four actors | `-Os` | 221,812 | 483,838 | 12,230 |
| Full room 1 | `-Os` | 219,925 | 631,699 | 14,557 |

## Compiler work and throughput

Each game still has three inline trials, ten materializations and
one loop layout trial. At `-O2` and `-O3` there are 44 emissions and
352 / 376 internal probes for practice / full. At `-Os` there are 45
emissions and 354 / 382 probes. TN has zero inline trials, three
materializations, 24 emissions and 144 probes (25 and 150 at `-Os`).
Its counters are identical for A, B and C.

B and C reuse more of the prefix before placement. The direct form
avoids adding Boolean value trees to these callers. Private-input
misses fall from 97 / 98 to zero, with one additional routine miss.
This drops prefix executions from 511 to 415 and 526 to 429. At
`-O2` rewrite analysis builds go from 80,601 to 79,957 and 82,851
to 82,200. C adds four observation queries, 79 visited points and
two lazy reverse indexes per game compilation. TN issues no queries.

[Wall-time ranges and rates](timings.csv) and [individual runs](rounds.csv)
use the standalone CLI with no tracing or listing. Each XEX matched
its listing build. The table gives main-run median wall seconds, with
the C rate based on unrounded times.

| Case | Goal | A | B | C | C lines/s |
|---|---|---:|---:|---:|---:|
| Practice, 1,908 lines | `-O2` | 10.265 | 10.222 | 9.929 | 192.2 |
| | `-O3` | 10.533 | 10.311 | 10.254 | 186.1 |
| | `-Os` | 10.651 | 10.547 | 10.664 | 178.9 |
| Full game, 2,334 lines | `-O2` | 11.558 | 11.453 | 11.440 | 204.0 |
| | `-O3` | 11.578 | 11.506 | 11.426 | 204.3 |
| | `-Os` | 11.994 | 11.875 | 11.989 | 194.7 |
| TN cart, 2,356 lines | `-O2` | 3.335 | 3.349 | 3.334 | 706.7 |
| | `-O3` | 3.348 | 3.363 | 3.348 | 703.6 |
| | `-Os` | 3.678 | 3.679 | 3.723 | 632.8 |
| TN standalone, 2,356 lines | `-O2` | 3.287 | 3.300 | 3.295 | 715.1 |
| | `-O3` | 3.340 | 3.325 | 3.327 | 708.1 |
| | `-Os` | 3.611 | 3.633 | 3.687 | 638.9 |

In the repeated pairs, A → C medians for practice were 10.383 → 10.205 s
at `-O2`, 10.415 → 10.260 s at `-O3` and 10.692 → 10.630 s at `-Os`.
The 2.1% increase for TN standalone at `-Os` did not repeat
(3.798 → 3.795 s). Its compiler work and executable were identical.
The small timing differences give little evidence of a throughput gain.

The game needs a further **2.30 s practice / 2.10 s full** reduction
at `-O2` for 250 lines/s, or 6.11 / 6.77 s for 500 lines/s. TN exceeds
500 at every goal. The smaller proposals leave the number of complete
materializations and emissions unchanged.

## Reproduction

Apple M1 Pro, macOS, rustc 1.99.0. All three builds share the same
unrelated local changes. Match the [42 input digests](../6502-bounded-selection/inputs.csv),
including the locally spaced `room.act` and both generated
[game modules](../../../samples/mr-robot/README.md#build-and-test).
Use the retained `build/loop-registers/B` directory as A. Copy the
previous study's `inputs.csv` and its four local `.act` files to the work
directory. Build B and C with
`cargo build --locked --release --bin actionc --bin actionc-emit`
in separate trees. Copy both executables under each build letter.

Run from the repository root with Python including py65. The collectors
share the earlier [matrix](../6502-bounded-selection/matrix.py) and
[listing jobs](../6502-boolean-lowering/images.py). Use a fresh directory
for the timing logs. Keep each timing job serial.

```sh
work=build/direct-returns
study=docs/benchmarks/6502-direct-returns
timing=docs/benchmarks/6502-bounded-selection/measure.py
python3 "$study/decisions.py" "$work" A
for build in B C
do
  python3 docs/benchmarks/6502-boolean-lowering/images.py "$work" "$build"
  python3 "$study/decisions.py" "$work" "$build"
done
python3 "$timing" "$work" --builds ABC --goals O2 \
  --cases robot-standalone robot-full tn-cart tn-standalone \
  --output "$work/timing-O2.jsonl"
python3 "$timing" "$work" --builds ABC --goals O3 Os \
  --cases robot-standalone robot-full tn-cart tn-standalone \
  --output "$work/timing-other.jsonl"
python3 "$study/repeats.py" "$work"
python3 "$study/report.py" "$work" "$work/report"
python3 docs/benchmarks/6502-loop-registers/paths.py "$work" > "$work/report/paths.csv"
```

The main runs start with a warm-up (default optimization for `-O2`).
Three timed rounds rotate BCA, CAB and ABC. [Repeats](repeats.py)
start with CA and alternate order. Repeat practice at every goal and
any case where one compiler's maximum exceeds its minimum by over 5%
or C's median exceeds A's by over 2%. Two short test rebuilds overlapped
the initial practice runs at `-O3` and `-Os`. The timed repeat rounds
ran serially without concurrent builds.

For the [probe programs](probes.py), use C's library and dependencies.
Set `libs` to its `target/release/deps` directory and `rlib` to the
`libactionc-*.rlib` produced with its CLI.

```sh
rustc --edition 2024 -L dependency="$libs" --extern actionc="$rlib" \
  "$study/control.rs" -o "$work/control"
python3 "$study/probes.py" "$work" > "$work/report/probes.csv"
python3 "$study/trials.py" "$work" --collect > "$work/report/trials.csv"
```

[trials.py](trials.py) builds a private copy of C, observes both
linked images at the cost comparison in the full `-O3` run and
checks the selected XEX against C. The temporary observer uses the
routine and block IDs from this measurement. It does not participate
in any timing run. For paired frames, follow the
[frame instructions](../6502-loop-registers/README.md#reproduction)
with A and C at `-O2` and `-Os`.

## Test scope

Focused MIR6502 library checks covered Boolean recognition, comparisons,
expansion, selection, costs, callee facts and replay. Integration checks
covered enums, direct comparisons, inline CLI and phase tracing. VM
checks covered inline scalars, call predicates, comparison values,
callee facts and Mr. Robot. Source parsing and listing checks exercised
LF and CRLF. With the internal master peephole switch off, `#0` can remain an
abstract Boolean branch. The test checks preservation of that call at
the MIR boundary. The end-to-end switch check uses `>0`. Both tests
run on cartridge and standalone.

The focused suites passed 208 library, 31 integration and 49 VM tests.
Two existing opt-in arithmetic audits remained ignored. An isolated
export without the unrelated working-tree edits also passed the nine
direct inliner tests, three phase trace tests and all 21 inline scalar
and callee fact VM tests.

The wider matrix and both PAL progressions remain part of
[consolidated release qualification](../../MIR6502_GENERALIZED_BOOLEAN_LOWERING_IMPLEMENTATION_PLAN.md#consolidated-release-qualification).
