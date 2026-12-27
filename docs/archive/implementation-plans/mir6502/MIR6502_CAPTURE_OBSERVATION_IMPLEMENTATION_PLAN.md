# MIR6502 implementation plan for direct capture observation

The [audit](../../../benchmarks/6502-capture-observation/README.md) at `776861b4`
found six standalone SORT comparisons where both exits replace the saved
parameter byte with a result. A machine read in another routine cannot
run in the interval from entry to the replacement. Use the existing
[local overwrite proof](../../../MIR6502_LATE_CLEANUP_DESIGN.md#direct-parameter-bytes-in-index-calculations)
to establish that interval.

## 1. Distinguish machine operands in the read inventory

Record the origin of each [physical read](../../../../src/mir6502/late_cleanup/mod.rs).
Distinguish operations with MIR sites, decoded machine operands and
observations without a usable site or operand. Keep the resolved physical
extent and owner. Preserve the existing site projection for consumers
that require a MIR operation, including SArgs and branching tail calls.

Check decoded, unresolved, numeric buffer and summary observations.
The inventory change alone must preserve capture decisions.

## 2. Narrow the direct parameter veto

In [direct parameter cleanup](../../../../src/mir6502/late_cleanup/direct_parameters.rs),
allow a different owner's decoded, physically resolved machine operand
only when the saved byte is the sole direct result slot. Retain the
existing privacy, exposure, entry, alias and control-flow checks. Each
path must actually overwrite that byte before a read, call, unknown
operation, unresolved cycle or return. Preserve result writes, forwarding,
joint validation and final-layout replay. Expose the local reason for a
retained store separately from the whole-program refusal in the trace.

Exercise a neutral comparison with a real machine read in another owner.
Test same-owner and unresolved reads, numeric buffers, missing or wider
results, incomplete paths, calls, loops and physical exposure. Require six
correct removals in both runtimes in the SORT inventory test. Keep caller
lifetime analysis, SArgs ownership, dispatcher proofs, ABI and placement
policy unchanged.

## 3. Check selected images and runtime behavior

Run affected MIR6502 unit, integration and Atari VM tests. Compare final
MIR, XEX hashes, work counters and VM clocks to the [audit controls](../../../benchmarks/6502-capture-observation/images.csv)
at `$3000`. Reassemble LF and CRLF listings and check traced output.
Verify the [28-image matrix](../../../benchmarks/6502-direct-parameter-bytes/matrix.csv)
against the prior production hashes.

Expect standalone DM1 and DM2 to shrink by 12 bytes each, with DM1 saving
40,437 cycles and DM2 timing unchanged. Require all other images and both
neutral fixtures to stay byte-identical. Investigate any extra placement
trial, emission or change outside those six stores and their dependent
instruction indices. Document the results and commit each slice separately.

## Implementation and verification

1. `55e6d6e8` records the observation origin while preserving the MIR site
   projection. The original four-build SORT check still passed, including
   the standalone veto.
2. `270dd7b6` applies the exception to direct captures. The updated SORT
   check identifies the same six BYTE, CARD and INT owners on cartridge
   and standalone. A neutral machine reader exercises the full decision
   and losing the decoded inventory on replay invalidates the deletion.
3. [Production verification](../../../benchmarks/6502-capture-observation/README.md#production-verification)
   matched all six audit images, both DM1 orders and the DM2 clocks.
   Standalone sizes are 4,606 and 2,580 bytes. The
   [comparison](../../../benchmarks/6502-capture-observation/matrix.csv) found no
   other changes. Every SORT image retained 12 emissions and 48 probes.

The isolated build passed 130 focused library checks, 204 regular tests
across the 37 `mir6502_*` integration targets, 13 additional MADS checks
and 69 tests across 11 Atari VM targets including the measured images.
The historical bounded-call TN comparison against argument-X artifacts
was outside this check. Direct parameter tests and the SORT inventory
also passed with the existing local compiler edits.
