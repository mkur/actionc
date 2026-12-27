# MIR6502 size outlining eligibility audit

> **Historical evidence.** See the [follow-up results](../6502-outlining-eligibility-release/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

26 December 2026 · Compiler `10ed5125` · [Previous qualification](../6502-generalized-outlining/README.md)
· [Design](../../MIR6502_GENERALIZED_OUTLINING_DESIGN.md)

**Start with byte addition and subtraction in single-block final callees
for TN.** This alone saves 39 bytes on each TN build. For the wider suite,
the largest opportunity is sharing direct accesses to fixed compiler and
ABI slots, followed by arithmetic in the sequences being moved. Keep
these two eligibility decisions separate in MIR6502.

The recommended experiments together save **1,258 bytes across 32 images**.
22 shrink and ten remain byte-identical. Excluding both TNDBG builds leaves
832 bytes saved in 20 images. All results are from an instrumented archive.
The released compiler and the sample sources are unchanged.

| Linked XEX at `$2C00` | TN cart | TN standalone | TNDBG cart | TNDBG standalone |
|---|---:|---:|---:|---:|
| Release | 9,045 | 9,059 | 11,821 | 11,835 |
| Only the additional scalar operations and slots (`workspace`) | 9,034 | 9,048 | 11,654 | 11,668 |
| Only byte arithmetic in the final callee (`byte_call`) | 9,006 | 9,020 | 11,775 | 11,789 |
| Both (`shortlist`) | **8,995** | **9,009** | **11,608** | **11,622** |
| Broader direct operands and callees (`direct_callee`) | 8,984 | 8,998 | 11,593 | 11,607 |

TN's first free byte moves from `$5A29` to `$59F7` on cartridge and from
`$5A37` to `$5A05` standalone under the shortlist. Getting standalone
strictly below 9,000 still requires ten bytes. The broader experiment
gets there with two bytes to spare, but needs substantially wider proofs.

## 1. Which whole operations should be shareable?

The current [instruction matcher](../../../src/mir6502/outline/sequence.rs)
admits register transfers, immediates and selected direct byte loads and
stores. It checks ordinary object identity or fixed slots `$A0–$A3`.
This restriction affects retained endings, leaf helpers and prefixes
before a final call. The following comparisons keep the released callee
test. Savings are relative to the same linked release in every row.

| Experiment | Images smaller | Bytes saved | Without TNDBG | TN per runtime |
|---|---:|---:|---:|---:|
| Fixed `$A4–$AB` (`low_scratch`) | 11 | 521 | 215 | 6 |
| Fixed `$AC–$AF` (`pairs`) | 7 | 64 | 58 | 3 |
| Both ranges (`scratch`) | 12 | 585 | 273 | 9 |
| All additional fixed slots (`fixed_zp`) | 12 | 598 | 286 | 9 |
| Byte arithmetic and register updates (`math`) | 13 | 331 | 309 | 2 |
| Additional compiler ZP homes (`homes`) | 6 | 39 | 39 | 0 |
| Byte logic (`logic`) | 7 | 14 | 14 | 0 |
| Byte shifts (`shifts`) | 1 | 9 | 9 | 0 |
| Additional named or numeric ZP (`source_zp`) | 3 | 11 | 7 | 0 |
| Additional direct RAM at `$0400–$7FFF` (`ram`) | 0 | 0 | 0 | 0 |
| Arithmetic, logic, shifts and homes (`core`) | 22 | 478 | 456 | 2 |
| Core plus fixed `$A4–$AF` (`workspace`) | 22 | **1,088** | **754** | **11** |
| All direct variants (`direct`) | 22 | 1,127 | 785 | 13 |

**Treat the fixed lanes as typed operands.** The range includes live
argument bytes and pointer pairs. Sharing must preserve the exact lane,
access order, owner and lifetime, including any named object lent that
storage. See the [pointer scratch contract](../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md).
In TN, `Xloop` stages a byte at `$A5`, `FormatDirectoryRow` prepares
`$AC/$AD`, and `Copy` stages arguments. In TNDBG, repeated setup in
`Copy` accounts for much of the larger result. Boing cart alone supplies
the extra 13 bytes from going beyond the two fixed ranges.

**Model complete byte operations.** All 33 new arithmetic-only leaf
groups use addition or subtraction. For example, TN loads a local in
`Copy` and adds one with `CLC` and `ADC #1`. Three six-byte sequences
become three calls and a seven-byte body, saving two bytes. SORT.DM2's
`QuickSort` also carries a borrow between low and high bytes. A useful
proof must preserve incoming carry, produced carry, other flags and
registers, including when a group starts or ends inside a word calculation.
The linked instructions for each entire MIR operation must agree at
every site and on replay. Keep the existing checks for interior targets,
fixups and changes to adjacent instructions.

The four `core` families save 393 bytes in isolation and 478 together.
They can form longer sequences. In the shortlist, the selected arithmetic,
logic and shift families actually use add, subtract, AND, left shift and
right shift. No selected group needed negation or register increments.
The probe accepts accumulator rotates within byte expansions. It excludes
read-modify-write memory operations.

**Defer indirect reads.** With only ordinary `IndirectIndexedY` loads
added to all direct families, all 32 XEX sizes stay at the direct result.
The broader load probe also accepts live and paged Y, excluding scaled Y.
A paged load in Lander cart and both SORT.DM1 images loses the
[emitter's retained Y state](../../../src/mir6502/emit.rs#L6125) when
separated from its producer. Finalization rejects the complete plan.
Relative to release, those images grow by 90, 36 and 46 bytes. Relative
to the direct experiment, they lose 281, 149 and 206 bytes. The existing
fallback is the pre-outlining input, so it also drops successful release
groups. These are experimental failures. Keep dependent loads out until
there is an explicit producer and index proof. The data gives little
reason to add a second finalization attempt.

## 2. Which callees can end a shared prefix?

A caller replaces an argument prefix and `JSR target` with `JSR helper`.
The helper executes that prefix and `JMP target`. The target's own body
stays in place. The callee sees the original stack depth and returns
directly to the caller. The return address is pushed earlier and its
numeric value can change. This requires both an unobservable earlier push
and a callee that cannot inspect or depend on the return address.

With released prefixes, 940 distinct call sites across the suite reached
the [callee check](../../../src/mir6502/outline/sharing.rs). Only 13
qualified. They produced 39 windows because several prefix lengths may
end at one call. All 39 failed the initial profitability test.

| Allowed final callees with released prefixes | Call windows | Selected groups | Replaced sites | Linked bytes saved |
|---|---:|---:|---:|---:|
| Release | 39 | 0 | 0 | 0 |
| Also byte add/sub in one block | 345 | 20 | 112 | **170** |
| Broader arithmetic, compares and conversions in one block | 345 | 20 | 112 | 170 |
| Also multiple blocks and other leaf operations | 412 | 22 | 119 | 174 |
| Also pointer operations | 506 | 26 | 127 | 190 |
| Also generated callees containing direct calls | 1,248 | 34 | 151 | 198 |
| Also observable Action entries | 1,276 | 34 | 151 | 198 |

The first two arithmetic variants produce byte-identical images to each
other across the suite. All 112 selected sites call
[TN's `Relpos`](../../../samples/tn/modern/LIB.ACT#L205) across TN, TNDBG
and both runtimes. This is one source idiom repeated extensively. The
additional four bytes for multi-block leaves come from Mr. Robot cart.
Pointer operations add four bytes per SORT image through `AddList`.
Nested calls add eight bytes in total across TN and TNDBG. Observable
entries add nothing.

The linked `Relpos` body is small enough to inspect directly.

```asm
    CLC
    ADC.Z global_zx
    STA.Z global_kx
    TXA
    CLC
    ADC.Z global_zy
    STA.Z global_ky
    RTS
```

It reads `$5A/$5B` and writes `$FF/$FE`. No instruction reads the stack.
The original [final-call contract](../../MIR6502_GENERALIZED_OUTLINING_DESIGN.md#a-single-final-direct-call)
still suffices for this example. The prefix contains only immediates and
the generated callee has no nested call. The earlier `JSR Window` stays in
the caller.

| TN prefix ending in `JSR Relpos` | Sites | Original bytes per site | Estimated saving |
|---|---:|---:|---:|
| `LDX #0` | 11 | 5 | 17 |
| `LDA #1`, `LDX #1` | 5 | 7 | 13 |
| `LDX #2` | 7 | 5 | 9 |
| `LDX #$FF` | 3 | 5 | 1 |

The first group replaces 55 bytes with 33 bytes of calls and one five-byte
helper. Together the four groups earn 40 bytes and displace a one-byte
leaf in `Window`, giving the measured 39. In TNDBG the six groups save
46 bytes per runtime after competition.

## Interaction and recommendation

| Enabled together | Saved in 32 images | TN each | TNDBG each |
|---|---:|---:|---:|
| Arithmetic, fixed `$A4–$AF`, byte callees (`simple`) | 1,097 | 50 | 213 |
| Also logic, shifts and homes (`shortlist`) | 1,258 | 50 | 213 |
| All direct operands and byte callees (`budget`) | 1,301 | 53 | 218 |
| All direct operands and broader leaf callees (`direct_leaf`) | 1,305 | 53 | 218 |
| All direct operands and broader callees (`direct_callee`) | 1,373 | 61 | 228 |

The shortlist adds the independent savings exactly, 1,088 + 170.
The wider combination earns 48 more bytes than its independent results
of 1,127 and 198 predict. In particular, three calls from `Copy` to
[`FindNext`](../../../samples/tn/modern/TN.ACT#L395) can now share an
arithmetic prefix. They earn nine bytes and displace the two-byte leaf
for the same arithmetic. This accounts for seven of the final 11 TN
bytes. One more comes from [`Alloc`](../../../samples/tn/modern/LIB.ACT#L116),
two from a source ZP read in `Sort`, and one from a further `Relpos`
prefix in `Inv` using `$E2`. Both `FindNext` and `Alloc` require
reasoning across control flow and nested calls.

The shortlist earns 191 bytes on Lander cart, 113 and 160 on SORT.DM1,
27 each on SORT.DM2, 47 on Boing cart, 32 and 35 on the two standalone
CIRCLE demos, and 12 and 8 on Mr. Robot. Cart precedes standalone
where both are given. Ten images have no closed end of code under the
[existing rule](../../../src/mir6502/outline.rs#L277). They can share
retained endings but cannot append helpers. That rule stays fixed here.

1. **For TN, extend the final-callee proof first.** Retain a single
   generated block, the direct Action ABI, the physical entry, a plain
   return and the direct-call checks. Admit native byte add/sub when the
   complete lowering is stack-independent. Verify direct operands and
   the actual linked implementation, including any implicit helper or
   saved register. Reject stack access, hidden calls, unproved pointer
   access and any intervening entry. Keep volatile accesses and opaque
   or machine code outside this proof. Existing [callee facts](../../../src/callee6502.rs#L303)
   and [return summaries](../../../src/mir6502/analysis/known_callees.rs#L231)
   describe effects and preserved values. Neither proves independence
   from the return PC.
2. **For general size, extend direct scalar matching.** Start with typed
   fixed lanes and explicit byte add/sub. Cover both incoming and
   outgoing carry, identity across routine owners, and live argument
   bytes. These changes together with step 1 capture the entire
   shortlist gain in TN. Extend compiler homes, AND and shifts with
   their own flag and ownership tests for the remaining 161 suite bytes.
   Use bounded typed encodings and the existing post-placement selector.
3. **Defer wider callee analysis and indirect extraction.** The extra
   115 suite bytes above the shortlist involve a mix of broader operand
   and callee permissions. A general interprocedural proof solely for
   those calls has limited support here. Keep the existing exclusion of
   calls inside a moved prefix. The larger figures are conditional size
   measurements, with no safety endorsement for the expanded classes.

## Execution and listing checks

The [TN VM workload](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs)
passed for both combinations below, including TNDBG, both runtimes and
the balanced controls. The eight size images executed were matched
byte-for-byte against the matrix. The workload covers sorting, tags,
panels, menu transitions and guarded copies with stubbed I/O. It
provides no full disk replay or general proof of call safety.

| Image | Release panel cycles | Shortlist | Broader direct and callee | Shortlist copy 256 / 512 |
|---|---:|---:|---:|---:|
| TN cart | 733,830 | 743,166 | 759,226 | 40,691 / 270,985 |
| TN standalone | 733,809 | 743,286 | 759,239 | 39,893 / 268,461 |
| TNDBG cart | 734,094 | 742,976 | 760,580 | 45,164 / 289,926 |
| TNDBG standalone | 734,118 | 743,063 | 760,608 | 44,366 / 287,418 |

Release timings come from the [published workload](../6502-generalized-outlining/README.md#execution-and-controls).
For TN the 64-file panel workload costs about 1.3% more cycles for the
shortlist and 3.5% more for the broader variant. Peak stack during
`InitPanels` stays at ten bytes. Replacing a direct call with a call
and a tail jump adds three cycles per execution before layout effects.
A new ordinary leaf pays a call and a return.

All 32 shortlist images reproduced in separate compiler invocations.
For all 22 changed images, MADS reproduced fresh listings at both the
original origin and `+$0200`, using LF and CRLF. Moving only the origin
in the original listing also passed for 20. Both MUSIC listings have a
pre-existing relocation problem. The [display list in `DL15`](../../../samples/toolkit/modern/MUSIC.DEM#L39)
contains data that the listing prints as instructions such as
`BVS $32C5`. The numeric target stays fixed after the move. MADS reports
an out-of-range branch for both the release and the probe. Regenerating
the listing at the desired origin succeeds.

## Evidence and limits

[Image matrix](matrix.csv) · [Aggregate results](summary.csv)
· [Decisions and hashes](decisions.csv) · [New selected groups](groups.csv)
· [Reproduction](REPRODUCE.md)

The audit tested 38 configurations including the control on each of 32
`-Os` images. The clean release, instrumented control and all published
release hashes agree. The control also reproduces every published
tail, leaf and final-call window count. The probe holds the placed
program fixed, reuses the ordinary selection order and reserves the
existing address recipes first. Each configuration runs the linked
trial and loop-layout selection. The measurements include load headers,
branch relaxation, displacements and rejected trials. No whole-program
compiler timing is inferred from this batched run.

The probe compares complete typed operations and exact encodings. It
can miss equivalent spellings and operands that move at relink time.
It also explores some combinations whose stack, flag or memory safety
would need additional proof. These two limitations make the numbers
neither a guaranteed saving nor a global optimum. The experiment adds
no new compiler options and changes no NIR or ABI contract.
