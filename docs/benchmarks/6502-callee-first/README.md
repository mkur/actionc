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

## Installing one caller frame

The study reruns the same decisions and replaces only the caller's frame.
It verifies the other bindings, the final home and independent residence
checks. A synthetic store inserted in either the callee or the caller's
setup must break the reduced example's lifetime proof.

| Routine | Recovered byte | XEX before → after | VM cycles before → after |
|---|---|---:|---:|
| Reduced `Keep` at `$41C7` | `saved` in `$A2` | 50 → 49 | 98 → 99 |
| TN `Inv` at `$2C00` | `cnt` in `$E4` | 9,590 → 9,587 | 757 → 755 |

The TN control equals the private `order` XEX built from `d7c09108`.
The reduced case costs a cycle despite being smaller. The original
workload improves on both measures. The [VM test](../../../tools/vm-runtime-tests/tests/callee_first.rs)
calls TN's initializer before timing one invocation. Both measurements
include the same call stub. It checks call arguments, stack, cursor and
the entire 960-byte screen for TN.

```sh
export ACTIONC_CALLEE_STUDY="$PWD/build/callee/cases"
cargo test --lib standalone_compiled_callee_ -- --include-ignored --nocapture
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml --test callee_first standalone_single_caller_placement -- --ignored --nocapture
```

## Named placements

Revision `f092dae2` assigns each caller using the already compiled
callees. All three applications pass the standalone VM checks. Each
has one program scan, one lowering per routine (97, 101 and 99), one
layout solve, one encoding and no recovery.

| Standalone `-O2` | `order` XEX | Named XEX | Selected cycles, `order` → named |
|---|---:|---:|---|
| TN | 9,590 | 9,393 | Large copy 235,837 → 235,763 |
| Full game | 25,489 | 25,351 | Play 3,849 → 3,819 |
| Practice | 16,014 | 15,876 | Four-actor play 231,786 → 230,393 |

The global tail still makes block-local spill decisions after the
caller is bound. For example, `TileAt` uses `$E0–$E1` there and
`MoveEnemy` must keep its values elsewhere. Reserve the lowest free
lanes up to the number of uncolored spills. The physical checks still
apply. A reviewed buffer write that depends on a staged temporary can
also lose its destination proof. Leave that caller value in ordinary
storage when the required evidence depends on staging.
