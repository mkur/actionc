# MIR6502 copy and comparison measurements

The [implementation plan](../../MIR6502_COPY_AND_COMPARISON_IMPLEMENTATION_PLAN.md)
uses clean `8936a69e` as the baseline. Each row includes the preceding
changes. Sizes are linked XEX bytes at `$2000`. The [kernel driver](../6502-codegen-refresh/kernels.rs)
measures standalone cycles from entry through RTS and checks the results.

| Change | Cartridge | Standalone | Routine | Body bytes | Cycles |
|---|---:|---:|---|---:|---:|
| Baseline | 5,038 | 5,830 | | | |
| Store widened byte directly | 5,024 | 5,816 | GUESSING | 139 → 127 | 17,252,712 → 13,808,456 |

Both runtimes select one `widened-byte-binary-store` in the suite.
GUESSING stores the subtraction result directly and clears the high byte.
Removing the two spill homes accounts for the extra two linked bytes
saved. The driver verified 1,000 matches. The other six kernels kept
their sizes and cycle counts. LANDSCAPE and StopTimer still need the
extended value for a later multiplication, so their stores stay unchanged.
