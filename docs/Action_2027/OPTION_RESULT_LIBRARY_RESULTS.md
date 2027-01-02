# Option and Result costs on Atari MIR6502

For a hot loop that filters and scores a digit, use a single `CASE`.
At `-O2` a successful call to `O.Map(O.Filter(...))` took 1,020 cycles
against 389 for the single match. For two dependent calls, sequential
`?` produced the smallest program at both goals. For error conversion,
`R.MapError` matched a handwritten routine taking a function pointer in
every measured column.

These are whole-driver costs for [four small programs](../../fixtures/runtime/option-result).
They include preparing arguments and observing the answer. Measure the
actual loop before applying these differences to a larger program.

## Reading the tables

* XEX is the complete standalone file in bytes. Code sums non-runtime
  routine ranges in the listing, including the driver and callbacks.
  Private counts emitted `__actionc_value_*` storage bytes. It excludes
  parameter slots, user locals, zero page and spills.
* Jumps counts indirect `JMP` sites in non-runtime routines. These are
  static sites, including ones skipped on a particular path. The remaining
  columns give VM cycles from entry to the stop address.
* Direct calls name the callback. Pointer controls pass it as a routine
  argument. Wrapped adds a user function around the library expression.
  The last implementation in each group calls the library from `Main`.
  Difference subtracts the indicated baseline from that last row.

## Filter and score

The [filter driver](../../fixtures/runtime/option-result/filter.act) uses
255 for absence, 10 for rejection, and 0 and 7 for acceptance. The
predicate runs only for present inputs. The score callback runs only
on acceptance. The baseline is the direct single match.

| Goal | Form | XEX | Code | Private | Jumps | Absent | Reject | Zero | Seven |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| -O2 | Direct CASE | 416 | 348 | 15 | 0 | 259 | 344 | 389 | 389 |
| -O2 | Pointer CASE | 580 | 453 | 25 | 2 | 490 | 627 | 720 | 720 |
| -O2 | Wrapped | 941 | 786 | 40 | 2 | 955 | 1085 | 1192 | 1192 |
| -O2 | Filter + Map | 811 | 667 | 35 | 2 | 783 | 913 | 1020 | 1020 |
| -O2 | **Difference** | +395 | +319 | +20 | +2 | +524 | +569 | +631 | +631 |
| -Os | Direct CASE | 397 | 329 | 15 | 0 | 232 | 301 | 363 | 363 |
| -Os | Pointer CASE | 566 | 439 | 25 | 2 | 468 | 605 | 720 | 720 |
| -Os | Wrapped | 920 | 765 | 40 | 2 | 933 | 1045 | 1192 | 1192 |
| -Os | Filter + Map | 790 | 646 | 35 | 2 | 761 | 873 | 1020 | 1020 |
| -Os | **Difference** | +393 | +317 | +20 | +2 | +529 | +572 | +657 | +657 |

Even with both callbacks passed by pointer, the single match saves
300 cycles on acceptance at both goals. The `-O2` listing shows a call
to `Filter`, a tag check and a two-byte transfer into the next argument
before the call to `Map`. Both callbacks still use indirect jumps.

## Two fallible calls

The [two-step driver](../../fixtures/runtime/option-result/steps.act)
returns error 41 for input 0, error 42 for 1, and success 263 for 7.
The second call runs only after the first succeeds. The baseline uses
`LET n=First(item)?` followed by `RETURN(Second(n))`. The pointer
control uses the same body with an indirect second call.

| Goal | Form | XEX | Code | Private | Jumps | First error | Second error | Success |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| -O2 | Nested CASE | 614 | 523 | 32 | 0 | 207 | 312 | 432 |
| -O2 | Sequential `?` | 514 | 435 | 24 | 0 | 289 | 325 | 317 |
| -O2 | Pointer `?` | 606 | 477 | 28 | 1 | 451 | 529 | 521 |
| -O2 | Wrapped | 707 | 569 | 33 | 1 | 609 | 770 | 762 |
| -O2 | AndThen | 627 | 496 | 29 | 1 | 498 | 659 | 651 |
| -O2 | **Difference** | +113 | +61 | +5 | +1 | +209 | +334 | +334 |
| -Os | Nested CASE | 521 | 432 | 30 | 0 | 265 | 385 | 419 |
| -Os | Sequential `?` | 454 | 377 | 22 | 0 | 265 | 384 | 399 |
| -Os | Pointer `?` | 557 | 429 | 26 | 1 | 421 | 582 | 597 |
| -Os | Wrapped | 666 | 529 | 29 | 1 | 582 | 739 | 754 |
| -Os | AndThen | 586 | 456 | 25 | 1 | 471 | 628 | 643 |
| -Os | **Difference** | +132 | +79 | +3 | +1 | +206 | +244 | +244 |

Nested matching wins on early failure at `-O2`. Sequential `?` wins on
success at both goals. The `AndThen` listing checks the incoming tag,
invokes the second function indirectly on success and checks the returned
variant. An extra wrapper costs another 80 XEX bytes and 111 cycles on
each path at both goals.

## Translate an error

The [conversion driver](../../fixtures/runtime/option-result/translate.act)
preserves success 7 and translates error 134 into 390. The baseline calls
the converter directly on failure. The pointer control and `MapError`
each call it through one indirect jump.

| Goal | Form | XEX | Code | Private | Jumps | Success | Failure |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| -O2 | Direct CASE | 452 | 376 | 21 | 0 | 332 | 360 |
| -O2 | Pointer CASE | 560 | 432 | 26 | 1 | 512 | 594 |
| -O2 | Wrapped | 690 | 551 | 31 | 1 | 684 | 766 |
| -O2 | MapError | 560 | 432 | 26 | 1 | 512 | 594 |
| -O2 | **Difference** | +108 | +56 | +5 | +1 | +180 | +234 |
| -Os | Direct CASE | 437 | 361 | 21 | 0 | 309 | 360 |
| -Os | Pointer CASE | 548 | 420 | 26 | 1 | 493 | 594 |
| -Os | Wrapped | 678 | 539 | 31 | 1 | 665 | 766 |
| -Os | MapError | 548 | 420 | 26 | 1 | 493 | 594 |
| -Os | **Difference** | +111 | +59 | +5 | +1 | +184 | +234 |

## Reuse a specialization

The [reuse driver](../../fixtures/runtime/option-result/reuse.act)
maps three times and stores three eights. One callback is the baseline.
Two different byte callbacks still require one body check and one
`Map<BYTE,BYTE>`. A word return adds a second body check and
`Map<BYTE,CARD>`. This last change also widens the result passed to the
driver. The size difference includes both effects.

| Goal | Form | XEX | Code | Private | Jumps | Cycles |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| -O2 | One callback | 712 | 578 | 25 | 1 | 1468 |
| -O2 | Two callbacks | 718 | 584 | 25 | 1 | 1468 |
| -O2 | Two widths | 960 | 805 | 35 | 2 | 1528 |
| -O2 | **Difference** | +248 | +227 | +10 | +1 | +60 |
| -Os | One callback | 684 | 550 | 25 | 1 | 1504 |
| -Os | Two callbacks | 687 | 553 | 25 | 1 | 1507 |
| -Os | Two widths | 915 | 760 | 35 | 2 | 1567 |
| -Os | **Difference** | +231 | +210 | +10 | +1 | +63 |

## Bundled modules

Moving [OPTIONS](../../embedded/modules/options.act) and
[RESULTS](../../embedded/modules/results.act) into the compiler left all
32 rows of measurements unchanged. The four drivers also produced
byte-identical XEX files at both goals. A copied release compiler built
both [examples](../../samples/option-result/README.md) without a module
path. Unused imports left the test executable byte-for-byte unchanged.

The [existing lookup order](../tutorials/MODULES.md#add-shared-module-directories)
checks embedded modules before host files. If a project already imports
a local `OPTIONS` or `RESULTS`, give that module a qualified name such
as `GAME.OPTIONS`, move its source to `game/options.act` and update its
imports to `USE GAME.OPTIONS AS O`. An alias alone cannot select a host
file with the same module name.

## Type aliases and expression syntax

The [score](../../fixtures/runtime/option-result/score-modern.act) and
[CIO reader](../../fixtures/runtime/option-result/reader-modern.act)
use transparent aliases, local openings, dotted members, a pipeline and
a bare callback. Each checks an option with `?`. The corresponding
[explicit score](../../fixtures/runtime/option-result/score-explicit.act)
and [explicit reader](../../fixtures/runtime/option-result/reader-explicit.act)
use qualified names, a call with `@Points` and an exhaustive `CASE`.

Both spellings gave the same sizes and specialization counts with
compiler `e9229753`. Each driver has one indirect jump and one specialized
routine body. The score driver uses four generic type instances and the
reader uses five. Equivalent aliases also shared one `OWN` counter in
a separate [VM check](../../tools/vm-runtime-tests/tests/option_result.rs).

| Driver | Goal | XEX | Code | Private | Cycles with explicit names and CASE | Cycles with aliases and `?` |
| --- | --- | ---: | ---: | ---: | --- | --- |
| Score | -O2 | 1355 | 1043 | 51 | 1438 / 1246 / 1106 / 1035 | 1439 / 1247 / 1105 / 1035 |
| Score | -Os | 1189 | 989 | 51 | 1267 / 1267 / 1063 / 1014 | 1268 / 1268 / 1062 / 1014 |
| Reader | -O2 | 3135 | 2702 | 105 | 2492 / 2300 / 2153 / 1834 / 1917 | 2493 / 2301 / 2152 / 1834 / 1917 |
| Reader | -Os | 2919 | 2596 | 105 | 2313 / 2313 / 2105 / 1826 / 1909 | 2314 / 2314 / 2104 / 1826 / 1909 |

Read the cycle columns from left to right. The score inputs are seven,
zero, absence and error 42. The reader inputs are `7`, `0`, `A`, EOF
and error 134. Its driver prepares a one-byte buffer or a terminal
reader state so the timing includes `CIO.NextByte` without device latency.
Each read runs once. `Points` runs once even on absence and skips
both read errors.

The option check reverses the conditional branch in `Points`. Taking
the branch on a present value costs one extra cycle. Falling through on
absence saves one cycle. Failure paths are unchanged. The counters are
absent from both timed programs.

Run the paired syntax comparison from the repository root at `e9229753`
to reproduce these figures. The current reader fixtures exercise a real
refill through a controlled CIO device, so their timings include that work.

```sh
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test option_result score_and_reader_syntax -- --nocapture
```

## Reproduce

The initial run used the compiler and sample modules at `5e37ca57`
with the [comparison harness](../../tools/vm-runtime-tests/tests/support/option_result_cost.rs).
Run from the repository root.

```sh
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --features atari-test/standalone --test option_result standalone_suite_comparisons -- --nocapture
```

Each pair uses the same compiler, origin $3000, seed at $06FF and stop
address $07F0. A separate instrumented build checks each output and both
call counts before measurement. The timed build removes the counters
and verifies the three output bytes again. The drivers use LF at `-O2`
and CRLF at `-Os`. The harness checks semantic body counts for reuse.
Byte and cycle figures are observations, with no speed thresholds.
