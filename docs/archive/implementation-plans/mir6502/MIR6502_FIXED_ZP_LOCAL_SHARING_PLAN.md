# Sharing fixed-address local bytes with MIR6502 parameter homes

## Goal and baseline

Keep TN’s four `Range` locals at the addresses its source specifies. Let an ordinary parameter in another routine use one of those bytes when the compiler can prove that every observable read still gets the right value. Make the decision at compile time. The first implementation covers named parameter homes in the Atari argument scratch window `$A0–$A3`, including both lanes of a pointer and a split parameter lane. Core scratch coloring, spill promotion and persistent homes continue to use their existing reservations. [Range source](../../../../samples/tn/modern/LIB.ACT#L779) · [Current placement policy](../../../MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md)

At `560ca684` and origin `$3000`, TN is 9,544 XEX bytes on cartridge and 9,681 standalone. As an experiment, removing the four address assignments from the source saved 18 and 24 bytes respectively. `Range` stayed at 162 bytes, `Strcpy` went from 40 to 20, and `Fnamecmp` from 109 to 105. That experiment changed the source’s address guarantees. Measure the compiler change against the **original, pinned source** on both sides.

## What the proof must establish

For each candidate parameter lane and physical byte, check both directions. A compiler-generated store may destroy a fixed value needed later or leave a new value for a later numeric read. A source store, callee or ABI operation may in turn destroy the parameter while it is live. Include the period after the parameter’s last use until any different contents can no longer be observed. Two routines with disjoint call stacks can still communicate through `Peek($A1)` after the first returns.

In `Range`, `len` at `$A1` crosses the keyboard call. The reviewed `Getchar` preserves it and returns its character in A and `$A0`. The loop sets `i` at `$A0` after that call. These are separate facts about separate bytes. A callee that restores a byte on return may still read its incoming value. [Keyboard contract](../../../../samples/tn/modern/LIB.ACT#L258) · [Call and memory effects](../../../6502_SHARED_CALLEE_FACTS_DESIGN.md)

## Implementation slices

Commit each slice with its focused checks.

1. **Retain the identity of fixed declarations.** MIR lowering currently flattens absolute locals into a per-frame byte set, and inlining unions those sets. Keep a companion inventory keyed by original routine ID, local ID and byte offset. Record backing, extent, lifetime requirements and aliases from verified IR. Account for volatile accesses and externally observable storage. Preserve the owner and distinguish each inlined use. Derive and cross-check the existing reservation union, including unused declarations, partial overlaps, the `$00FF` boundary and 16-bit wrap. A byte also claimed by a fixed global, volatile or hardware storage, an overlapping declaration of uncertain lifetime, or a permanent runtime reservation stays reserved. This slice should reproduce the baseline images byte for byte. [MIR lowering](../../../../src/mir6502/lower.rs) · [Declaration union](../../../../src/mir6502/ir.rs) · [Inlining](../../../../src/mir6502/materialize/inlining.rs)

2. **Prove when a physical byte is observable.** Build a site-indexed inventory of reads, definite writes, possible writes and address escapes. Retain the origin of each access through lowering where available. Numeric accesses, assembly operands, data relocations, bounded buffers and indirect accesses must contribute even when they never name the local. Use existing ownership and call facts to exclude disjoint targets. For a fixed address, an arbitrary pointer cannot be assumed disjoint merely because the owner’s local address was never taken. Treat an unresolved observation as a conflict wherever it can observe a changed byte.

   Project absolute accesses and fixed ABI accesses to the same physical byte for this analysis. The existing home-liveness analysis tracks fixed MIR homes and omits ordinary absolute memory. Compute per-byte liveness on the CFG, including joins, loops, entry and exits. Only an overwrite guaranteed on every relevant path, independent of the previous contents, can discard the old value. A conditional store cannot do that on its skipped path. A read-modify-write consumes the incoming value first. Include implicit ABI reads and writes for argument staging, entry capture and returns. In analysis-only tests, distinguish `Range.len` from `Range.i` at the keyboard call. Add controls for a value read on the next invocation and a numeric read after return. [MIR effects](../../../../src/mir6502/analysis/effects.rs) · [Home liveness](../../../../src/mir6502/analysis/home_liveness.rs) · [Assembly observations](../../../../src/mir6502/analysis/known_callees/observations.rs)

3. **Check a proposed home in its calling contexts.** Project the candidate parameter’s actual capture, reads, writes and handoff onto the proposed physical lane. Compose the fixed-byte facts with existing call-site and descendant analyses. Check the owner calling the borrower, the borrower calling the owner, and sequential calls with a later read. Include argument setup before transfer, any callee scratch observed during the call, and the result consumed after return. Check every lane for a contiguous word and retain the independent fourth ABI input at `$A3` until consumed.

   Reuse the existing reentry analysis for escaped entries, callbacks, interrupts and unresolved indirect calls. Require evidence for each possible overlapping context. TN’s command table is a concrete case where an address-taken routine and its descendants may appear reentrant. Run this analysis on the pinned TN source before changing placement. For each proposed pointer pair in `Fnamecmp` and each handoff lane in `Strcpy`, trace either the proof or the first blocking site. An unresolved command-table target should identify the relevant call path. Add a positive fixture with independent lifetimes and negative fixtures for a live caller byte, a callee that reads and restores the byte, reentry and a conflict on only the high lane. [Spill calling contexts](../../../../src/mir6502/parameter_homes/spills/contexts.rs) · [Call-site residence facts](../../../../src/mir6502/parameter_homes/calls.rs)

4. **Use the proof in selection and independently replay it.** Keep the complete declaration union. In the optimized parameter selector, query the proof only for a candidate that overlaps a potentially shareable fixed local. Cache byte and call summaries per MIR revision. Apply the same query to leaf pointer selection and the argument-handoff path. Keep object-specific evidence for the verifier. The current program-wide numeric observation set also feeds selection and final verification. Refine an overlap by site only when the proof covers that observation. Keep checks for the parameter’s former inline address and every other physical observer. [Home selection](../../../../src/mir6502/parameter_homes.rs) · [Layout and relocation checks](../../../../src/mir6502/parameter_homes/physical.rs)

   At each verification boundary check the binding against the facts available at that phase. Before accepting a trial, rederive its safety from the retained and selected MIR and the actual old and new layouts, including expanded calls and scratch. A stale proof, an unexplained overlap, or one failing lane rejects that candidate. Reject unproved overlaps injected directly into MIR even if the planner never ran. Use the existing trial cost rule and its exact rollback on equal or larger XEX output. Add verifier mutation tests for an altered lane, new raw read and stale callee review. Record the byte, borrower, conflicting site or successful proof in the existing trace. [MIR verifier](../../../../src/mir6502/verify.rs) · [Trial selection](../../../../src/mir6502/preparation.rs)

5. **Qualify the pinned TN source and decide on the optimized default.** Compare proof off and on with the same compiler, sources, runtime and origin. For each of `$A0–$A3`, record the selected borrowers or the concrete reason reuse failed. Inspect `Fnamecmp` pointer pairs, `Strcpy → MovePage` handoff, the four absolute accesses in `Range`, routine sizes and complete XEX sizes. If the command table, an opaque call or a pointee blocks TN, report the exact site and missing fact before expanding the analysis. Enable the optimization on evidence of a verified size win with the pinned source and passing behavioral controls.

   Run the real keyboard, `Range` and `PopUp` VM cases, pointer comparisons across page boundaries, and ordered copies on both runtimes. Keep the existing TN pointer-reservation assertion as the proof-off control. Add a proof-on case that preserves the fixed addresses and verifies the selected decision, plus an independent hard-reservation fixture that must always reject the overlap. Run the existing Lipsum fixed-local regression to protect live `$E0–$E7` storage. [Current pointer assertion](../../../../tests/mir6502_parameter_pointers.rs) · [Keyboard and menu VM cases](../../../../tools/vm-runtime-tests/tests/tn_dispatch.rs) · [Copy handoff VM cases](../../../../tools/vm-runtime-tests/tests/parameter_argument_handoff.rs) · [Lipsum regression](../../../../tools/vm-runtime-tests/tests/home_admission.rs)

All analysis and verification in this plan belong to MIR6502. Use the existing verified NIR declaration facts at lowering. If a necessary fact is absent there, document it at the shared boundary and run the repository’s shared-contract checks before consuming it.

## Qualification

The trial is available through `Mir6502Config::enable_fixed_local_parameter_sharing`.
Both standard configurations leave it disabled. The opt-in compiler keeps the
ordinary selected executable unless the alternative produces a smaller full
load file. All proof work happens in the compiler.

| At origin `$3000` | Cartridge off / on | Standalone off / on |
| --- | ---: | ---: |
| Pinned TN, XEX bytes | 9,544 / 9,544 | 9,681 / 9,681 |
| `Range`, code bytes | 162 / 162 | 162 / 162 |
| `Fnamecmp`, code bytes | 109 / 109 | 109 / 109 |
| `Strcpy`, code bytes | 40 / 40 | 40 / 40 |
| Independent scalar fixture, XEX bytes | 94 / 86 | 94 / 86 |

In TN, the complete images match byte for byte. `Range.i`, `len`, `f` and
`ch` retain `$A0`, `$A1`, `$A2` and `$A3` respectively. The calling-context
trace rejects each of these four bytes for both borrowers. In `Fnamecmp`,
block 0 operation 7 loads through the incremented `s` in the first
`s^#t^` comparison. In `Strcpy`, block 0 operation 2 reads `t^` to compute
the length for `MovePage`. Either pointer could name any of the four physical
bytes. Admitting the proposed pointer pairs or split handoff requires bounds
on the addresses supplied by callers. The keyboard's preservation of
`Range.len` does not supply those bounds. [TN source](../../../../samples/tn/modern/TN.ACT)
· [Range and keyboard source](../../../../samples/tn/modern/LIB.ACT)

In the scalar fixture, the main routine writes its fixed word at `$A2–$A3`
after calling `Borrow`. Every continuing path overwrites both lanes before
reading them. `Borrow.value` uses that pair and each runtime saves eight bytes.
The VM exercises a page crossing and 16-bit wrap, then checks the result and
both bytes written by the owner. [Fixture](../../../../fixtures/runtime/fixed_local_sharing.act)
· [Selection tests](../../../../tests/mir6502_parameter_pointers.rs)
· [VM tests](../../../../tools/vm-runtime-tests/tests/parameter_pointer_homes.rs)

This implementation checks the entire borrower activation, including reachable
callees, then follows physical liveness through its returns. Only an
unconditional direct store to a fixed address ends a prior value's lifetime.
A reviewed machine routine can supply closed direct read and write ranges.
Argument-dependent machine buffers remain conservative for this proof.
Calls with open directions, unbounded indirect accesses, ambiguous inlined
owners and externally observable entries can reject otherwise disjoint
lifetimes. Ordinary scalar allocations, split handoffs and verifier
replay all use the same byte-level query.
