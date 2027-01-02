# ![Modern Action! for Atari 8-bit computers · actionc](docs/images/modern-action.png)

Write games, graphics demos and applications for Atari 8-bit computers.
Compile with **actionc** on Windows, macOS or Linux. Run your program on
a real Atari or in an emulator.

**[Download](#download) · [Run a demo](#run-a-demo) · [Read the manual](#programmers-manual)**

<!-- showcase:start -->

| [![Platforms and ladders in the first room](docs/images/mr-robot.png)<br>Mr. Robot](samples/mr-robot/README.md) · [XEX](https://github.com/mkur/actionc/releases/download/nightly/mr-robot.xex) | [![Purple and white bars folding into a wave](docs/images/kefrens.png)<br>Kefrens Bars](samples/demoscene/kefrens.act) · [XEX](https://github.com/mkur/actionc/releases/download/nightly/kefrens.xex) | [![TOMS Navigator showing the MyDOS boot disk and a RAM disk with 499 free sectors](docs/images/toms-navigator.png)<br>TOMS Navigator](samples/tn/README.md) · [ATR](https://github.com/mkur/actionc/releases/download/nightly/toms-navigator.atr) · [XEX](https://github.com/mkur/actionc/releases/download/nightly/toms-navigator.xex) |
|:---:|:---:|:---:|
| **[![Interference patterns in rainbow bands](docs/images/plasma.png)<br>Plasma](samples/demoscene/plasma.act) · [XEX](https://github.com/mkur/actionc/releases/download/nightly/plasma.xex)** | **[![Yellow and pink balls tracing butterfly wings](docs/images/bobs-vbxe.png)<br>Unlimited Bobs for VBXE](samples/demoscene/unlimited-bobs-vbxe.act) · [XEX](https://github.com/mkur/actionc/releases/download/nightly/unlimited-bobs-vbxe.xex)** | **[![Two spheres reflecting a checkerboard floor](docs/images/spheres.png)<br>Spheres Ray Tracer](samples/vbxe/raytracer/spheres/spheres_raytracer.act) · [XEX](https://github.com/mkur/actionc/releases/download/nightly/spheres_raytracer.xex)** |

<!-- showcase:end -->

## Download

Choose the [nightly build](https://github.com/mkur/actionc/releases/tag/nightly) for your computer.

| Windows | macOS | Linux |
|:---:|:---:|:---:|
| [x86-64 · ZIP][win] | [Apple silicon][mac-arm] · [Intel][mac-intel] | [x86-64 · tar.gz][linux] |

Extract the archive and [compile your first program](#your-first-program).
Each package includes `hello.act`, a quick start and the Programmer’s Manual.
Windows and macOS may display a warning because the builds are unsigned.
You can also [build from source](docs/DEVELOPMENT.md).

[win]: https://github.com/mkur/actionc/releases/download/nightly/actionc-nightly-x86_64-pc-windows-msvc.zip
[mac-arm]: https://github.com/mkur/actionc/releases/download/nightly/actionc-nightly-aarch64-apple-darwin.tar.gz
[mac-intel]: https://github.com/mkur/actionc/releases/download/nightly/actionc-nightly-x86_64-apple-darwin.tar.gz
[linux]: https://github.com/mkur/actionc/releases/download/nightly/actionc-nightly-x86_64-unknown-linux-musl.tar.gz

## Run a demo

Try a demo without installing the compiler. On your XL/XE or in an emulator,
disable BASIC and load an Atari executable (`.xex`). For **TOMS Navigator**,
boot the disk image (`.atr`) as drive `D1:`. It includes MyDOS.

Start with **Kefrens Bars** on a standard machine. For **Mr. Robot**, use a
64 KB PAL XL/XE. Spheres and Unlimited Bobs for VBXE require
[VBXE FX 1.2x](samples/vbxe/README.md). Enable a second POKEY at `$D210`
for sound in Unlimited Bobs for VBXE.

<!-- demos:start -->

[Download all demos (ZIP)](https://github.com/mkur/actionc/releases/download/nightly/actionc-demos.zip)

### Atari XL/XE

| Demo | Description | Download |
|---|---|---|
| [Mr. Robot](samples/mr-robot/README.md) | A remake of Mr. Robot’s game engine in Action! with all 22 original rooms. | [XEX](https://github.com/mkur/actionc/releases/download/nightly/mr-robot.xex) |
| [Kefrens Bars](samples/demoscene/kefrens.act) | A raster demo in pure Action! that updates a single row of pixels every two scanlines. | [XEX](https://github.com/mkur/actionc/releases/download/nightly/kefrens.xex) |
| [TOMS Navigator](samples/tn/README.md) | A two-panel file manager for MyDOS with RAM disk support on the 130XE. | [ATR](https://github.com/mkur/actionc/releases/download/nightly/toms-navigator.atr) · [XEX](https://github.com/mkur/actionc/releases/download/nightly/toms-navigator.xex) |
| [Plasma](samples/demoscene/plasma.act) | A GTIA mode 9 plasma demo that uses inline ASM to set the color of each scanline. | [XEX](https://github.com/mkur/actionc/releases/download/nightly/plasma.xex) |

### VBXE FX 1.2x

| Demo | Description | Download |
|---|---|---|
| [Unlimited Bobs for VBXE](samples/demoscene/unlimited-bobs-vbxe.act) | A demo that uses the VBXE blitter to draw trails of shaded balls in 15 patterns. | [XEX](https://github.com/mkur/actionc/releases/download/nightly/unlimited-bobs-vbxe.xex) |
| [Spheres Ray Tracer](samples/vbxe/raytracer/spheres/spheres_raytracer.act) | A progressive ray tracer based on a ten-line Atari BASIC program. | [XEX](https://github.com/mkur/actionc/releases/download/nightly/spheres_raytracer.xex) |

<!-- demos:end -->

## Your first program

Open `hello.act` in a plain text editor, or save [this sample](samples/hello-world.act)
under that name in the extracted folder. Here’s the program and its output.

```action
PROC Main()
  PrintE("Hello, world!")
RETURN
```

```output
Hello, world!
```

Open a terminal in the same folder and run the command for your system.

**Windows PowerShell**

```powershell
.\actionc.exe --wait-for-key hello.act
```

**macOS and Linux**

```sh
./actionc --wait-for-key hello.act
```

Load `hello.xex` on your Atari with BASIC disabled. `--wait-for-key` keeps
it on screen until you press a key. Press SPACE to return to DOS.
The compiler’s [GPL notice](USAGE.md#runtimes) appears because the program
includes the runtime code for `PrintE`.

**Using an emulator?** Install [Atari800](https://atari800.github.io/)
or, on Windows, [Altirra](https://www.virtualdub.org/altirra.html). Replace
`actionc` with `actionc-run` in the command above to compile and launch in one step.
The [emulator guide](docs/ACTIONC_RUN.md) also explains how to make a bootable disk.

## Modern Action!

Award 50 bonus points from level 3 onwards and 10 on earlier levels.
Save this as `bonus.act` and run it just like `hello.act`.

```action
MODULE ARCADE
USE SYS

PROC Main()
  LET level=3
  LET bonus=IF level>=3 THEN 50 ELSE 10 FI
  SYS.Print("BONUS ")
  SYS.PrintBE(bonus)
RETURN

ENDMODULE
```

```output
BONUS 50
```

`LET` names a value, `IF` chooses the bonus and `USE SYS` brings in the
system library. Change `level` to 2 and the program prints `BONUS 10`.

| Language feature | Try it in a program |
|---|---|
| [Modules and interfaces](manual/chapters/19-modules.md) | Share a score printer between games. |
| [Records and enumerations](manual/chapters/11-records.md) and [variants](manual/chapters/16-variants.md) | Keep the right data for each game state. |
| [Generics and constant parameters](manual/chapters/17-generics.md) | Reuse a search routine or choose a buffer size at compile time. |
| [Generators](manual/chapters/09-arrays.md#building-an-antic-display-list) | Build an ANTIC display list while compiling. |
| [Typed error propagation](manual/chapters/18-errors.md) | Handle a failed file read where you can recover. |
| [32-bit integers](samples/long-integers/long-integers.act), [fixed-point and real numbers](manual/chapters/13-numbers.md) | Track large scores or move a ship half a pixel per frame. |
| [Hardware modules](samples/demoscene/kefrens.act) and [inline assembly](manual/chapters/27-machine-code.md) | Change the display while the Atari draws it. |

## Programmer’s Manual

<a href="manual/actionc-manual.pdf"><img align="right" width="116" src="docs/images/manual-cover.png" alt="Modern Action! Programmer’s Manual cover"></a>

**[Read the PDF](manual/actionc-manual.pdf) · [Download offline HTML](https://github.com/mkur/actionc/releases/download/nightly/actionc-manual.html)**

Both editions open offline. The [HTML file](manual/actionc-manual.html)
includes the illustrations and fonts.

Start with [the greeting on the cover](manual/guide.md) and
[read a name from the keyboard](manual/contents.md#3-reading-a-name-from-the-keyboard).
[Part II](manual/contents.md#part-ii-the-core-language) covers the core language.
[Part III](manual/advanced.md) covers advanced types, generics, error handling
and modules. The manual is a preview edition.

[Command reference](USAGE.md) · [Tutorials and documentation](docs/README.md)

<br clear="right">

## Examples

Browse the [sample collection](https://github.com/mkur/actionc/tree/main/samples) or start with a project.

| Topic | Programs |
|---|---|
| Drawing and color | [Atari Fuji](samples/atari-fuji-logo.act) draws with lines. [Rainbow](samples/rainbow.act) changes colors as the screen is drawn. |
| Animation | [Unlimited Bobs](samples/demoscene/unlimited-bobs.act) leaves trails across three screens. [Plasma](samples/demoscene/plasma.act) bends bands of color using sine tables. |
| Games | [Mr. Robot](samples/mr-robot/README.md) combines joystick controls, collision detection and sound. |
| Applications | [TOMS Navigator](samples/tn/README.md) manages files in two panels. |
| VBXE graphics | [Unlimited Bobs for VBXE](samples/vbxe/README.md#unlimited-bobs) uses the hardware blitter. The [ray tracers](samples/vbxe/README.md#other-samples) calculate lighting and reflections. |

## Using original Action! sources

Try `actionc --mode compatibility program.act` for programs that rely on
the original compiler’s conventions. The result still runs standalone.
Add `--runtime cart` to use the Action! cartridge’s resident routines.
See [build modes](USAGE.md#build-modes) and [runtimes](USAGE.md#runtimes).

## Development

The [developer guide](docs/DEVELOPMENT.md) covers building, testing and
inspecting compiler output. Experimental targets include the
[65816](docs/MIR65816_EMISSION_CONTRACT.md),
[Motorola 68000](docs/MIR68K_CHECKPOINT.md) and [Amiga](docs/AMIGA.md).

## License

Copyright © 2026 Michal Kurcewicz. The compiler is [GPL-3.0-or-later](LICENSE).
The license of a compiled program depends on its source and any
[linked runtime code](USAGE.md#runtimes). The [Action! cartridge](roms/ACTION-ROM-NOTICE.md),
[MyDOS disk](atr/MYDOS-NOTICE.md), [AltirraOS](roms/ALTIRRAOS-LICENSE)
and historical materials retain their own licenses.
