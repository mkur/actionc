# MIR6502 size outlining and tail merging

25 December 2026 · [Design](../../MIR6502_GENERALIZED_OUTLINING_DESIGN.md)
· [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_GENERALIZED_OUTLINING_IMPLEMENTATION_PLAN.md)
· [Images and isolated comparisons](images.csv)
· [Decisions](selection.csv) · [Compiler work](work.csv)

**TN saves 90 bytes on each runtime.** The copy buffer moves earlier
by the same amount. TNDBG gains 160 bytes. Across the 32 release images,
17 shrink and 15 stay byte-identical. The total reduction is 944 bytes.
All previous address helpers and site counts survive.

## What changed

The control is `1439b743`. The final compiler is `6215e366`. Both use
`-Os` on unmodified sources. Each size includes the Atari load headers.
TN and TNDBG use origin `$2C00`.

| Program | Cartridge XEX | Standalone XEX | Cartridge buffer | Standalone buffer |
|---|---:|---:|---|---|
| TN | 9,135 → 9,045 | 9,149 → 9,059 | `$5A83` → `$5A29` | `$5A91` → `$5A37` |
| TNDBG | 11,981 → 11,821 | 11,995 → 11,835 | `$65A1` → `$6501` | `$65AF` → `$650F` |

The first TN leaf loads both bytes of the local menu pointer in
`PopUp` into A and X. Eight six-byte copies occupied 48 bytes.
Eight calls and one seven-byte body occupy 31 bytes. That one group
saves 17 bytes. All 14 new TN leaves together have 60 call sites.
The existing address groups still have 33 sites across four helpers.
TNDBG has 16 new leaves with 84 sites and retains 46 sites across
five address helpers.

| Other program | Cartridge bytes saved | Standalone bytes saved |
|---|---:|---:|
| Lander | 90 | 3 |
| Mr. Robot | 78 | 52 |
| SORT.DM2 | 47 | 47 |
| SORT.DM1 | 36 | 46 |
| Boing | 27 | 7 |
| PMG.DM2 | 6 | 0 |
| KALSCOPE | 3 | 0 |
| Unlimited Bobs | 0 | 2 |

The [design experiment](../../MIR6502_GENERALIZED_OUTLINING_DESIGN.md#what-tn-establishes)
found 483 cartridge bytes by comparing instructions. It included 197
bytes in call-containing tails and nested helpers outside this release.
The other 286 included indirect reads, reuses of unrelated storage and
calls to existing helpers. The compiler requires whole typed operations,
the same logical operands and a surviving stack proof. It can select
different overlapping groups. The final-call form adds no bytes saved
in the production matrix. For example, TN’s `Relpos` uses arithmetic
and explicit absolute variables. The first callee proof only admits
one block of scalar transfers, byte accesses and immediates.

The [combined fixture](../../../tests/fixtures/outline_mixed.act) exercises
both address recipes, a retained return, a scalar leaf and an argument
prefix ending in a direct jump. The separate three-site prefix saves
nine bytes. The [trace tests](../../../tests/mir6502_phase_trace.rs)
also cover a ten-byte saving from explicit jumps, a later call as the
stack witness and a page-one observation that prevents extraction.

## Selection and regressions

The `local`, `returns`, `leaves` and `calls` columns in the image table
show cumulative builds at `b16be704`, `1d17caa7`, `f8948dc8` and
`f0ac8191`. The last three columns restrict the final selector to one
new family each, with the original address groups reserved first.

On their own the tails save 284 bytes, the leaves save 665 and the
final-call form saves zero. Together they save five bytes less than
the sum of those isolated results. Competing sites and final layout
account for a one-byte difference in Mr. Robot cart and two bytes in
each TNDBG build. The combined result includes 46 retained endings
with 120 redirects and 140 leaves with 506 call sites across the
matrix.

The first preparation build `93f2fe8c` matched all 32 size artifacts,
listings, maps and complete work records. Slice 2 activated no new
production path.

At slice 5, standalone Boing, Lander and Mr. Robot lost their earlier
savings. Their last MIR block failed the closed-end check for appended
code, so adding a leaf prevented the whole proposal from reaching
emission. The final selector rules out appended bodies before ranking
when this proof is missing. It still shares retained endings. There
is no second attempt.

Mr. Robot gives up two bytes on each runtime relative to the most
permissive intermediate tail match. A generated branch inside the
increment in `PLAY.Fall` already targets the load of zero. That address
is inside a MIR block. The final selector keeps the load at both sites
and shares the store and return with `PLAY.Slide`. This preserves
the existing incoming edge without treating a generated label as
a new block entry.

The selection table counts proved windows before conflict resolution,
including singletons. Unprofitable counts include occurrences in
groups too small to save bytes. Tail counts include the retained
anchor. The total estimate and linked saving include existing address
groups and compare against the input to the selector. The image
table compares against the released compiler, which already shared
addresses. Occupied ends are exclusive and in decimal.

## Cost and verification

Four common endings in TN redirect seven sites, saving 21 bytes. The
leaves save 69. TNDBG redirects eight sites to five retained endings
for 27 bytes, and saves 133 from leaves. The nine eligible final-call
windows in TN and ten in TNDBG all fail the initial cost test. TN's
whole plan estimates 353 bytes and realizes 352 against the unshared
image. TNDBG estimates 543 and realizes 545. These totals include
existing address sharing. SORT.DM1 standalone estimates 64 and
realizes 46. The compiler always prices the final encodings.

Across the matrix, the largest operation table has 2,159 entries in
Mr. Robot cart. TNDBG standalone has the most candidate occurrences
at 1,217. These are counts of retained evidence. The [process measurements](compile-time.csv)
include the whole compiler's peak resident memory.

| Case | Emissions | Inner probes | Outlining trials |
|---|---:|---:|---:|
| TN, each runtime | 24 → 24 | 144 → 144 | 1 → 1 |
| TNDBG, each runtime | 24 → 24 | 144 → 144 | 1 → 1 |
| Mr. Robot cart | 44 → 45 | 352 → 358 | 0 → 1 |
| Mr. Robot standalone | 44 → 45 | 352 → 360 | 0 → 1 |

All 12 extra emissions correspond to previously unshared images
getting one trial. The net increase is 58 inner probes. These are the
relaxation passes inside emission. Materialization counts are identical
on all 32 cases. The full and truncated trace builds agree on the maps,
output identities and work counters.

Two alternating pairs of untraced release compiles per case gave
these means. Peak RSS is the larger observation for each binary.
Other test processes ran on the same host. Build caches differed
between archived builds and the final clean release test build.
Use the counters to assess compiler work. The timing sample is too
small to establish differences of a few percent.

| Image | Wall ms | CPU ms | Peak RSS MiB |
|---|---:|---:|---:|
| TN cart | 3,754 → 3,797 | 3,609 → 3,630 | 100.9 → 105.1 |
| TN standalone | 3,881 → 3,552 | 3,558 → 3,443 | 100.6 → 102.7 |
| TNDBG cart | 5,463 → 5,814 | 5,188 → 5,400 | 129.6 → 124.7 |
| TNDBG standalone | 6,216 → 5,489 | 5,418 → 5,060 | 124.9 → 123.8 |
| Mr. Robot cart | 10,334 → 11,106 | 9,924 → 10,517 | 138.7 → 130.5 |
| Mr. Robot standalone | 9,724 → 10,248 | 9,632 → 10,181 | 149.2 → 145.4 |

## Execution and controls

The [TN workload](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs)
runs TN and TNDBG under both runtimes at `$2C00`. It checks sorting,
selection, tags, panel swaps, menu input and highlight transitions,
copies and guard bytes. Both panels contain 64 files. The copy
columns are for 256 and 512 bytes of arena capacity. These are CPU
cycles with I/O stubs. The control values come from the
[previous size qualification](../6502-direct-zp-qualification/README.md).
No MyDOS disk replay was used.

| Image | Open panels | Copy 256 | Copy 512 | Final SwapWin |
|---|---:|---:|---:|---:|
| TN cart | 721,718 → 733,830 | 39,305 → 40,504 | 257,883 → 269,406 | 1,044 |
| TN standalone | 722,632 → 733,809 | 38,507 → 39,706 | 255,403 → 266,930 | 898 |
| TNDBG cart | 721,944 → 734,094 | 42,465 → 44,595 | 271,285 → 286,707 | 1,050 |
| TNDBG standalone | 721,940 → 734,118 | 41,667 → 43,797 | 268,765 → 284,219 | 904 |

Peak stack during panel setup remains ten bytes in all four size
builds. Opening the panels takes 1.5–1.7% more CPU cycles. The
512-byte copy takes about 4.5% more on TN and 5.7% more on TNDBG.
These are the measured costs of selecting smaller code.

All 17 changed production listings reassemble to the independent XEX
at their original origin and 512 bytes higher with LF and CRLF, giving
68 matching binaries. The mixed test also executes both runtimes at
`$2C00` and `$2E00` for all 256 byte inputs. The VM checks guard bytes,
argument registers, call order, the final flags and stack pointer,
and use of the last available return pair. LF and CRLF copies of the
mixed source compile to the same 318 bytes at each configuration.

Default, `-O2`, `-O3` and disabled outlining have identical binaries,
maps, listings and work counters in all 32 cases. With peepholes
disabled, six builds succeed. The same 26 fail before emission with
identical diagnostics from both drivers and identical work records.
All experimental switches are confined to the control archives.

Release checks passed 2,829 MIR6502, code generation and compiler
artifact library tests, four opt-in library MADS checks, 226 integration
tests, 15 opt-in integration checks and the 668 active VM tests.
Two subsequent focused trace tests passed at `df14fb4f` and `e9b8de67`.
The opt-in TN workload at `c3130163` also passed, including menu
checks with the runtime-specific loader. The full VM suite used
the locked VM dependency from the clean compiler checkout.

## Reproduction

Run from the root of a clean checkout. Set `W` to an empty absolute
working directory. Use isolated archives and matching release
`actionc` and `actionc-emit` binaries. Build with `cargo build --release --locked --bin actionc --bin actionc-emit`.
Name the binary directories
`base`, `local`, `returns`, `leaves`, `calls` and `final` using the
revisions above. The [matrix driver](../6502-optimization-goals/measure.py)
uses the [source inventory](../6502-constant-scaling/images.csv)
plus TNDBG on both runtimes. MADS must be on PATH.

```sh
bench=docs/benchmarks/6502-generalized-outlining
measure=docs/benchmarks/6502-optimization-goals/measure.py
for side in base local returns leaves calls final
do
    python3 "$measure" "$W/$side/actionc" "$W/$side-Os" -Os
done
for side in base final
do
    python3 "$measure" "$W/$side/actionc" "$W/$side-default"
    python3 "$measure" "$W/$side/actionc" "$W/$side-O2" -O2
    python3 "$measure" "$W/$side/actionc" "$W/$side-O3" -O3
done
sh "$bench/controls.sh" "$W"
python3 "$bench/details.py" "$W"
python3 "$bench/relocate.py" "$W"
python3 "$bench/qualify.py" "$W"
python3 "$bench/compile_time.py" "$W"
```

[Controls](controls.sh) modify disposable copies only. The
[trace collector](details.py) checks full and truncated output identity,
maps and work. [Qualification](qualify.py) checks the released hashes,
sizes, address counts, disabled configurations and unchanged goals.
[Relocation](relocate.py) derives the changed set from the two builds.
The [timing runner](compile_time.py) uses POSIX child process accounting.
Run the [backend commands](../6502-outline-stack/QUALIFICATION.md#backend-checks)
and include `compiler::artifacts::` in the library filters.
