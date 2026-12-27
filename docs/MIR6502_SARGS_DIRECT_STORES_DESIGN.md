# MIR6502 direct SArgs parameter stores

Implemented · 24 December 2026 · Atari modern profile · Cartridge and standalone
· [Implementation plan](archive/implementation-plans/mir6502/MIR6502_SARGS_DIRECT_STORES_IMPLEMENTATION_PLAN.md)
· [Qualification](benchmarks/6502-sargs-joint/README.md)

**Decide whether the selected captures can omit their staging stores
together.** The [existing direct form](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#specializing-sargs-capture)
stores A, X and Y in the first three frame bytes and copies the remaining
arguments from `$A3` onward. For each of `$A0–$A2`, every path from an
omitted store to a supported read must first overwrite the byte with an
independently defined value. This includes reads after the callee returns.

The [Mr. Robot experiment](benchmarks/6502-sargs-direct/README.md) illustrates
both reasons to decide jointly. In the staged run, `Compose` overwrote all
three bytes after each of 136 `DrawRow` calls. Making both direct removes
that overwrite too. The two entries also share a size budget. Allowing
either alone grew each image by four bytes relative to the staged pair.
Allowing both saved eight bytes per image and 11,724 cycles over 64
standalone ticks with four enemies.

## Prove the chosen forms together

Keep the [modern capture contract](ATARI_BREAK_POLICY_DESIGN.md#implementing-modern-capture)
and the [common checks](../src/mir6502/sargs/proof.rs) for the private helper,
all its users, writable disjoint frames, outstanding inputs, stack aliases,
`$82–$85`, registers and flags. Direct stores still require a dead A at the
continuation. Keep the new proof local to SArgs. Leave shared
[row address checks](../src/mir6502/late_cleanup/row_reads.rs), placement,
the ABI and emission unchanged.

1. After the common checks, let the [chooser](../src/mir6502/sargs/cost.rs)
   consider direct stores provisionally at every otherwise eligible
   entry when the configuration permits them.
2. Bind the winning forms in an unmeasured MIR candidate. Collect the
   `RoutineId`s whose bound form is direct. Remove all their staging
   effects together and retain the actual effects of every staged copy.
   An empty set needs no additional proof.
3. Check all three bytes against this candidate and the current physical
   map using the existing whole-image proof first. Try the
   [joint proof](../src/mir6502/sargs/direct.rs) only for a possible home
   overlap or ABI reservation. A refusal code alone cannot authorize an
   overlap. For example, `physical-alias` also covers executable storage
   and indexed accesses.
   Recheck every possible observer, including those hidden by an earlier
   refusal. Never count a deleted store as an independent definition.

## Which routines can see a missing store?

Start with the direct entries and follow native calls **backwards** to
all transitive callers, including tail calls. A caller can resume after
a changed capture even when its own entry reads no incoming scratch.
Account for alternate entries and handler edges. Decline the additional
proof if an escape, indirect call, callback or opaque body leaves a relevant
path unknown.

| Routine in the candidate | Evidence required for each byte |
| --- | --- |
| Direct entry or any caller that can reach one | Reject any potentially observing read in the routine, even one apparently before the call. This covers loops and repeated calls without reasoning about individual return paths. |
| Other native routine with a possible read | Require a current physical entry fact showing that the read is independent of the incoming byte. The routine cannot execute a changed capture internally. |
| Routine with no relevant read | Complete effect coverage suffices. A full entry summary is unnecessary. |

Include instruction operands, read-modify-write operations, outgoing
arguments, implicit inputs, actual result uses and promised ABI outputs.
Check callees separately. An ABI reservation alone says nothing about
which value a routine reads. In the audit, six routines could reach a
changed capture. All [68 direct reads](benchmarks/6502-sargs-direct/native.csv)
were in 16 other routines. Requiring a summary for every routine would
have excluded callers with no relevant reads.

## Reuse physical evidence

Use [`MirAcyclicEntryAnalysis::new`](../src/mir6502/analysis/known_callees/entry_inputs/acyclic.rs)
on the candidate at `ActualEntry`. Exclude placement-only assumptions
from `at_origin`. For each independent reader, require
[`observed_zp()`](../src/mir6502/analysis/known_callees/entry_inputs.rs)
to exclude the byte and verify that the fact covers the actual access.
Use `defined_results` only for ABI bytes defined on **every normal return**.
For example, `Climb` reads `$A0` after `Ladder` supplies its result. A
possible write or clobber cannot establish that result. Check incoming
reads before crediting any definition.

Apply the [storage rules](MIR6502_STORAGE_OBSERVATION_DESIGN.md#semantic-boundary)
to every overlapping byte. A private parameter or local may share the
address only with verified placement, lifetime and independent definitions.
Protect live caller temporaries, persistent or exposed storage, explicit
addresses, volatile accesses, indexed ranges and caller buffers. Missing
coverage or an unresolved overlap vetoes the proof. For a runtime call,
credit a store before a possible buffer read only when the bound provider
and call site establish that order on every relevant path. A summary of
possible writes gives no ordering guarantee.

The [read inventory](../src/mir6502/sargs/direct/reads.rs) uses the image
origin to revalidate home placement. The separate read proof relies
only on entry facts that hold independently of origin. For `MoveBlock`, the
verified invocation and the bound cartridge or standalone entry must
establish that the three register stores precede any source buffer read.
This exception is confined to the three staging bytes.

## Fallback and replay

If the joint proof fails before measurement, run the chooser once with
direct stores disabled for the group. Keep the generic helper if no staged
plan qualifies. Do not search subsets. Preserve the existing cycle limits
and require the copies to use fewer than `45 + 6 × entries` bytes. Measure
**at most one proposal per input** against the generic linked image.

Use the same rule in [selection, replay and current-program validation](../src/mir6502/sargs/selector.rs).
Replay must reproduce the exact bound forms. Recompute the caller set and
reader evidence for the candidate under the final protected map. Revalidate
physical homes, callee contracts and [earlier decisions](../src/mir6502/late_cleanup/preservation.rs).
If verification or replay fails, or the linked image fails to shrink,
retain the measured generic input. Reject later rewrites that invalidate
the proof.

## Acceptance

Test independent homes and guaranteed results alongside a missing branch
definition, a caller read after return, a tail call, an escaped entry, an
overlapping buffer and a pair where the second capture supplied the only
overwrite after the first. Exercise both fallback points and invalidate
a binding and a layout during replay.
On both runtimes check frame contents, flags, stack balance and linked size.
Repeat the standalone zero- and four-enemy VM comparisons against staged
copies. Use linked evidence for the cartridge sample whose screen overlaps ROM.
