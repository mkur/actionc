# Kefrens bars in ANTIC mode D

The [pure Action! sample](../samples/demoscene/kefrens.act) draws a
four-color ribbon on 192 scanlines using one 40-byte row at `$5400`.
Each of the 96 display list entries points to this row. ANTIC fetches
it once and repeats it from its internal buffer. This gives the CPU
time to paint the next stroke in RAM while the current one is visible.
The demo loops continuously. Reset the Atari or close the emulator to stop it.

To move the display data, change `DATA_BASE` in the sample. Choose a free
4 KiB block starting on a 1 KiB boundary. This keeps the display list
inside one ANTIC block and the lookup tables on page boundaries.
The addresses below use the default `DATA_BASE` of `$5000`.

## Drawing a stroke

Four 2-bit pixels fit in a byte. A 13-pixel stroke starting as late as
pixel three still fits in four bytes. `BuildStrokes` packs the four
alignments once, then repeats the appropriate pattern and masks for
each of 137 horizontal positions. Each table starts on a page boundary
to avoid an extra cycle on indexed reads.

`line0` through `line3` are views of that row starting one byte apart.
`Raster` uses the same column for all four stores. The edge masks keep
pixels outside the stroke. The two middle bytes come straight from the
stroke tables. Each stroke leaves the previous strokes visible on either
side, so the program clears the row only once per frame.

## Generating the display list and motion

`RepeatedRows` yields 96 copies of `4D 00 54`. The initializer adds three
blank instructions and the final jump `41 00 50`. Its two address selectors
refer to the first element at `$5000`. All 294 bytes fit in one ANTIC
1 KiB block. The list ends at `$5125`.

`SineWave` produces one 256-byte period at each of `$5500` and `$5700`.
The compiler [counts the elements](Action_2027/COMPILE_TIME_GENERATORS_DESIGN.md#inferred-array-lengths)
in all three initializers. The XEX loader installs the arrays directly.
`PrepareFrame` advances two byte indices from `fastPhase` and `frame`,
wrapping as they pass 255. The phase advances per frame are 59 and 1.

For frame `t` and row pair `i` the left edge is
`68 + S(13*i-t,22) + S(3*(i+t),46)`, where `S(p,a)` rounds
`a × sin(2πp/256)` to the nearest integer. The left edge ranges from 0
to 136. Across all 24,320 within-frame transitions the largest step is
11 pixels, so adjacent strokes overlap by at least two pixels.

## Starting on the correct scanline

The first visible line is 32. Poll `VCOUNT` for the change from 13 to
14, then use three `WSYNC` writes to finish lines 28, 29 and 30.
`Main` issues the first two waits. `Raster` looks up the first position
and column before issuing the third.
The first stroke is ready by the end of line 31. Subsequent strokes
are drawn on odd scanlines.

Reading `VCOUNT` immediately after `WSYNC` can start the loop one
scanline late. The CPU resumes at cycle 105 and a four-cycle load
reads the register at cycle 108. The counter advances at cycle 111.
A late start makes the CPU paint the row while ANTIC is fetching it.
The edge then tears even when every interval fits its budget. The [Altirra Hardware Reference Manual](https://www.atari800xl.eu/docs/reference/altirra-hardware-reference-manual.pdf#page=77)
describes the timing in sections 4.9 and 4.10.

## Timing and checks

The [VM test](../tools/vm-runtime-tests/tests/kefrens.rs) counts CPU
cycles between `WSYNC` writes and adds indexed read and branch page
penalties. The VM omits ANTIC DMA. The test allows more time on the
repeat because ANTIC already has the playfield bytes.

| Scanline | Work | Measured maximum | Test limit |
| --- | --- | ---: | ---: |
| Repeat | Paint four bytes and write `col` to `WSYNC` | 65 cycles | 85 cycles |
| Fetch | Select the next position and column and write `x` to `WSYNC` | 40 cycles | 45 cycles |

The continuous demo occupies **1,395 XEX bytes** at the default origin
with standalone MIR6502 at both `-O2` and `-O3`. Removing the keyboard
exit and display restoration saved 97 bytes. The raster routine, display
list and sine tables are byte-for-byte unchanged in both builds.

The following measurements cover the earlier versions with a keyboard
exit. The setup limit is 5,200 CPU cycles.

| Stage | XEX bytes | Cart `-O2` / `-O3` setup | Standalone `-O2` / `-O3` setup |
| --- | ---: | ---: | ---: |
| Generated display list, original motion | 1,373 | 3,841 / 3,841 | 3,919 / 3,841 |
| Generated display list and sine tables | 1,492 | 4,304 / 4,304 | 4,572 / 4,304 |

The VM check covers all 192 scanlines over 256 frames, the palette, the
four writes in order, the absence of row writes during fetch and the wait
values. It then supplies a key and checks that the first frame of the
next cycle still draws correctly.

In Atari800 7.3.2 the four builds of the 1,492-byte version matched the
reference across all 336 pixels of each visible scanline for 420 PAL
frames and 504 NTSC frames. These are emulator results.

Run the test from the repository root.

```sh
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test kefrens
```
