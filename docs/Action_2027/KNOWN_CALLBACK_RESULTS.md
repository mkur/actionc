# Known callback results on standalone MIR6502

The compiler resolves all four library callbacks in the filter, steps
and translation drivers. Across the [32 original rows](OPTION_RESULT_LIBRARY_RESULTS.md),
20 now produce smaller images and run faster on every measured path.
The other 12 produce byte-identical XEX files. No generic instance was
added.

| Library path at -O2 | XEX before → after | VM cycles before → after | Current direct control | Current pointer control |
| --- | ---: | ---: | ---: | ---: |
| Filter and score 7 | 811 → 703 | 1020 → 892 | 389 | 647 |
| Both steps succeed | 627 → 564 | 651 → 583 | 317 | 521 |
| Translate error 134 | 560 → 503 | 594 → 529 | 360 | 529 |
| Three maps with one callback | 712 → 605 | 1468 → 1258 | — | — |

The control columns give cycles. The direct controls use one match or
sequential `?`. The handwritten pointer controls also benefit when the
target can be proved. The remaining gap to a single match includes
additional calls, tag dispatch and transfers into mutable parameter
homes. See the [per-site audit](KNOWN_CALLBACK_AUDIT.md) for the exact
frame and capture costs.

## Which calls changed

* Filter and Map each receive one callback. The handwritten pointer
  filter calls Keep directly and still reads Points after that call.
  The pointer steps routine reads Second after First. Both later reads
  stay indirect because the earlier call is an effect barrier.
* AndThen calls Second directly. The compiler proves that its normal
  returns have tag 1 or 2, including the branch that initializes the
  unused high byte through a byte pointer. This removes two range
  checks, one inside AndThen and one in its caller. The input dispatch
  still handles unknown tags. [Validity rules](../VARIANT_CASE_VALIDATION.md#known-callbacks)
  also protect results whose address escapes.
* Repeated uses of Increment resolve together. Increment and Other
  still share one indirect byte-returning Map. Wider resolves in its
  separate word-returning instance. The two-callback control is unchanged.

## Paired results

Each cell gives the new measurement. Parentheses give the change from
`b4f9387e`. XEX and code are bytes, private counts emitted compiler
capture bytes, and jumps counts static indirect sites in user routines.
Cycle values follow the same input order as the [comparison harness](../../tools/vm-runtime-tests/tests/support/option_result_cost.rs).

| Driver | Path order |
| --- | --- |
| Filter | Absent, rejected, zero, seven |
| Steps | First error, second error, success |
| Translate | Success, failure |
| Reuse | Three calls with input seven |

### -O2

| Form | XEX | Code | Private | Jumps | VM cycles |
| --- | ---: | ---: | ---: | ---: | --- |
| Filter direct | 416 | 348 | 15 | 0 | 259, 344, 389, 389 |
| Filter pointer | 520 (−60) | 399 (−54) | 19 (−6) | 1 (−1) | 467 (−23), 556 (−71), 647 (−73), 647 (−73) |
| Filter wrapped | 824 (−117) | 677 (−109) | 32 (−8) | 0 (−2) | 913 (−42), 996 (−89), 1057 (−135), 1057 (−135) |
| Filter + Map | 703 (−108) | 567 (−100) | 27 (−8) | 0 (−2) | 748 (−35), 831 (−82), 892 (−128), 892 (−128) |
| Steps nested | 614 | 523 | 32 | 0 | 207, 312, 432 |
| Steps sequential | 514 | 435 | 24 | 0 | 289, 325, 317 |
| Steps pointer | 606 | 477 | 28 | 1 | 451, 529, 521 |
| Steps wrapped | 635 (−72) | 501 (−68) | 29 (−4) | 0 (−1) | 583 (−26), 695 (−75), 687 (−75) |
| AndThen | 564 (−63) | 437 (−59) | 25 (−4) | 0 (−1) | 479 (−19), 591 (−68), 583 (−68) |
| Translate direct | 452 | 376 | 21 | 0 | 332, 360 |
| Translate pointer | 503 (−57) | 379 (−53) | 22 (−4) | 0 (−1) | 493 (−19), 529 (−65) |
| Translate wrapped | 624 (−66) | 489 (−62) | 27 (−4) | 0 (−1) | 658 (−26), 694 (−72) |
| MapError | 503 (−57) | 379 (−53) | 22 (−4) | 0 (−1) | 493 (−19), 529 (−65) |
| One callback | 605 (−107) | 479 (−99) | 17 (−8) | 0 (−1) | 1258 (−210) |
| Two callbacks | 718 | 584 | 25 | 1 | 1468 |
| Two widths | 888 (−72) | 741 (−64) | 27 (−8) | 1 (−1) | 1446 (−82) |

### -Os

| Form | XEX | Code | Private | Jumps | VM cycles |
| --- | ---: | ---: | ---: | ---: | --- |
| Filter direct | 397 | 329 | 15 | 0 | 232, 301, 363, 363 |
| Filter pointer | 506 (−60) | 385 (−54) | 19 (−6) | 1 (−1) | 445 (−23), 534 (−71), 647 (−73), 647 (−73) |
| Filter wrapped | 800 (−120) | 653 (−112) | 32 (−8) | 0 (−2) | 892 (−41), 968 (−77), 1068 (−124), 1068 (−124) |
| Filter + Map | 679 (−111) | 543 (−103) | 27 (−8) | 0 (−2) | 727 (−34), 803 (−70), 903 (−117), 903 (−117) |
| Steps nested | 521 | 432 | 30 | 0 | 265, 385, 419 |
| Steps sequential | 454 | 377 | 22 | 0 | 265, 384, 399 |
| Steps pointer | 557 | 429 | 26 | 1 | 421, 582, 597 |
| Steps wrapped | 594 (−72) | 461 (−68) | 25 (−4) | 0 (−1) | 556 (−26), 664 (−75), 679 (−75) |
| AndThen | 523 (−63) | 397 (−59) | 21 (−4) | 0 (−1) | 452 (−19), 560 (−68), 575 (−68) |
| Translate direct | 437 | 361 | 21 | 0 | 309, 360 |
| Translate pointer | 491 (−57) | 367 (−53) | 22 (−4) | 0 (−1) | 474 (−19), 529 (−65) |
| Translate wrapped | 612 (−66) | 477 (−62) | 27 (−4) | 0 (−1) | 639 (−26), 694 (−72) |
| MapError | 491 (−57) | 367 (−53) | 22 (−4) | 0 (−1) | 474 (−19), 529 (−65) |
| One callback | 577 (−107) | 451 (−99) | 17 (−8) | 0 (−1) | 1294 (−210) |
| Two callbacks | 687 | 553 | 25 | 1 | 1507 |
| Two widths | 843 (−72) | 696 (−64) | 27 (−8) | 1 (−1) | 1485 (−82) |

## Compile time and emissions

Times are milliseconds for a complete release compiler invocation,
including startup and writing the XEX. Each cell gives the median and
[min, max] for ten alternating runs after two warm-ups per compiler.
The inputs were the four unmodified
[drivers](../../fixtures/runtime/option-result), [Mr Robot](../../samples/mr-robot/main.act)
with its practice module path and [TN](../../samples/tn/modern/TN.ACT).
The reuse input contains both widths.

| Goal | Input | Baseline | With callbacks resolved | Emissions before → after |
| --- | --- | ---: | ---: | ---: |
| -O2 | Filter | 21.70 [21.00,23.01] | 21.28 [20.68,22.58] | 1 → 1 |
| -O2 | Steps | 18.18 [17.85,19.61] | 16.20 [15.48,16.62] | 1 → 1 |
| -O2 | Translate | 16.34 [15.70,18.55] | 15.86 [15.21,16.78] | 1 → 1 |
| -O2 | Reuse | 28.58 [28.20,31.42] | 28.87 [28.09,30.80] | 1 → 1 |
| -O2 | Mr Robot | 921.12 [913.22,976.91] | 923.15 [912.54,962.97] | 1 → 1 |
| -O2 | TN | 566.74 [562.69,592.63] | 567.61 [564.34,576.67] | 1 → 1 |
| -Os | Filter | 55.67 [55.02,56.75] | 55.76 [54.60,59.84] | 2 → 4 |
| -Os | Steps | 63.72 [62.55,67.61] | 47.98 [46.92,52.95] | 2 → 2 |
| -Os | Translate | 38.49 [37.92,39.66] | 36.20 [35.72,37.24] | 2 → 2 |
| -Os | Reuse | 73.49 [71.92,79.45] | 72.81 [71.40,78.46] | 4 → 4 |
| -Os | Mr Robot | 3976.89 [3789.67,4583.87] | 3954.75 [3782.12,4653.09] | 4 → 4 |
| -Os | TN | 1218.18 [1210.75,1300.34] | 1217.98 [1211.51,1306.97] | 4 → 4 |

The timing comparison used `b4f9387e` and `b498c6e4` on an Apple M4 Pro
with Rust 1.99.0. We checked the final guard for hardware reads at
`d061539a` separately against these images and work counts. Mr Robot and
TN emitted byte-identical XEX files at both goals. Their timing ranges
overlap. Steps at `-Os` saw the largest compile-time gain. The median
fell by 15.74 ms and the MIR6502 pipeline attempt count fell from 86
to 80.

The NIR change adds no trial emission. Separate `--trace-mir6502` builds
showed a change in `work.emission_invocations` only for Filter and its
wrapper at `-Os`. The two existing aggregate alternatives each triggered
a successful address-outlining attempt after direct calls became
available. In the unwrapped driver the outlines saved two and three
bytes respectively. The final image uses the latter. Pipeline attempts
stayed at 68. The 0.09 ms median increase falls within the run-to-run
spread.

## Reproduce

Use the [standalone comparison command](OPTION_RESULT_LIBRARY_RESULTS.md#reproduce)
at each revision. The harness checks output and call counts in an
instrumented build and verifies output again in the timed build. Both
versions check generic body reuse. The new version also checks indirect
site counts. Use the unmodified drivers for compile timings.

Build both executables with
`cargo build --locked --release --bin actionc --bin actionc-emit`.
Run each compiler with `--mode mir6502 --runtime standalone`, the chosen
goal and an explicit XEX path.
Collect traces separately with `actionc-emit --runtime standalone` and
the same goal. Using `--trace-max-bytes 0` retains the work counters.

## Validation

The NIR snapshots were unchanged. All 57 NIR fixtures passed the sweep.
The broader [corpus check](../../tests/nir_corpus.rs) now distinguishes
35 named-module inputs from four include fragments that depend on the
enclosing program. It checks the diagnostic for each source and verifies
the report with LF and CRLF. The public compiler and standalone VM tests
exercise the complete programs.

Focused checks covered 246 compiler unit tests, 204 integration tests
including the snapshots and corpus check, and 52 standalone VM tests.
The VM cases included argument evaluation order, distinct callbacks
sharing a generic instance, variant corruption through an opaque call
and snapshot preservation across mutations. All 64 baseline and final
release image sizes matched the corresponding VM measurements.

## Remaining cost

The strongest next candidate is the unused callback argument in a
closed receiver. At `-O2` MapError now has only three more user code
bytes than the direct control, yet its XEX is 51 bytes larger and the
failure path still costs 169 extra cycles. Its six-byte frame still
uses SArgs. Measure an internal four-byte call frame against the current
six-byte version before changing parameter passing. Preserve the public
ABI and keep dynamic callers on the original path.
