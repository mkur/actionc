# MIR6502 copy and comparison measurements

The [implementation plan](../../archive/implementation-plans/mir6502/MIR6502_COPY_AND_COMPARISON_IMPLEMENTATION_PLAN.md)
uses clean `8936a69e` as the baseline. Each row includes the preceding
changes. Sizes are linked XEX bytes at `$2000`. The [kernel driver](../6502-codegen-refresh/kernels.rs)
measures standalone cycles from entry through RTS and checks the results.

| Change | Cartridge | Standalone | Routine | Body bytes | Cycles |
|---|---:|---:|---|---:|---:|
| Baseline | 5,038 | 5,830 | | | |
| Store widened byte directly | 5,024 | 5,816 | GUESSING | 139 → 127 | 17,252,712 → 13,808,456 |
| High-byte comparisons | 5,002 | 5,794 | SIEVE1028 | 167 → 159 | 9,586,528 → 8,811,923 |
| Same build | | | SIEVE1899 | 185 → 177 | 16,089,786 → 14,835,086 |
| Same build | | | MONTECARLO | 209 → 203 | 5,108,882 → 5,028,882 |
| Guarded indexed load | 4,997 | 5,789 | BSORT | 77 → 72 | 2,306,991 → 2,047,911 |

The [seven kernel results](kernels.csv) include both countdown controls,
which stayed unchanged at each step. The [linked images](images.csv)
record XEX sizes and final SHA-256 hashes against the [previous release
measurements](../6502-multiplication-specializations/images.csv).
Six images shrank and 22 stayed byte-identical.

## What changed

Both runtimes select one `widened-byte-binary-store` in the suite.
GUESSING stores the subtraction result directly and clears the high byte.
Removing the two spill homes accounts for the extra two linked bytes
saved. The driver verified 1,000 matches. The other six kernels kept
their sizes and cycle counts. LANDSCAPE and StopTimer still need the
extended value for a later multiplication, so their stores stay unchanged.

Both runtimes select five `word-boundary-high-compare-branch` sites,
two per sieve and one in MONTECARLO. At the boundary the low comparison
always sets carry. The selector can therefore use `SEC` before the high
`SBC` and preserve all results, including the overflow flag. After
instruction selection, the existing comparison analysis proves A and
V dead on both exits at all five sites. Each then becomes a single
`CMP` after the high-byte load (`carry-branch-subtract-to-compare`).
The VM verified both sieve counts and 7,793 Monte Carlo hits.
Higher absolute addresses, volatile reads and indirect sources retain
both reads. Signed, equality and nonboundary comparisons keep their
existing selection.

BSORT selects one `guarded-static-indexed-byte-load` per runtime. The
swap still reads the right element a second time. It uses `LDA $8001,X`
in place of `TXA`, `CLC`, `ADC #1`, `TAY` and `LDA $8000,Y`. A watched
swap reads right, left, right, left before writing either element. The
skip path reads right and left once. The driver checked all 255 sorted
bytes and the buffer guards. A second run also checked a sentinel at
`$80FF`, immediately after the final element. The selector keeps the old
computation when the index can wrap, when its guard can be bypassed, or
when moving the displacement could change a page-crossing read.

Outside the suite, Boing saves three bytes in MakeTools on each runtime
by removing a temporary store. Lander saves ten bytes in Play by comparing
the high bytes of both coordinates with eight. TN and Mr. Robot retain
their previous images.

As a separate check, building with the compiler edits already present
in the workspace gave 5,091 → 5,050 bytes on cartridge and 5,883 → 5,842
standalone. All seven kernel measurements matched the corresponding clean
builds before and after the changes. These workspace sizes are outside
the 28-image report.

## Compiler work

The [work counts](work.csv) show unchanged materializations, placement
trials and emission invocations across all 28 cases. The suite needs
eight fewer rewrite analysis builds on each runtime. TN and Mr. Robot
keep all their previous counts.

Only Boing changes the number of [internal branch layout probes](../../../src/mir6502/emit.rs).
MakeTools loses a three-byte store inside a forward branch, shortening
the final displacement from 125 to 122. The emitter takes 120 probes
instead of 108 on cartridge and 138 instead of 120 standalone. The
respective invocation counts remain 21 and 24. No selector calls the
emitter to measure alternatives.

A diagnostic build toggled only the widened store and reproduced both
sets of Boing images. Counting calls to `emission_probe_for_layout_traced`
by caller isolated the difference to the MakeTools branch. Before the
change the emitter tried shortening that branch at offset 128 on 12
layouts per runtime. After the change it fits during ordinary relaxation.
More intermediate layouts now shorten the branch and need a further
round to confirm the new positions.

| Runtime | Ordinary rounds before → after | Speculative probes before → after |
|---|---:|---:|
| Cartridge | 96 → 120 | 12 → 0 |
| Standalone | 108 → 138 | 12 → 0 |

## Qualification and reproduction

The release build passed 1,791 MIR6502 library tests, 209 MIR6502 and
listing integration tests, and 624 VM tests. Additional checks passed
for the classic recursive-call ABI, the exhaustive signed Q4 arithmetic
audit and 16 opt-in MADS tests. Other opt-in measurements and tests
requiring separate reference artifacts were outside this run.

Use the [image builder](../6502-codegen-refresh/images.py) and the
[kernel measurement procedure](../6502-codegen-refresh/reproduce.md#cpu-measurements)
on the baseline and each successive commit. Use
`ACTIONC_MIR6502_PEEPHOLES=aggregate` on a separate build of each
changed program. The statistics repeat during compilation, so read
the selected count per build without summing repeated reports.
Run the [work measurement](../6502-multiplication-specializations/measure.py)
in `work` mode and read the complete counters from each trace manifest.

For each runtime, MADS rebuilt the suite listing with both LF and CRLF.
At `$2000` and after changing only `ACTIONC_ORIGIN` to `$41C7`, all
eight assembled images matched fresh compiler output byte for byte.
