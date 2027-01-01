# Unsigned byte FOR loops after single evaluation

1 January 2027 · Standalone MIR6502 · [Implementation plan](../../FOR_LOOP_OPTIMIZATION_IMPLEMENTATION_PLAN.md)
· [TN size audit](TN_FOR_GROWTH.md) · [TN placement audit](TN_FOR_LIMIT.md)

**TN stayed at 9,334 bytes through `d71dc136`.** All 32 [standalone applications](../6502-standalone-release/cases.csv)
produced byte-identical `-O2` images with each combination of changes.
The [long-integer sample](../../../samples/long-integers/long-integers.act)
saved nine bytes. Two focused programs saved 24 and 29 bytes.

## What changed

* [NIR](../../../src/nir/optimizer_byte_loops.rs) removes a wrap guard
  when the counter **after the body** can take the next step safely.
  It also uses `i < n` for `i <= n-1` when the captured byte is positive
  at the subtraction. The two decisions are independent. If the body
  changes `n`, the comparison still uses its entry value.
* [MIR6502](../../../src/mir6502/materialize/byte_limits.rs) can read an
  invariant scalar parameter or local at the loop header. This removes
  a private copy. The pass checks every block of the natural loop and
  rejects calls, exposed frames, possible writes and observable reads.
* The [range solver](../../../src/nir/analysis/ranges/mod.rs) runs once
  per candidate routine outside the optimizer fixed points. It forgets
  cells stored in the backedge block to avoid simulating each step.
  Its limits remain 512 blocks, 4,096 operations and 4,096 evaluations
  per routine. Missing proofs leave the original code in place.

## Independent measurements

Each cell gives **XEX bytes / VM cycles** at `-O2`, origin `$3000`.
The two fixtures execute `Main`. For the long-integer sample the size
covers the entire program and the cycles cover `Fibonacci(47)`, which
returned 2,971,215,073. The VM runs from `$0600` through the return to
`$0605`, including `LDA #47` and `JSR`. Repeating baseline and final at
`$3080` gave the same sizes and cycles.

| Release build | [Byte limits](../../../fixtures/runtime/for_byte_limits.act) | [Byte counts](../../../fixtures/runtime/for_byte_counts.act) | Long integers |
|---|---:|---:|---:|
| Baseline `0e0e0b7b` | 296 / 28,013 | 547 / 39,156 | 3,485 / 8,720 |
| Guards alone `5b813279` | 286 / 26,965 | 535 / 35,579 | 3,485 / 8,720 |
| Storage alone | 284 / 27,743 | 547 / 39,156 | 3,476 / 8,662 |
| Both `f45e6619` | 272 / 25,930 | 535 / 35,579 | 3,476 / 8,662 |
| Both plus positive counts `d71dc136` | 272 / 25,930 | 518 / 34,775 | 3,476 / 8,662 |

For storage alone, apply the two MIR6502 files from `f45e6619` to
`12515bcf`. Use the same final fixture sources with all five compilers.
The [standalone case inputs](../6502-standalone-release/qualify.py)
supply origins, generated files and module paths for the applications.

| Routine | Instruction bytes before → after | Wrap guard | Private limit cell |
|---|---:|---|---|
| BoundedLoop | 45 → 35 | Removed | Removed |
| FullLoop | 43 → 37 | Kept | Removed |
| ChangedLoop | 56 → 50 | Removed | Kept |
| ObservedLoop | 51 → 51 | Kept | Kept |
| Sum | 63 → 46 | Removed | Removed |
| Change | 56 → 45 | Removed | Kept |
| Unchecked | 43 → 43 | Kept | Kept |
| Fibonacci | 217 → 209 | Kept | Removed |

Each removed cell also removes one absolute store and one byte of
ordinary RAM. The reused parameters stay at `$A0` in the fixtures and
`$E0` in Fibonacci. The zero-count case in `Unchecked` still wraps to
255 and runs 256 times. The volatile limit in `ObservedLoop` is read
once. Factorial keeps its capture across the multiply helper.

At both `-Os` and `-O3` the limits fixture shrank from 292 to 270 bytes,
the counts fixture from 544 to 517 and long integers from 3,485 to 3,476.
The five application images below stayed identical to their respective
baselines in all three modes.

| Application | `-O2` | `-Os` | `-O3` |
|---|---:|---:|---:|
| TN | 9,334 | 8,983 | 9,320 |
| TNDBG | 12,342 | 11,616 | 12,328 |
| Mr. Robot practice | 15,535 | 15,430 | 15,592 |
| Mr. Robot full | 24,899 | 24,707 | 24,876 |
| Kalscope | 3,857 | 3,853 | 3,853 |

## Why the application images stayed the same

A census of baseline optimized NIR counted 94 byte guard sequences with
a counter load, a guarded add and store, and a backedge to the inclusive
test. This counts repeated builds of shared routines. Of these, 56
test an endpoint of zero or 255 where the step can wrap. The other 38
have dynamic limits. None supplied a usable post-body range and none
had a direct stable local or parameter as the limit in MIR6502.

| Dynamic sites | Count | First obstacle to simplifying the limit |
|---|---:|---|
| TN and TNDBG, Window × 3, Range, Draw, Handle | 12 | Fixed-address reads lack repeatability or stability facts |
| TN and TNDBG, Path, TagAll, SetWin | 6 | Calls can write through pointers into memory that may overlap `active` |
| TN and TNDBG, Print, PrintFname, Instr | 6 | Indirect length read must remain a single read |
| TN and TNDBG, Sort and FindNext, plus TN Copy | 5 | No positive lower bound at subtraction |
| Both Mr. Robot builds, FlexSpring and Label | 4 | Addition or indirect load |
| BuildSprites, PMCreate in three images, SortDirectory | 5 | No positive lower bound at subtraction |

TNDBG's additional `Copy` guard uses a block parameter for its counter.
That shape falls outside the load and store census. The compiler leaves
it alone. No record-field or fixed-address exception was added.

TN still has 15 capture stores and 13 ordinary RAM cells. The three
Window loops share one cell. The [subsequent string read and comparison changes](TN_FOR_GROWTH.md#standalone-results-after-implementation)
saved 36 bytes with all captures retained. The [scratch reservation](TN_FOR_LIMIT.md#recommended-fix)
still displaces `PopUp.d` to `$2F44`.

## Compilation cost and checks

Median wall time in milliseconds on the M4 Pro, with one warmup per
binary followed by eight alternating pairs of release CLI runs. Each
timed output was compared with its saved image.

| Input | Baseline | Final |
|---|---:|---:|
| TN | 561.40 | 561.91 |
| Mr. Robot practice | 869.64 | 872.93 |
| Long integers | 61.27 | 61.53 |
| Byte counts | 9.32 | 9.73 |

MIR6502 traces for all eight measured inputs and all five builds showed
one materialization per compilation, unchanged routines lowered and
zero additional zero-page fallbacks, loop layout trials or inline trials.

* The NIR snapshot check, all 59 sweep fixtures and 292 filtered root
  tests passed. Raw fixtures are unchanged. The root run used the
  standalone feature and filters `nir::`, `nir_`, `byte_limits::`,
  `for_limits` and `for_steps_execute`. The unfiltered suite includes
  cartridge cases and was outside this run.
* The [standalone VM checks](../../../tools/vm-runtime-tests/tests/for_limits.rs)
  passed with LF and isolated CRLF fixtures, as did ascending and
  descending steps, long-integer output and the 68k and 65816 limit
  checks. The 65816 crate needed an isolated lockfile refresh for
  `actionc-w65c816` and local ca65 and ld65. The tracked lockfile is unchanged.
* TN menus, directory, panels and copies passed. The menu cases took
  60,492 cycles, 64-file panel initialization 634,097 and the two copies
  35,969 and 233,972. TNDBG directory, panels and copies also passed.
* The [keyboard test](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L653-L669)
  passed its ordered reads and failed at the existing `local_PopUp_d`
  zero-page assertion. A separate diagnostic build omitted only that
  assertion and passed the remaining keyboard and home checks.
  The checked-in assertion [now passes after the scratch fix](TN_FOR_LIMIT.md#standalone-results).
