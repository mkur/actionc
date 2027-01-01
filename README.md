# actionc · Modern Action! for Atari 8-bit computers

Use **actionc** to compile Action! games, graphics demos and applications on
Windows, macOS or Linux. Run them on a real Atari or in an emulator.
**No Action! cartridge required.**

[Download](#download) · [Run a demo](#run-a-demo) · [Your first program](#your-first-program) · [Programmer’s Manual](#programmers-manual) · [Examples](#examples) · [View on GitHub](https://github.com/mkur/actionc#readme)

| [Unlimited Bobs](samples/demoscene/unlimited-bobs.act) | [Mr. Robot](samples/mr-robot/README.md) | [VBXE ray tracer](samples/vbxe/README.md) |
|:---:|:---:|:---:|
| [![Blue sprites tracing a spiral](docs/images/unlimited-bobs.png)](samples/demoscene/unlimited-bobs.act) | [![Mr. Robot on the first room’s platforms and ladders](docs/images/mr-robot.png)](samples/mr-robot/README.md) | [![Ray-traced Atari Fuji reflected in a checkerboard floor](docs/images/vbxe-fuji.png)](samples/vbxe/raytracer/fuji/fuji_raytracer.act) |

## Download

Choose the [nightly build](https://github.com/mkur/actionc/releases/tag/nightly) for your computer.

| Windows | macOS | Linux |
|:---:|:---:|:---:|
| [x86-64 · ZIP][win] | [Apple silicon][mac-arm] · [Intel][mac-intel] | [x86-64 · tar.gz][linux] |

Extract the archive and open a terminal in the folder containing `actionc`.
The Windows and macOS builds are unsigned, so you may see a system warning.
You can also [build the tools from source](docs/DEVELOPMENT.md).

[win]: https://github.com/mkur/actionc/releases/download/nightly/actionc-nightly-x86_64-pc-windows-msvc.zip
[mac-arm]: https://github.com/mkur/actionc/releases/download/nightly/actionc-nightly-aarch64-apple-darwin.tar.gz
[mac-intel]: https://github.com/mkur/actionc/releases/download/nightly/actionc-nightly-x86_64-apple-darwin.tar.gz
[linux]: https://github.com/mkur/actionc/releases/download/nightly/actionc-nightly-x86_64-unknown-linux-musl.tar.gz

## Run a demo

Download an XEX and load it on your Atari or in an emulator with BASIC
disabled. You can try these demos without installing the compiler.
[Enable VBXE](samples/vbxe/README.md) for Spheres and the VBXE edition of
Unlimited Bobs. For stereo sound, enable a second POKEY at `$D210`.

<!-- demos:start -->

[Download all demos (ZIP)](https://github.com/mkur/actionc/releases/download/nightly/actionc-demos.zip)

| Demo source | Hardware | Download |
|---|---|---|
| [Kefrens Bars](samples/demoscene/kefrens.act) | Atari XL/XE | [kefrens.xex](https://github.com/mkur/actionc/releases/download/nightly/kefrens.xex) |
| [Unlimited Bobs](samples/demoscene/unlimited-bobs.act) | Atari XL/XE | [unlimited-bobs.xex](https://github.com/mkur/actionc/releases/download/nightly/unlimited-bobs.xex) |
| [Unlimited Bobs for VBXE](samples/demoscene/unlimited-bobs-vbxe.act) | VBXE FX 1.2x, optional stereo POKEY | [unlimited-bobs-vbxe.xex](https://github.com/mkur/actionc/releases/download/nightly/unlimited-bobs-vbxe.xex) |
| [Plasma](samples/demoscene/plasma.act) | Atari XL/XE | [plasma.xex](https://github.com/mkur/actionc/releases/download/nightly/plasma.xex) |
| [Landscape](samples/graphics/landscape.act) | Atari XL/XE | [landscape.xex](https://github.com/mkur/actionc/releases/download/nightly/landscape.xex) |
| [Spheres Ray Tracer](samples/vbxe/raytracer/spheres/spheres_raytracer.act) | VBXE FX 1.2x | [spheres_raytracer.xex](https://github.com/mkur/actionc/releases/download/nightly/spheres_raytracer.xex) |

<!-- demos:end -->

## Your first program

Save this as **`hello.act`** in the extracted folder using a plain text editor.

```action
PROC Main()
  PrintE("Hello, Atari!")
RETURN
```

Run the command for your terminal from the folder where you saved the file.

| Terminal | Compile | Compile and run in an emulator |
|---|---|---|
| Windows PowerShell | `.\actionc.exe --wait-for-key hello.act` | `.\actionc-run.exe --wait-for-key hello.act` |
| macOS or Linux | `./actionc --wait-for-key hello.act` | `./actionc-run --wait-for-key hello.act` |
| Tools on your `PATH` | `actionc --wait-for-key hello.act` | `actionc-run --wait-for-key hello.act` |

**Compile** writes `hello.xex` in the current folder. Load this executable on
your Atari. The compiler prints a GPL runtime warning because it includes
the code for `PrintE` in the executable.

**Compile and run** needs [Atari800](https://atari800.github.io/) or, on
Windows, [Altirra](https://www.virtualdub.org/altirra.html).

You should see **Hello, Atari!** on the Atari screen. `--wait-for-key` keeps
the greeting visible after the program finishes. Press SPACE to return to
DOS. Try changing the greeting and running the command again.

See the [emulator guide](docs/ACTIONC_RUN.md) if the runner can’t find your
emulator or you want to make a bootable disk image.

## Modern Action!

Suppose your game awards 50 bonus points from level 3 onwards and 10 before
that. Save this as `bonus.act` and run it the same way as `hello.act`.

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

`LET` names a value, `IF` chooses the bonus and `USE SYS` brings in the system
library. Change `level` to 2 and run it again.
**BONUS 50** becomes **BONUS 10**.

For larger projects, split code into [modules](docs/tutorials/MODULES.md),
organize game data with [records](manual/chapters/11-records.md) and
[variants](docs/tutorials/VARIANTS.md), or calculate with
[32-bit integers](samples/long-integers/long-integers.act) and
[floating-point numbers](docs/tutorials/REAL.md). You can also access Atari
hardware directly and mix [6502 assembly](samples/inline-asm-fine-scroll.act)
with Action!.

## Programmer’s Manual

<a href="manual/guide.md"><img align="right" width="116" src="docs/images/manual-cover.png" alt="Modern Action! — Programmer’s Manual"></a>

Start with [the first program](manual/guide.md) in **Modern Action!**.
[Part II](manual/contents.md#part-ii-the-core-language) covers the core language.
[Part III](manual/advanced.md) covers advanced types, generic routines,
error handling and modules.

For the **HTML and PDF** preview, open the latest successful [manual build](https://github.com/mkur/actionc/actions/workflows/manual.yml)
and download the `actionc-manual` artifact. You can also
[build both editions locally](manual/README.md#build-the-preview).

[Command reference](USAGE.md) · [Tutorials and documentation](docs/README.md)

<br clear="right">

## Examples

| [ACS Logo](samples/logo.act) | [Kalscope](samples/toolkit/modern/KALSCOPE.DEM) | [TOMS Navigator](samples/tn/modern/TN.ACT) |
|:---:|:---:|:---:|
| ![Rainbow stripes forming the ACS logo](docs/images/acs-logo.png) | ![Kalscope drawing a symmetrical pattern](docs/images/kalscope.png) | ![TOMS Navigator’s two file panels](docs/images/toms-navigator.png) |

Browse the [sample collection on GitHub](https://github.com/mkur/actionc/tree/main/samples)
or pick a project to explore.

| Program | What to look for |
|---|---|
| [Hello World](samples/hello-world.act) | A minimal text program |
| [Atari Fuji](samples/atari-fuji-logo.act) | Drawing a logo with lines |
| [Rainbow](samples/rainbow.act) | Changing colors as the screen is drawn |
| [Unlimited Bobs](samples/demoscene/unlimited-bobs.act) | Building animated trails with three screen buffers |
| [Unlimited Bobs for VBXE](samples/vbxe/README.md#unlimited-bobs) | Drawing 15 patterns with the hardware blitter and playing stereo music |
| [Mr. Robot](samples/mr-robot/README.md) | Joystick controls, collision detection and sound |
| [TOMS Navigator](samples/tn/README.md) | A full two-panel file manager |
| [VBXE ray tracers](samples/vbxe/README.md) | Lighting and reflections on a VBXE-equipped Atari or emulator |

## Compiling original Action! programs

For older sources that rely on the original compiler’s conventions, try
`actionc --mode compatibility program.act`. This still builds a standalone
program. Add `--runtime cart` if you want to use the Action! cartridge’s
resident routines. See [build modes](USAGE.md#build-modes) and
[runtimes](USAGE.md#runtimes).

## Other targets and development

Experimental targets include the [65816](docs/MIR65816_EMISSION_CONTRACT.md),
[Motorola 68000](docs/MIR68K_CHECKPOINT.md) and [Amiga](docs/AMIGA.md).
The [developer guide](docs/DEVELOPMENT.md) covers building, testing and
inspecting compiler output.

## License

Copyright © 2026 Michal Kurcewicz. The compiler is [GPL-3.0-or-later](LICENSE).
The license of a compiled program depends on its source and any
[linked runtime code](USAGE.md#runtimes). The [Action! cartridge](roms/ACTION-ROM-NOTICE.md),
[MyDOS disk](atr/MYDOS-NOTICE.md), [AltirraOS](roms/ALTIRRAOS-LICENSE)
and historical materials retain their own licenses.
