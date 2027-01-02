# Kefrens bars in Action! on the Amiga

**Proposed design** for `samples/amiga/kefrens-bars.act` · MIR68K · PAL · MC68000 · OCS

Use the full **320 × 256** non-interlaced playfield. Draw a metallic ribbon
whose ridges move with single-pixel precision. A fold rises from the bottom, holds a
cooler reflection across the lower half, then opens again. The target is one
new frame per PAL field, about **50 fps**. Timing still needs measurement.

The [Atari sample](../samples/demoscene/kefrens-bars.act) paints eight pixels
across an 80-pixel row every two scanlines. Keep its two travelling waves,
accumulated strokes and 256-frame cycle. On the Amiga, evaluate the waves at
each new scanline and draw a 32-pixel stroke with a one-pixel highlight.
Scaling up the Atari coordinates after rounding would still move the stroke
in eight-pixel steps.

Four bitplanes give 16 simultaneous colors. At 320 pixels the display fetches
80 words per line. At 640 pixels the same depth consumes all 160 memory slots
during active fetch, leaving little time for the Copper and Blitter.
See the hardware manual on [PAL geometry][pal] and [DMA allocation][dma].

## What makes the ribbon

Begin each frame with one row of alternating black and deep-blue pixels.
Paint the first stroke over that row. For each subsequent forward row, copy
the **completed previous row**, then replace only the 32 pixels under the
new stroke. The exposed edges of earlier strokes form the pleats. No pixels
carry over from the previous frame.

Reserve palette entries 0 and 1 for the pinstripes and 2–15 for the stroke.
An initial profile, in hexadecimal palette indices from left to right, is

```text
F E E D D C C B B A A 9 9 8 8 7  7 6 6 5 5 4 4 3 3 2 2 3 5 8 5 2
```

Keep the leading rim white, stagger the hue cycle through the descending
shades and give the shadow edge a narrow glint. Use RGB12 palette tables.
Vary the blue background down the screen with a Copper change every eight
lines. At the fold, switch two stroke colors per reflected line to a dimmer,
blue-tinted ramp, starting with the brightest. Stop at the bottom edge.
This spreads the transition over at most seven lines. The reflected pixels
keep their original indices.

## Motion at native resolution

Let `f` be the presented frame number modulo 256 and `r` the forward row,
starting at zero. The Atari version samples 96 rows. One new row advances
the old wave by `96/256 = 3/8` of a row. Express phases in eighths of the
original angle unit so both spatial steps and frame speeds stay integral.

```text
fast = (39*r -  8*f) mod 2048
slow = ( 9*r + 24*f) mod 2048
x    = 8 + wave(56, fast) + wave(80, slow)

wave(radius, angle)
    u      = angle mod 1024
    height = floor((radius * u * (1024 - u) + 131072) / 262144)
    return radius + height if angle < 1024, otherwise radius - height
```

Build the two 2,048-byte tables once with `LONGCARD` intermediates. In the
row loop, add 39 and 9 to the phases and mask with 2047. Widen the table
values to `CARD` before adding. The left edge ranges from 8 to 280, so the
last painted pixel is at most 311. Both margins retain at least eight pixels.
Use `CARD` for row counts too, since an open ribbon has 256 rows.

The fold height `fold` counts forward rows. Preserve the opening, closing and
hold times of the [reference effect](../tools/vm-runtime-tests/tests/kefrens.rs)
while rounding the fold to a single scanline.

```text
t         = min(f, 255 - f)
fold      = 256 - floor((128 * clamp(t - 48, 0, 48) + 24) / 48)
source(y) = y if y < fold, otherwise 2*fold - 1 - y
```

| Frame | Forward rows | Source rows in display order |
| --- | ---: | --- |
| 0–48 | 256 | 0 … 255 |
| 72 | 192 | 0 … 191, 191 … 128 |
| 96–159 | 128 | 0 … 127, 127 … 0 |
| 207–255 | 256 | 0 … 255 |

When the reflection is visible, the last forward row appears twice at the
seam. Draw only the forward rows. The Copper controls the order of display.

## Frame storage and drawing

Keep two independent pairs of bitmap and Copper list. Each bitmap interleaves
the four planes **by row**, so one rectangular Blitter copy can carry all
four planes forward. Plane `p` is numbered 0–3 in memory, least significant
color bit first. Its address is `base + 160*r + 40*p`.

| Allocation | Size | Placement |
| --- | ---: | --- |
| Two bitmaps | 2 × 256 × 4 × 40 = 81,920 bytes | Chip RAM |
| Two Copper lists, proposed capacity | 2 × 1,024 bytes | Chip RAM |
| Two wave tables | 4,096 bytes | CPU memory |
| Optional row positions | 256 × 2 = 512 bytes | CPU memory |

The baseline reserves **82 KiB of Chip RAM** for display data. Add code,
stack, palettes, masks and runtime state separately. Use Exec `AllocMem`
with `MEMF_CHIP` for every [DMA buffer][chip], including any Blitter source
tables. Ordinary HUNK data has no such placement guarantee. Keep each
allocation's address and exact byte count for `FreeMem`.

Precompute the stroke and coverage mask for each of the 16 possible offsets
within a word. Start at word `x div 16`, with the leftmost pixel in bit 15.
An aligned stroke spans two words per plane. A shifted stroke spans three.
Merge each word as `(old AND inverseMask) OR maskedStroke`. This preserves
both edges and keeps every MC68000 word access even.

Start with an Action! renderer for correctness. Then measure a Blitter
copy of 20 words × 4 rows with zero Blitter modulos followed by the masked
CPU stores. Each copy depends on the preceding stroke. Wait for the copy
before stamping its destination, and finish that stamp before starting the
next copy. Compare masked blits against CPU stores including setup time.

## Copper reflection and presentation

Set the four initial pointers to the first row's plane addresses. With no
horizontal scroll, each pointer advances 40 bytes during fetch. Add the same
signed [bitplane modulo][modulo] to both `BPL1MOD` and `BPL2MOD`. The table
describes the transition **after** the current visible line.

| Current line, in priority order | Next source row | Pointer delta | Modulo |
| --- | --- | ---: | ---: |
| Last line, `y = 255` | Hold until reload | 0 | −40 |
| Seam, `y = fold - 1` | Repeat | 0 | −40 |
| Above seam | Advance | +160 | +120 |
| Below seam | Reverse | −160 | −200 |

Each list initializes the display window, fetch range, bitplane controls,
pointers, forward modulos and palette. Emit changes only at transitions.
Write modulos early enough on the **current** line for its end-of-line
increment. Schedule color writes before the affected pixels. Combine events
on the same line and verify their horizontal timing with display DMA active.

Translate visible rows to beam lines before encoding [Copper waits][wait].
With the first visible line at 44, rows 211 and 212 straddle beam lines 255
and 256. Insert a late wait on line 255 before comparing wrapped vertical
positions. End with `$FFFF,$FFFE`. A 1,024-byte list holds 256 instructions.
Allow 64 for setup, 62 for background steps, 9 for modulo changes, 21 for
tint, one for wrap and one for the terminator. This gives a conservative
158-instruction budget. Reject overflow before publishing a list.

Build only the inactive pair. After all drawing finishes, publish its list
for a vertical-blank restart. Treat both buffers as busy until the new list
has taken over. If the deadline passes, repeat the complete old frame and
count the miss. Advance `f` only when the new pair is displayed. Every list
reloads its own pointers and palette so a repeated frame is safe.

## Action! and runtime responsibilities

The current [Amiga Shell runtime](AMIGA.md) supports console programs.
Graphics and input are proposed additions. Keep the existing relocatable
HUNK, parameterless entry and `--target motorola-68000 --runtime amiga`.
The initial test machine uses AmigaOS 3.1, at least 1 MiB total RAM and a
64 KiB Shell stack. Record the Chip RAM split separately.

| Proposed owner | Responsibility |
| --- | --- |
| Action! sample | Wave tables, stroke, palette, fold, frame loop and exit on left mouse button |
| `AMIGA.COPPER` | Bounded list construction in Action!, ordered waits and register moves |
| `AMIGA.CUSTOM`, `AMIGA.INPUT` | Register definitions, volatile word access to custom registers and byte access for mouse input |
| `AMIGA.BLITTER` | Copy, masked draw and completion checks |
| `AMIGA.DISPLAY` | Acquire the display, expose the back pair, present and restore |
| Native Amiga runtime | Classic Exec and graphics.library adapters, acquisition state and terminal cleanup |

Extend [runtime selection](../src/compiler/native/runtime.rs) with typed
services and validate signatures. Keep library vectors and register ABI in
the [Amiga adapters](../src/mir68k/amiga.rs). Follow the [MIR68K contract](MIR68K_EXECUTION_CONTRACT.md)
for identity, effects and width. Verify full addresses and ordered volatile
accesses in generated code. No new language syntax or effect-specific
compiler rule is required by this design.

### Returning to the Shell

1. Open graphics.library, confirm PAL, allocate storage and prepare a valid
   first frame before changing the display. Record each acquisition in
   process state that survives an abandoned Action! call stack.
2. Save the active View and system Copper state. Use [LoadView(NULL) and
   two WaitTOF calls][view] while OS interrupts still run. For direct blits,
   [own the Blitter and wait for idle][blit]. Save the DMA and interrupt
   enables that the exclusive display changes. Prevent the OS and the demo
   from programming the display concurrently.
3. During exclusive control, use beam position for synchronization and
   poll the mouse. Keep DOS output, allocation and blocking OS calls outside
   this interval. Verify the takeover and restoration order with a static
   picture before enabling animation.
4. On exit, drain pending blits, detach demo DMA and restore the system
   Copper and saved enables. Resume OS operation, release Blitter ownership,
   restore the saved View and allow both fields to settle. Free buffers only
   once DMA cannot reach them. Close acquired libraries exactly once.

Normal exit returns 0. Partial acquisition failure and terminal Action!
faults return 20. Both use the same idempotent release path, unwinding only
completed acquisitions. The [current fault path](../src/mir68k/amiga_program.rs)
resets the stack and writes a DOS diagnostic before general cleanup.
**Restore the display before that write**, even if the diagnostic itself
fails. A source-level call to `Close` alone cannot cover this path.

## Timing and acceptance

At nominal PAL speed a field lasts about 20 ms. With the ribbon open, 255
copies move 20,400 words. The [ideal A-to-D Blitter time][speed] is
`20,400 × 4 / 7.09 MHz ≈ 11.5 ms` before setup, contention or drawing.
At full reflection it falls to 5.7 ms. With serial copies and stamps, the
open case leaves roughly **235 CPU clocks per row** for everything outside
the copies. Measure it first. Overlap independent work such as preparing the
next stroke with a running blit. If copying dominates, prototype a repeated
scanline with saved overwritten words for the return path. That approach
trades memory traffic for a strict per-line deadline and needs its own
timing proof.

| Stage | Evidence needed |
| --- | --- |
| K0 · Bindings | Extend the [r68k OS shim](../tools/vm68k-runtime-tests/src/amiga.rs). Check ABI, allocation failure at each step, exact frees and unchanged console behavior. |
| K1 · Static display | Show four identifiable planes, switch pairs, exit by mouse and restore the Shell. Inject a terminal fault with the display active and verify restoration precedes DOS output. |
| K2 · Copper | Use numbered rows to check the seam, last line, background gradient, tint and PAL wrap. Decode waits and pointer deltas independently for every fold height from 128 to 256. |
| K3 · Animation | Compare raw and optimized Action! output against an independent pixel-by-pixel model for all 256 frames. Check every alignment, both margins, palette changes and frame 255 → 0. |
| K4 · Budget | Measure row copies, masked draws, list preparation and swaps separately. Record worst field time and missed presentations with normal CPU speed and DMA contention. |
| K5 · PAL run | In vAmiga, capture a complete cycle, repeat launch and exit, force a late frame, and exercise fault recovery. Record CPU, chipset, RAM, OS and emulator settings alongside the [existing smoke evidence](MIR68K_AMIGA_EMULATOR_VALIDATION.md). |

The r68k shim can establish geometry, memory bounds and call order. Qualify
50 fps only after a chipset-timed run presents all 256 consecutive frames
without a missed field, tearing or a visible split in the palette.

[pal]: https://www.amigascene.nl/AmigaDevDocs/Hardware_Manual/Hardware_Manual_guide/node0063.html
[dma]: https://www.amigascene.nl/AmigaDevDocs/Hardware_Manual/Hardware_Manual_guide/node012B.html
[chip]: https://wiki.amigaos.net/wiki/Programming_in_the_Amiga_Environment
[modulo]: https://www.amigascene.nl/AmigaDevDocs/Hardware_Manual/Hardware_Manual_guide/node0072.html
[wait]: https://www.amigascene.nl/AmigaDevDocs/Hardware_Manual/Hardware_Manual_guide/node004D.html
[view]: https://jvaltane.kapsi.fi/amiga/howtocode/copper.html
[blit]: https://wiki.amigaos.net/wiki/Classic_Graphics_Primitives#Accessing_the_Blitter_Directly
[speed]: https://www.amigascene.nl/AmigaDevDocs/Hardware_Manual/Hardware_Manual_guide/node012A.html
