# MIR6502 generalized code outlining and tail merging

Implemented 25–26 December 2026 · Optimized Atari 6502 · Cartridge and standalone
· [Original qualification](benchmarks/6502-generalized-outlining/README.md)
· [Original implementation plan](archive/implementation-plans/mir6502/MIR6502_GENERALIZED_OUTLINING_IMPLEMENTATION_PLAN.md)
· [Outlining eligibility](#outlining-eligibility)
· [Extension plan](archive/implementation-plans/mir6502/MIR6502_OUTLINING_ELIGIBILITY_IMPLEMENTATION_PLAN.md)
· [Optimization goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#repeated-address-calculations)
· [Address outlining](MIR6502_ADDRESS_OUTLINING_DESIGN.md)
· [Current machine contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#optimization-goals-and-final-address-sharing)

**Extend the existing `-Os` selector to share identical instruction sequences
in one linked trial.** First share common endings with a jump. Then extract
straight-line code into private leaves. Admit a final direct call through a
tail jump under a separate stack proof. Defer helpers that call another
routine and then resume until the compiler can prove the extra nested depth.

The goal is to keep ordinary Action! readable. No source directives, new
command-line option, runtime helper ABI, reserved zero-page storage or
changes to SemIR or NIR are needed. Keep default, `-O2`, `-O3`, disabled
optimization paths and other backends unchanged.

## What TN establishes

At `1439b743`, the [qualified size builds](benchmarks/6502-direct-zp-qualification/README.md)
of [TN](../samples/tn/modern/TN.ACT) already contain four address helpers.
The following diagnostic used those final listings at `$2C00`, without
changing the Action! source. It greedily shared repeated runs of up to 22
instructions, reassembled with MADS and relocated deferred storage.

| TN `-Os` | XEX bytes cart / standalone | Copy buffer cart / standalone | Cartridge panel cycles |
|---|---:|---:|---:|
| Baseline `1439b743` | 9,135 / 9,149 | `$5A83` / `$5A91` | 721,718 |
| Experimental sharing alone | 8,652 / 8,668 | `$58A0` / `$58B0` | 834,966 |

Two 64-entry panels cost 15.7% more CPU cycles with the directory and
display stubs. A 19,500-byte standalone MyDOS copy with a fixed 4,096-byte
buffer went from 1,477,302 to 1,487,247 VM cycles (+0.7%). The experiment
passed the TN VM checks and the disk contents matched. It did not establish
legality for arbitrary inputs, stack depths or callable entries.

| Disjoint groups in that experiment | Cartridge groups | Bytes saved cart / standalone |
|---|---:|---:|
| Common ending without a call | 6 | 39 / 39 |
| Common ending containing a call | 3 | 12 / 12 |
| Returning helper without a call | 31 | 168 / 166 |
| Helper whose only call is the last instruction | 14 | 79 / 79 |
| Helper with a call that must return into it | 17 | 185 / 185 |
| Total | 71 | 483 / 481 |

The three proposed forms account for **286 cartridge bytes** in this
selection. The remaining 197 come from tails containing calls and helpers
with nested calls. Even the 286 include some indirect reads, reused
physical homes and existing helper calls that this design excludes.
Removing an ineligible group can also free overlapping alternatives.

The smaller 8,476-byte cartridge experiment also changed the source and
several local instruction sequences. Use the measurements to prioritize
work. The compiler must decide from the linked result for each program.

## Three ways to share code

Let `L` be the original byte length at each of `N` disjoint proved sites.
Count the original terminator or final call in `L` when present. Absolute
`JMP` and `JSR` take three bytes each. A new `RTS` takes one.

| Form | Replacement | Estimated bytes saved | Extra cycles per redirected execution |
|---|---|---:|---:|
| Common ending | Keep one copy and jump to it from the other sites | `(N − 1) × (L − 3)` | 3 |
| Returning leaf | Call one new copy followed by `RTS` | `N × (L − 3) − (L + 1)` | 12 |
| Final direct call | Call one new copy ending in `JMP callee` | `N × (L − 3) − L` | 3 |

The cycle column covers control transfers. Relocation, page crossings and
changes to surrounding instructions can affect the complete workload.
With two sites the first profitable lengths are four bytes for a common
ending, eight for a returning leaf and seven for a final direct call.

### Common endings

Four TN exits emit `LDA #0`, `STA $A0`, `RTS`. Keep one five-byte ending
in place and replace the other three by jumps. This saves six bytes and
uses no extra stack. The retained copy gets a private label. Each redirected
path arrives with its own register values and returns to its own caller.

* Start with suffixes ending in an explicit `RTS` of an ordinary Action
  routine, or an unconditional absolute jump to the **same block in the
  same routine** with no edge arguments. Require the physical terminator.
  Exclude fallthrough, conditional branches, exits to the OS, existing
  tail calls and call-containing suffixes.
* Share return suffixes across routines only when the return ABI, result
  locations, stack convention and physical effects agree. All frame
  obligations must already be discharged. The shared label is internal.
  Preserve every original routine entry and its callable identity.
* Keep each redirected terminator associated with its original MIR exit.
  Record the transfer to the retained suffix and its final destination.
  A jump to a common label must never bypass a required operation, add a
  fallthrough path or produce a cycle of forwarding jumps.

### Straight-line leaves

Eight loads of the same two bytes of the `PopUp` menu pointer into A and X
each cost six bytes in the listing. Eight calls and a seven-byte leaf cost
31 bytes, saving 17 if all sites qualify. The caller resumes immediately
after its replacement `JSR`. A, X, Y, flags and memory at that point must
match the original sequence for every permitted input.

Initially admit only reviewed register operations, immediates and direct
accesses to identified ordinary bytes. Keep index-dependent memory
accesses, indirect accesses, I/O, volatile operations, read-modify-write
memory operations and stack instructions outside the generic matcher.
The two existing address patterns retain their specialized proofs.

### A single final direct call

For a straight-line prefix followed by an original `JSR callee`, emit
`JSR helper` at each site and end the helper with `JMP callee`. The callee
returns directly to the original continuation. Its entry must see the
same arguments, machine state and stack depth. Require a typed direct
routine call, known returning ABI, unchanged callee identity and an
unbiased relocation to the entry. Exclude runtime helpers, parameter
capture machinery, indirect calls and targets that can inspect a return
address, depend on the caller's PC or manipulate the stack outside the ABI.

The distinction matters in TN. Six sites prepare different arguments,
then execute `JSR Window`, `LDA #1`, `LDX #1`, `JSR Relpos`.
The 60 original bytes become 18 bytes of calls and a ten-byte helper
ending in `JMP Relpos`. **This 32-byte saving is deferred.** The earlier
`JSR Window` returns into the helper, with another return address still
live. A tail jump to `Relpos` solves only the last call.

## Outlining eligibility

Implemented 26 December 2026 · [Audit](benchmarks/6502-outlining-eligibility/README.md)
· [Release qualification](benchmarks/6502-outlining-eligibility-release/README.md)
· [Implementation plan](archive/implementation-plans/mir6502/MIR6502_OUTLINING_ELIGIBILITY_IMPLEMENTATION_PLAN.md)

Keep two independent decisions in MIR6502. The helper jumps to the same
callee at its current linked entry. The shared prefix must work at a new
location for every caller's incoming machine state. Adding an operation
to one set must never implicitly extend the other.

### Returning callee

Allow native byte addition and subtraction alongside the original scalar
operations in a generated, single-block Action callee. Require the direct
parameter and result ABI and a real `RTS`. Prove from the typed body and
its final encoding, including any entry and exit code, that only the
`RTS` accesses the stack or SP. Exclude alternate entries into the body,
implicit saves, hidden calls, indirect memory, volatile or hardware
access, inline machine blocks and unresolved effects.
Register preservation and balanced stack depth alone cannot establish
independence from the return address. Recheck that property in every
accepted layout. The [linked check](../src/mir6502/outline/sharing.rs)
allows only direct ZP or RAM at `$0400–$7FFF` for data accesses. It checks
the whole instruction stream from entry to return once per target in
each layout. A selected prefix protects its target against redirects.
When a redirect has already won there, the prefix must stand down.

Known direct nonvolatile ZP data in the callee may qualify when its
actual operands exclude page one. This gives no permission to move
those accesses into a helper. For example, TN's
[`Relpos`](../samples/tn/modern/LIB.ACT#L205) adds two offsets and stores
the results. Its callers can share `LDX #0` followed by the final call.
The additions stay in `Relpos`. Any preceding call stays in the caller.

### Movable operations

Apply the following rules to retained endings, returning leaves and
the prefix before a final call. Keep the existing proof for each form.

* Admit identified direct bytes in additional fixed lanes `$A4–$AF` and
  compiler-placed ZP homes. Distinguish ABI arguments, pointer scratch
  and storage lent to a named object. Preserve logical owner, lane,
  lifetime and access order under the [scratch contract](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md).
  Keep new fixed lanes owner-scoped. Do not extend the movable set to
  arbitrary numeric addresses or source-assigned ZP.
* Admit complete byte add, subtract, AND and constant shifts of A,
  including rotates through carry. One MIR operation may expand into
  several instructions. Match the entire expansion, including operand
  preparation, carry setup, every shift and each relocation. Preserve
  the distinction between setting, clearing and consuming incoming
  carry. A span may start or end within a word calculation only when
  carry, other flags and registers flow unchanged across the new
  transfers. Reject hidden dependencies on the original emitter state.
* Keep specialized address recipes first. Exclude indexed and indirect
  memory, memory read-modify-write, volatile accesses and stack operations
  from generic matching. In particular, a load relying on a previously
  prepared Y value cannot move independently of its producer.

This extension uses the existing 16-operation bound, original-call
witnesses, page-one exclusion and single linked trial. It introduces
no nested helpers, multi-block callee analysis or placement retries.
The [operation matcher](../src/mir6502/outline/sequence.rs) counts one
MIR operation per record. Reservations and attribution use that count.
Pricing, relocation and final checks use the complete encoded length.

## What constitutes a match

Keep the [selection point](../src/mir6502/mod.rs#L733) after placement and
product selection and before loop layout. MIR6502 selects from the winning
verified program and its converged physical layout. Emission records
instruction boundaries, writes the selected instructions and resolves
labels. Listing text, source names and coincidentally identical byte
strings have no authority over eligibility.

Extend the [linked layout](../src/mir6502/preparation.rs#L95) with compact
records for potentially eligible spans. Collect them independently of
tracing. The [proof retention check](../src/mir6502/outline.rs#L446) must
also admit a program with only repeated tails or generic sequences.
Use a cheap typed prefilter before retaining evidence. Reuse the selected
emission and its relocation index. Discovery must require no extra emission.

* **Site.** Identify the owner routine, block, first operation, operation
  count and optional terminator by stable IDs and indices. Keep physical
  byte ranges specific to one layout. Require reachable, consecutive whole
  operations within one block, a unique entry at the start and the stated
  exit. Preserve any entry label at the original start. Reject a branch,
  callable reference, data reference or alternate entry into the interior.
* **Instructions.** Bind the typed operations to a sequence of selected
  opcodes, addressing modes, operand widths and values. Normalize each
  relocation by its position in the sequence, kind, typed target and signed
  addend. Require exact agreement for every operand. Regenerate fixups
  against the new layout. Reject unsupported, missing, overlapping or
  ambiguous fixups. A hash can locate candidates. Compare the full records
  before grouping.
* **Storage.** Require the same logical storage, byte lane, physical home
  and access class. Include the owner for parameters, locals and spills.
  Permit common globals and defined ABI locations across routines. A
  shared zero-page number alone gives no such identity. For example, the
  four exits using `LDA $E3` in the experiment may refer to different
  objects even though the opcodes match.
* **Machine state.** Check the same ordered reads, writes, flag inputs and
  outputs, register effects, scratch definitions and call effects. Values
  entering two sites may differ. The shared instructions must implement
  the same transformation for every admitted state. Account for emitter
  facts such as a known Y value, scaled offsets and suppressed reloads.
  Exclude partial operations, implicit zero-byte producers, split fused
  comparisons, prologues, inline machine blocks and opaque barriers.

Use typed instruction descriptions to emit private bodies with symbolic
operands. Keep the MIR unchanged. Binding a shared label invalidates
fallthrough-only knowledge. Recheck the retained suffix at that label,
including the original path. Use conservative [tracked emission](../src/codegen/tracked_emitter.rs)
after a replacement call. Reject a match that needs hidden entry state
which cannot be established at every site. Do not copy bytes out of an
already linked executable.

## Stack and entry proofs

Preserve the [owner and entry restrictions](../src/mir6502/outline/entry.rs)
on both runtimes. Reject indirect calls, barriers, machine blocks,
unbalanced stack changes and SP clobbers in an owner under the existing
rules. Preserve normal entries, verified observable command entries,
split callable-table relocations, fixed locations and startup behavior.
Keep new labels private and collision-free in both link and listing
namespaces. A shared suffix adds no public entry or routine signature.

| Form | Proof required at every site |
|---|---|
| Common ending | Same incoming stack convention and final transfer. Introduces no stack access and needs no spare-capacity witness. |
| Returning leaf | Two free bytes at normal ABI depth, established by an original direct call under the existing rules. |
| Final direct call | The replaced original call itself establishes the two bytes. Prove that pushing earlier is unobservable and that the tail jump reaches the same callee at the same depth. |
| Call returning into a helper | A separate bound covering the entire nested call chain, including callbacks and interrupt assumptions. Decline while that proof is absent. |

For either new `JSR` form, apply the independent [page-one exclusion](../src/mir6502/parameter_homes.rs#L34)
before selection and after relocation. The two bytes written by a call
can remain changed after `RTS`. Prove the intervening operations cannot
observe or overwrite them. An ordinary pointer may designate page one.
The [native indexed access contract](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#native-indexed-accesses)
does not authorize an extra stack write visible to a pointee.

For a leaf, retain the [original call witness](../src/mir6502/outline/stack.rs).
Use a dominating direct non-tail call or the first qualifying call boundary
later in the same reachable block. Verify the complete path from the end
of the replaced span to a later call in both layouts. Protect witnesses
and their required paths when resolving conflicts. Only independently
verified balanced leaves may intervene under the existing path rules.
Never use an inserted call to prove another site's capacity.

For the final-call form, verify the original direct `JSR`, the replacement
`JSR` and the helper's final `JMP` with their exact target relocations.
Record this mapping separately from a surviving witness. A moved call
cannot simultaneously serve as another site's original witness. Reject
calls with observable return addresses, unresolved stack effects or
incompatible parameter and result contracts. A balanced return alone says
nothing about peak depth while a nested callee runs.

## Bounded selection and one linked decision

Extend the [immutable address plan](../src/mir6502/outline.rs) with
distinct records for retained endings, leaf bodies and final-call bodies.
Use the existing optimized size, peephole and address-outlining gates.
No new forms run on a path that disables today's selector.

1. Select the existing profitable address groups unchanged. Reserve their
   complete operations, producer ranges and witnesses. Never mine generated
   helpers or redirect calls into them. Protect the current indexed and
   copy optimizations from overlapping generic candidates.
2. Enumerate suffixes and straight-line windows up to 16 complete operations
   per start, counting a terminator as one. Stop at an unsupported operation
   or control boundary. Intern instruction records once and index bounded
   sequences. Share dominance, entry, stack and relocation analysis per
   owner. Avoid pairwise scans of all sites and subset searches.
3. Filter unproved sites before pricing. Within a group take disjoint
   occurrences in stable site order. Prefer the largest positive estimated
   saving, then a common ending, a leaf and a final-call body, then stable
   instruction and site keys. For an ending retain the first eligible
   site. Reserve it as well as every redirected site. Check conflicts in
   both operation and byte ranges, including entry labels and protected
   calls. Reprice affected groups as occurrences disappear. Keep only
   positive savings with at least two sites. Use checked arithmetic.
4. Freeze all bindings before relaxation. A site may belong to one group
   only. No generated body calls another generated body. Emit at most
   one combined proposal, with no placement retry, repeated selection
   or search for a smaller subset. An empty plan costs no trial.

The 16-operation bound limits compiler work. Measure missed opportunities
and memory cost before widening it. The diagnostic used instruction
counts, so its search space differs from the proposed selector.

During each emission pass, recheck each binding and consume each selected
span once. After convergence, verify the original instructions against
the recorded proof, each redirect and destination, the complete ordered
helper region and all surviving calls. Account for every removed or moved
relocation. Permit only the planned new edges into retained tails and
helper entries. A helper region must be unreachable by fallthrough.

Apply the [whole-image checks](MIR6502_ADDRESS_OUTLINING_DESIGN.md#linked-acceptance-and-rollback)
to the combined result. Replay placement, product, late rewrite and
cleanup proofs. Preserve the ABI, runtime binding, entry tables, skipped
ranges and storage layout except for the permitted uniform slide of
deferred storage. Require a strictly smaller linked image, a smaller XEX
and a known nonincreasing occupied end. Charge changes in branch forms,
register reloads and all helper bodies. Reject ties.

On failure retain the complete image and trace entering outlining.
This can lose existing savings if a new group fails late. Compare each
extension against the preceding qualified selector, including address
groups, retained endings and helpers. Narrow admission on regressions.
Keep one linked trial.

Price [loop layout](MIR6502_LOOP_LAYOUT_DESIGN.md#selection-and-rollback)
against the accepted image. Exclude rotations that move a retained tail,
redirect or witness outside the layout validator's supported cases.
Rebind all sites by stable IDs and verify their transfers, original
witnesses and physical ranges again after any rotation. A failed rotation
retains the accepted sharing result.

## Evidence required before enabling each form

Extend [phase tracing](MIR6502_PHASE_TRACING.md#optimization-goals) with
counts by form, rejection reason, overlap losses, retained sites, body
bindings, original stack witnesses, estimates and the actual linked delta.
Keep `outline_trials` as a count of finalizations. Attribute a replacement
transfer to the first consumed operation and record zero-length ranges for
the rest, including any consumed terminator. Keep the retained tail's
original ranges. Show its incoming edges and each helper's callers
separately. Filtering or disabling tracing must leave the image and work
counts unchanged.

* Extend the [selector tests](../src/mir6502/outline/tests.rs) with neutral
  examples for each form, including programs with no address candidates.
  Check two-site break-even lengths, overlapping repeats, deterministic
  choices, mixed address groups, aliases at the same ZP byte, different
  relocation addends, interior references and stale machine state. Corrupt
  individual branches, destinations, fixups and witnesses to test rollback.
* Extend the [VM tests](../tools/vm-runtime-tests/tests/address_outlining.rs)
  across both runtimes. Check live registers and flags, ordered accesses,
  low stack space, page-one observations, multiple entry paths and return
  continuations. Include a legal final call and the rejected two-call
  example. Check listings, maps and MADS relocation at two origins,
  including branch-range and deferred-storage boundaries.
* Compare the [32-image baseline](benchmarks/6502-direct-zp-qualification/images.csv)
  and independent fixtures with each form isolated and combined. Report
  reachable sites, XEX and occupied-end changes, cycles, peak stack, build
  time, retained evidence and trial counts. Require unchanged output for
  other goals and disabled paths. Confirm no loss of current address
  savings. Check TN and TNDBG directory, menu and file-copy behavior
  separately from compiler profitability. Publish misses as well as wins.

The [machine contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#optimization-goals-and-final-address-sharing)
records the qualified forms. Keep it synchronized with the selector,
emission and layout checks.
