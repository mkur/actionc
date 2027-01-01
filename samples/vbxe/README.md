# VBXE samples

These samples target a VBXE FX 1.2x core at either standard register base,
`$D640` or `$D740`.

## Unlimited Bobs

[Download the nightly XEX](https://github.com/mkur/actionc/releases/download/nightly/unlimited-bobs-vbxe.xex)
and load it on an XL/XE with VBXE enabled and BASIC off. Enable a second
POKEY at `$D210` for stereo sound. On mono machines the animation runs
silently. Without VBXE, the demo displays a
message and waits for a key. The [standard edition](../demoscene/unlimited-bobs.act)
runs on an unexpanded XL/XE.

![Four of the fifteen numbered patterns in Unlimited Bobs for VBXE](../../docs/images/unlimited-bobs-vbxe.png)

The [demo](../demoscene/unlimited-bobs-vbxe.act) interleaves nine patterns
made from sine waves with six that follow sampled curves. Each pattern
lasts about 22 seconds, including the closing curtain. The full sequence
spans two loops of [Spaceship 505](../music/spaceship-505/README.md) by Zzzax.
ANTIC displays the animation number and live bob count below the picture,
for example `Animation #01/15    Bobs: 0016`. The count tracks bobs drawn
on one page and resets at the start of each animation.

The demo widens the SR320 overlay to 336×232 on PAL and 336×216 on NTSC.
Each frame, the blitter adds sixteen shaded 16×16 balls to one of six pages.
Transparent pixels leave earlier trails visible. The vertical blank handler
shows the completed page before playing the next music tick. Two fill
commands draw the curtain from both edges, clearing each page for reuse.

Action! generators calculate the waves, coordinate scales, velocities,
page addresses, row offsets and color bands at compile time. They also
divide two music loops among the scenes for each TV system. At startup
the demo selects the schedule. On NTSC it also copies two 256-byte
vertical tables over the PAL defaults so both systems can use the same
drawing loop.

Build from the repository root. The six [sampled paths](../demoscene/unlimited-bobs-vbxe-tracks.inc)
and [song module](../music/spaceship505.act) are included.

```sh
cargo run --release --bin actionc -- --mode mir6502 --runtime standalone -O2 \
  --module-path samples -o unlimited-bobs-vbxe.xex samples/demoscene/unlimited-bobs-vbxe.act
```

To change the sampled curves, edit [make_bobs_tracks.py](../demoscene/make_bobs_tracks.py)
and run `python3 samples/demoscene/make_bobs_tracks.py` before compiling.
Add `--check` to compare the generated curves with the include file.

## Choosing a VBXE module

| Module | What it owns |
| --- | --- |
| [`ATARI.VBXE`](../../embedded/modules/atari/vbxe.act) | Device detection, register names and access to the selected register page |
| [`ATARI.VBXE.FRAMEBUFFER`](../../embedded/modules/atari/vbxe/framebuffer.act) | A single 320×192 indexed image, row pointers and blitter fills |
| [`ATARI.VBXE.SR320`](../../embedded/modules/atari/vbxe/sr320.act) | A centered 320×192 overlay, palette 1, the display list and an 8 KiB CPU window |
| [`ATARI.VBXE.BLITTER`](../../embedded/modules/atari/vbxe/blitter.act) | The hardware command layout, rectangle fills, copies, transparent overlays and list execution |

For a single image, start with [Gradient](gradient.act). `FRAMEBUFFER.Init()`
returns zero if the display cannot be opened. On success it leaves the
overlay hidden and clears the visible pixels to index zero in one blit.
Install your palette with `SR320.SelectColor(0)` and `SR320.RGB(red,green,blue)`,
then call `FRAMEBUFFER.Show()`. Finish with `FRAMEBUFFER.Shutdown()`.

`RowAddress(y)` maps the band containing row `y` and returns a pointer to its
first pixel, or zero for a row outside the image. Fetch a fresh pointer after
changing bands, calling `Clear(color)` or calling `FillRow(y,color)`. Both
fills wait for the blitter and leave the padding after pixel 319 untouched.
The framebuffer reserves local addresses `$00000–$00024` for the display list
and fill command, and `$04000–$1BFFF` for pixels and padding.

```sh
actionc --runtime standalone samples/vbxe/gradient.act
```

For custom layouts or page flipping, use the lower-level modules directly.
`SR320.Open(bank,offset,stride)` checks the core and prepares the display
with the overlay hidden. It returns zero on failure. Keep the CPU program
out of `$A000–$BFFF`, which becomes the window into local memory. Reserve
local bytes `$00000–$0000F` for the display list. Start a palette run with
`SelectColor(index)` and write consecutive entries with `RGB(red,green,blue)`.
Call `Show()` when the picture is ready. `Close()` hides the overlay,
disables the window and restores the saved BASIC mapping.

Display and blitter addresses use **64 KiB banks** and byte offsets.
For example, bank 2 and offset `$0400` mean local address `$20400`.
Only `Map()` takes a **4 KiB bank number**. Calling `Map($20)` exposes
`$20000–$21FFF`, so CPU address `$A400` reaches that same byte.
`SetBuffer(bank,offset)` changes the display address, keeps the stride and
leaves the first window mapped. Call it during vertical blank. The caller
chooses nonoverlapping ranges that fit in local RAM.

For a blit, place a `Command` array in the mapped window. `Prepare()` sets
the dimensions, row steps and mode. `Fill()` sets up a constant color.
Both return zero for invalid dimensions or stride. Patch the addresses
after setup. Set `MORE` on each command except the last. `Start(bank,offset)`
takes the **local** address of the first command. Call `Wait()` before
reusing the list or showing its destination. The blitter also works with
a custom display list after `VBXE.Detect()` succeeds.

This small example fills a screen in bank 1 with a single shade of blue.
The CPU writes the command at `$A100`. The blitter reads it at `$00100`.

```action
MODULE BLUE_SCREEN
USE ATARI.OS
USE ATARI.VBXE.SR320 AS Video
USE ATARI.VBXE.BLITTER AS Blit

VOLATILE Blit.Command clear=Video.WINDOW_BASE+$100

PROC Main()
  IF Video.Open(1,0,Video.WIDTH)=0 THEN RETURN FI
  IF Blit.Fill(@clear,Video.WIDTH,Video.HEIGHT,Video.WIDTH,1) THEN
    clear.dstBank=1
    Video.SelectColor(1)
    Video.RGB(16,64,192)
    Blit.Start(0,$100)
    Blit.Wait()
    Video.Show()
    OS.CH=OS.NO_KEY
    WHILE OS.CH=OS.NO_KEY DO OD
  FI
  Video.Close()
RETURN

ENDMODULE
```

The [Altirra Hardware Reference Manual](https://www.atari800xl.eu/docs/reference/altirra-hardware-reference-manual.pdf#page=361)
describes the display list in table 99 and the blitter command in table 102.

## Other samples

- `detect.act` reports the detected register page and revision;
- `gradient.act` marks the boundaries between 16-row bands in white
- `shared/` contains reusable VBXE framebuffer support;
- `raytracer/spheres/` contains the original sphere kernel, probe, and renderer;
- `raytracer/neon/` contains the neon-planet scene, palette, probe, and renderer;
- `raytracer/fuji/` contains the extruded-Fuji scene, palette, probe, and renderer.

The [Mandelbrot project](../graphics/mandelbrot/README.md) also provides a
320x192 VBXE renderer using this shared framebuffer layer. It calculates each
pixel with signed Q4.12 arithmetic and uses direct palette colors without
dithering or scaling. Build it with either maintained backend (`mir6502` or
`optimized`):

```sh
actionc --mode mir6502 --runtime standalone --module-path samples/vbxe \
  samples/graphics/mandelbrot/mbfixed-vbxe.act
```

Load the resulting `mbfixed-vbxe.xex` with the VBXE device enabled.

Build the spheres ray tracer as a standalone XEX:

```sh
actionc --module-path samples/vbxe --profile modern \
  --runtime standalone samples/vbxe/raytracer/spheres/spheres_raytracer.act
```

Build the neon planet as a standalone XEX:

```sh
actionc --module-path samples/vbxe --profile modern \
  --runtime standalone samples/vbxe/raytracer/neon/neon_raytracer.act
```

Build the 3D Fuji as a standalone XEX:

```sh
actionc --module-path samples/vbxe --profile modern \
  --runtime standalone samples/vbxe/raytracer/fuji/fuji_raytracer.act
```

Enable a VBXE FX 1.2x expansion in Altirra, then open `raytracer.xex` or
one of the other generated XEX files as an executable image. None of these
programs requires the Action! cartridge. The original ray tracer keeps the
BASIC program's field of view while tracing every pixel of a 320 by 192 SR320
overlay independently.

AltirraSDL also requires the VBXE device to be added to the emulated machine.
If a renderer appears black, build and run `gradient.act` first: a visible
gradient confirms that the SR320 overlay and VBXE memory window are configured.
The Fuji renderer paints its blue backdrop before starting the slower
native-REAL geometry, so it remains visibly active while the first object row
is traced.

The Fuji renderer starts with 32 by 32 pixel tiles, displaying each traced
sample immediately. Later passes use 16, 8, 4, 2, and finally 1 pixel tiles.
The complete composition therefore appears as a coarse mosaic before the much
slower native-REAL geometry sharpens it into the final image.

The framebuffer uses a 512-byte stride and twelve 8KB regions in VBXE local
memory. MEMAC exposes one region at a time through `$A000-$BFFF`; compiler tests
verify that both maintained backends keep the standalone program outside that
CPU window.

The sphere kernel in `spheres/spheres_scene.act` is independent of VBXE. It
preserves the BASIC camera, two alternating unit spheres, reflections, and
checkerboard floor. It uses all 256 entries of a monotonic cold-steel VBXE
palette instead of the original 16-level ordered dither. Representative rays
are executed against the Atari OS floating-point package in the VM test suite.

The neon planet is a second native-REAL ray tracer rather than a screen-space
illustration. It traces continuous perspective camera rays and analytically
intersects a sphere, tilted annulus, and floor plane. The floor reflection
traces a mirrored virtual sphere, while coherent surface normals provide
directional diffuse and Blinn-Phong-style specular lighting. Its cast shadow is
another sphere-ray occlusion test. Palette indexes divide into four 64-entry
material families for the sky, warm planet, cyan rings, and magenta floor. Once
rendering finishes, the brightest ring and grid colors pulse through palette
writes without changing framebuffer pixels. This makes the programmable VBXE
palette visible as an active display feature rather than only a setup step.

The Fuji scene is a third native-REAL kernel. It constructs the familiar
three-band silhouette from readable curves rather than a bitmap or imported
mesh, extrudes that silhouette through a finite depth, and rotates it around
the vertical axis. Rays that enter the near silhouette hit the red front face;
rays that enter only the far silhouette cross a side wall. Binary refinement
locates those side hits, and transformed surface normals give the extrusion
its darker directional shading. Secondary rays cast the Fuji's shadow onto a
warm checkerboard floor, while reflected camera rays trace an upside-down
virtual copy below that plane. A dedicated VBXE palette separates the deep
blue sky, warm stars, bright face, darker side walls, and neutral floor.

All complete renderers progressively refine the same banked 320 by 192
framebuffer and are checked with both maintained compiler backends to keep all
load segments outside the `$A000-$BFFF` MEMAC window. Their hardware-independent
scene probes also execute in the 6502 VM to keep representative pixels stable
across the classic and MIR6502 backends.
