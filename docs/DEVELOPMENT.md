# Building actionc from source

For prebuilt executables, use the [nightly downloads](https://github.com/mkur/actionc/releases/tag/nightly).
To build locally, install Rust with Cargo and a native C compiler (C++17 on
MSVC). The repository pins the Rust version in [rust-toolchain.toml](../rust-toolchain.toml).

## Install the command-line tools

Run these commands from the repository root.

```sh
cargo install --locked --path . --bin actionc --bin actionc-run --bin actionc-emit
actionc --version
actionc --wait-for-key samples/hello-world.act
```

Cargo normally puts the executables in `~/.cargo/bin`. Add that directory to
your `PATH` if your shell cannot find them. To try the compiler without
installing it, run `cargo run --bin actionc -- --wait-for-key samples/hello-world.act`.

The command-line tools use [mimalloc](../licenses/MIMALLOC-LICENSE.txt)
by default. Add `--no-default-features` to the Cargo command to use the system
allocator and omit the native dependency. The Rust library leaves allocator
selection to the application. Library consumers can set `default-features = false`.

## Inspect a program

Use the [command reference](../USAGE.md) to choose a mode or runtime.
For a source-annotated 6502 assembly listing alongside the executable, run

```sh
actionc --wait-for-key samples/hello-world.act -o build/hello.xex --listing build/hello.asm
```

The [MADS listing guide](../USAGE.md#mads-compatible-listings) explains
how to reassemble the listing and move the main segment. The compiler
itself needs no assembler.

Use [actionc-emit](../USAGE.md#actionc-emit-modes) to inspect one stage at a time.

```sh
actionc-emit --emit-nir samples/hello-world.act
actionc-emit --emit-optimized-nir samples/hello-world.act
actionc-emit --emit-map samples/hello-world.act
```

See [code generation profiles](CODEGEN_PROFILES.md) for backend selection
and optimization goals, and [actionc-run](ACTIONC_RUN.md) for emulator setup.

## Tests and repository layout

Run a focused test target with `cargo test --locked --test actionc_cli`.
The full Rust suite uses `cargo test --locked`. The [CI workflow](../.github/workflows/ci.yml)
also runs the separate virtual machine test crates.

| Directory | Contents |
|---|---|
| [src](../src/) | Compiler, code generators and command-line entry points |
| [tests](../tests/) and [fixtures](../fixtures/) | Integration tests, regression inputs and snapshots |
| [samples](../samples/) | Maintained Action! programs |
| [corpora](../corpora/) and [surveys](../surveys/) | Archived sources, disk images and compatibility studies |
| [manual](../manual/README.md) | Programmer’s Manual and its HTML and PDF publisher |
| [docs](README.md) | Reference material, design notes and benchmarks |
| [tools](../tools/) | VM tests, comparison scripts, disk and emulator utilities |
