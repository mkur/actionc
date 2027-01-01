# Removing unused callback arguments on standalone MIR6502

At both `-O2` and `-Os`, MapError now finishes the failure path in 361
cycles, one cycle behind the handwritten match. Its executable is two
bytes smaller than the match. On success it takes seven fewer cycles.
The previous [direct-call optimization](KNOWN_CALLBACK_RESULTS.md)
had resolved the callback but still passed its address.

At each goal, 12 of the 16 comparison programs used SArgs before this
change. Four still use it. Ten programs got smaller and faster on every
measured path. The other six produced byte-identical XEX files.

## Where the savings come from

In the [translation driver](../../fixtures/runtime/option-result/translate.act)
the result pointer occupies A and X, and the input pointer occupies Y
and $A3. The callback address occupied $A4 and $A5. Dropping it brings
the call down to four bytes, which MIR6502 can pass directly. At `-O2`
this saves 45 bytes of SArgs runtime code, six bytes of user code and
two bytes of parameter storage.

[Linked NIR](../NIR_TARGET_SHAPE.md#internal-signatures-for-known-callbacks)
removes an unused parameter and its matching routine addresses together.
It leaves the callback routine itself callable at its original signature.
A stored callback, a second possible target or an exposed receiver keeps
the affected parameter. No generic routine is cloned.

The pointer filter still reads Points after calling Keep. It loses the
Keep argument but retains Points. The pointer steps routine reads Second
after First and keeps its original frame. In the two-width driver only
the word-returning Map loses its callback. The byte-returning Map still
serves two different callbacks and requires SArgs.

## Results

The arrows compare `b6924d57` with `55d457f9`. Single values are unchanged.
XEX sizes are bytes. Cycles use input 7 for filter, steps and reuse,
and input 134 for a translation error. The [comparison harness](../../tools/vm-runtime-tests/tests/support/option_result_cost.rs)
also checks absence, rejection, zero, both early errors and successful
translation. It checks outputs, callback counts, indirect jumps and
SArgs bindings at both goals.

| Program | -O2 XEX | -O2 cycles | -Os XEX | -Os cycles |
| --- | ---: | ---: | ---: | ---: |
| Filter direct | 416 | 389 | 397 | 363 |
| Filter pointer | 520 → 510 | 647 → 607 | 506 → 496 | 647 → 607 |
| Filter wrapped | 824 → 758 | 1057 → 721 | 800 → 734 | 1068 → 732 |
| Filter + Map | 703 → 637 | 892 → 556 | 679 → 613 | 903 → 567 |
| Steps nested | 614 | 432 | 521 | 419 |
| Steps sequential | 514 | 317 | 454 | 399 |
| Steps pointer | 606 | 521 | 557 | 597 |
| Steps wrapped | 635 → 582 | 687 → 519 | 594 → 538 | 679 → 511 |
| AndThen | 564 → 511 | 583 → 415 | 523 → 467 | 575 → 407 |
| Translate direct | 452 | 360 | 437 | 360 |
| Translate pointer | 503 → 450 | 529 → 361 | 491 → 435 | 529 → 361 |
| Translate wrapped | 624 → 571 | 694 → 526 | 612 → 556 | 694 → 526 |
| MapError | 503 → 450 | 529 → 361 | 491 → 435 | 529 → 361 |
| One callback | 605 → 536 | 1258 → 754 | 577 → 505 | 1294 → 790 |
| Two callbacks | 718 | 1468 | 687 | 1507 |
| Two widths | 888 → 877 | 1446 → 1278 | 843 → 832 | 1485 → 1317 |

## Compiler cost

Final emission counts stayed the same in all 36 comparisons, including
Mr Robot and TN. The shorter frames exposed more candidates to the
existing inliner. With `-Os`, Filter plus Map now considers inlining Keep
once for each of two aggregate layouts. It rejects both expansions
because they grow the image by three bytes and one byte respectively.
The two trials raise the number of materializations from six to eight.
The one-callback driver also goes from six to eight, with each trial
adding three bytes. The pointer filter runs one extra trial and rejects
an 11-byte increase with uncertain timing.

The [inliner](../../src/mir6502/materialize/inlining.rs) predicts three
bytes of growth for Keep in both layouts. Its separate size check cannot
estimate the growth, so both candidates proceed to layout at this revision.
The [follow-up measurements](../benchmarks/6502-early-inline-rejection/README.md)
show which trials the compiler can skip and where the same prediction
would lose a smaller image.

| Input | -O2 ms | -Os ms | -O2 emissions | -Os emissions |
| --- | ---: | ---: | ---: | ---: |
| Filter | 23.40 → 25.70 | 57.54 → 76.31 | 1 | 4 |
| Steps | 17.98 → 18.15 | 50.14 → 49.50 | 1 | 2 |
| Translate | 17.88 → 18.94 | 37.42 → 38.98 | 1 | 2 |
| One callback | 24.83 → 25.89 | 52.70 → 63.51 | 1 | 4 |
| Two widths | 32.57 → 33.17 | 76.33 → 80.40 | 1 | 4 |
| Filter pointer | 18.59 → 18.53 | 30.92 → 36.39 | 1 | 1 |
| Mr Robot | 935.29 → 941.41 | 3675.41 → 3675.96 | 1 | 4 |
| TN | 587.54 → 595.46 | 1170.12 → 1168.39 | 1 | 4 |

Times are medians of ten alternating release CLI runs after two warm-ups
per compiler on an Apple M4 Pro with Rust 1.99.0. Other work was running
on the machine, so small timing differences are inconclusive. The game
builds used the [same inputs and module paths](KNOWN_CALLBACK_RESULTS.md#compile-time-and-emissions)
as the preceding comparison. Both games produced byte-identical images
at each goal.

## Verification

Run the [standalone comparisons](OPTION_RESULT_LIBRARY_RESULTS.md#reproduce)
and collect [compiler traces](KNOWN_CALLBACK_RESULTS.md#reproduce)
separately. Use the default trace budget to inspect individual inlining
decisions. The summary counters are available with `--trace-max-bytes 0`.

All 64 release image sizes agreed with the VM measurements. The NIR
snapshots were unchanged and all 57 fixtures passed the sweep. Focused
checks passed for 248 compiler unit tests, 204 integration tests including
the snapshots, and 60 standalone VM tests. They cover shared signatures,
partial calls, callback values saved after a direct call, argument
evaluation order and word arguments that follow a removed callback.
