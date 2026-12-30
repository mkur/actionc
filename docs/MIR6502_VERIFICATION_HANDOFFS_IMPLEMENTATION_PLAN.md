# Keep successful MIR6502 verification across ownership transfers

30 December 2026 · Standalone `-O2`
· [Time audit](benchmarks/6502-standalone-time-reaudit/README.md#three-boundaries-worth-investigating)
· [Starting release](benchmarks/6502-local-reaching-definitions/README.md)

**Result.** [Standalone qualification](benchmarks/6502-verification-handoffs/README.md)
measured one fewer check per handoff. TN went from 15 checks to 12
and full Mr. Robot from 16 to 13.

**Goal.** Check each selected, immutable pre-emission input once through
binding, late selection, cleanup and final emission. The audit found the
following second checks of identical inputs before local reaching lookup.

| Handoff | TN | Full Mr. Robot |
|---|---:|---:|
| Late selection to cleanup | 16.3 ms | 24.2 ms |
| Accepted cleanup to final image | 16.1 ms | 24.5 ms |
| Binding to the first late selector | 16.6 ms | 24.6 ms |

These are inclusive costs of observed checks. Measure the effect on
the current release in each slice.

## Contract

Move the existing [LateProgram](../src/mir6502/pre_emission.rs) and
borrow its view. Only a successful bound `PreEmission` verification
of this owned MIR at this origin qualifies. A new program, clone, edit,
replacement, origin or different binding context starts cold. Keep
post-materialization verification independent. Keep diagnostics in
their original order, including prepared-image phase labels.

Do not infer identity from equality, a routine ID, an address or a hash.
Add no cache. Preserve layout and physical checks, reference sets,
preservation replay, costs, selection decisions and emission. Raw MIR
entry points keep their own checks. Leave NIR and home selection alone.

## Commit slices

1. **Count the work.** In test builds count actual verifier calls in
   [PreEmission::verify](../src/mir6502/pre_emission.rs). Use the two
   [standalone applications](../src/mir6502/selection/fixed/workload.rs)
   without tracing. Confirm the [audit](benchmarks/6502-standalone-time-reaudit/passes.csv)
   counts of 15 and 16 calls through this entry point. Exclude direct
   verifier calls outside it. Check failed verification and fresh inputs.
2. **Enter cleanup.** Pass the selected owner to
   [cleanup](../src/mir6502/late_cleanup/mod.rs) and measure its view
   with the requested references. Check accepted and declined edits,
   cold input and independent physical maps. A proposal must verify
   on its own. Expect one fewer call per application.
3. **Leave cleanup.** Keep the winning owner through pointer trial
   completion and [final emission](../src/mir6502/mod.rs). A declined
   edit returns the entering owner. A retry rebuilds from cold history.
   Keep the separate spill-pruning path conservative. Check disabled
   cleanup, rollback, invalid raw images and prepared diagnostics. Expect
   a second saved call on both applications.
4. **Leave binding.** Make the resolved core an owner before
   [layout revision](../src/mir6502/preparation/leaf.rs). Let the first
   late selector inherit the verified input when the binding context
   agrees. Keep borrowed home facts local, and give any fresh replacement
   its own evidence. Test the distinction between phases, enabled home
   analysis, changed origin and replacement. Expect 12 and 13 calls.
5. **Qualify.** Compare release snapshots of each slice against the
   preceding one on TN and full Mr. Robot. For the cumulative comparison
   warm both builds, alternate launch order for six serial pairs per
   application and repeat the control to measure noise. Measure allocation
   requests separately. Compare exact XEX and diagnostic bytes, ordered
   decisions, trace work and standalone VM cycles. Recheck the ordinary
   release build and publish the measurements. Investigate any missing
   reduction, output difference or timing regression before adoption.

Use focused standalone tests and commit each checked slice. Include
trace-off, truncated and complete coverage and pointer trial rollback.
