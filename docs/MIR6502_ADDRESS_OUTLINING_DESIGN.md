# MIR6502 address outlining with multiple helpers

Implemented · 25 December 2026 · Optimized Atari 6502 · Cartridge and standalone
· [Implementation plan](archive/implementation-plans/mir6502/MIR6502_ADDRESS_OUTLINING_IMPLEMENTATION_PLAN.md)
· [Production qualification](benchmarks/6502-address-outlining/README.md)
· [Pointer copy audit](benchmarks/6502-outline-pair/README.md)
· [Optimization goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#repeated-address-calculations)
· [Current machine contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#optimization-goals-and-final-address-sharing)

**Select all disjoint, profitable address groups together and pay for one
linked comparison.** Keep the existing indexed address helper and add a
leaf that copies an ordinary global pointer into a fixed zero-page pair.
Use the existing optimized `-Os`, peephole and address-outlining gates.
Keep the ABI, user options, other optimization goals and other backends
unchanged.

## Why the selection policy comes first

The selector at `a363458e` took one group.
TN's existing 19 indexed sites offer 194 bytes. The best new pointer
group offers 59. Adding only the new pattern under that policy
would save zero bytes across the [32 measured builds](benchmarks/6502-outline-pair/images.csv).
Even a second slot would go to different patterns in TN and TNDBG.

| XEX at `$2C00` | Previous `-Os` | More indexed groups | Both changes | Copy space gained |
|---|---:|---:|---:|---:|
| TN cartridge | 9,286 | 9,279 | 9,218 | 68 bytes |
| TN standalone | 9,300 | 9,293 | 9,232 | 68 bytes |
| TNDBG cartridge | 12,219 | 12,139 | 12,064 | 155 bytes |
| TNDBG standalone | 12,233 | 12,153 | 12,078 | 155 bytes |

The [linked trials](benchmarks/6502-outline-pair/timings.csv) used four
helpers in TN and five in TNDBG. The pointer groups contribute 61 bytes
in TN and 75 in TNDBG. The other 28 images were unchanged. Opening two
64-file panels in TN cartridge went from 692,364 to 721,760 cycles
(+4.25%). The row pointer helper alone ran
2,470 times. The workload stubs some UI routines and never entered the
extra indexed helpers. Retain the 12-cycle call and return cost per use
when assessing the tradeoff. Program names, measured frequencies and
expected sizes have no role in selection.

## Two exact patterns

MIR6502 owns recognition, legality and selection. Use the verified
pre-emission operations and the physical image that won placement and
product selection. Keep the MIR unchanged. Emission consumes the frozen
plan during relaxation and final writing. No new NIR facts, source
annotations or generic instruction matching are required.

| Pattern | Replace | Keep in the caller | Saving for `n` sites |
|---|---|---|---:|
| Indexed word address | Existing 14-byte suffix of one scale-two `MaterializeIndexedAddress` | Index producer, including a zero-byte producer, and indirect access | `11n − 15` |
| Global pointer copy | Four consecutive byte operations, ten bytes in total | All following index setup and indirect accesses | `7n − 11` |

The indexed pattern retains its current A, X, Y, flags, pointer pair
and scaled-Y offset contract. The pointer copy must match the following
operations in order in one reachable block.

| Operation | Operand |
|---|---|
| Direct byte load into A | Global `g`, offset 0 |
| Direct byte store from A | Fixed zero-page slot `p` |
| Direct byte load into A | The same global `g`, offset 1 |
| Direct byte store from A | Fixed zero-page slot `p + 1` |

Match the four typed `Load` and `Store` operations. The audited copies
have already expanded by this point. Looking only for
`MaterializeAddress` misses them. In both patterns use the global's
`SymbolId` and require both bytes to be ordinary, consecutive, relocatable
storage. The pair must be private scratch at `$AC/$AD` or `$AE/$AF`.
Exclude volatile operations, numeric addresses, locals, parameters,
spills, mixed globals, reversed lanes and intervening operations.

Check exact opcodes, addressing modes and operand bytes. Require exactly
two nonoverlapping, zero-addend `Word16` relocations to the corresponding
global bytes. Their operand offsets relative to the replacement start
are 3 and 8 for the indexed suffix, 1 and 6 for the copy. Reject interior
entry points and any other overlapping fixup. Apply the same checks to
each emitted body, followed immediately by `RTS`.

The copy leaf preserves read and write order. On return A holds the
high byte, N and Z describe it, X and Y survive, and all other flags
are unchanged. Keep the [emitter's conservative call handling](../src/codegen/tracked_emitter.rs#L191)
initially. Losing knowledge of Y changed one `DEY` into `LDY #0` in
`FormatDirectoryRow`, reducing a 59-byte estimate to 58 linked bytes.
Do not assume the estimate is exact or retain stale emitter facts.

## One immutable plan

Keep the [selection point](../src/mir6502/mod.rs#L733) before loop
layout. Use the same typed recognizer for early proof retention,
physical range collection, stack analysis and replay. A program with
only pointer copies must be able to qualify. Keep candidate ranges and
relevant original calls in the converged [linked layout](../src/mir6502/preparation.rs#L95),
independent of trace settings.

* **Group identity** is the pattern kind, global ID and pair base.
  Matching bytes at different storage identities cannot share a body.
* **Site identity** is the routine ID, block ID and first operation
  index. Record the operation count, group ID and original stack
  witness. Byte offsets belong to one layout. Distinguish the full
  operation range from the replaced suffix for the indexed form.
* **Body identity** is an index in a deterministic ordered list. Map
  every site to exactly one body. Keep helper labels private and unique
  under both linker and listing name rules. Preserve
  `ACTIONC.OUTLINE.Scale2` for the first indexed group. Check collisions
  with user, runtime and other generated labels before finalization.
  Decline the proposal on a collision. Names serve printing and linking only.

Discard individually unproved sites before pricing. Require disjoint
operation spans and disjoint replaced byte ranges. The two forms cannot
overlap in valid MIR. Conflicting records indicate inconsistent evidence
and cancel discovery. Group the remaining sites and charge each leaf
once, including its return. Keep groups with strictly positive checked
savings. Order by descending saving, then pattern kind, global ID and
pair base. Order sites by stable site key. Reject arithmetic overflow
or an unrepresentable layout.

An empty plan costs no trial. Otherwise freeze every selected group and
append one independent leaf per group in plan order. Do not nest helpers,
search subsets, rerun placement or materialize MIR again. The number of
groups is bounded by the disjoint sites, with at least two per body.
Share the reachability, dominance and call analysis across all candidate
groups in a routine. Keep physical records only for relevant operations,
call targets and ranges. One trial covers all groups.

## Stack and entry guarantees

Retain the [owner and call checks](../src/mir6502/outline/stack.rs),
[observable entry rules](../src/mir6502/outline/entry.rs) and independent
[page-one exclusions](../src/mir6502/parameter_homes.rs#L34). Each site
needs two transient stack bytes at normal ABI depth. A sibling helper
cannot establish this capacity.

Prefer a dominating original direct non-tail call before the first
operation. Otherwise require the first call boundary after the complete
site in the same reachable block to be a qualifying direct call. Retain
its operation, target routine and proof kind. Verify the three-byte
`JSR` and unique unbiased relocation to that routine's entry in every
layout. A tail jump or optional call gives no guarantee.

For a later call, decode straight-line execution from the **end** of the
original suffix or fourth operation, and from the end of its replacement
in each trial. Keep the existing opcode restrictions. An intervening
`JSR` is allowed only at an exact planned site whose own destination,
fixup and balanced body have been verified, including a different group.
Check the full set of helper bindings before validating these paths.
Reuse checked suffixes only within the same layout, block and original
call. Leave cross-block forward proofs and indirect reads inside helpers
outside this design.

## Linked acceptance and rollback

During each emission pass, recheck the operation shape at the recorded
start and consume the full span once. Preserve the indexed producer.
After convergence, verify the unchanged MIR and site inventory, the
producer bytes, all planned calls and the complete ordered helper region.
Each site must call **its assigned body** with one unbiased word fixup.
Reject swapped targets, extra calls, missing or duplicate fixups,
unexpected entry references and branches into helper interiors. Preserve
the existing distinction between code references and biased indexed
operands into deferred data.

Apply the current [whole-image checks](../src/mir6502/outline.rs#L826)
once. Preserve startup, signatures, callable tables, physical homes and
the permitted uniform slide of deferred storage. Replay placement,
product, late rewrite and cleanup proofs. Require a strict linked image
reduction and a known, nonincreasing occupied end. Compare against the
selected image entering outlining. The old single-group result is a
qualification baseline and costs no separate compiler trial.

| Failure point | Image and trace retained |
|---|---|
| No qualifying group or inconsistent plan | Original image entering outlining |
| Any emission, proof, layout or cost failure in the combined trial | Original image entering outlining, with no subset retry |
| Subsequent loop rotation fails | Accepted outlined image, including all its helpers |

An invalid group discovered late can sacrifice a valid group's saving.
Accept that risk to preserve the one-trial limit. Measure regressions
against the current compiler before enabling the change. A successful
rotation must satisfy the [existing permutation checks](../src/mir6502/loop_layout/validation.rs)
and verify the same site-to-body bindings and original calls at their
new offsets.

## Observability and qualification

Keep [phase tracing](MIR6502_PHASE_TRACING.md#optimization-goals) optional.
Report eligible sites across all groups, selected group and site counts,
later-call counts, summed estimates, per-group pattern and savings, and
one linked decision with its actual delta or rejection reason.
`outline_trials` continues to count finalizations. Attribute the copy's
`JSR` range to its first operation and emit zero-length ranges at its end
for the other three. Preserve one event per operation and terminator.
Filtering or truncation must leave the output and work counts unchanged.

The [regressions](../src/mir6502/outline/tests.rs) cover pointer-only
programs, mixed groups, both scratch pairs, deterministic ties, label
collisions, malformed windows and multiple groups sharing a later witness.
They corrupt individual bindings and check image and snapshot rollback.
The [VM tests](../tools/vm-runtime-tests/tests/address_outlining.rs)
exercise entry tables, page crossings, registers, flags and stack limits
on both runtimes. The [qualification report](benchmarks/6502-address-outlining/README.md)
covers the 32-image comparison, TN workloads and LF/CRLF MADS checks at
both origins. Keep diagnostic probes out of production qualification.
