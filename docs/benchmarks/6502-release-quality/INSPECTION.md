# MIR6502 generated code at the release freeze

27 December 2026 · `23dd30d5` · [Measurements](MEASUREMENTS.md)
· [Reproduce](REPRODUCE.md#reproduce-the-inspection)
· [Inspection plan](../../MIR6502_RELEASE_AUDIT_AND_CONSOLIDATION_PLAN.md#3-inspect-the-generated-code)

The clearest recurring costs in this sample are repeated word address
setup, argument copies and the placement of loop tests. The byte blitters
already keep a common index in Y. The display tests pass with a mixture
of Action! and assembly. Three known loop placement losses reproduce
at the original addresses.

[57 linked instruction ranges](routines.csv) give exact bytes, procedure
sizes, half-open addresses and assembly. The examples below shorten
symbol names and resolve some operands numerically. Each visit counts
execution of the **first instruction** in the selected range. A zero is
observed, a blank is unmeasured. Use [the complete procedure map](procedures.csv)
for code outside these ranges. All costs labelled *estimate* use local
instruction or byte arithmetic with other code fixed. They do not predict
the outcome of a compiler change.

## TN and TNDBG

At `$2C00`, `-Os` frees 336 bytes in TN and 711 in TNDBG on either
runtime. The [copy capacity and VM tests](MEASUREMENTS.md#tn-at-2c00)
show where the savings go. With the same transfer arenas, TN pays about
10% more CPU time for directory initialization and 8–12% for copy.
Neither measurement includes physical disk latency.

**Directory.** In TN cartridge the 240-byte balanced `FormatDirectoryRow`
becomes 185 bytes. TNDBG has the same sizes. The
[18-byte row probe](probes.csv) at `$70F8` shows why the change costs
226 cycles on TN cartridge and 228 on standalone.

```asm
; TN cartridge -Os, FormatDirectoryRow at $3ED1
JSR $4E4F          ; shared setup for the current row
LDY $E3
LDA ($AC),Y
JSR Internal

; ACTIONC.OUTLINE.Copy at $4E4F, 11 bytes
LDA s
STA $AC
LDA s+1
STA $AD
RTS
```

The balanced site at `$3F91` has the ten setup bytes inline. Eight
static calls in the size-mode row routine and two in `SetWin` share one
helper. The row probe enters it 19 times. *Estimate* — 59 bytes saved
across those ten sites, with 228 cycles spent on 19 extra JSR/RTS pairs
per test row. The balanced cartridge path also paid two branch page
cycles, which disappear at size. TNDBG's helper starts at `$58A1` and
serves eleven sites including one outside the two procedures. Keeping
the pointer live longer would require proving both that `s` is unchanged
and that intervening calls preserve the selected pointer bytes.

**Panels.** Cartridge `SetWin` falls from 604 to 538 bytes. TNDBG adds a
three-byte counter increment at `$41FB` in its 541-byte size-mode version.
The 32-byte `SwapWin` still spends 22 bytes from `$4176` on setting up
20, calling the cartridge multiplier, adding one, storing `zx` and
returning. That executes once per swap. The [source](../../../samples/tn/modern/TN.ACT)
toggles `winnum` and calls `SetWin` before using it. A two-value
replacement would need the post-call range of the global.

**Copy and shared returns.** TN cartridge `Copy` falls from 625 to 565
bytes. At `$4747` and `$483D` it calls the same 13-byte helper to
initialize `mem` from `buffer`. The two three-byte calls and that helper
replace two 12-byte copies, saving five bytes locally. TNDBG's 804-byte
`Copy` uses the same shape at `$502B` and `$519A` amid additional
`MarkCopy` diagnostics. The panel positioning calls share a cheaper tail.

```asm
; TN cartridge -Os, Copy at $4732, one of five callers
JSR $4DD4
; ACTIONC.OUTLINE.Call.4 at $4DD4
LDA #$01
LDX #$01
JMP Relpos         ; Relpos returns directly to Copy
```

The balanced sequence at `$48E0` takes seven bytes. *Estimate* — five
such sites shrink from 35 to 22 bytes and pay one extra three-cycle JMP
per execution. The caller must need no further work inside the helper.
The jumps from `Bget` and `Bput` to `BlockIO` are already written in
source assembly. Crediting those to the optimizer would overstate its effect.

## Mr. Robot practice

Standalone `-O2` at `$3000`. The [practice VM test](../../../tools/vm-runtime-tests/tests/mr_robot.rs)
holds right for 64 updates with zero or four injected actors. The
counters cover PlayTick through Paint to the next Sample. Each VM cycle
is charged to the procedure containing the executing PC. Callee costs
stay with the callee. The VM omits taken branch page penalties.

| Procedure | Bytes | No actors, cycles | Four actors, cycles | Observation |
|---|---:|---:|---:|---|
| ROOM.Unpack | 437 | 0 | 0 | Called for room loading, outside both update windows. |
| PLAY.MoveEnemy | 837 | 4,736 | 47,063 | The cursor advances once per update even for empty slots. |
| PLAY.Walk | 304 | 15,008 | 15,008 | 64 four-byte input captures in each run. |
| PLAY.Contact | 142 | 8,720 | 8,720 | 64 probes for support above the player in each run. |
| MACHINE.Paint | 326 | 50,960 | 76,048 | Entered 64 times per run. |
| MACHINE.DrawRow | 277 | 0 | 87,344 | 136 row entries with four actors. |

* [Movement](../../../samples/mr-robot/play.act) uses `(cursor+1) & 3`.
  At `$3D17` it scales by seven with shifts and subtraction in ten bytes,
  including an intermediate store. The bounded index keeps the low-byte
  product in range. At `$4813`, Walk uses 45 bytes to receive the record
  pointer, stage four bytes in ZP and copy them into the value parameter.
  Dropping that snapshot needs a proof that subsequent observable reads
  still see the incoming value.
* Contact uses 20 bytes at `$4465` to form `INT(row)-1`, call Support and
  store the result. Row zero requires a negative neighbor. A byte-only
  decrement would change the argument from `$FFFF` to `$00FF`.
* [Rendering](../../../samples/mr-robot/machine.act) uses 24 bytes at
  `$4ED2` to double the row index, propagate its ninth bit into the base
  address and load the screen pointer. All 136 calls reached it. The
  following two-column loop uses a 15-byte initialization and test at
  `$4EFA`. The address setup repeats even for nearby rows. Narrowing or
  caching it needs a row bound and stable table contents across calls.
  The room loader's similar offset read at `$3721` contributes nothing
  to these 64-update measurements.

## Toolkit SORT and ALLOCATE

The [SORT VM workload](../../../tools/vm-runtime-tests/tests/placement_trials.rs)
sorts 500 deterministic bytes ascending and then descending in DM1.
DM2 sorts 40 pointers to counted strings. It verifies order, adjacent
guards and the unchanged string pool. Cartridge `-O2` at `$3000` took
1,505,295 and 1,279,500 VM cycles for DM1, and 198,341 for DM2.
Standalone took 1,538,772, 1,303,167 and 200,375 respectively.

**DM1.** The 348-byte Partition prepares a comparison in 17 bytes at
`$333D`, loading both words from absolute homes and passing the high byte
of the pivot through `$A3`. It reached that site 3,026 and 2,104 times.
The homes must survive nested comparisons and swaps. Moving them to ZP
without respecting those callees would risk corrupting the scan.

```asm
; Swap, DM1 cartridge -O2 at $317F
STA i              ; three two-byte stores
STX $E1
STY j
LDA i              ; the same three registers are restored
LDX $E1
LDY j
JMP BSwap
```

This 12-byte capture and reload inside a 16-byte wrapper ran 1,305 and
837 times. *Estimate* — 38,556 cycles across both sorts for those six
instructions. Any deletion must establish that the stores and resulting
flags are unnecessary along the tail edge. BSwap itself spends another
23 bytes at `$3126` reconstructing the address of element `i` after
reading it. That pointer competes with the address of `j`. The 79-byte
DM2 Compare instead selects a typed comparator and ends the observed
string path with a five-byte reload and jump at `$33E3`, visited 329 times.
The selected string path alone cannot justify dropping the other dispatches.

**ALLOCATE.** The [fixture](../../../fixtures/runtime/allocate_word_load_sharing.act)
keeps the actual toolkit procedures. The [direct calls](probes.csv)
walk past a 255-byte block to split a 264-byte block for a 256-byte
request, then independently test Free between two neighbors. Alloc took
346 cartridge and 382 standalone NMOS cycles. Free took 464 on both.

```asm
; Alloc, cartridge -O2 at $303F
LDY #$00
LDA (current),Y
CMP nBytes         ; carry is the no-borrow input to the high comparison
INY
LDA (current),Y
SBC $A1
BCS found
```

This test occupies 13 bytes inside a 241-byte Alloc. Standalone Alloc
uses 257 bytes, including an eight-byte pointer copy before the same
test at `$3073`. The test runs twice in this walk. *Estimate* — the four
extra ZP instructions account for 24 of the 36 additional cycles. Both
Alloc and Free load the list head twice in 20 bytes at `$301A` and
`$3122` on cartridge. The two destinations need the same word.
By contrast, the 19-byte next-link update at `$3054` must keep the old
pointer valid until both bytes have been fetched.

## Boing and Lander

Both 58-byte blitters at `-O2` use the same Y for every byte operand.
The column test stays in the register. There is no address comparison or
overlap fallback in either inner loop. Source and destination advance in
the original forward order. The [direct probes](probes.csv) checked
aligned buffers, crossings, identical pointers and overlaps of one byte
in either direction. A change to traversal order would need a stronger
alias proof.

```asm
; BOING.Blit, cartridge $44BD, 9 bytes
LDA ($A2),Y
STA ($A0),Y
INY
CPY #$0C
BCC $44BD

; LANDER.BlitXor, cartridge $33FD, 13 bytes
STY $E2            ; temporary index copy on every iteration
LDA ($A2),Y
EOR ($A0),Y
STA ($A0),Y
INY
CPY #$04
BCC $33FD          ; next PC $340A crosses back into page $33
```

Boing copies 52 rows of twelve bytes in 13,696 aligned cycles and
13,713 crossing on both runtimes. Lander XORs twelve rows of four.
It takes 1,834 / 1,847 cycles on cartridge and 1,787 / 1,800 standalone.
Only 36 taken inner branches cross a page per cartridge call. The other
eleven cycles come from the row branch at `$3428` back to `$33FB`.
The corresponding standalone branches stay on page `$34`. This is a
placement cost on identical loop shapes.

The extra STY in Lander has no direct reader inside the routine. The
final column home is a different byte, `$E1`. *Estimate* — the store
costs two bytes and 144 cycles across 48 iterations per call, before
any layout change. Removing it requires proving the temporary write is
unobservable under the indirect memory and scratch contracts.

The [120-frame VM scripts](../../../tools/vm-runtime-tests/tests/reaction.rs)
counted 624 and 48 first-byte-loop visits through the first frame.
The following 119 updates executed 74,256 Boing byte copies and 11,424
Lander XORs, corresponding to one and two blits per update. The separate
aligned and crossing probes use synthetic addresses. Their times cannot
be substituted directly for the frame totals.

## Plasma and Unlimited Bobs

The [startup measurements](cycles.csv) and [display checks](display.py)
answer different questions. CPU probes include indexed and taken branch
page costs. Atari800 7.3.1 measured publication cadence on the linked
images with XL AltirraOS and display DMA. Neither measurement establishes
how a hypothetical all-Action! rewrite would perform.

**Plasma, cartridge at `$3000`.** The 87-byte Action! FillPage rebuilds
both 16-bit pointers in 42 bytes from `$30C6` on each of 256 iterations.
The input index wraps at the supplied pattern length while the output
index wraps at 256. A single shared index would change that relationship.
The bounded 64-byte pattern takes 27,420 cycles after argument capture.
This happens during setup.

Raster and ApplyWave are [source assembly](../../../samples/demoscene/plasma.act).
At `$3281`, the 52-byte ApplyWave uses three shifts and consumes carry
with `LDA #$60 / ADC #$00` inside a 16-byte sequence. It patches 160
rows in 6,756 cycles on either list. Both lists passed the ordered
read/write and guard checks. All three goals have the same XEX. The
first Raster compare at `$3219` arrived on PAL lines 272–273 and NTSC
lines 10–11. All 1,024 measured RTCLOK intervals per system were one tick.

**Unlimited Bobs, standalone at `$8000`.** Size mode takes 37,496 cycles
for the 190-byte BuildShiftedBobs versus 30,161 cycles for 218 bytes
balanced. The size version calls two outlined helpers for the mask and
again for the pixels at `$8642`, `$8648`, `$865C` and `$8662`. Each
helper occupies eleven bytes including RTS. *Estimate* — four extra
JSR/RTS pairs across three shifted variants of 48 bytes cost 6,912
cycles of the 7,335-cycle difference. The 28-byte procedure reduction
includes moving 22 bytes into these helpers. The whole XEX shrinks by
16 bytes. Table construction is outside the frame loop.

The Action! DrawFrame and StampBob routines cost 170 and 83 bytes at
balanced. Per frame DrawFrame calls StampBob eight times. The 16-byte
sequence at `$8A27` masks the X coordinate, shifts six times to select
a 64-byte variant and tail-jumps to the 80-byte [assembly compositor](../../../samples/demoscene/unlimited-bobs.act).
Its 18-byte inner loop at `$89B8` uses X for mask and pixel data, Y for
the screen column, and patched absolute screen addresses. It processes
48 bytes per sprite. Preserving both indexes across rows and respecting
the guarded screen range matter for any high-level substitute.

| Linked build | Sprite / crossing cycles | First eight-bob draw | Active PAL single intervals | Active NTSC single intervals |
|---|---:|---:|---:|---:|
| `-O2` and identical `-O3` | 1,781 / 1,793 | 16,553 | 3,992 | 4,792 |
| `-Os` | 1,781 / 1,793 | 16,553 | 3,993 | 4,792 |

The original fixed-window checker rejected the size PAL trace. Its first
effect contained **1,001 publications** including the final black one.
The next three each contained 1,000. The balanced PAL spans were all
1,000 and all NTSC spans were 1,200. The revised check finds complete
effects from the screen-clear gaps and compares the balanced results
against the original checker on the same samples. It excludes the last
black publication of each effect. No active interval took two or more
blanks. The one-publication difference remains unexplained.

## CIRCLE and KALSCOPE

**CIRCLE.DM1 and DM2.** All four balanced images at `$3000` have a
405-byte Circle. The [source](../../../corpora/toolkit/original/extracted/CIRCLE.ACT)
writes the color once per circle, then emits eight symmetric points per
iteration. On DM1 cartridge the five bytes at `$3039` store color to
`$02FD`. The next 32 bytes compute `Phi+y1+y1` with two 16-bit
additions and absolute spills before adding one. *Estimate* — the
straight-line sequence costs 46 cycles on each of 436 DM1 or 192 DM2
iterations, derived from 3,488 and 1,536 validated points. Any alternative
must preserve the full intermediate width and live coordinates.

DM2 cartridge calls Plot at `$A6C3` from `$314A`. Standalone calls its
eleven-byte resident Plot at `$351E` from `$3193`. That routine calls
Pos1, reads `$02FD` and jumps to PutD. The [measured Circle totals](MEASUREMENTS.md#practice-and-graphics-tests)
include runtime execution. Their cartridge/standalone difference cannot
be attributed solely to the arithmetic in Circle.

**KALSCOPE at `$5000`.** Both balanced cartridge pixel procedures take
46 bytes. The [source](../../../samples/toolkit/modern/KALSCOPE.DEM)
explicitly captures A and X in `$A0/$A1` with four machine bytes.
The generated Plot8 row lookup at `$55BD` uses 14 bytes and reloads Y
from `$A1` between the low and high tables. The low-byte store goes
to `$CB`. *Estimate* — retaining Y through this disjoint store could
avoid two bytes and three cycles per call given stable address and
value facts. The final eight bytes at `$55DE` already hold the same
index across the read, OR and write. Erase8 uses AND at `$560C`.
The source also explicitly touches display hardware and the attract-mode
timer. The [framebuffer test](../../../tools/vm-runtime-tests/tests/kalscope.rs)
checks the resulting image through the first erase. The bounded InitGr8
time alone does not measure continuous plotting.

## Controlled native comparisons

[Peer results](peers.csv) cover the compatibility suite on both runtimes
at all three goals and fresh builds of the [C](../6502-loop-layout/loops.c)
and [Pascal](../6502-loop-layout/loops.pas) kernels. Each cell below gives
**procedure bytes / local NMOS cycles** at origin `$2000`. The two
MIR6502 columns use `-O2`. Compatibility `-O3` is byte-identical.
Oscar64 `-Os` and `-O3` also produced one identical image.

| Kernel | MIR6502 cart | MIR6502 standalone | Mad Pascal | Oscar64 |
|---|---:|---:|---:|---:|
| BSORT | 67 / 1,789,339 | 67 / 1,789,593 | 68 / 1,917,872 | 50 / 1,718,212 |
| SIEVE1028 | 156 / 7,003,856 | 156 / 7,012,955 | 159 / 6,672,770 | 111 / 5,724,081 |
| SIEVE1899 | 174 / 13,086,656 | 174 / 13,086,656 | 152 / 10,893,669 | 123 / 10,339,621 |

* BSORT makes 64,516 comparisons over 255 descending bytes. MIR6502 at
  `$2FD4` and Oscar64 at `$20B8` both end the inner loop with five bytes
  of `INX / CPX #$FE / BCC`. Oscar64 holds the swap byte in Y. MIR6502
  saves and reloads it in ZP when swapping. Pascal tests Y at `$2097`
  and jumps back to that test. The loop entry and final index value
  constrain rotation. At this placement MIR6502 is ahead of Pascal
  and 4.1% behind Oscar64 in cartridge cycles.
* In both sieves MIR6502 spends 15 bytes on the marking address and
  store at `$2ECE` or `$2F70`. It regenerates the zero low pointer
  byte on each mark. Pascal keeps that byte zero in `$80`. Oscar64's
  SIEVE1028 uses a zero low byte in `$A7` and folds the `$8000` base
  into the high byte using EOR at `$20EA`. This depends on the fixed
  base, bounded index and scratch lifetime.
* Oscar64's SIEVE1899 branches back at `$21BA` with the carry clear
  for the next update. MIR6502 explicitly clears carry at `$2F80`.
  Reusing flags requires all reaching paths to agree. MIR6502 spends
  roughly 27% more local cycles than Oscar64 here. The gap includes
  the outer scan and count as well as all 150,020 marks.

The [VM checks](../6502-loop-layout/measure.rs) use a fresh machine per
entry. Inputs, 8-bit values and 16-bit indices/counts match the
[Action! kernels](../../../samples/benchmarks/bench). The C pass counter
counts down to one instead of using an inclusive zero bound. C explicitly
writes the result to `$0608`. Pascal and Action! use the same fixed
result words. These differences remain charged to their procedures.
Both sieves run ten passes on 8,192 bytes at `$8000`. The VM checked
65,025 BSORT writes, 146,490 and 150,020 ordered sieve marks, stack,
guards, complete arrays and final counts. Timing starts at entry and
includes the final RTS. Fill JSRs count. The ten helper bodies add
905,280 raw VM cycles for MIR6502, 637,790 for Pascal and 904,510 for
Oscar64, separately recorded in `helper_vm_cycles`. Program startup,
other procedures and packaging are excluded.

The VM omits the taken branch page cycle. `local_model` adds it once
using the page of PC + 2. The independent [py65 check](../6502-loop-layout/check_cycles.py)
matched all local totals. For example, SIEVE1028 includes 0, 9,099,
148,069 and 146,509 branch page cycles respectively in table order.
Native peer sizes and timings exactly reproduce the [prior results](../6502-loop-layout/results.csv).

## The three rotation losses

[Fresh builds at both origins](rotations.csv) hold the candidate,
source and flags fixed and vary only the origin. A forward test enters
the body and an unconditional jump repeats the test. A rotated loop
branches backward from the bottom. The audit checks the linked branch
and its target, then checks the busiest JMP against the number of
comparisons or marks. An outer scan can still jump 81,920 times after
the inner marking loop rotates.

| Workload and goal | Entry at `$2000` | Cycles | Adjusted origin → entry | Cycles | Saved by shift |
|---|---:|---:|---|---:|---:|
| Full cartridge SIEVE1028, `-O2` and `-O3` | `$2F6F` | 7,442,606 | `$2020` → `$2F8F` | 7,004,516 | 438,090 |
| Nongraphics standalone BSORT, `-O2` and `-O3` | `$26D8` | 1,918,117 | `$200C` → `$26E4` | 1,789,339 | 128,778 |
| Full standalone SIEVE1899, `-O2` | `$3060` | 13,479,746 | `$2020` → `$3080` | 13,299,606 | 180,140 |
| Full standalone SIEVE1899, `-O3` | `$3060` | 13,149,586 | `$2020` → `$3080` | 13,299,606 | −150,020 |

The first three recover rotation. At the original origin SIEVE1028
branches forward from `$2FE8` to `$2FEF`. At the adjusted origin the
branch runs from `$3024` back to `$3007`. BSORT changes from
`$26F6 → $2711` to `$271B → $2703`. The BSORT saving versus today's
unshifted build exceeds the [historical loss](../6502-size-only/origins.csv)
by 508 cycles because the shifted result also improves on the old base.

The last row is a control. Speed already rotates SIEVE1899. Moving it
adds 150,020 page cycles with no change in raw local VM cycles. All
three original losses match the `compare` experiment against `91e48e4b`
at both origins. These are existing costs of the promoted comparison
change. This recheck found no additional regression relative to those
published results. The shifts are diagnostics. Page-aware procedure
ordering and further jump sharing remain post-release work.
