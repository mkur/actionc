# MIR6502 copy and comparison measurements

The [implementation plan](../../MIR6502_COPY_AND_COMPARISON_IMPLEMENTATION_PLAN.md)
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
