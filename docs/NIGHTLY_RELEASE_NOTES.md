# actionc nightly

This is an automated development build from the latest tested commit on
`main`. Nightly behavior and compiler output may change without notice.

Open `README.md` in the extracted compiler package to compile the included
`hello.act`. Both editions of the **Modern Action! Programmer’s Manual**
are in the `manual` folder. You can also download them separately.

[PDF](https://github.com/mkur/actionc/releases/download/nightly/actionc-manual.pdf) · [Offline HTML](https://github.com/mkur/actionc/releases/download/nightly/actionc-manual.html)

## Atari demos

Load an individual `.xex` on your Atari or in an emulator, or download
`actionc-demos.zip` for the whole collection. These are standalone builds.
Disable BASIC before loading them.

- **[Mr. Robot](https://github.com/mkur/actionc/blob/nightly/samples/mr-robot/README.md)**
  includes all 22 original rooms and Atari artwork from the
  Datamost disk image. Use a 64 KB PAL XL/XE. Move the joystick left or
  right to choose a room and press fire or START.
- **[TOMS Navigator](https://github.com/mkur/actionc/blob/nightly/samples/tn/README.md)**
  starts automatically when you boot its [MyDOS disk](https://github.com/mkur/actionc/releases/download/nightly/toms-navigator.atr)
  as drive `D1:`. On a 130XE, the disk sets up a 64 KB RAM disk on `D8:`
  before starting TN. On a 64 KB XL, both panels open on `D1:`.
  Use the separate XEX if you already run MyDOS.
  The demo ZIP includes the [MyDOS notice](https://github.com/mkur/actionc/blob/nightly/atr/MYDOS-NOTICE.md)
  and [source archive](https://github.com/mkur/actionc/tree/nightly/atr/source).
- **Spheres** and **Unlimited Bobs for VBXE** require VBXE FX 1.2x.
  Enable a second POKEY at `$D210` for sound in Unlimited Bobs.

The [demo table](https://github.com/mkur/actionc/blob/nightly/README.md#run-a-demo)
links to the sample guides and source files. The ZIP also includes
Landscape and standard Unlimited Bobs. The [nightly source tree](https://github.com/mkur/actionc/tree/nightly)
includes the demos, build tools and Action! runtime sources.

## Compiler downloads

Choose the archive for Windows x86-64, macOS (Apple silicon or Intel)
or Linux x86-64.

Each package includes `actionc`, `actionc-run`, `actionc-emit` and the
experimental WDC 65816 compiler, `actionc-65816`. Run `actionc-65816 --help`
for examples.

Packages also include build information, documentation and third-party notices.
The package's `licenses/runtime-source` directory contains the exact GPL Action
runtime sources embedded in the compiler. The separate Action! source archive
contains corresponding source for the bundled cartridge. Use `SHA256SUMS` to
verify downloaded assets.

Windows and macOS binaries are currently unsigned. SmartScreen or Gatekeeper
may therefore display a warning. The exact source commit and build toolchain are
recorded in each package's `BUILD-INFO.txt`.

## Compatibility Note

The experimental direct SemIR-native backend and its Rust entry point were
removed without a deprecation window. The `semir-native`, `native`,
`sem-ir-native`, `native-ir`, and `modern-ir` codegen-source spellings, along
with the equivalent profile aliases, now fail as invalid values. The SemIR
bridge and the SemIR -> NIR -> MIR6502 pipeline remain available.

The obsolete `actionc::tac` Rust compatibility namespace and duplicate
`actionc-tac-sweep` binary were also removed. Rust clients and developer tools
should use `actionc::nir` and `actionc-nir-sweep` directly.
