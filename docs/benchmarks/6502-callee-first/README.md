# Callee-first standalone measurements

[Implementation plan](../../MIR6502_CALLEE_FIRST_COMPILATION_IMPLEMENTATION_PLAN.md)
· [Previous qualification](../6502-decision-order/README.md#standalone-qualification)

## Replaying rejected placements

Run `cargo test --lib standalone_compiled_callee_study -- --ignored --nocapture`
from the repository root with the original game inputs prepared. The
[test](../../../src/mir6502/parameter_homes/initial/study.rs) selects
the private ordered route in memory and disables recovery. It compares
the complete output with observation on and off, then reproduces the
assigned frames from the captured typed program.

The second replay keeps the typed caller operations, requests and
liveness. It answers call queries from the lowered control. A query
record includes the retained caller, block, operation, target and first
failure. Removed and ambiguous sites have no corresponding instruction
claim. The blocker records include the individual storage objects.
Frame records distinguish the original assignment, its final installed
bytes and the alternative proposal.

| Standalone `-O2` | TN | Full Mr. Robot |
|---|---:|---:|
| Unbounded normal-return dependencies before → after | 48 → 1 | 27 → 2 |
| Extra entry-register rejections before → after | 17 → 0 | 6 → 0 |
| Routines with changed frame proposals | 24 | 9 |
| Of those, previously without resident bytes | 21 | 7 |
| Remaining unbounded indirect write dependencies | 15 | 4 |

The first two rows count the same trace events as the
[previous study](../6502-decision-order/work.csv). A more precise answer
can expose another blocker. For example, TN's `Strcpy` still has an
unresolved forwarded destination. No alternative proposal contributes
to the control image. Each one needs independent verification.
