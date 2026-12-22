# MIR6502 byte-product selection cost

22 December 2026 · Baseline `15071d76`

## Finding

The [byte-product selector](../src/mir6502/byte_products.rs) runs
the backend twice for a possible widening win. The [paired CPU measurements](benchmarks/6502-byte-products/README.md#compile-time-tradeoff)
show 10.333 seconds becoming 20.034 seconds for the Mr. Robot practice
build. TN has no qualifying extension and already skips the trial.

A release trace of the workspace practice build at $3000 with standalone
runtime counted 24 core materializations, four parameter placement trials,
48 callee summary builds and 178 emission requests. The control spends
ten materializations selecting the initial program and two trying leaf
and cross-call placements. Repeating this search to choose a multiplier
accounts for the other twelve. A 4 ms process sample put 1,865 and 1,804
of 3,669 samples in the two alternatives. The trace's bounded detail
journal filled during the second search. Work counters continue after
that limit.

## Reuse boundary

Use the [selected checkpoint](../src/mir6502/preparation.rs) and the
**accepted input** from [placement](../src/mir6502/parameter_homes.rs).
They carry different information. The checkpoint supplies the selected
optimization settings, helpers and staging context. The accepted input
also contains the winning parameter and local homes, scratch reservations
and any approved capture removals. A failed trial must leave both the
previous input and its executable available.

Changing a multiplier can change the helper inventory, its scratch
contract, spill numbering, register use, callee summaries, branch distances
and final observation ranges. Splicing routines into the old executable
would need new proofs for all these dependencies. Recompute the core once
from the chosen input, rebind helpers, rediscover any selected cross-call
spill placement and replay the downstream verification and relocation
checks. Retain the strict final load-file comparison, even when adding or
removing a helper changes the number of runtime routines.

## Delivery and acceptance

1. Return the winning placement input alongside the executable. Verify
   selection, rollback and the fixed-local comparison independently.
2. Resume one product alternative from that input. Use the same rule for
   materialized MIR inspection before placement. A guarded or missing
   checkpoint permits only independent reconstruction. Preserve the
   control on an invalid proposal, no new byte call, a tie or growth.
   Diagnostic reporting must replay the same choice.
3. Compare with the [existing corpus](benchmarks/6502-byte-products/images.csv)
   and the feature-off control. Count work for the eligible practice build
   and a no-candidate control. Check both runtimes, the address-selection
   interaction, VM behavior and final artifacts. Measure compiler CPU time
   separately from 6502 execution cycles.
