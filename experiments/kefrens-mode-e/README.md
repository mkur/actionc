# Single-pixel Kefrens bars in ANTIC modes $0D and $0E

Both programs draw the same four-color ribbon. There are 160 pixels
across and 96 strokes, each two scanlines high. The edge can move one
pixel at a time with horizontal scrolling off. The programs share the
[stroke and wave tables](kefrens-tables.inc) and the [frame setup and
synchronization](kefrens-run.inc). The [mirrored demo](../../samples/demoscene/kefrens-bars.act)
uses GTIA 10.

Use [mode D](kefrens-mode-d.act) for the largest timing margin. ANTIC
fetches the 40-byte row on the first scanline and repeats it from its
internal buffer on the second. While the first line is being fetched,
the CPU selects the next position and column. It paints during the
repeat, when the display no longer needs the row in RAM.

[Mode E](kefrens-mode-e.act) demonstrates how to draw with a fresh
playfield fetch on every scanline. It alternates two 40-byte buffers.
The second half of each pair copies four bytes to keep them in sync.

Build both from the repository root at the default origin. Press any
key to leave the demo.

```sh
dir=experiments/kefrens-mode-e
mkdir -p "$dir/outputs"
for mode in d e; do
  name=kefrens-mode-$mode
  cargo run --release --bin actionc -- --mode mir6502 --runtime standalone -O2 \
    --listing "$dir/outputs/$name.asm" -o "$dir/outputs/$name.xex" "$dir/$name.act"
done
```

## Starting on the correct scanline

The first visible line is 32. Poll `VCOUNT` for the change from 13 to
14, then use three `WSYNC` writes to finish lines 28, 29 and 30.
The first stroke is ready by the end of line 31. Subsequent strokes
are drawn on odd scanlines.

Reading `VCOUNT` immediately after `WSYNC` can start the loop one
scanline late. The CPU resumes at cycle 105 and a four-cycle load
reads the register at cycle 108. The counter advances at cycle 111.
A late start makes the CPU paint the very buffer ANTIC is fetching.
The resulting edge moves with the stroke even when the time between
every two waits fits the budget. The [Altirra Hardware Reference Manual](https://www.atari800xl.eu/docs/reference/altirra-hardware-reference-manual.pdf#page=77)
describes the timing in sections 4.9 and 4.10.

## Drawing a pair of lines in mode E

Four 2-bit pixels fit in a byte. A 13-pixel stroke starting as late as
pixel three still fits in four bytes. `BuildStrokes` packs the four
alignments once, then repeats the appropriate pattern and masks for
each of 137 horizontal positions. Each table starts on a page boundary
to avoid an extra cycle on indexed reads.

1. While ANTIC reads the odd buffer, merge the first and fourth bytes
   with the old pixels and write the two middle bytes directly.
2. While ANTIC reads the even buffer, copy the four completed bytes to
   the odd buffer. Both copies now agree. Fetch the next position
   before the wait.

### Keeping strokes connected

The original radii of 28 and 40 pixels let the stroke move up to
15 pixels per pair. That left gaps at 398 of the 24,320 transitions in
a full cycle. Radii of 23 and 45 removed the gaps, but 180 transitions
still moved the full 13 pixels. At those joins the two strokes touched
only at a corner.

`BuildWave` limits the rise near the centre of the fast wave to seven
pixels per pair. The slow wave moves at most four. Even when they move
in the same direction, successive strokes share at least **two pixels**.
The largest change from the previous path is two pixels. Both waves
keep their original periods and peak heights.

The limit is computed once while building the tables. The raster loop
and its timing are unchanged. The [VM test](../../tools/vm-runtime-tests/tests/kefrens.rs)
checks the overlap at every transition as well as the packed pixels.

## Measurements

The [mode E loop](kefrens-mode-e.act) fits the 60-cycle budget
with both edge masks. The [VM test](../../tools/vm-runtime-tests/tests/kefrens.rs)
checks the bytes, write order, wait values, display restoration and
longest interval between consecutive `WSYNC` writes over 256 frames.
All 192 visible lines passed on cartridge and standalone at `-O2` and
`-O3` at the default origin. The VM counts CPU cycles without ANTIC DMA.
The harness adds any indexed read or branch page penalties in `Raster`.
Mode D takes at most **65 cycles** on the repeat and **41 cycles**
on the fetch line, including a branch across a page. Its XEX is
1,157 bytes. The two lines have different budgets because the repeat
has no playfield fetch. The table below covers mode E only.

In AltirraSDL 4.50.32 with a PAL 800XL profile, both standalone
builds matched the expected stroke pattern on all 256 frames. Before
the timing fix, the two lines differed in 20,404 of the 24,576 pairs
in mode E. After the fix, every pair matched. This check compares
raw emulator frames before scaling and presentation on the host display.

In Atari800 7.3.2, mode D matched every pixel on all four builds for
416 PAL frames and 500 NTSC frames each. In mode E the emulator can
show the first byte of the next copy at the end of the preceding pair.
The first store completes in horizontal blank, before the emulator
finishes drawing that line. Use mode D when comparing captures.

| Compiler and source | Paint | Copy | XEX bytes |
| --- | ---: | ---: | ---: |
| `5f35eadf`, former inline assembly | 60 | 59 | 1,212 |
| `5f35eadf`, Action! writing zero at each wait | 186 | 163 | 1,374 |
| `38b345b9`, Action! writing zero at each wait | 186 | 163 | 1,309 |
| Direct copies with a shared index | 186 | 83 | 1,253 |
| Direct copies with distinct indices too | 152 | 83 | 1,229 |
| Reuse the index across adjacent copies | 140 | 74 | 1,215 |
| First masked update selected | 110 | 74 | 1,195 |
| Ordered byte stores and both masked updates | 74 | 68 | 1,147 |
| Keep X and Y across waits | 62 | 62 | 1,135 |
| Reuse the tested counter, still writing zero | 62 | 59 | 1,135 |
| Action! with explicit position and column writes | 60 | 57 | 1,131 |
| Two-pixel minimum overlap | 60 | 57 | 1,188 |
| **Direct VCOUNT polling and shared frame setup** | **60** | **57** | **1,187** |

The builds through counter reuse write zero at each wait. With the current source,
the paint interval uses four cycles for the column, 34 for the edges,
18 for the middle bytes and four for the wait. The longest copy interval
uses 36 for the four copies, 13 for the counter and taken branch, four
for the next position and four for the wait.

For a measure of motion, count each time a given row stays at the same
horizontal position from one frame to the next, including the wrap from
frame 255 to frame zero. Over 96 rows and 256 frames the byte-positioned
GTIA 10 version held still 49.9% of the time. Pixel positioning reduced
that to 13.3% with the original wave proportions and 12.0% with the
adjusted radii and minimum overlap.

## Pure Action! timing comparison

In the mode E `Raster`, the first wait writes the position held in X. The second
writes the column held in Y. ANTIC accepts any byte for this register.
The compiler emits `STX` and `STY` because those are the bytes the
program requests. The final wait still writes zero.

To reproduce the control, change only `ANTIC.WSYNC=x` and
`ANTIC.WSYNC=y` in `Raster` to `ANTIC.WSYNC=0`. Rebuild at the same
origin. Two extra loads of zero cost two cycles on each scanline.

Run the regression test from the repository root with

```sh
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml --test kefrens
```

## Can the compiler reach 60 cycles?

The [MIR6502 design note](../../docs/MIR6502_STATIC_BYTE_ARRAY_UPDATES_DESIGN.md)
describes the implemented selections. The trials below predate them.
Starting from the 186 / 163 baseline, the first two trials edit the six
indexed copies in the compiled XEX. The others use inline assembly in
place of the loop. Each keeps four writes per line and writes **zero**
to every `WSYNC`.

| Instruction choices | Paint | Copy |
| --- | ---: | ---: |
| Direct indexed copies with index reloads | 152 | 83 |
| Reuse the indices across adjacent copies | 146 | 74 |
| Direct indexed arithmetic, saving and reloading indices around waits | 68 | 67 |
| Keep X and Y across waits, use an ordinary RAM counter | 62 | 61 |
| Place the private counter in zero page | 62 | 59 |
| Also simplify the white rim in the source | **58** | **59** |

**Direct copies.** Each `oddLine(y)=evenLine(y)` originally cost 32
cycles. Loading Y and using `LDA evenLine,Y` and `STA oddLine,Y`
takes 12. Three subsequent copies can reuse Y when the destination
cannot change the index. The two middle bytes on the paint line need
X for the pattern and Y for the screen column. These cases also occur
in ordinary array code.

**Keep the arithmetic in A.** The right edge needs `LDA even3,Y`,
`AND keepRight,X`, `ORA ink3,X` and `STA even3,Y`. This is the fixed-array
counterpart of the [indirect masked update](../../docs/MIR6502_INDEXED_MASKED_UPDATES_DESIGN.md).
The third trial also uses direct X/Y loads and a bottom-tested loop. It still saves X before the first wait and Y before
the second. Keeping those values in registers saves six cycles on each
line. The [register retention proposal](../../docs/MIR6502_INDEXED_REGISTER_RETENTION_DESIGN.md)
describes the memory ordering and register proofs needed here.

**The last four paint cycles belong to the artwork.** The first four
pixels are all color 3, or binary `11`. At every alignment, `ink0(x)`
has ones wherever the stroke covers the first byte and zeros outside
it. The source can therefore use `evenLine(y)==%ink0(x)` for that
byte. Keep the right mask. Changing the rim color would require
rechecking this shortcut. The compiler should never assume it.

There is a second option for arbitrary patterns. Explicitly write
`ANTIC.WSYNC=x` after loading the position and `ANTIC.WSYNC=y` after
painting. Leave the final wait at zero. With both masks, a counter in
ordinary RAM and direct `STX` and `STY`, that model took **60 / 59**.
The compiler must always write the byte requested by the source.

Both passing models matched the reference in the VM for 256 frames
on both runtimes at `-O2` and `-O3`, including the values written to
`WSYNC`. Each standalone build also matched all visible pixels over
416 PAL and 500 NTSC frames in Atari800.
