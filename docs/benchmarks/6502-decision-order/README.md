# MIR6502 decision order

[Implementation plan](../../MIR6502_DECISION_ORDER_IMPLEMENTATION_PLAN.md) · modern standalone

## Isolate timing during placement

The [eight runs](placement.csv) vary admission past the first estimate
and the treatment of timing when applying homes. All four controls
match the [original experiment](../6502-leaf-eligibility/outcomes.csv)
byte for byte. The independent policy retains ABI, growth, binding,
exit, helper and physical checks. Both policies still do the initial
linked pricing in this experiment.

| Admitted groups | XEX with timing veto | XEX with independent placement | Independent play / draw |
|---|---:|---:|---:|
| Normal policy | 25,200 | 25,200 | 3,669 / 9,206 |
| Jump | 25,206 | 25,206 | 3,669 / 9,206 |
| Walk | 26,158 | 25,209 | 3,652 / 9,206 |
| Both | 26,159 | 25,215 | 3,652 / 9,206 |

The Walk-only image ends at $926C inclusive. Keeping placement recovers
949 bytes compared with the failed placement. The normal policy still
declines both groups. With both admitted, the new policy spends 15 bytes
over normal and saves 17 cycles on the sampled play phase.

The [path test](../../../tools/vm-runtime-tests/tests/mr_robot.rs#L860)
measures the routines directly from real tick entries. The six columns
in `path_cycles` are Walk on a ladder, fire bypass, climb, Jump on a
ladder, landing and early jump. Normal gives 250/256/427/147/132/79
cycles. Admitting both with independent placement gives
233/256/427/128/110/74. All runs check the returned motion and stack.
The frame test also checks stack and tick and reports the same four
state values across all runs. These are selected paths within one game.

Run `python3 docs/benchmarks/6502-decision-order/placement.py` from the
repository root with the original game inputs prepared. It builds the
pinned compiler in a temporary worktree. Only that tree has the study
overrides for caller IDs and timing. The traced and ordinary CLI images
must match, and the VM loader recompiles each captured executable.
