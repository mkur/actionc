# MIR6502 compile time

## Comparison reference

The [reference census](reference.json) uses the working tree at `35ef308e`.
Its source hash matches the [analysis reuse build](../6502-analysis-reuse/measurements.json).
The [implementation plan](../../MIR6502_COMPILE_TIME_IMPLEMENTATION_PLAN.md)
records the separate timing experiment.

Each row below gives the code bytes for one routine in three materialized
programs. Ordinary home counts for these routines stayed constant.

| Input | Routine | Baseline | All legal captures | After restoration |
|---|---|---:|---:|---:|
| TN | Fnamecmp | 185 | 211 | 185 |
| TN | Instr | 66 | 60 | 60 |
| TN | Print | 58 | 52 | 52 |
| TN | PrintFname | 58 | 52 | 52 |
| Mixed | Pair | 47 | 55 | 47 |
| Mixed | Keep | 30 | 24 | 24 |

The local prediction identified block 9 of Fnamecmp in TN and TNDBG and
block 0 of Pair in the mixed regression. Baseline lowering chose the
dual-indirect comparison in each of those blocks. All three captures
grew and the original selector restored all three. No accepted capture
in the corpus had this competing plan. Earlier comparisons in the same
routine can use the dual-indirect form independently.

The trial sizes are emitted image bytes before later optimizations and
packaging. TN took four core runs, including one placement continuation,
with zero callee tail retries. Turning off captured comparisons gave two
runs and grew the cartridge XEX from 9,427 to 9,445 bytes.

To reproduce, use [comparisons.py](comparisons.py) on the reference tree
with the [profile build procedure](../6502-tn-reprofile/README.md#reproduction).
The driver accepts TN, DBG or the path to one of the
[corpus inputs](../../../src/mir6502/materialize/captured_compare_measurements.rs).
Use policy D, cartridge and time mode. For the mixed case use the source
from the [two-routine regression](../../../src/mir6502/materialize/captured_comparisons.rs).
The probe writes the site, trial and decision records to standard error
and the work counts to standard output. Set `CAPTURE_OFF=1` for the
disabled control. A final cost measurement in the reference can repeat
the proposal measurement without repeating core lowering.
