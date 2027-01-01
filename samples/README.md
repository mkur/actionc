# Samples

This directory is for source files a user might reasonably compile or read as
examples.

```text
*.act       small standalone Action! examples
amiga/      MC68000 Shell console, arrays, sorting and fault examples
sio/        Atari OS serial-device requests with typed transfer/results
fujinet/    FujiNet network streams through Atari SIO
benchmarks/ compiler benchmark suite and its benchmark modules
demoscene/  Atari raster effects and animation
graphics/   graphics demonstrations
mr-robot/   PAL platform game with a practice room and a local disk importer
music/      Atari music players and playback assets
reaction/   Atari ports of ReAction's Boing and Lander
toolkit/    maintained modernized ACTION! Toolkit programs
tn/         maintained TOMS Navigator sources
vbxe/       VBXE detection, framebuffer, and ray-tracing examples
```

[Spaceship 505](music/spaceship-505/README.md) includes stereo POKEY playback
exports and a compact 6502 player with a generator and register tests.

[Mr. Robot](mr-robot/README.md) runs on a 64 KB PAL XL/XE. After the
Python setup, `./samples/mr-robot/run.sh` plays all 22 rooms with Atari
artwork and display list interrupts for the row colors. Use `--practice`
for the single room without Python or a disk image.

The [Amiga examples](amiga/README.md) use `--runtime amiga` and have their own
native build and r68k execution coverage.

The [SIO example](sio/README.md) reads a disk sector through the embedded
`ATARI.SIO` transport. It supports modern classic/MIR6502 and both Atari runtimes.

The [FujiNet example](fujinet/README.md) opens an HTTP resource, reads bounded
chunks through `ATARI.FUJINET.NET`, handles waiting/EOF/errors and closes its channel.

`inline-asm-fine-scroll.act` demonstrates MADS-style inline assembly with
Action objects, a statically relocated ANTIC display list, a `SCREEN`-encoded
display buffer, and an immediate vertical-blank routine.

`rainbow_asm.act` is a compact inline-assembly version of the original
`rainbow.act` raster effect.

The [ReAction ports](reaction/README.md) include a rotating checkered ball
and a keyboard-controlled lunar lander. Both draw directly into the Atari
Graphics 7 bitmap. The VM tests compare the first 120 screens with the
originals and report startup and animation costs separately.

See [`vbxe/README.md`](vbxe/README.md) for the VBXE configuration and build
instructions.

`demoscene/midpoint-displacement.act` generates a one-dimensional midpoint-
displacement landscape using integer arithmetic and draws it in high-resolution
graphics mode.

[Kefrens bars in ANTIC mode D](demoscene/kefrens-mode-d.act) draws a
four-color ribbon entirely in Action! using one 40-byte row. ANTIC
fetches the row once and displays it twice. While ANTIC repeats the
row from its internal buffer, the CPU paints the next stroke in RAM.
The compiler builds the display list and both sine tables with
`GENERATOR` and `YIELD`. Three `CONST` arrays place them at `$5000`,
`$5500` and `$5700` in the XEX.
See the [stroke layout and timing notes](../docs/KEFRENS_MODE_D.md).
Use MIR6502 at the default origin to leave `$5000–$5FFF` free for the
display list, row and lookup tables. Press any key to exit.

```sh
cargo run --release --bin actionc -- --mode mir6502 --runtime standalone -O2 \
  -o kefrens-mode-d.xex samples/demoscene/kefrens-mode-d.act
atari800 -xl -nobasic -run kefrens-mode-d.xex
```

[Mirrored Kefrens bars](demoscene/kefrens-bars.act) draws a ribbon that folds up
from the bottom of the screen and opens out again. The bright ridges,
pinstripes and moving reflection take inspiration from the Amstrad CPC
intro [Wunderbar by Arkos and Benediction](https://demozoo.org/productions/170884/).

Action! combines two travelling waves and cycles the colors of a GTIA
mode 10 stroke. The inline 6502 loop paints eight pixels every two
scanlines. ANTIC reads one 40-byte row while the CPU updates the other.
Each stroke leaves earlier strokes visible on either side. To draw the
reflection, the loop restores the four bytes each stroke covered, working
backwards from the fold.

Use MIR6502 for the scanline timing. The default origin leaves room for
the display list, both rows, wave tables and saved bytes at `$5000–$5AFF`.
The wave pointers use `$E0–$E3`. Press any key to restore the previous display.

```sh
cargo run --release --bin actionc -- --mode mir6502 --runtime standalone \
  -o kefrens.xex samples/demoscene/kefrens-bars.act
atari800 -xl -nobasic -run kefrens.xex
```

The [VM test](../tools/vm-runtime-tests/tests/kefrens.rs) checks the display
list, palette and all 192 scanlines against a reference image for each of
256 frames. It also checks the setup and WSYNC cycle budgets and display
restoration on cartridge and standalone.

[Unlimited Bobs](demoscene/unlimited-bobs.act) draws a broad ribbon,
stacked coils, a twelve-petal rosette and a tilted spiral. Eight bobs per
frame leave trails on three rotating ANTIC mode-E bitmaps. Each figure fades
to black before the next one starts. The bottom row shows the current
animation and bob count.
[Spaceship 505](music/spaceship-505/README.md) by Zzzax plays continuously
on two POKEYs, including while the demo clears the buffers between effects.

Run the [standalone XEX](../unlimited-bobs.xex) on an XL/XE with BASIC off
and stereo POKEY enabled at `$D210`. To rebuild it from the repository root,
keep the source origin of `$8000` above the screens and display lists.

```sh
actionc --runtime standalone -o unlimited-bobs.xex samples/demoscene/unlimited-bobs.act
```

The [VBXE edition](vbxe/README.md#unlimited-bobs) draws multicolored balls
with the hardware blitter. Enable VBXE FX 1.2x and stereo POKEY to run the
[VBXE XEX](../unlimited-bobs-vbxe.xex). Both demos use the same music.

`real-basics.act` is the complete introductory program from the
[native REAL tutorial](../docs/tutorials/REAL.md).

[`fixed-point/q8_8.act`](fixed-point/q8_8.act) demonstrates signed Q8.8
construction, arithmetic, truncation, motion, and wrapping with `MATH.Q8_8`.
The [sample README](fixed-point/README.md) has build commands and exact output;
all three compiler modes and both runtimes are covered.

[`long-integers/`](long-integers/) demonstrates unsigned `LONGCARD` and signed
`LONGINT` with factorial, Fibonacci, decimal printing, and explicit widening.
Its README contains build instructions and expected output. All three Atari
compiler modes run the example with either the cartridge or standalone runtime.

`variant-tree.act` demonstrates recursive variant data in a checked fixed arena
with an EMPTY sentinel and iterative insertion/traversal. Both Atari backends
and runtimes are covered. See the [variant tutorial](../docs/tutorials/VARIANTS.md).

`generic-types.act` demonstrates generic Option/Result values, typed callbacks,
embedded arrays, and TreeOf nodes in a fixed arena. It prints 7, 1000, and 12.

`if-case-expressions.act` chooses integer and enum values with IF and CASE,
including exhaustive MaybeByte matching with locally opened constructors.
Both modern Atari backends/runtimes are covered; it prints 17, 3, 42, 0, and 1.
See the [expression tutorial](../docs/tutorials/IF_CASE_EXPRESSIONS.md) for build
commands, explicit arm conversions and evaluation rules.

`algebraic-types.act` combines Event and ReadResult variants, an ordinary record
payload, OptionalByte, generic Option/Result, nested patterns and ordered guards.
Both Atari backends/runtimes are covered; it prints 65, 0, 9, 10, 7, and 5.

`union-views.act` demonstrates overlapping word/byte views, preserved trailing
bytes and immutable LET snapshots. Both modern Atari backends/runtimes are
covered; it prints 4728, 18, 165 and 0. See the
[union tutorial](../docs/tutorials/UNIONS.md).

`graphics/fedora.act` translates an Atari BASIC 3D sine-surface plot whose
rendered shape resembles a fedora. It uses the portable `MATH.Sqr` and
`MATH.Sin` native REAL procedures.

`graphics/landscape.act` draws a procedurally perturbed, layered landscape in
GTIA mode 9 and leaves the completed image on screen. Its source is also
accepted by the original Action! cartridge compiler.

[`graphics/koala/`](graphics/koala/README.md) loads the same MicroIllustrator
picture in two ways. [`KOALA`](graphics/koala/koala.act) uses pattern matching
to decode whole runs. `ATARI.IMAGE` can split a run across a series of
columns. Both viewers wait for a key.

[`graphics/mandelbrot/`](graphics/mandelbrot/README.md) ports Oscar64's fixed
point Mandelbrot sample using `MATH.Q4_12` and LONGINT intermediates. The
shared numerical kernel drives a printing probe, a 160x192 Atari display, and
a 320x192 VBXE variant. Both displays calculate every pixel independently.
The probe and standard display build in all three modes with either runtime;
the VBXE variant uses standalone Optimized classic or MIR6502 and direct RGB
palette colors. The project README records rounding rules and build commands.

[`graphics/unknown-pleasures/`](graphics/unknown-pleasures/README.md) contains
data-driven renderings of the CP1919 pulse plot. Start with
`PLEASURE.ACT`, a small 320x192 example accepted by the original
Action! cartridge compiler at `$2C00`, with all 300 samples in each of 50 traces.
Actionc can build it with either the cartridge runtime or a standalone runtime.
The VBXE version uses SR320 with quarter-scanline grayscale antialiasing.

[`benchmarks/`](benchmarks/README.md) contains the Action! port of the Atari
Mad Pascal benchmark suite, including complete, compatibility, and
non-graphics runners.

Archived disk images, byte-exact extractions, raw ATASCII sidecars, and original
compiler outputs live under `corpora/`. Survey scripts and generated comparison
reports live under `surveys/`.

## Build coverage

Every Action-family source in this directory has an explicit role in
`tests/sample_build_matrix.rs`:

- **Executable** sources have one or more known-good compiler, runtime, and
  module-path combinations. Release-tier cases cover the supported classic
  backend; advertised MIR6502 combinations are tracked separately as
  experimental. A MIR6502-only executable must document why no classic build
  exists; it remains covered by the experimental build gate.
- **Dependencies** name the executable samples which consume them.
- **Amiga executables** compile through the separate native Amiga API; their
  HUNK output and behavior are checked by the MC68000 VM suite.
- **Source-only** files carry a concrete reason why they are retained without
  an executable build contract.

The catalog test fails when a source is added, removed, renamed, duplicated, or
left without a role. Executable checks compile through the public compiler API,
parse the resulting Atari load file, verify `RUNAD`, and enforce any declared
origin or reserved-memory constraints.

Run the same gates locally with:

```sh
cargo test --test sample_build_matrix sample_catalog_
cargo test --test sample_build_matrix release_sample_builds_produce_valid_load_files
cargo test --test sample_build_matrix advertised_mir6502_sample_builds_produce_valid_load_files
```

The build cases are deliberately explicit rather than a Cartesian product.
Adding a sample therefore advertises only combinations that are actually
maintained and tested.
