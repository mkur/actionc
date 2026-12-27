# MIR6502 measurement and whole-program emission

22 December 2026 · Study complete · Selector-local reuse implemented
· [Study plan](archive/implementation-plans/mir6502/MIR6502_EMISSION_DESIGN_STUDY_PLAN.md)
· [Selector-local implementation plan](archive/implementation-plans/mir6502/MIR6502_SELECTOR_LOCAL_MEASUREMENT_REUSE_IMPLEMENTATION_PLAN.md)
· [Reproducible evidence](benchmarks/6502-emission-study/README.md)
· [Production results](benchmarks/6502-selector-reuse/README.md)

**Measure each immutable candidate once per selector.** Keep the existing selector
order, placement trials and acceptance rules. Reuse the converged layout and the
facts already computed for that candidate. Start with the four strict image
comparisons observed in the study and the same check in
[ordinary argument staging](../src/mir6502/materialize/argument_staging.rs).
Leave the encoder, cross-selector ownership and placement policy alone in
the first change.

Single-digit full byte emissions are feasible. The prototype reached **5 for
Mr. Robot and 2 for TN**. Changing the emitter to count instead of write bytes
gave essentially no additional speedup. Most of the gain came from avoiding
duplicate layout work. The best next investment after local reuse is to carry
verified layout through adjacent selectors when they receive the same selected
program.

## Where the time goes

[Request accounting](benchmarks/6502-emission-study/ACCOUNTING.md) explains the
101 and 80 requests. In Mr. Robot, four late pipelines make 90 requests. TN
runs two pipelines that make 72. The same candidate can supply a map, a local
cost and a strict size comparison. An apparently seven-emission decision often
has just two inputs.

Median wall seconds from six paired release rounds. The counts in parentheses
are complete candidates encoded into bytes and whole-program instruction walks,
including layout probes.

| Experiment | Mr. Robot standalone $3000 | TN cart $2C00 |
|---|---:|---:|
| Unchanged release | 6.424 (101 / 909) | 3.613 (80 / 560) |
| Instrumented control | 6.461 (101 / 909) | 3.623 (80 / 560) |
| Reuse plain costs and finalized lengths | 6.287 (83 / 747) | 3.486 (56 / 392) |
| Also share with physical measurements | **6.072 (51 / 459)** | **3.416 (38 / 266)** |
| Also count bytes in measurement paths | 6.056 (5 / 459) | 3.409 (2 / 266) |
| Also replay conditional tails | 5.955 (5 / 153) | 3.351 (2 / 114) |

[Paired results](benchmarks/6502-emission-study/README.md#serial-results)
show local sharing beating the simpler plain control in all twelve comparisons.
The median paired savings over release were 362 ms and 203 ms. Counting next
cost 2 ms on Robot and saved 6 ms on TN. Recording beat sharing by a further
117 ms and 61 ms, including the cost of rebuilding the records at each new
deferred base. There is no consistent memory advantage. The highest measured
process peak was 126.4 MiB on Robot with sharing.

In one diagnostic control run, verification took 1,514 / 916 ms, layout 748 /
391 ms, physical map construction 128 / 75 ms and the last instruction walk
58 / 38 ms. Finalization took 9.5 / 7.4 ms and XEX formatting inside selection
less than 0.03 ms each. Replacing packaging is useful because it avoids asking
for another emission. It saves little on its own. No local option reduces the
number of verification calls, physical maps or logical decisions.

The [previous experiment](benchmarks/6502-emission-reuse/README.md#end-to-end-results)
included adjacent selectors. It reduced 6.517 to 5.690 s and 3.662 to 3.110 s
by reusing verification and layout. Its 16 additional layout matches and 16
verification matches per program require transferring evidence across selectors.
Its timing series is separate and overlaps the savings here. Do not add them.

## Evidence a caller can use

[PreEmission](../src/mir6502/pre_emission.rs) already ties successful bound
verification to one immutable input and origin. Give that owner access to a
successful measurement when a caller is likely to ask again. A declined or
failed request must preserve the existing fallback and diagnostic order.
Keep the variant that can always run the original emitter.

| Consumer | Minimum reusable evidence | Recompute or use the ordinary path when |
|---|---|---|
| Local filters | Final block lengths by routine ID plus the caller's own frame accounting | Any routine is restored, the frame changes or an ID is absent |
| Strict whole-image check | Successfully finalized payload length, with the XEX length rule owned by the [writer](../src/codegen/output.rs) | Relocation fails, the writer or runtime has a different layout, or the inventory guard fails |
| Placement and replay | Converged object layout, branch plan, execution and machine ranges, storage intervals, symbols and program end | Origin, code, bindings, helper inventory or storage changes |
| Physical references | Resolve the requested historical references against this candidate's placement and repeat the proof | Any reference program, removed access, machine range or callee evidence changes |
| Inline cycle and path cost | Patched bytes and instruction ranges read by the [inline evaluator](../src/mir6502/materialize/inlining_cost.rs) | Always produce the byte image on this path |
| Selected executable, listing and trace evidence | Real instructions, data, symbols, relocations, source ranges and verified physical facts | Always finalize every complete trial executable under the existing selection contract |

An emission summary alone does not establish a successful patch. Keep the current
point of failure for each caller. Never treat a map built for an edited program's
own accesses as proof about a removed reference from its baseline. Even when
layout can be reused, build the physical view for the actual witnesses. Retain the
existing [preservation obligations](MIR6502_LATE_CLEANUP_DESIGN.md#layout-and-earlier-proofs).
The local filter compares code and homes independently. The whole-image rule
allows one routine to grow when the complete compatible executable shrinks.

Keep measurements lazy. Of 543 selector inputs across 28 builds, 281 had a map
as their only request. They need no saved emitter clone or extra cost tables.
For a filtered proposal create a fresh owner. Preserve the selected original
and checkpoint for rollback. Never cache failure or use a numeric hash, a debug
name or equality of lengths as a proof of identity. Across a selector boundary
only a transfer of the exact selected program with its evidence qualifies. Reset
at trial boundaries.

## What single digits leave behind

The count-only prototype keeps a position in the existing tracked emitter,
including processor state, labels, pending patches, spans and relocation checks.
The same instruction choices run even when the buffer is absent. Recording
additionally saves block starts, conditional positions, block ends and total
length on the first walk of each fixed placement. Subsequent relaxation probes
rebind block labels and invoke the existing conditional terminator writer.
A converged walk still constructs and validates all fixups. The experiment
avoids storing a second complete instruction or fixup stream.

* Robot still needs four complete executables, including three superseded
  candidates, plus one inline image. TN needs both complete executables.
  Only the final winner is written to the user's output file. Deferring the
  other executables would require changing the artifact and rollback contract.
* There are still 46 / 36 full-program sizing calls and 408 / 228 layout probes.
  Recording turns 306 / 152 probes into shorter passes but revisits 92,412 /
  31,312 conditional tails. The remaining 153 / 114 full walks visit 11,322 /
  10,944 routines. There are still 48 / 32 physical maps and 101 / 80 relocation
  finalizations. Counting storage writes differently cannot remove those decisions.
* A deferred object can move after a rewrite. Rebuild records for every different
  deferred base. Re-run ordinary lowering if a moved address could change a
  zero-page mode, width, helper, alignment, fallthrough, machine encoding or
  processor-state-dependent choice. A self-enabling branch needs the original
  convergence algorithm. No second 6502 encoder is justified.
* To authorize a physical proof, an alternative needs identical ranges, symbols,
  storage, reference resolution, branch choices, diagnostics and fixup validity
  at the same origin. The [differential checks](benchmarks/6502-emission-study/README.md#qualification)
  establish this on the tested inputs. They do not prove every future encoding
  has a fixed prefix independent of branch relaxation.

## Priority and decision

1. **Share local measurements.** Begin with retained costs and the writer's
   finalized length comparison. Then let a requested physical measurement
   supply the same layout and costs. Both increments won every paired primary
   comparison. Keep storage and verification attached to the existing owner.
2. **Transfer successful verification and layout only with the selected input.**
   The [cross-selector design](MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md) defines
   ownership through acceptance, restoration and rollback. The
   [layout results](benchmarks/6502-layout-transfer/README.md) measure
   the incremental gain over [verification alone](benchmarks/6502-verification-transfer/README.md).
3. **Defer branch replay.** It was repeatably faster, but buys about 2% over
   sharing while adding an invariant to every affected encoding. Revisit only
   if layout is still material after reuse. Counting alone has no case on time.
4. **Preserve selection policy.** [Shadow predictions](benchmarks/6502-emission-study/PREDICTIONS.md)
   missed eight winning late rewrites with a weighted operation rule. Local
   lengths removed none of the ten losses. ZP access density missed 22 of 42
   placement wins. Pre-late rankings agreed on this corpus, but no surviving
   placement challenge lost and the selected program influences subsequent
   proposals. Moving late optimization after placement would need a separate
   policy decision and a quality study with losing placements.

Use paired compile time, unchanged decisions and output identity as acceptance
criteria. A numerical emission target alone rewards performing the same work
without writing the bytes. Local measurement sharing reduced full emissions
to 51 for Mr. Robot and 38 for TN. Carrying finalized layout with the winner
reduced these counts to 31 and 22 with unchanged physical map counts.
