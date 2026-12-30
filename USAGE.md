# actionc Usage

Install `actionc` from this repository:

```sh
cargo install --path . --bin actionc
```

Compile an Action! source file with:

```sh
actionc [--mode <mode>] [--runtime cart|standalone] [--wait-for-key] [options] \
  [-o <file.xex>] [--listing <file.lst>] <file.act>
```

For the default Atari target, without `-o` or `--output`, `actionc` writes `<source-stem>.xex` in the current
directory. Missing parent directories are created automatically. Developer
representations and raw stdout output are provided by `actionc-emit`.

Install the developer output tool separately when needed:

```sh
cargo install --path . --bin actionc-emit
```

## Build Modes

For native MC68000 output, select `--target motorola-68000` instead of an Atari
mode. The default native runtime is `bare`, which writes a `.native.json` manifest
and binary payloads. `--runtime amiga` writes one relocatable `.amiga` Shell
executable with the supported SYS console calls:

```sh
actionc --target motorola-68000 --runtime amiga \
  -o build/hello.amiga samples/amiga/hello.act
```

Amiga output rejects `--origin`; load addresses come from the OS. Bare output
retains its full-width origin option. Both use modern semantics and MIR68K.
See [Amiga usage](docs/AMIGA.md) for supported calls, stack setup and the pending
real-OS acceptance step, and the [native runner guide](tools/vm68k-runtime-tests/README.md)
for bare images. The modes below apply to Atari output.

Modes provide user-facing presets for the compiler's lower-level profile and
backend settings:

- `--mode compatibility` conservatively compiles original Action! source. This
  is the default.
- `--mode optimized` enables the optimized path for maintained and modernized
  source.
- `--mode mir6502` selects the experimental MIR6502 compiler pipeline.

`--mode=<mode>` is also accepted. A mode cannot be combined with explicit
`--profile` or `--backend` options.

## Persistent routine locals

Use `OWN` on a routine-local declaration when calls should share one object.
Its initializer takes effect once. The following function returns 1 on its
first call, 2 on its second, and so on until the byte wraps.

```action
BYTE FUNC NextCount()
  OWN BYTE count=[0]
  count==+1
RETURN(count)
```

On classic Atari, existing source can omit `OWN`. The compiler preserves
values that a later call can read, including on paths that skip an assignment.
On native 65816 and 68k, ordinary locals belong to each invocation. Use
`OWN` to share a local across calls, including recursive calls.

## Common Commands

Generate an Atari load-format object file and a source listing in one
invocation:

```sh
actionc samples/hello-world.act \
  --output target/hello-world.xex \
  --listing target/hello-world.lst
```

Generate the optimized classic-backend listing:

```sh
actionc samples/hello-world.act \
  --mode optimized \
  --output target/hello-world-modern.xex \
  --listing target/hello-world-modern.lst
```

Inspect NIR:

```sh
cargo run --quiet --bin actionc-emit -- \
  --emit-nir samples/hello-world.act

cargo run --quiet --bin actionc-emit -- \
  --emit-optimized-nir samples/hello-world.act
```

Try the experimental MIR6502 backend:

```sh
cargo run --quiet --bin actionc-emit -- \
  --profile modern \
  --backend mir6502 \
  --emit-source-listing samples/hello-world.act
```

## `actionc` Output Options

- `-o <file>` and `--output <file>` select the load-format object path.
- `--listing <file>` additionally writes re-originable, source-annotated MADS
  assembly. Generated addresses and bytes appear in comments.
- Parent directories are created automatically.
- `-o -` is rejected; use `actionc-emit --emit-load` for binary stdout.

## `actionc-emit` Modes

`actionc-emit` writes one representation to stdout. Emit modes are mutually
exclusive; with no explicit mode it preserves the historical `--emit-code`
hex-text behavior.

- `--emit-load` writes an Atari load-format binary to stdout. Redirect it to an
  `.xex` file.
- `--emit-source-listing` writes re-originable MADS assembly with Action! source
  comments. `--emit-listing-source` is accepted as an alias.
- `--emit-listing` writes the same MADS assembly without Action! source
  comments.
- `--emit-code` writes generated code bytes as hex text.
- `--emit-map` writes the generated code map, including source ranges and
  optimization records.
- `--emit-proofs` writes the proof/fact view for generated code.
- `--emit-proof-attempts` writes proof-attempt diagnostics. `--emit-proof-debug`
  is accepted as an alias.
- `--emit-tokens` writes lexer tokens.
- `--emit-semir` writes the semantic IR.
- `--emit-nir` writes verified NIR before optimization.
- `--emit-optimized-nir` writes the optimized NIR passed to MIR6502.
- `--emit-nir-stats` writes deterministic lowered/optimized NIR censuses,
  scalar-home promotability and blocker counts, and the aggregate optimizer
  delta.
- `--emit-mir6502` writes MIR6502 before materialization.
- `--emit-materialized-mir6502` writes MIR6502 after materialization.
  `--emit-mir6502-materialized` is accepted as an alias.

## MADS-Compatible Listings

The two listing forms share one assembly syntax. They include the compiled
origin, explicit zero-page/absolute encoding suffixes, semantic routine and
storage labels, generated internal control-flow labels, data directives,
original address/byte comments, and a final `$02E2` `RUNAD` segment. For
example, calls and storage accesses use names such as `proc_main`,
`global_buffer`, and `param_copy_source` when the generated code map identifies
their targets. The source-listing form adds only comments, so both forms are
valid MADS input.

Names are deterministic, ASCII, case-insensitive, and qualified by role and
scope. Internal targets without a source-level identity use stable scoped
ordinals such as `loc_main_1`; their names never encode an address. When
several source symbols alias one address, the listing defines every alias and
chooses one deterministic name for operands.

For an unedited listing, MADS 2.1.7 reproduces the complete `actionc` load file
byte for byte:

```sh
actionc samples/hello-world.act \
  --output build/hello-world.xex \
  --listing build/hello-world.asm
mads build/hello-world.asm -o:build/hello-world-mads.xex -s
cmp build/hello-world.xex build/hello-world-mads.xex
```

The listing starts with one editable definition:

```asm
ACTIONC_ORIGIN = $3000
        ORG ACTIONC_ORIGIN
```

Change only `ACTIONC_ORIGIN` to move the generated main segment. Leave fixed
numeric addresses and the final `ORG $02E2` RUNAD segment unchanged. The
address/byte comments describe the original artifact and become stale after
re-origining. The selected range must fit in 16-bit address space and avoid OS,
cartridge, display, and application memory. This is re-originable assembly,
not runtime-relocatable compiler IR or reconstructed Action! source. MADS is an
optional consumer and is never invoked by `actionc`.

Developers with MADS installed can run the unchanged- and cross-origin oracle:

```sh
ACTIONC_MADS=mads tools/check-mads-listings.sh
```

## Profiles

Profiles are the lower-level compatibility and optimization policy used by a
mode. Advanced users may select one directly instead of using `--mode`:

- `--profile legacy` is the default. It is the most compatible profile and
  allows most old Action! idioms.
- `--profile compat` is accepted as an alias for `legacy`.
- `--profile modern` enables the modern layout and optimization policy, and it
  requires explicit source forms for some ambiguous old idioms.

Both profiles accept `actionc` syntax extensions such as explicit casts,
address values, function pointers, and machine-block label-byte syntax. See
[docs/CODEGEN_PROFILES.md](docs/CODEGEN_PROFILES.md) and
[docs/SYNTAX_EXTENSIONS.md](docs/SYNTAX_EXTENSIONS.md) for details.

For day-to-day optimized binaries, prefer:

```sh
--profile modern --backend classic
```

## Backends

Backends are the lower-level code-generator selection used by a mode. Advanced
users may select one directly instead of using `--mode`:

- `--backend classic` is the default. It is the mature AST-based backend and the
  supported path for runnable Atari load files today.
- `--backend legacy` and `--backend default` are accepted as aliases for
  `classic`.
- `--backend mir6502` selects the experimental MIR6502 backend. It requires
  `--profile modern`.

The legacy profile is the most compatible. The modern profile with the classic
backend usually produces the smallest binaries. MIR6502 is the future direction
for `actionc`, but it is experimental today.

Source files can provide default compiler settings with leading comments:

```action
;@actionc profile modern
;@actionc backend mir6502
```

These settings are used only when the corresponding command-line option is not
provided. An explicit mode overrides both annotations; explicit `--profile`
and `--backend` flags override their corresponding annotation.

## Runtimes

Runtime selection is independent of profile and backend:

- `--runtime cart` is the default and resolves helpers and library calls to the
  Action! cartridge ABI.
- `--runtime standalone` selectively links implemented GPL runtime routines
  into the generated program and never silently falls back to a cartridge
  address.

Both classic and MIR6502 support standalone output. The experimental surface
includes compiler-required argument-copy and integer-arithmetic helpers plus
migrated block-memory, string, miscellaneous, graphics, and core I/O resident
routines. Traditional single-file programs call these routines by their usual
unqualified names, such as `Zero`, `SCopy`, `Position`, `Print`, and `PutE`;
no source-level module declaration or import is required. Coverage is not yet
complete. A referenced resident routine without a standalone binding fails at
compile time; select the cart runtime until that routine is available.

Runtime selections appear in generated maps and MADS listings. `--emit-map`
prints `runtime` and `runtime-binding` records; listings use corresponding
`Runtime` comments and include GPL source provenance for linked routines.

When standalone output includes GPL runtime code, `actionc` and `actionc-run`
print a warning. It names the directly selected public `SYS` procedures and
compiler helpers; their required runtime dependencies are included too. A
standalone program that needs no embedded runtime code does not produce the
warning.

## Source Origin

A root source file may select the emitted program address directly:

```action
ORG $A000
```

`ORG` accepts a compile-time scalar constant expression and may appear once in
the root source file, either before a named `MODULE` or among its top-level
declarations. It is program placement metadata and does not emit an executable
operation. A command-line `--origin` explicitly overrides it.

Origin precedence is: explicit `--origin`, source `ORG`, legacy Action! code
pointer `SET` inference, then the `$3000` compiler default. The `SET` behavior
is retained for compatibility with existing Action! sources; new programs
should use `ORG` when they need a fixed load address.

## Keeping Atari output on screen

```sh
actionc --runtime standalone --wait-for-key samples/hello-world.act
```

With `--wait-for-key`, the Atari waits for a new key after the entry
procedure returns. Read the output and press SPACE to return to the loader.
The pause prints nothing. Omit the option for programs that handle their own
exit. Both `actionc` and `actionc-run` support it in all Atari 6502 modes
with either runtime.

The option places a 17-byte launcher at the load origin. It calls the
program using two extra bytes of hardware stack. On normal return it clears
the Atari OS key code (`CH` at `$02FC`), waits for a new code, clears it and
returns. This requires the OS keyboard handler to be active. A program that
exits directly to DOS bypasses the pause.

## Other Options

- `--origin <addr>` overrides the source code origin. Addresses may be decimal,
  `$` hex, or `0x` hex, for example `12288`, `$3000`, or `0x3000`.
- `--origin=<addr>` is also accepted.
- `--runtime cart|standalone` selects the runtime provider. The value is a
  separate argument; `--runtime=<value>` is intentionally not accepted.
- `--mode=<mode>` is accepted as an alternative to `--mode <mode>`.
- `--profile=<profile>` and `--backend=<backend>` are also accepted.
- `--diagnostic-byte-ranges` includes byte ranges in diagnostics.
- `--debug-diagnostic-spans` is accepted as an alias for
  `--diagnostic-byte-ranges`.
- `-h` and `--help` print the short usage line.

## Advanced Development Options

`--codegen-source` is a compiler-development switch for the classic backend. It
is useful when validating internal lowering paths, but normal users should leave
it at the default.

- `--codegen-source ast` is the default and the primary classic backend path.
- `--codegen-source semir` uses the SemIR bridge. It lowers through SemIR, then
  reconstructs the AST-facing backend input so output can be compared with the
  AST path.
- `--codegen-source=<source>` is also accepted.

`sem-ir` is accepted as an alias for `semir`.

`--codegen-source` does not select the MIR6502 pipeline. `--backend mir6502`
always lowers through SemIR, NIR, optimized NIR, and MIR6502.

## Named Modules

Named modules are enabled in standard builds. A module occupies one source
file and imports other modules with `USE`:

```action
MODULE GAME
USE DEMO.COLOR

PROC Main()
  COLOR.Show()
RETURN
ENDMODULE
```

The root source directory is the default project module root. Add repeatable
search roots for shared code with `--module-path`:

```sh
actionc --module-path ../shared --module-path ./generated game.act
```

The compiler loads the transitive `USE` graph. Each loaded user module is
currently emitted whole, including unreferenced routines and storage;
visibility through `PUBLIC` and `USE ALL FROM` does not alter inclusion. By
contrast, the standalone `SYS` runtime and compiler helpers are selectively
linked from the referenced dependency closure. Start with the
[modules tutorial](docs/tutorials/MODULES.md), then see
[modules and runtime usage](docs/Action_2027/MODULES_AND_RUNTIME_USAGE.md) for
the detailed lookup and inclusion contract.

## Native REAL

The modern profile provides a native six-byte Atari packed-decimal `REAL`
type. Select it through the recommended optimized mode:

```sh
actionc --mode optimized --runtime standalone samples/real-basics.act
```

REAL supports arithmetic, comparisons, explicit conversion back to Action
integer types, aggregate storage, and pointer-oriented `MATH` and qualified
`SYS` library procedures. Both runtime choices still use the Atari OS
floating-point package. Start with the
[native REAL tutorial](docs/tutorials/REAL.md), then see the
[native REAL library reference](docs/Action_2027/MODULES_AND_RUNTIME_USAGE.md#native-real-library).

## Compile And Run

`actionc-run` is the user-facing compile-and-run command. It builds a bootable
MyDOS ATR without an intermediate `.xex` file and launches Atari800 or Altirra:

```sh
cargo install --path . --bin actionc-run
actionc-run --wait-for-key samples/hello-world.act
```

Use `--mode compatibility|optimized|mir6502` to select a compiler mode,
`--emulator auto|atari800|altirra` to select an adapter, and
`--emulator-path <path>` to override discovery. The bundled Action! cartridge
is used by default; replace it with `--cart <path>` or disable it with
`--no-cart`. `--no-cart` also selects standalone compilation, while the
default and `--cart <path>` select cart compilation.

To create an ATR without launching an emulator:

```sh
actionc-run --no-run --out-atr target/hello-world.atr samples/hello-world.act
```

See [docs/ACTIONC_RUN.md](docs/ACTIONC_RUN.md) for discovery rules, temporary
artifact behavior, and the full runner interface.

## Advanced Compile And Run Helper

[tools/compile-run-atr.sh](tools/compile-run-atr.sh) compiles a source file,
copies the generated object into a bootable ATR, and can launch `atari800`:

```sh
tools/compile-run-atr.sh samples/hello-world.act
```

This shell helper is retained for custom source ATRs, existing-object packing,
host-object loading, raw Atari800 arguments, and lower-level compiler
development controls. Use `actionc-run` for the normal portable workflow.

The full command form is:

```sh
tools/compile-run-atr.sh [options] <source.act> [source.atr]
tools/compile-run-atr.sh --pack-object <file.com> [options] [source.atr]
```

If `[source.atr]` is omitted, the helper uses `atr/mydos.atr`.

With compilation:

```sh
tools/compile-run-atr.sh \
  --profile modern \
  --backend classic \
  --out-dir target/readme-sample \
  samples/hello-world.act
```

With an existing object:

```sh
tools/compile-run-atr.sh \
  --pack-object target/hello-world.com \
  --no-run
```

Helper options:

- `--profile <legacy|modern>` selects the `actionc` profile. The default is
  `legacy`; `compat` is accepted as a legacy alias.
- `--profile=<legacy|modern>` is also accepted.
- `--backend <classic|mir6502>` selects the `actionc` backend. The default is
  `classic`; `legacy` and `default` are accepted as classic aliases, and `mir`
  and `6502` are accepted as MIR6502 aliases.
- `--backend=<classic|mir6502>` is also accepted.
- `--origin <addr>` passes an explicit origin to `actionc`.
- `--name <stem>` chooses the Atari output filename stem. The default is the
  source basename or packed-object basename, uppercased and truncated to fit an
  Atari 8.3 `.COM` filename.
- `--out-dir <dir>` keeps generated artifacts in a chosen directory.
- `--out-atr <file.atr>` writes the ATR to an explicit path.
- `--object <file.com>` writes the generated object to an explicit path.
- `--pack-object <file.com>` skips compilation and packs an existing object.
- `--input-object <file.com>` is accepted as an alias for `--pack-object`.
- `--run-mode disk|host` selects how `atari800` is launched.
- `--atari800 <path>` selects the emulator executable. The default is
  `$ATARI800` or `atari800`.
- `--cart <rom>` attaches an Atari cartridge ROM when launching the emulator.
- `--no-cart` launches with no cartridge, ignoring both the cartridge
  environment variables and any cartridge saved in Atari800's user
  configuration.
- `--os <rom>` selects the Atari XL/XE OS ROM passed to `atari800`.
- `--no-os` uses the emulator's configured/default OS ROM.
- `--no-run` builds the ATR without launching `atari800`.
- `--keep` keeps temporary artifacts and prints their path.
- `-h` and `--help` print the helper usage.

Advanced helper options:

- `--codegen-source <ast|semir>` passes the classic-backend
  development switch through to `actionc`. The default is `ast`.
- `--codegen-source=<source>` is also accepted.
- `--codegen <source>` and `--codegen=<source>` are accepted as aliases for
  `--codegen-source`.

Helper environment variables:

- `ACTIONC_BACKEND` overrides the default helper backend.
- `ACTIONC_CODEGEN_SOURCE` overrides the default helper codegen source for
  compiler-development runs.
- `ACTIONC_ATARI800_CART` selects the cartridge ROM passed as `atari800 -cart`.
- `ACTION_VM_CART` is the fallback cartridge ROM setting shared with VM tools.
- `ACTIONC_ATARI800_OS` selects the OS ROM passed as `atari800 -xlxe_rom`.
- `ACTION_VM_OS` is the fallback OS ROM setting shared with VM tools.
- `ATARI800` overrides the emulator executable.
- `ATARI800_ARGS` appends extra words to the `atari800` invocation.
