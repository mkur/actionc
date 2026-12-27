# MIR6502 multiplication specializations

Implemented · 23 December 2026 · [Code generation priorities 1 and 2](archive/snapshots/MIR6502_CODEGEN_PRIORITIES_2026-12-23.md#current-order)
· [Implementation plan](archive/implementation-plans/mir6502/MIR6502_MULTIPLICATION_SPECIALIZATION_IMPLEMENTATION_PLAN.md)

**Use one proof of the operands and result for every multiplication
choice.** Replace the body of the existing unsigned byte helper and
recognize a second byte captured after an unsigned extension. These
two changes work together and require no new MIR operation or helper
identity. A specialization with a different input convention needs
its own typed identity. The first such helper serves constants
with two set bits. See the [linked results and eligibility limits](benchmarks/6502-multiplication-specializations/README.md).

In the [audit](benchmarks/6502-codegen-refresh/README.md), the combined
changes cut MONTECARLO cycles by **40.5%** with identical Action! source.
The earlier selector missed both squares. Replacing the helper alone
leaves those calls on the general word path.

| Compiler | Suite cart bytes | Suite standalone bytes | MONTECARLO cycles, standalone |
|---|---:|---:|---:|
| Baseline `b6a2cf4b` | 5,085 | 5,884 | 8,587,153 |
| Shorter generated MultB | 5,081 | 5,873 | 8,587,153 |
| Recognize the second load | 5,049 | 5,841 | 7,337,517 |
| Both | 5,038 | 5,830 | 5,108,882 |

## What belongs where

SemIR and verified NIR determine evaluation order, conversions, signedness
and arithmetic width. MIR6502 chooses how to compute that value. Emission
binds labels and writes the selected instructions. No source pattern,
symbol spelling or sample identity participates in selection.

Keep three decisions separate.

| Question | Authority | Result |
|---|---|---|
| What values can this site supply? | [Typed operand analysis](../src/mir6502/materialize/runtime/products.rs) and routine use/def | Captured operands in source order, known zero high lanes, literal factors, required result width and removable definitions |
| Which implementations are legal? | [Typed binary selection](../src/mir6502/materialize/runtime.rs) and the [rewrite checks](../src/mir6502/rewrite/driver.rs) | An existing reduction, a helper with explicit input and result lanes, or the ordinary word path |
| Which choice wins for this program? | [Linked product selection](../src/mir6502/byte_products.rs) | One verified program with its own placement, helper inventory and output |

Use a small, short-lived product description inside materialization.
Identify the multiply and any removable extensions by MIR site in the
current routine. Represent the input values with existing typed MIR
operands. Keep the two physical input widths independent of the result
width in `MirRuntimeBinarySelection`. A constant is a property of a
captured operand. Equal operands require the same captured definition or
a separate value proof. Two loads from the same address are insufficient.

Keep existing constant folding, explicit low-result narrowing, power-of-two
reductions and applicable loop strength reductions ahead of helper selection.
An address calculation that needs a bound on the row or that folds the next
addition belongs to the [address design](MIR6502_ADDRESS_GENERATION_DESIGN.md).
The byte specializations here must work for all 256 values of a byte.

## Prove the product once

For a word multiply with no incoming carry and ignored outgoing carry,
prove each operand independently. Accept a byte constant, a word constant
in 0–255, a uniquely captured byte or a word with a proven zero high lane
and captured low lane. An unsigned byte-to-word extension also qualifies
when its producer can be removed safely. Keep the complete word result,
including `$FE01` for 255 × 255. In `CARD(a+1)*b`, a byte addition that
wraps at 255 still wraps before widening.

The missing case in [MONTECARLO](../samples/benchmarks/bench/montecarlo.act#L15)
has this shape, with the volatile input already captured upstream.

```text
u = load.byte a
w = zero_extend.word u
v = load.byte b
r = mul.word w, v
```

Keep both loads in place. Supply the captured bytes `u` and `v` to
the product, with zero high lanes for the word operation. Remove only
the dead extension. The proof works for distinct inputs, repeated
inputs and either multiply operand order. It never requires treating
this as a square.

* Match within one block. Start at the multiply and accept its adjacent
  unsigned extension, or look past one byte load whose destination is
  exactly the other operand. Retain the existing two-extension case,
  including a load that feeds the second extension. Allow only operations
  accounted for by these captures. Do not skip arbitrary intervening loads.
* Both lanes of an extended temp must come from the same earlier definition.
  Check all uses, including lane uses, edges and terminators. Every use of
  a removed word must be replaced at this product. Deduplicate removal
  when both operands refer to the same extension. Other consumers of the
  original byte remain valid. The [use/def index](../src/mir6502/analysis/use_def.rs)
  records occurrences. Establish reaching values from order and unique
  definitions, or decline the match.
* Preserve the identity and order of all reads. A volatile producer may
  already have yielded a stable temp. Never match through a volatile
  operation, mutable pointer-cell evaluation, store, call, machine block,
  barrier or control-flow edge. Reject a live register in place of a
  captured temp, ambiguous lanes, signed extensions and unknown high bytes.
  The ordinary lowering remains available.

Use the same query in candidate discovery, actual exposure and
[arithmetic home reconstruction](../src/mir6502/materialize/arithmetic_homes.rs).
Keep a cheap structural filter and construct indexes lazily. Discovery
may skip a trial only when it can exclude every supported shape. A filter
requiring `Extend` immediately before `Mul` would lose the new case.
Recompute the proof on the current MIR after rewrites or replay. Apply
removals only after all queries against that block's original sites.
The [direct store consumer](../src/mir6502/materialize/store_consumers.rs)
and ordinary expansion must agree on helper, lane order and result.
If reconstructed helper sites disagree with the actual sequence, decline
the home proof.

## Replace the general byte kernel

Keep `MirRuntimeHelper::MulByte` and replace its [generated body](../src/mir6502/runtime.rs#L9)
for every existing binding. There is no reason to compile both kernels
to choose between them. The generated routine is shared by cartridge
and standalone. The private SYSLIB routine also named MultB, resident
MultI, explicit overrides and wide multiplication keep their own bindings.

| Property | Contract |
|---|---|
| Inputs | Unsigned bytes in A and X under the existing binary arithmetic convention |
| Result | A holds the low byte, X the high byte, on every normal return |
| Effects | A, X, Y and flags may change. Balanced stack. No incoming scratch value required. Retain the existing possible reads and writes at `$82–$87`. |
| Binding | One compiler-generated machine block for the selected helper, with RTS supplied by the routine terminator |

Store the multiplicand in `$83` and the multiplier in `$86`. Zero A,
`$82` and `$84`. Shift `$86` right once to put the first bit into carry.
For each of eight rounds, if carry is set, clear it and add `$83` to A.
Rotate A and then `$86` right through carry. The carry out of the low
byte selects the next bit. The loop counter must leave carry intact.
Store the high result in `$87`, then load A from `$86` and X from `$87`.

The add's ninth bit enters bit seven of A. Each rotation moves one
finished result bit into the low byte while shifting out one remaining
multiplier bit. After eight rounds no multiplier bits remain. The
[generated body](../src/mir6502/runtime.rs) occupies 31
bytes plus RTS. It preserves the previous final scratch contents,
including untouched `$85`. These contents grant no new result lanes or
allocation permissions.

The [exhaustive check](benchmarks/6502-codegen-refresh/check_helper.py)
measured 290 → 171 average cycles across all pairs at the tested layout.
V differed for 19,299 pairs. The [private signature](../src/mir6502/runtime_contracts/signatures.rs)
clobbers flags. Audit any more precise exit facts and test live flag
consumers across the call. Neither a clobber nor an observed final load
authorizes a caller to reuse flags without a separate proof.

## Adding a specialization

| Opportunity | Where it belongs |
|---|---|
| Another way to prove a zero high byte | Extend the operand query. Reuse the same helper. |
| Faster code for every pair of bytes | Replace the body under the existing contract. |
| An inline shift or addition | Use typed MIR with its own carry and clobber proof. |
| A helper taking a shift count, one operand for a square, or a genuine word and a byte | Give it a distinct typed key and validate its argument and result lanes. |

The two MONTECARLO products need only the first two changes. A square
helper would require proof of equal values. A genuine word times a byte
stays on the word path until it has its own implementation.

For a new key, define the mathematical result, the proof required at the
site, the conversion to physical arguments, result lanes, entry reads,
possible writes, clobbers and stack behavior together. Extend helper
declaration, [invocation](../src/mir6502/runtime_contracts/invocation.rs),
[verification](../src/mir6502/verify.rs), home reconstruction, generated
binding and trace printing in the same change. A missing proof leaves
the more general candidate available. Do not create a registry of source
patterns or a new selection pass for each factor.

### First additional family to evaluate

An unsigned byte constant with exactly two set bits has the form
`k = (1 + 2^p) × 2^q`, where `p ≥ 1`, `q ≥ 0` and `p + q ≤ 7`.
Group constants by the trailing shift `q`. For example, 24 and 40 share
`q = 3` and use `p = 1` and `p = 2` respectively. In each
[combined Mr. Robot practice build](benchmarks/6502-codegen-refresh/changes.csv),
seven generated MultB call sites load 40 into X and one loads 24.
All eight could share a single body without a separate routine per literal.

The `MulByteShiftAdd` key includes `q`. A receives the captured byte and
X receives the **shift count** `p`. This is a different contract from
MulByte even though the same registers are involved. Derive both counts
from the typed literal and verify the bounds and reconstruction of `k`
using its two set-bit positions. Check reconstruction independently in
wider arithmetic. Retain the literal and count through setup verification
so the verifier can check that the correct immediate reaches X unchanged.
An A/X signature alone cannot establish this. Reject zero or unknown
`p` because DEX would wrap from zero. A zero `q` simply omits the final
shifts. Reversing physical operands must preserve source evaluation order.

The isolated 6502 probe saves A in `$82` and clears the high byte with
LDY #0 and STY `$83`. The loop executes ASL A, ROL `$83`, DEX and BNE
back to ASL for `p` shifts. The last ROL clears carry because
`255 × 2^p ≤ 32,640`. ADC `$82` adds the original byte back and BCC skips
INC `$83` when the low sum fits. Emit `q` more ASL/ROL pairs, then
LDX `$83` and RTS. The product never exceeds 255 × 255. Keep the
conservative scratch footprint and prove differences in final scratch
state unobservable before replacing a call.

| Factor | Helper bytes including RTS | Entry through RTS | General 32-byte MultB |
|---|---:|---:|---:|
| 24 | 30 shared | 55–59 cycles | 163 cycles |
| 40 | 30 shared | 67–71 cycles | 163 cycles |

The py65 probe checked all 28 factors × 256 bytes at `$6000` and
`$60F6` with C/V/N/Z initially all clear and all set in binary mode.
It checked the full product, stack and adjacent guards. Timings use
`$6000` and exclude JSR. The body costs `21 + 3q` bytes. With unchanged
two-byte X setup, replacing the general helper saves only two body bytes
for `q = 3`. One unrelated dynamic product could keep that helper linked
and add 30 bytes. **These are routine measurements.** Require
linked and caller evidence before enabling this family. No bound on a
game coordinate or change to the row optimization is needed.

## Keep selection bounded

1. Use the shorter kernel wherever the current policy already selects
   generated MultB. Keep direct standalone byte products, resident
   cartridge alternatives, disabled optimizations and explicit bindings
   under their existing rules.
2. Include the new second-load shape in the **existing grouped widening
   trial**. Skip it when no relevant product survives. Compare
   against the verified control with the same new kernel. A valid widening
   alternative must actually increase the number of byte products and
   strictly reduce the complete XEX. Count each body once, including all
   remaining MultI dependencies, placement, staging and branch changes.
   The [materialized MIR view](../src/mir6502/mod.rs) uses its own measured
   comparison before final placement.
3. Start the constant trial from the winning generic program. Consider
   a single common `q` covering **all**
   remaining generated MultB calls, with a smaller body (`q ≤ 3`) and no
   larger argument setup. Skip mixed groups. Permit at most one extra grouped
   comparison for this family, never one per site, factor or subset.
   Require replacement of the intended calls and removal of the generic
   body. The widening call-count test alone cannot recognize that win.
   Priorities 1 and 2 incur no such additional trial.

Use the [accepted placement and checkpoint](archive/reviews/MIR6502_BYTE_PRODUCT_COST_AUDIT.md)
for replay under the winning policy. Keep only the decision across MIR
versions. Rediscover current sites, bind helpers, recompute affected
summaries and spill homes, then verify the new placement and final
layout. Preserve the existing guarded rebuild for widening. Skip
optional specialization when a safe replay is unavailable. A failed
proof, missing cost, tie, growth or rejected verification retains the
preceding winner intact. Diagnostics must reproduce that winner.

### Current constant eligibility

The [group check](../src/mir6502/byte_products/factors.rs) matches the ordered
sequence of routine IDs, block IDs and factors in the generic winner and
the replay. A literal X load or an immediate A followed by a direct X load
is a cheap eligibility filter. Only the original typed product authorizes
the new arguments. Each call must retain the immediate count in X and the
[checked helper binding](MIR6502_PSEUDO_MACHINE_CONTRACT.md#runtime-helpers).

The first implementation proves scratch privacy across the entire image.
It resolves all source objects and all direct accesses outside the bound
multiplier against each version's physical layout. It rejects indirect
accesses, opaque code, other calls and any possible alias with the changed
bytes. This covers successors and return paths conservatively. A future
path-sensitive proof could admit more programs by establishing definite
overwrites before all possible reads. Group selection needs no such
assumption today.

## Acceptance

* Exercise both operand orders, different bytes, repeated values,
  explicit double widening, byte wrap, full word stores, arguments,
  comparisons and subsequent arithmetic. Include negative and true word
  inputs, another use on an outgoing edge, ambiguous definitions, live
  carry, barriers and ordered hardware reads. Test the original source
  against the redundant-cast control.
* Extend the [helper test interpreter](../src/mir6502/runtime.rs#L423)
  for accumulator and zero-page ROR. Check every byte pair with carry
  both ways, scratch seeds and guards, return registers and stack.
  Check actual linked routines on both providers and across page
  boundaries. For each further specialization exhaust its declared
  domain and test rejection immediately outside it.
* Compare helper-only, operand-only and combined builds against the
  [28 clean images](benchmarks/6502-codegen-refresh/images.csv).
  Check the cartridge link threshold, mixed dependencies, rollback,
  listings and trace decisions. Keep pending workspace results separate.
  Require no image growth across this corpus. Count trials, core replays
  and parameter searches separately from 6502 cycles.
* Recheck the [measured workloads](benchmarks/6502-codegen-refresh/reproduce.md),
  including TN panels and copies, Lander pixels, the deterministic
  MONTECARLO oracle and both practice traces. Qualify affected MIR6502
  and VM suites, MADS relocation and PAL frame deadlines before release.
