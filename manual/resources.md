# Appendices G–J

## G. Modes and targets

The Atari defaults are `--mode mir6502` and `--runtime standalone`.

| Mode | When to use it |
| --- | --- |
| `--mode mir6502` | All the programs in this book, including [Chapter 18](chapters/18-errors.md). |
| `--mode optimized` | Modern Action! with the classic backend. Use `CASE` to check a result. |
| `--mode compatibility` | Start here for a [cartridge program](action-36.md#trying-a-cartridge-program). |

The standalone runtime includes the library code the program needs.
With `--runtime cart`, run the program with the Action! cartridge
present. Both runtimes support checked results in MIR6502 mode.

For other targets, see the [65816 emission contract](../docs/MIR65816_EMISSION_CONTRACT.md),
[MC68000 backend notes](../docs/MIR68K_CHECKPOINT.md) and
[Amiga output options in USAGE.md](../USAGE.md).

## H. Known limits

**Loop steps.** The classic backend requires a constant `STEP`.
Use a nonzero constant in portable programs. For a step the player
chooses at run time, use [`WHILE`](chapters/07-control.md#testing-before-or-after-a-pass).

**Checked results.** On the Atari, `?` and `ON` need MIR6502.
To handle a failure in either modern mode, match the result with
`CASE` as in [Listing 16–6](chapters/16-variants.md#returning-a-variant-from-a-function).

**Generic routines and constant parameters.** Use MIR6502 for
[Listing 17–5](chapters/17-generics.md#choosing-a-capacity).
The first four listings in Chapter 17 also work in optimized classic mode.

## I. Command-line options

| Option | Effect on an Atari build |
| --- | --- |
| `--wait-for-key` | Wait for a new key after the entry procedure returns. |
| `--listing game.asm` | Write a [source listing](chapters/12-source-files.md#reading-the-generated-listing) alongside the build. |
| `--origin 0x4000` | Override the program’s `ORG` for this build. |
| `--module-path dir` | Add a [module search directory](chapters/19-modules.md#finding-a-module-on-disk). |
| `-o game.xex` | Name the output file. |

See the [compiler command reference](../USAGE.md),
[emulator runner guide](../docs/ACTIONC_RUN.md)
and [source annotations](../docs/ACTIONC_ANNOTATIONS.md).

## J. Example programs

Try [generic records and variants](../samples/generic-types.act),
the [variant tree](../samples/variant-tree.act) or the
[Koala image loader](../samples/graphics/koala/koala.act).
The [sample catalogue](../samples/README.md) lists build settings,
hardware requirements and expected results.
