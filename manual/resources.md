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

**Rounding inside a print call.** In [Listing 13–2](chapters/13-numbers.md#getting-a-whole-number),
replacing the assignment and print call with `SYS.PrintCE(CARD(points^))`
prints an incorrect score in `--mode optimized` with either runtime.
MIR6502 prints 667. In both modes, `rounded=CARD(points^)` followed
by `SYS.PrintCE(rounded)` gives 667 and leaves the average intact.

**Local imports.** If `actionc main.act` reports “cannot find module”
in [Listing 19–1](chapters/19-modules.md#building-the-project),
use `./main.act` or add `--module-path .` to search the current
directory. Both work in either modern mode with either runtime.

**Traditional load addresses.** With `--mode optimized --runtime standalone`
and `--wait-for-key`, inferring the origin from `SET` can produce
“classic standalone output lost application entry `Main`”. Keep
`Main` in place. Replace the code pointer and code base settings
with one [`ORG` directive in the root file](chapters/12-source-files.md#choosing-the-load-address).
For example, `SET $E=$4000` and `SET $491=$4000` become `ORG $4000`.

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
