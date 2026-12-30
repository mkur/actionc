# actionc

[![Cross-platform CI](https://github.com/mkur/actionc/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/mkur/actionc/actions/workflows/ci.yml)
[![Nightly build](https://github.com/mkur/actionc/actions/workflows/nightly.yml/badge.svg?branch=main)](https://github.com/mkur/actionc/actions/workflows/nightly.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)

`actionc` is a Rust cross-compiler for the Atari 8-bit Action! language. It
compiles Action! source code on a modern computer into Atari load-format
executables, with a compatibility-oriented path for original programs and an
optimized path for maintained code.

The project is under active development. The compatibility and optimized modes
are the primary ways to build runnable programs; the newer MIR6502 mode is
available for experimentation and compiler validation.

Development builds for Linux, Windows, and macOS are published through the
moving [nightly prerelease](https://github.com/mkur/actionc/releases/tag/nightly).
Nightly Windows and macOS binaries are currently unsigned and may trigger an
operating-system warning.

## Current status

The user-facing compiler offers three build modes:

| Mode | Purpose | Status |
|---|---|---|
| `compatibility` | Compile original Action! sources conservatively | Default |
| `optimized` | Produce smaller code from maintained or modernized sources | Recommended for maintained code |
| `mir6502` | Exercise the new SemIR → NIR → MIR6502 pipeline | Experimental |

`actionc` is not a byte-for-byte clone of the original cartridge compiler.
Compatibility work focuses on source behavior, public ABI conventions, storage
layout, and running real programs correctly.

## Quick start

You need a recent stable Rust toolchain with Cargo and a native C compiler
(C++17 on MSVC) for mimalloc. From a clone of this repository, install
the user-facing compiler with

```sh
cargo install --path . --bin actionc
```

The `actionc`, `actionc-emit`, `actionc-run` and `actionc-65816` executables
use [mimalloc](licenses/MIMALLOC-LICENSE.txt) by default. Add
`--no-default-features` to build with the system allocator and omit the
native dependency. The `actionc` library leaves allocator selection to
the application. Library consumers can use `default-features = false` to
omit mimalloc altogether.

Compile the minimal [Hello World](samples/hello-world.act) sample and generate
a source-annotated 6502 listing at the same time:

```sh
actionc samples/hello-world.act \
  --output build/hello-world.xex \
  --listing build/hello-world.asm
```

`actionc` creates missing output directories. If `--output` is omitted, it
writes `<source-stem>.xex` in the current directory.

All three Atari modes default to `--runtime standalone`. The executable
includes the library routines it needs and runs without an Action! cartridge.
The compiler warns when it links GPL runtime code. Use `--runtime cart` to
build for the Action! cartridge. See [runtime selection](USAGE.md#runtimes).

The `.xex` file is an Atari load-format executable. The optional `.asm` file is
a re-originable, source-annotated MADS assembly listing. Generated addresses
and bytes remain visible in comments, while routines and known storage use
readable labels such as `proc_main` and `global_buffer`. If MADS 2.1.7 is
installed, the unedited listing reconstructs the same complete load file,
including `RUNAD`:

```sh
mads build/hello-world.asm -o:build/hello-world-mads.xex -s
cmp build/hello-world.xex build/hello-world-mads.xex
```

To move the generated main segment, change only the generated
`ACTIONC_ORIGIN` definition. Fixed numeric addresses and the `ORG $02E2` RUNAD
segment must remain unchanged. Address/byte comments then describe the original
artifact, and you remain responsible for choosing a usable memory range. This
is re-originable assembly, not a runtime-relocatable object. MADS is optional
and is not used by `actionc` itself.

## Run it on an Atari emulator

Install the cross-platform runner:

```sh
cargo install --path . --bin actionc-run
```

It compiles the source, creates a bootable MyDOS ATR in memory, and starts
Atari800 or Altirra without a cartridge by default.

```sh
actionc-run samples/hello-world.act
```

On Windows, automatic discovery prefers Altirra and falls back to Atari800. On
Linux and macOS it uses Atari800. Use `--no-run --out-atr <file>` to create the
ATR without launching an emulator. Use `--runtime cart` to compile for and
mount the bundled Action! cartridge.

See [Running programs with actionc-run](docs/ACTIONC_RUN.md) for emulator
discovery, cartridge overrides, retained artifacts, and the complete runner
interface. The older `tools/compile-run-atr.sh` remains available for advanced
custom-ATR and compiler-development workflows.

## What it supports

- Atari load-format object generation and source-annotated, re-originable
  MADS-compatible 6502 listings;
- the original Action! source style used by historical programs;
- explicit casts, address values, typed function pointers, and other documented
  syntax extensions;
- named project modules with deterministic `USE` lookup, plus embedded `SYS`
  and `ATARI.*` modules;
- native six-byte Atari packed-decimal `REAL` arithmetic and first-party math,
  conversion, and I/O libraries in the modern profile;
- compatibility, optimized, and experimental MIR6502 build modes;
- classic AST-based code generation and the experimental MIR6502 pipeline;
- source annotations that select a default profile or backend;
- inspection of tokens, SemIR, NIR, MIR6502, maps, proofs, and raw generated
  output through `actionc-emit`.

The maintained samples include small graphics programs, the Action! Toolkit,
and TOMS Navigator. These larger programs are also used for compatibility and
runtime regression testing.

The experimental 65816 native scalar emitter has a separate
[`actionc-65816` driver](docs/MIR65816_EMISSION_CONTRACT.md). It produces
freestanding images with checked stack frames, direct far calls and assembly
interoperability. The [execution corpus](tools/native65816-runtime-tests/README.md)
tests real binaries on the VM's 24-bit bus. Context switching and full Exec
qualification remain later steps in the [implementation plan](docs/MIR65816_IMPLEMENTATION_PLAN.md).

An experimental MC68000 path is available through the public CLI and native
compiler API. It executes integer arithmetic, control flow, calls and arrays
with the [bare native ABI](docs/MIR68K_EXECUTION_CONTRACT.md):

```sh
actionc --target motorola-68000 --origin 0x10000 \
  -o build/program.native.json --listing build/program.68k.txt program.act
```

This selects modern semantics, MIR68K and the bare runtime automatically.
`--backend mir68k`, `--profile modern` and `--runtime bare` are optional explicit
settings. `--no-opt` disables shared NIR optimization; `--no-codegen-opt`
independently disables target optimizations. Atari `--mode` and runtime settings
cannot be combined with native compilation. A root
`;@actionc target motorola-68000` annotation also selects native output; explicit
flags override annotations. Repeated `--module-path` options work on both targets.

Native output is a [versioned manifest and binary payload bundle](docs/NATIVE_IMAGE_FORMAT.md),
with default name `<source-stem>.native.json` in the current directory. Keep its
payloads beside the manifest when copying it. The optional listing contains
physical MIR68K inspection text. `actionc-emit --target motorola-68000` supports
segment hex (`--emit-code`), this listing (`--emit-listing`), native symbols
(`--emit-map`), and token/SemIR/NIR inspection. The
[r68k development runner](tools/vm68k-runtime-tests/README.md) provides execution
checks.

The [68K checkpoint](docs/MIR68K_CHECKPOINT.md) records the supported surface,
validation evidence, remaining gaps and priorities for resuming development.

An experimental Amiga Shell runtime produces a single relocatable executable:

```sh
actionc --target motorola-68000 --runtime amiga \
  -o build/hello.amiga samples/amiga/hello.act
```

It implements SYS byte/string and BYTE/CARD/INT/LONGCARD/LONGINT decimal output.
The OS assigns load addresses, so `--origin` is invalid. The runtime requests
AmigaOS 3.1. All four smoke samples passed in vAmiga, including fault recovery.
See [Amiga usage](docs/AMIGA.md) for samples,
supported calls, stack setup and the vAmiga smoke procedure. The modes below
describe Atari output.

## Choosing a mode

The default `compatibility` mode is intended for old Action! source code:

```sh
actionc PROGRAM.ACT \
  --mode compatibility \
  --output build/PROGRAM.XEX
```

For maintained source where smaller output is preferred, use `optimized` mode:

```sh
actionc PROGRAM.ACT \
  --mode optimized \
  --output build/PROGRAM.XEX
```

Use `mir6502` mode for the experimental compiler pipeline:

```sh
actionc PROGRAM.ACT \
  --mode mir6502 \
  --output build/PROGRAM-MIR.XEX
```

With modern Atari MIR6502, choose a program-wide optimization goal with
`--optimize-for size` (`-Os`), `--optimize-for balanced` (`-O2`, the default)
or `--optimize-for speed` (`-O3`). Size limits inlining to smaller images
or faster ties and can share repeated word-array address calculations.
Speed allows more growth for a proved cycle saving.
The same options work with `actionc-run` and MIR6502 code inspection.

Modes select the appropriate lower-level compiler profile and backend. Advanced
users can still select those components directly instead of using `--mode`.
The detailed rules and source-level differences are documented in
[Code-generation profiles](docs/CODEGEN_PROFILES.md) and
[Syntax extensions](docs/SYNTAX_EXTENSIONS.md).

## Samples

- [Hello World](samples/hello-world.act) — minimal text output;
- [Inline-assembler fine scroller](samples/inline-asm-fine-scroll.act) — a
  static screen-code buffer and custom ANTIC display list driven by an
  immediate vertical-blank routine;
- [Atari Fuji logo](samples/atari-fuji-logo.act) — graphics and drawing calls;
- [Logo](samples/logo.act) and [Rainbow](samples/rainbow.act) — historical
  graphics examples; [Rainbow ASM](samples/rainbow_asm.act) shows the raster
  effect rewritten with inline assembly;
- [Action! Toolkit](samples/toolkit/README.md) — maintained modernized Toolkit
  programs;
- [Named modules](samples/modules/README.md) — reusable project modules,
  embedded hardware interfaces, and standalone `SYS` examples;
- [Native REAL basics](samples/real-basics.act) — packed-decimal arithmetic,
  integer promotion, and qualified REAL output;
- [TOMS Navigator](samples/tn/README.md) — a large real-world Action! program.

| [ACS Logo](samples/logo.act) | [Kalscope](samples/toolkit/modern/KALSCOPE.DEM) | [TOMS Navigator](samples/tn/modern/TN.ACT) |
|:---:|:---:|:---:|
| ![ACS Logo rainbow effect](docs/images/acs-logo.png) | ![Kalscope graphics demo](docs/images/kalscope.png) | ![TOMS Navigator](docs/images/toms-navigator.png) |

Original disk material and byte-exact source extractions live under `corpora/`.
Maintained, user-facing source belongs under `samples/`.

## Inspect compiler output

`actionc-emit` preserves the developer-facing, stdout-oriented interface for
compiler representations and raw artifacts:

```sh
cargo run --quiet --bin actionc-emit -- \
  --emit-nir samples/hello-world.act

cargo run --quiet --bin actionc-emit -- \
  --emit-optimized-nir samples/hello-world.act

cargo run --quiet --bin actionc-emit -- \
  --profile modern \
  --backend mir6502 \
  --emit-source-listing samples/hello-world.act
```

Both `--emit-listing` and `--emit-source-listing` produce re-originable MADS
assembly. The latter differs only by adding Action! source comments.

Install it separately when you want to use it outside the repository:

```sh
cargo install --path . --bin actionc-emit
```

## Documentation

- [Action! with actionc — Programmer’s Manual preview](manual/README.md)
  and [the modern core language reference](manual/contents.md#part-ii-the-core-language)
- [Command-line usage](USAGE.md)
- [Running programs with actionc-run](docs/ACTIONC_RUN.md)
- [Modules tutorial](docs/tutorials/MODULES.md)
- [Native REAL tutorial](docs/tutorials/REAL.md)
- [Variants, generic types and pattern matching](docs/tutorials/VARIANTS.md)
- [Untagged unions and typed storage views](docs/tutorials/UNIONS.md)
- [Documentation index](docs/README.md)
- [Code-generation profiles](docs/CODEGEN_PROFILES.md)
- [Syntax extensions](docs/SYNTAX_EXTENSIONS.md)
- [Action! storage layout](docs/ACTION_STORAGE_LAYOUT.md)
- [Resident library notes](docs/resident_library.md)

## Development

Run the complete Rust test suite with:

```sh
cargo test
```

The main repository areas are:

```text
src/        compiler, code generators, and command-line entry points
tests/      integration and regression tests
fixtures/   focused compiler inputs and checked snapshots
samples/    maintained user-facing Action! programs
corpora/    archived disks, original sources, and raw comparison material
surveys/    compatibility sweeps, VM captures, and investigation reports
docs/       current reference documentation and archived implementation notes
manual/     programmer’s manual sources and HTML/PDF publisher
tools/      local build, comparison, ATR, and emulator helpers
```

## License

Copyright (C) 2026 Michal Kurcewicz

The `actionc` compiler and original supporting code in this repository are
free software licensed under the [GNU General Public License, version 3 or any
later version](LICENSE).

The license of the compiler does not, by itself, apply to programs compiled
with `actionc`. Generated programs remain subject to the licenses of their
source code and any runtime or other material included in them.

Third-party and historical material retains its own licensing terms. In
particular, the bundled Action! 3.6 cartridge is available under
[GPL version 3 or later](roms/ACTION-ROM-NOTICE.md), the bundled MyDOS 4.53/3
image is covered by its [historical distribution terms](atr/MYDOS-NOTICE.md),
and the bundled AltirraOS image is covered by its
[file-specific permissive license](roms/ALTIRRAOS-LICENSE); ROM provenance and
licensing notes are recorded in [roms/README.md](roms/README.md). Material under
`corpora/` is not relicensed by the `actionc` license.

Native 65816 programs can use [C-string literals and the CSTRING library](docs/cstring.md).
