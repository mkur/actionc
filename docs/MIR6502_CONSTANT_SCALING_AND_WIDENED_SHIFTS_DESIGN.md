# MIR6502 constant scaling and widened shifts

Implemented · 24 December 2026 · Optimized Atari 6502
· [Implementation plan](archive/implementation-plans/mir6502/MIR6502_CONSTANT_SCALING_AND_WIDENED_SHIFTS_IMPLEMENTATION_PLAN.md)
· [Qualification results](benchmarks/6502-constant-scaling/README.md)

**Keep the high byte in A across repeated shifts. Compute a scaled index
once before adding the base.** Start with these two changes because both
saved space and time in assembled trials. For an arithmetic
expression such as `CARD(i) * 7`, compare the cost of inlining with the
cost of keeping a shared multiplier in the linked program.

MIR6502 should share the arithmetic identities and width proofs across
these uses. Each selector still decides how to deliver its result. A
private word in memory, a low byte in A and a pointer ready for a field
access have different costs and live state.

## Evidence and priorities

The code quality audit at `a22b3e1d` changed generated assembly and ran the resulting programs.
These are independent experiments. Their savings cannot be added.

| Candidate | Sites per runtime | XEX saving, cart / standalone | Standalone cycles before → after |
|---|---:|---:|---|
| Repeated widened shifts, Mr. Robot | 11 | 131 / 131 | 698,428 → 686,568 over 64 four-enemy ticks |
| Same shifts, Boing | 4 | 84 / 84 | Setup only, untimed |
| Same shifts, Lander | 3 | 27 / 27 | 11,255 → 11,105 in DrawDigit |
| Same shifts, benchmark suite | 1 | 25 / 25 | 118,046 → 116,926 in LIPSUM row 0 |
| Full seven-byte record offset, Mr. Robot | 22 | 330 / 330 | 698,428 → 679,192 over the same ticks |
| Low byte of a product by 20, TN | 1 | 4 / −4 | 874 → 719 in SwapWin |

The record trial also cut the busiest tick from 12,161 to 11,857 cycles. It works for
**every byte index**. A separate 748-byte saving required assuming all
22 indices were at most 36. Treat that figure as an upper bound until
each use has a proof.

### What the other compilers suggest

A separate NMOS 6502 probe read an unsigned byte at `$4600` and wrote a
word at `$4602`. Entries show procedure bytes / cycles through RTS for
all 256 inputs. Size excludes shared routines and time includes them.
The MIR6502 build used standalone with several different products linked.

| Expression | MIR6502 | Mad Pascal 1.7.9 | vbcc 6502 V0.7, `-O=1023 -speed` |
|---|---:|---:|---:|
| `CARD(i) LSH 3` or `CARD(i) * 8` | 45 / 70 | 25 / 47 | 31 / 56 |
| `CARD(i) * 7` | 19 / 199 | 31 / 55 | Word helper, untimed |
| `(CARD(i) LSH 3) - i` | 59 / 90 | 38 / 70 | 38 / 68 |
| `CARD(i) * 40` | 19 / 195 | 17 / 90–95 | Word helper, untimed |

For the shift, Mad Pascal kept the high byte in A and shifted the low
byte in memory. vbcc kept the low byte in A and rotated the high byte
in memory. Its multiply library was unavailable for timing. Mad Pascal
used `8*i - i` for seven, reading the input again for the subtraction,
and a dedicated routine for forty.

Recognize the scale while the compiler still knows the input and
destination. Expanding the identity in Action! already costs 59 bytes.
A new helper for each literal would also compete
with [existing shared products](MIR6502_MULTIPLICATION_SPECIALIZATION_DESIGN.md)
and [row tables](benchmarks/6502-row-products/compiler.md).

## One arithmetic rule, three result requirements

SemIR and verified NIR keep the source widths, conversions, evaluation
order and effects. Work from typed MIR6502 `Extend`, `Lsh`, `Mul` and
address operations. In particular, preserve any truncation *before*
extension. A byte shift followed by extension can lose bits that a
widened shift retains. Emission only encodes the selected operations
and supplies layout and verification evidence.

Use a small pure query on a proven unsigned byte `u` and a positive
constant `k ≤ 255`. Return candidate shifts, one optional addition or
subtraction of the original byte, and a trailing shift. No persistent
IR node, general expression search or source-pattern registry is needed.

| Factor | Calculation | Examples |
|---|---|---|
| `2^p` | `u << p` | 4, 8, 16 |
| `(2^p + 1) << q` | `((u << p) + u) << q` | 5, 20, 24, 40 |
| `(2^p - 1) << q` | `((u << p) - u) << q` | 7, 14, 28, 255 |

For a non-power of two, strip `q` trailing zeros. Test whether the odd
part minus or plus one is a power of two. Reconstruct the factor in
wider arithmetic with `1 ≤ p ≤ 8` and `p + q ≤ 8`. Consider both forms
for three. A shift by eight can place the byte directly in the high
lane. Keep the existing zero, identity and wider power-of-two rules.

* **Full word.** Compute both bytes. The largest product is 65,025.
  Even `256*u` fits. Carry or borrow must reach the high byte before
  any trailing shift. A byte multiply can still deliver a word in A:X.
* **Low byte only.** Compute modulo 256 if the existing
  [discarded-high proof](../src/mir6502/materialize/narrowing.rs)
  covers the entire result. No input bound is necessary. For TN this
  permits `((u << 2) + u) << 2` in byte arithmetic.
* **Complete address.** Preserve `base + k*u + displacement` modulo
  65,536. Using only the low product requires a bound on this exact
  capture. Putting the whole access in Y additionally requires
  `k*max(u) + displacement + width - 1 ≤ 255` after any constant
  adjustment to the base. Always account for carry into the base high
  byte. Follow the [indexed record rules](MIR6502_ADDRESS_GENERATION_DESIGN.md#indexed-records).

Reuse the [operand proof](../src/mir6502/materialize/runtime/products.rs)
and [routine-wide use/def index](../src/mir6502/analysis/use_def.rs).
Start within one block. Require one reaching definition for both lanes
of an extension and account for every use of a removed value, including
successors and terminators. Preserve the captured byte until its last
use. A volatile load may already have produced that byte. Keep the load
in place and never duplicate it, combine two reads or defer a pointer
cell read. Stop at calls, stores with unknown overlap, machine blocks
and control-flow boundaries. Signed extensions, unknown high bytes and
dynamic factors keep their current paths.

## Keep the high byte in A

[Materialization](../src/mir6502/materialize.rs) already turns a power-of-two
multiply into a shift. Keep the [one-bit store consumer](MIR6502_PSEUDO_MACHINE_CONTRACT.md#destination-aware-widened-byte-shifts).
Target counts two and three first, from either spelling. Preserve the
nibble split, larger-count helpers, whole-byte projections, right shifts
and variable counts.

After homes are assigned, match the typed chain that repeatedly reloads
both bytes and doubles the high byte with `ADC`. The following sequence
shifts the unsigned byte in A left by three and retains all eleven bits.

```asm
    ASL A
    STA low
    LDA #0
    ROL A
    ASL low
    ROL A
    ASL low
    ROL A
```

After step `s`, `low = (u << s) & 255` and A contains the high byte.
`STA` and `LDA #0` preserve the first carry. Each memory shift supplies
the next carry. Store the high byte once in its required home. Only
forward the result into an adjacent store or addition when its operand
order, carry chain and live outputs are proved. In particular, adding
a constant to the low byte must propagate carry into the saved high byte.

A hand-coded version of the probe above took **24 bytes and 44 cycles**
with a private ZP low byte. It wrote the destination high byte first.
Keep the original store order by default. That exact version needs two
distinct, ordinary, nonvolatile destination bytes, disjoint from the
source and scratch, and proof that the order and changed exit state
are unobservable. The core itself requires no reordered output stores.

Extend the [private memory shift selector](../src/mir6502/materialize/memory_shifts.rs)
under its existing switches and post-home rewrite driver, before physical
ZP coloring. The proposed machine contract adds only `MirUpdateOp::Asl`
for a direct post-home BYTE `UpdateMem`. It reads and writes that byte,
defines C/N/Z and preserves A/X/Y/V. Reject word, indexed, register and
pre-home forms. Use the existing byte `Lsh` with `FromPrevious` for
`ROL A`. Teach the verifier to recognize the memory carry producer and
reject interrupted chains. Update effects, value invalidation, printer,
encoding and costs together with the [machine contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#private-memory-right-shifts).

The NMOS memory shift writes the old value before writing the new one.
Use only an owned private spill or virtual ZP home. Exclude named storage,
fixed scratch, exposed or volatile memory and devices. Prove the low
and high homes distinct, every displaced intermediate dead and any
surviving home correct. Recheck that placement respects these lifetimes.
The old `ADC` defines V and `ROL` preserves it. A live, unproved V alone
rules out the change. Check A/X/Y and C/N/Z/V through successor blocks
for every replacement. Keep the existing binary arithmetic convention.

## Form a record offset before adding the base

For stride seven, the [current selector](../src/mir6502/materialize/record_bases/scaled.rs)
computes `base + (4*i - i) + 4*i` for an unrestricted byte index.
Its last addition reproduces the original C/V and it leaves `4*i` in
`$AE/$AF`. Keep this fallback.
Prefer reuse of an already valid address. Otherwise, for a captured byte
and immediate or relocatable base, consider the full subtract form.

1. Save `i`. Form the high byte of `8*i` as `i >> 5` **before** the
   subtraction. Form the low byte with three left shifts.
2. Set carry and subtract the saved byte. Load the high byte without
   changing carry and subtract zero with the low subtraction's borrow.
3. Clear carry and add the base once, propagating carry. Leave the full
   address in `$AC/$AD` and retain the original field accesses.

At `i = 32` the subtraction turns `$0100` into `$00E0`. The product
increases from 252 at 36 to 259 at 37. A proved maximum of 36 allows the
modulo-256 sequence even though `8*i` can wrap. Neither array extent
nor the indices seen in a trace prove the bound.

Relax the current `4*i` postcondition only where the
[pointer scratch contract](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#what-an-action-pointer-can-observe)
allows it. Prove that no generated use consumes the omitted definition
and no ABI value, leased home or live capture overlaps a changed write.
Check both lanes and all changed flags, especially C/V. An arbitrary
read of residual scratch creates no obligation. Invalidate reuse facts
for omitted definitions. Replay the proof against final physical homes.
Keep the existing scale-one, two and three paths and row-address choices.

## Selection and cost

* **Shifts.** Use local instruction sizes and cycles for the complete
  chain, including capture, spills and delivery. Neither bytes nor cycles
  may increase and at least one must decrease. Resolve ties and unknown
  costs in favor of the original. No new placement or emission trial.
* **Addresses.** Use the [existing record comparison](../src/mir6502/materialize/record_bases.rs).
  Require a smaller image, no growth in affected routines, identical
  frames, no additional occupied ZP bytes and successful replay.
* **Products.** Keep the [byte-product selector](../src/mir6502/byte_products.rs)
  and its winning executable as the control. Preserve the existing
  two-set-bit `MulByteShiftAdd` ABI and grouping by trailing shift.
  All surviving generated MultB calls must still qualify together for
  that helper with a common `q ≤ 3`.
  The subtract form is inline only. Never reinterpret an explicit call,
  override or unknown binding as arithmetic.

For inline products, identify sites on typed MIR before helper expansion.
Use the same proof in discovery, lowering, direct stores and arithmetic
home reconstruction. Leave products used by selected row tables intact.
Charge for saving `u`, restoring result lanes and retaining any helper
still needed elsewhere. If the 19-byte procedure above grew to 31 bytes,
retiring a 32-byte helper would pay for that change at one or two sites.
At three sites the program would grow by four bytes before layout effects.

Form one proposal from locally smaller sites. Include larger sites for a
helper only if all remaining users can be inlined and the estimated cost
of the group falls when its body disappears. Give resident code no credit
for body removal. Skip the trial when neither condition holds.

Allow at most **one additional grouped comparison per program** for
inlining, never a build per site or factor. Resume from
the [accepted placement and checkpoint](archive/reviews/MIR6502_BYTE_PRODUCT_COST_AUDIT.md#reuse-boundary).
Rediscover the same typed sites and factors. Rebind helpers and prove
changed runtime scratch unobservable in both layouts. Recheck effects,
placement and final addresses. Require a strictly smaller XEX. An unavailable
checkpoint, changed proof or failed verification keeps the control.
Apply the same rules on both runtimes. TN's measured four-byte growth
would reject that standalone trial. Cartridge still needs proof that
its resident call and setup can safely disappear. The pointer scratch
policy grants no permission to change observable runtime workspace.

## Acceptance

1. Execute the selected instructions for all 256 inputs, both incoming
   carries and both overflow states. Check every admitted factor against
   full and low products, both operand orders, stack balance, guard bytes
   and live outputs. Include counts 0, 1, 2, 3, 4, 7, 8, 15 and 16.
2. Check bases near page and address wrap, field widths and Y at 255.
   Reject narrowing with a live high byte and removal of a shared value.
   Test fallback for interrupted carry, changed live V, overlapping homes,
   observable scratch and volatile destinations.
   Include a captured volatile input with exactly one source read.
3. Compare enabled and disabled builds on cartridge and standalone.
   Exercise mixed and last-helper users, row-table retention and failed
   replay. Record selected sites, rejection reasons, helper inventory,
   XEX bytes, cycles and compiler trial counts. A program with no
   qualifying sites should incur no extra emission.
4. Repeat the [audit workloads](benchmarks/6502-constant-scaling/README.md#execution-costs)
   with compiler output. Compare both practice states tick by tick,
   peak cycles, Lander pixels, Boing setup, LIPSUM rows and TN panels.
   Report missed sites separately from measured gains. Keep signed
   CIRCLE reassociation, new range analysis and speed-for-size modes
   outside this proposal.
