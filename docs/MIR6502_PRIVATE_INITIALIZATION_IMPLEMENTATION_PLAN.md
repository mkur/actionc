# Check private byte initialization in the MIR6502 verifier

30 December 2026 · Standalone `-O2`
· [Previous release](benchmarks/6502-verification-handoffs/README.md)
· [Earlier caller audit](benchmarks/6502-standalone-time-reaudit/callers.csv)

**Completed.** The private check is enabled by default.
[Standalone qualification](benchmarks/6502-private-initialization/README.md)
measured paired savings of 20.5 ms on TN and 73.8 ms on full Mr. Robot.

**Goal.** Report exactly the same reads of uninitialized compiler-private
bytes without constructing the optimizer's store identities, reaching
sets, explicit fixed-pair proofs and use maps for each routine.

## Contract

The [verifier](../src/mir6502/verify.rs#L728) owns phase gating, CFG
validation, diagnostic order and wording. Keep the existing behavior for
an invalid CFG. Only reachable reads of spill bytes and virtual zero-page
bytes are checked. Public fixed bytes remain readable on entry.

Use the existing [home transfers](../src/mir6502/analysis/home_liveness.rs)
and [allocated aliases](../src/mir6502/analysis/home_definitions.rs).
A definite write initializes that byte and its allocated private aliases.
A possible clobber cannot establish initialization. Reads precede writes,
including within one operation. Check terminators after all operations.
Preserve all diagnostic sites in reachable block ID, operation and byte
order, including repeated reads of the same uninitialized byte.

## Commit slices

1. **Measure the current verifier.** Use an isolated release build of
   `b16240c2` to count and time the full analysis and undefined-read
   query together after CFG validation. Run standalone TN and full
   Mr. Robot with tracing off. Record invocation counts, reported reads
   and elapsed scope time. The earlier 28 and 86 ms measurements predate
   the removal of three verification passes.
2. **Compare a smaller analysis.** Scan each reachable block in order.
   Collect guaranteed writes and only reads that precede a local write.
   If a read depends on predecessors, use the existing forward CFG
   solver. The entry boundary marks private bytes possibly undefined,
   predecessor sets join by union, and guaranteed writes remove bytes.
   Filter the recorded reads using the block input. Skip dataflow when
   all reads are decided locally. In comparison runs return the original
   answer and require exact equality of the ordered site and byte lists
   for every invocation on both programs. Include focused cases for
   missing word lanes, aliases, calls, conditional writes, read-modify-write,
   branches, backedges, unreachable blocks and terminators.
3. **Route the verifier.** Use the smaller check at the existing call site.
   Keep the full analysis for optimizer consumers and as the test oracle.
   Preserve verifier diagnostics, phase checks and conservative effects.
   Run the affected MIR6502 analysis and verifier tests and standalone
   trace, placement and cleanup checks. Add no cache or shared IR change.
4. **Qualify and decide.** Compare uninstrumented releases at the same
   revision with full and private-only verification. Warm both builds.
   Alternate launch order over six serial pairs per input and repeat the
   control for noise. Count allocations and time the new scope separately.
   Preserve XEX bytes, diagnostics, recorded decisions, trace work and
   standalone VM cycles. Require agreement with the reference and a
   measurable benefit before making the smaller check the default.
   Recheck the ordinary release build and publish results including
   noise, any regressions and limits on the conclusions.

Commit after each focused check. Keep all validation standalone-only.
