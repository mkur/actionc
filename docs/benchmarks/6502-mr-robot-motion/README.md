# Mr. Robot motion variant size audit

28 December 2026 · [Game](../../../samples/mr-robot/README.md) · [Motion and timing](../../MR_ROBOT_ABSTRACTIONS.md) · [XEX measurements](images.csv) · [Routine sizes](routines.csv) · [PAL runs](pal.csv)

This audit predates [MIR6502 direct transfer](DIRECT_ASSIGNMENT.md)
and [direct construction in SemIR](../6502-direct-variants/README.md).
Its measurements use the old contract for inactive bytes.

**Keep the variant. The first compiler opportunity is clearing a single
unused byte in a private constructor.** The compiler generates a longer
sequence to construct `Walking` than to construct `Jumping(31)`. An isolated
control producing the same two bytes saved **164 bytes** across four sites.
The next opportunity is the indirect copy to a statically known field.

The full Atari build grew from **24,885 to 25,601 bytes** (+716, 2.88%).
This comparison includes changes to control flow, parameter passing and
audio. The actor remains 11 bytes. The two-byte `Motion` replaces the enum
and the separate jump phase, and the standalone transit byte disappears.
The last destination still belongs to the room.

## Where the 716 bytes went

Both builds use the same compiler, 22 rooms, Datamost artwork, DLIs,
standalone runtime, `-O3` and origin `$3000`. The current compiler reproduces
both previously measured XEXs byte for byte. Zero-page placement runs in
both builds. The earlier failed variant build that lost placement is
excluded.

| XEX component | Enum | Variant | Change |
| --- | ---: | ---: | ---: |
| PLAY | 4,475 | 4,982 | +507 |
| AUDIO | 828 | 928 | +100 |
| ARTWORK | 2,751 | 2,776 | +25 |
| MACHINE | 4,525 | 4,544 | +19 |
| Runtime | 440 | 456 | +16 |
| ROOM and MAIN | 1,833 | 1,833 | 0 |
| Bytes before the first procedure | 10,021 | 10,070 | +49 |
| XEX headers and run vector | 12 | 12 | 0 |
| **Total** | **24,885** | **25,601** | **+716** |

The 49 extra data bytes comprise 32 bytes of constructor temporaries,
nine in `PlayTick`, six in audio, two parameters in `Travel`, one local
each in `Paint` and `Pose`, less one spill in `Jump` and the old transit
byte. The final static array ends at `$955C`, leaving **675 bytes** before
the work font at `$9800`. XEX length alone misses the arrays past the
loaded segment.

### 1. Constructing and assigning states

The following eight instruction ranges in [PLAY](../../../samples/mr-robot/play.act)
cover the construction and transfer itself. End addresses are exclusive.
They exclude surrounding calls, returns and control flow. These are **gross
costs in the variant build**, already included in the table above.

| Procedure | Assignment | Range | Code bytes | Inline temporary bytes |
| --- | --- | --- | ---: | ---: |
| StartWalking | Walking | `$62FB–$6344` | 73 | 6 |
| TryClimb | Climbing | `$686A–$68B3` | 73 | 6 |
| Fall | Falling | `$6AB8–$6B01` | 73 | 6 |
| Slide | Sliding | `$6B0F–$6B58` | 73 | 6 |
| Launch | Jumping(31) | `$68F5–$691A` | 37 | 2 |
| Walk | Transport(116) | `$6C8C–$6CB1` | 37 | 2 |
| Travel | Transport(ticksLeft) | `$6735–$675D` | 40 | 2 |
| Jump | Jumping(phase-1) | `$6A8B–$6AB5` | 42 | 2 |
| **Total** | | | **448** | **32** |

`Fall` and `Slide` each used five bytes to set the enum. The new
73-byte assignment accounts for their entire **+68 bytes each**.
`Launch` used ten bytes for the phase and enum and now uses 37 (+27).
Five paths share one `StartWalking` body. Counting it five times would
overstate the size cost.

#### Why an empty state is expensive

`Walking` must produce a tag of 1 and a zero payload. Its 73 bytes break
down into 10 to save the destination address, 32 to form and save a
pointer to the temporary and zero its second byte, five to write the
temporary tag, ten to reload the destination pointer and 16 to stage and
copy the two bytes. The last part includes a stack round trip.

[SemIR](../../../src/semantic/ir/aggregate.rs) captures the assignment
destination before evaluating the right-hand side. It constructs a
private value, zeros unused bytes, writes the private tag last and then
copies the complete value. For a one-byte gap, `element_range` uses a
constant index through a pointer. In the MIR, the zero is a computed
store while the tag is a direct local store.

[MIR6502 tiny fills](../../../src/mir6502/materialize/tiny_fills.rs) can
replace a counted fill loop with direct stores. A single byte has no
loop to match. [Copy forwarding](../../../src/mir6502/materialize/copy_values.rs)
cannot recover a full set of captured bytes across that indirect write.
An explicit payload instead produces two direct local stores, so the copy
can forward their values. That explains the apparently backwards costs.

The following independent probes gave identical procedure sizes in the
cartridge and standalone runtimes at `-O3`. Sizes include the return.

| Assignment in a minimal procedure | Bytes |
| --- | ---: |
| Idle, one unused byte | 74 |
| Idle, two unused bytes | 44 |
| Idle, three unused bytes | 50 |
| Active(31), no unused byte | 38 |
| Active(31), one unused byte | 91 |
| Active(31), two unused bytes | 54 |
| Two constant stores to ordinary byte fields | 11 |

The one-byte gap also hurts a populated constructor. Moving the two-byte
variant from an inline field to a standalone global produced the same
74 and 38 bytes. The problem follows the gap and the replacement copy.

In the `explicit-zero` control, the four empty constructors had a dummy
byte set to zero. Constructor order, tag values, object width and final
bytes stayed the same. `StartWalking`, `TryClimb` and `Slide` each shrank
by 36 bytes, `Fall` by 38. The four routines lost 16 inline temporary
bytes between them. Two unrelated jumps in `TakeItem` and `Label` became
one byte shorter each. The complete XEX shrank by **164 bytes**. This
control measures the opportunity. Dummy fields would burden the game API.

#### How much more might be possible

Every assignment targets the same fixed field at `robot+9`. Even
`Launch` saves and reloads that address and writes a private copy.
[Constructor storage elimination](../../../src/mir6502/materialize/constructor_storage.rs)
currently proves terminal transfers through a result parameter and its
callers. Ordinary replacement of a global field falls outside that proof.

A local instruction budget for the eight sites is six constant pairs at
ten bytes each, eleven for an absolute byte load and tag, and thirteen for
the zero-page phase load, subtraction and tag. This assumes two absolute
stores in destination order and available registers. The resulting
**84 bytes versus 448** suggests up to **364 code bytes** of opportunity
for that sequence, plus at most 32 inline temporary bytes. This estimate
**includes** the single-byte gap opportunity. It is not a measured linked
saving. Branch layout, register availability and zero-page placement can
all change.

The [storage contract](../../VARIANT_STORAGE_CONTRACT.md) still requires
destination evaluation first, a complete source snapshot and preservation
of the old value during effects or faults. A direct transfer would need
proof that the destination is stable and all required payload evaluation
has finished. Any removed store or home also needs its alias proof to
survive placement. Losing zero-page placement across the rest of the
program could outweigh the entire saving.

### 2. Passing the input record

`PlayTick` grew by 93 bytes. It now has two paths that call `Walk(input)`,
one when climbing ends on a row boundary and one for the ordinary case.
Each emits a four-byte snapshot, address setup, call and jump in 34 bytes
(`$6E91–$6EB3` and `$6ED0–$6EF2`). Only one runs in a tick. The enum
build already had one such sequence. The second also needs a four-byte
temporary. Both versions spend 45 bytes copying the value again on entry
to `Walk`.

The `input` controls kept the public `PlayTick(TickInput)` interface
and passed just the two fields used by the private `Walk` routine.
At `-O3` this saved **125 bytes** with the variant, comprising 50 in
`Walk`, 62 in `PlayTick`, 12 in data and one from the layout of
`MACHINE.Label`. It also saved **102 bytes** with the enum. The difference
attributable to the refactor by this comparison is **23 bytes**.
This is the most useful source-level option if space becomes tight.

### 3. Pattern matching and audio

There are six unmatched-path range checks, three in `PlayTick` and one
each in `Pose`, `Paint` and `Movement`. Each uses two comparisons, two
branches and a jump to the invalid-tag handler, 11 bytes. The shared
handler adds 16 bytes. That accounts for **82 bytes** including the
handler. The earlier image already linked `Error` and `Break`.
[Invalid tags must fault before a user ELSE](../../VARIANT_CASE_VALIDATION.md).
Removing those checks indiscriminately would change the language contract.

[Audio](../../../samples/mr-robot/audio.act) grew by 100 bytes overall.
`Movement` grew by 60, the separate `Transport` costs 78, and `Jump`
and `Update` shrank by 17 and 21. The new `walking` expression alone
takes 49 bytes at `$8CB2–$8CE3`. Both equality results are materialized
as bytes, stored, loaded and combined. The enum code already compared
the direction in two places, so that 49 is a gross cost. Boolean value
generation deserves a separate look after constructor handling.

## Measured alternatives

| Build | XEX bytes | Change from current variant | Free before work font | Peak PAL VCOUNT |
| --- | ---: | ---: | ---: | ---: |
| Enum, `-O3` | 24,885 | −716 | 1,391 | 154 |
| Variant, `-O3` | 25,601 | 0 | 675 | 154 |
| Enum, `-Os` | 24,795 | −806 | 1,481 | 153 |
| Variant, `-Os` | 25,499 | −102 | 777 | 154 |
| Variant with explicit zeros, `-O3` | 25,437 | −164 | 839 | 154 |
| Enum with two input bytes, `-O3` | 24,783 | −818 | 1,493 | 153 |
| Variant with two input bytes, `-O3` | 25,476 | −125 | 800 | 154 |
| Variant with two input bytes, `-Os` | 25,363 | **−238** | 913 | 154 |

For both reference sources, `-O2` and `-O3` produced identical XEXs.
`-Os` reduced the difference between the reference builds from 716 to
704 bytes, only 12 bytes. The combined 238-byte saving above is a
separate linked measurement. Independent savings do not add exactly.

All eight [Atari800 progressions](pal.csv) cleared the same 22 rooms
in 38,315 gameplay ticks with zero missed deadlines. Scores, reserves,
frame counts, redraws and overlaps matched room by room. Each run passed
392 redraw comparisons. The variant's busiest rooms were 3 and 9 at
154 out of 156 VCOUNT units, about four scanlines left. These routes
exercise live GTIA contacts and deterministic enemy decisions. They
cannot establish worst-case timing for every input.

## Reproducing the comparison

- The enum source is `samples/mr-robot` from `91a516c2` with blank-line
  edits. The variant is the working tree with `Motion.Jumping(phase)`,
  `Motion.Transport(remaining)` and the copy-forwarding checkpoint fix.
  Use the same release compiler for every build. The [image digests](images.csv)
  identify the measured outputs.
- Follow the [Datamost build instructions](../../../samples/mr-robot/README.md#build-and-test)
  with the same generated PACK and ATARIART modules, substituting the
  indicated optimization goal. Keep each listing with its XEX. Use the
  [PAL monitor](../../../tools/mr-robot/pal.py) from the matching source
  revision because the enum and variant use different actor offsets.
- For the isolated `explicit-zero` control, give the four empty constructors
  a single BYTE payload, supply zero at each assignment and ignore it in
  the corresponding patterns. For the `input` controls, pass stick and fire
  as two BYTEs to `Walk` and read the parameters directly. The `-Os`
  input control uses the ordinary variant, without the dummy fields.
- Measure each `PROC` as end minus start in its MADS listing. Sum the
  ranges and the bytes from `$3000` to the first procedure, then add 12
  for the XEX framing and RUNAD. The [routine inventory](routines.csv)
  retains renamed and split procedures separately. MADS reassembled
  all eight listings byte for byte.
- The small probes used a global record with a leading BYTE and a
  `State` field. `Main` calls a procedure containing only the assignment.
  For `Idle`, vary the other alternative's payload from BYTE to CARD
  to CARD plus BYTE. For `Active(31)`, give `Active` a BYTE and add
  a wider alternative for the gap cases. Inspect pre-materialization
  MIR with `actionc-emit --profile modern --backend mir6502 --runtime standalone --emit-mir6502`.
  The ordinary byte-field comparison has no variant semantics.
