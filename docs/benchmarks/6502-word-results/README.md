# Direct word-result stores on MIR6502

> **Historical evidence.** See the [follow-up results](qualification.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

25 December 2026 · `b01475ac` · [Sites](sites.csv) · [Linked sizes](sizes.csv) · [VM traces](vm.csv) · [py65 timings](demos.csv)

The [compiler qualification](qualification.md) reports the implemented rule,
its two excluded sites and the linked execution results.

**Extend the existing post-home store forwarding rule.** Start with
addition and subtraction. They cover 31 of 45 promising sites and every
affected program. Include bitwise results as a separately measured step.
XOR supplies the largest repeatable gain, about 4% in KALSCOPE. One
doubling operation fits the same pattern. A separate shift optimizer
would have little reach here.

These are experiments on reassembled listings. The compiler's existing
proofs were queried without selecting new code. A production change still
needs to validate the earlier store, choose between competing rewrites
and recheck final placement.

## What survives the checks

Count the [16 inputs](../6502-constant-scaling/images.csv) once each,
using standalone except for cartridge Plasma. The initial 33 matches
were sequences ending in `ADC`. Two used `ASL` on the low byte to double
a word. The same store pattern also follows subtraction and bitwise
operations.

| Operation | Seen | Later reader | Fixed destination | Tried | Bytes removed |
|---|---:|---:|---:|---:|---:|
| Add | 31 | 11 | 3 | 17 | 146 |
| Subtract | 20 | 6 | 0 | 14 | 126 |
| XOR | 11 | 2 | 0 | 9 | 72 |
| AND | 4 | 0 | 0 | 4 | 32 |
| OR | 1 | 1 | 0 | 0 | 0 |
| Double | 2 | 0 | 1 | 1 | 12 |
| **Total** | **69** | **20** | **4** | **45** | **388** |

Ten programs benefit. MUSIC and the two PMG demos share Toolkit routines,
so the total counts repeated code. Across both runtimes the scan found
135 sites. The full trial shortened 18 of 30 images and left 12
byte-identical. The savings per execution are 12 cycles for two ZP
temporaries, 14 for mixed ZP and absolute storage, and 16 for two
absolute temporaries. The corresponding size savings are 8, 10 and 12
bytes. All three combinations occur.

### Why these copies survive

The [current matcher](../../../src/mir6502/materialize/peepholes.rs#L1964)
expects a direct load, an immediate low-byte update and a high-byte
update by zero. All seven surviving sites that match this narrower
form have later readers. The [chain exit rule](../../../src/mir6502/materialize/peepholes.rs#L4010)
also expects a following arithmetic operation. Neither handles the
common case of computing a word and finishing the assignment.

In [Mr. Robot's DrawRow](../../../samples/mr-robot/machine.act#L158)
the compiler has already calculated the low byte of `screenRow(y)+left`
in A. The carry is live. The following eight instructions can become
four. Names below abbreviate the actual standalone operands.

| Current code | Direct result |
|---|---|
| `STA $E2` | `STA pixel` |
| `LDA $E5` | `LDA $E5` |
| `ADC #0` | `ADC #0` |
| `STA $E5` | `STA pixel+1` |
| `LDA $E2` | |
| `STA pixel` | |
| `LDA $E5` | |
| `STA pixel+1` | |

The high input in `$E5` remains necessary. Its *new* definition, the
high result, dies after the copy. In binary mode the high operation
already leaves the final A, N and Z. Neither the removed loads nor any
of the stores change C or V. The first store moves earlier, across
both the high load and the right operand read.

### Boundaries

* Eighteen of the 20 rejected copies have later readers of **both**
  result bytes. Two in `LANDER.RandomBelow` have a reader of only one.
  Nine have a reader in another block. In TN's `Pull` the same result
  also feeds `allocp` and the indirect pointer. In Mr. Robot's
  `MACHINE.Player` successor comparisons use the staged result.
  The [site table](sites.csv) records a witness for each live byte.
* MUSIC and both PMG demos update the OS location `$02E5` in
  `PMGraphics`. MONTECARLO assigns its doubled result to explicit
  ZP at `$EC`. All four were excluded by the existing
  [ordinary-storage check](../../../src/mir6502/materialize/layout.rs#L424).
  An explicit address does not by itself establish volatile access.
* The scan covers an adjacent high-byte calculation and a low-then-high
  copy to a direct word. Address calculations qualify through the same
  pattern. Examples include `PMAdr`, `StampBob` and `DrawRow`.
  It excludes helper returns, loads through pointers in the moved
  interval, volatile transfers, wider aggregate copies and chains of
  memory shifts. It gives no estimate for those families.

## Size and execution

| Program | Arithmetic bytes saved | All bytes saved | Where the savings occur |
|---|---:|---:|---|
| Lander | 106 | 126 | 14 sites including drawing, setup, physics and random numbers |
| KALSCOPE | 16 | 80 | Two setup operations and eight XOR results in GenP and GenE |
| Boing | 40 | 40 | MakeTable and MakeFrames |
| Mr. Robot | 28 | 36 | DrawRow, MoveEnemy and Slide |
| MUSIC | 24 | 32 | PMG code and Burst |
| Each PMG demo | 16 | 24 | PMGraphics, PMAdr and PMMove |
| CIRCLE.DM2 | 10 | 10 | Demo caller outside the circle kernel |
| Unlimited Bobs | 8 | 8 | StampBob |
| Plasma | 8 | 8 | ApplyWaveAction setup |

The [VM data](vm.csv) separate raw CPU counts, additional taken-branch
page cycles inside the linked image and the cost of the removed
instructions at their original execution frequencies. The table adds
the page cycles omitted by the pinned VM. These timings exclude DMA and
interrupts. The two trial columns are independent comparisons with the
same control.

| Workload | Runtime | Control | Arithmetic | All |
|---|---|---:|---:|---:|
| KALSCOPE, first GenP to first GenE | Cartridge | 1,467,663 | 1,468,883 | 1,408,859 |
| KALSCOPE, first GenP to first GenE | Standalone | 1,470,164 | 1,470,164 | 1,410,140 |
| Lander, through first frame | Cartridge | 3,312,481 | 3,267,866 | 3,262,386 |
| Lander, through first frame | Standalone | 3,316,794 | 3,268,964 | 3,264,503 |
| Lander, 119 updates after first frame | Cartridge | 859,629 | 854,896 | 866,364 |
| Lander, 119 updates after first frame | Standalone | 860,125 | 855,133 | 855,246 |
| Boing, through first frame | Cartridge | 9,726,125 | 9,653,613 | 9,653,613 |
| Boing, through first frame | Standalone | 9,737,603 | 9,665,103 | 9,665,103 |
| Boing, 119 updates after first frame | Cartridge | 2,031,866 | 1,957,690 | 1,957,690 |
| Boing, 119 updates after first frame | Standalone | 1,958,288 | 1,958,288 | 1,958,288 |
| Mr. Robot, 64 ticks with four enemies | Standalone | 664,456 | 661,807 | 662,155 |
| Mr. Robot, 64 empty-room ticks | Standalone | 295,281 | 293,976 | 294,232 |

* **KALSCOPE** executed the eligible XOR sequences 5,002 times. At
  12 cycles each they saved 60,024 cycles. Cartridge placement added
  1,220 page crossings in both trials. The counter subtractions in
  [GenP and GenE](../../../samples/toolkit/modern/KALSCOPE.DEM#L203)
  still feed the zero tests.
* **Lander** saved 51,014 instruction cycles through the first frame
  and 4,656 on the following updates. The full cartridge trial at
  `$3000` moved the unchanged `BlitXor` from `$33F9` to `$33F1` after
  one XOR edit in `RandomBelow`. The two loop branches now cross a page
  8,568 and 2,618 times. The flight run costs **6,735 more cycles**
  overall. The [independent blitter check](demos.csv) confirms the
  change from 1,787 to 1,834 cycles on aligned buffers.
* **Boing** saved 72,512 instruction cycles through the first frame.
  None of the edited instructions ran during flight. The entire
  cartridge flight gain comes from placement. Its unchanged aligned
  blitter fell from 14,319 to 13,696 cycles.
* **Mr. Robot** executed the `DrawRow` site 136 times with four enemies.
  This accounts for all 1,632 instruction cycles saved. The remaining
  difference, including the empty-room gain, comes from branch placement.
* **Demos** measured with py65 saved 96 cycles in an eight-bob frame
  (16,273 → 16,177) and 12 cycles in the Action! Plasma updater
  (9,022 → 9,010). The default assembly updater stayed at 6,756.

## Recommendation

1. Extend [staged word forwarding](../../../src/mir6502/materialize/peepholes.rs#L1069)
   in the [existing fixed point](../../../src/mir6502/materialize.rs#L3363).
   Keep the current cases. Match the shared eight-operation tail after
   the low result is ready. Allow ordinary direct and immediate high
   inputs, including zero and nonzero constants. Nine candidates use
   an immediate high load. Four use one spill and one ZP temporary.
   Requiring two homes of the same kind would miss those four.
2. Keep the high load and operation intact. Require separate private
   temporary bytes and a writable ordinary target pair. Check both
   high reads against the earlier low destination and the removed low
   store, including physical aliases. Reject unresolved overlap, volatile
   accesses, indirect effects and barriers. Keep source-visible stores
   in low-then-high order. Reuse the [structural proof](../../../src/mir6502/rewrite/posthome.rs#L18)
   for both removed definitions, dependencies and exit state. It does
   not prove the timing of the earlier destination write.
3. Qualify add/subtract first, then bitwise operations. Test the single
   doubling shape only if it uses the same proof. Exercise in-place high
   reads, carry and borrow, live successor and backedge uses, either
   byte alone live, aliasing of either high input and fixed addresses.
   Retest both runtimes and multiple origins, including the adverse
   Lander placement. Keep page alignment separate from the legality
   rule. No new placement search or per-site full-image emission is
   justified by this audit.

See [reproduction and checks](reproduce.md) for the controls, trial
limitations and the evidence behind the estimates.
