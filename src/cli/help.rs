use super::CliFlavor;

const ARGUMENTS: &str = "[options] <file.act>";

const GENERAL: &str = "  --module-path <dir>       Add a module search directory. Repeat as needed.
  -h, --help                Show this help.
  -V, --version             Show the compiler version.";

const ATARI: &str = "  --mode <name>             mir6502 (default), optimized (classic backend)
                            or compatibility (legacy Action!).
  --runtime <name>          standalone (default) or cart.
  --wait-for-key            Wait for a new key after the program returns.";

const OPTIMIZATION: &str =
    "  --optimize-for <goal>     size (-Os), balanced (-O2, default) or speed (-O3).";

const MIR6502: &str = "Advanced MIR6502 options
  --initial-error-handler-exits       Assume the launch handler exits (default).
  --initial-error-handler-may-return  Allow the launch handler to return.
  --integer-card-output               Use experimental PrintC/PrintCE output.";

const ADVANCED: &str = "  --profile <name>          modern or legacy.
  --backend <name>          mir6502, classic or mir68k.
  --codegen-source <name>   ast (default) or semir for the classic backend.
  --diagnostic-byte-ranges  Include byte offsets in diagnostics.";

const NATIVE: &str = "  --no-opt                  Disable NIR optimization.
  --no-codegen-opt          Use conservative code generation.";

const MADS: &str = "Write re-originable MADS assembly with source
                            comments. ACTIONC_ORIGIN moves the main segment.";

pub(super) fn usage_error(flavor: CliFlavor) -> ! {
    let name = flavor.executable_name();
    eprintln!("Usage: {name} {ARGUMENTS}\nTry '{name} --help' for more information.");
    std::process::exit(2)
}

pub(super) fn print(flavor: CliFlavor) {
    match flavor {
        CliFlavor::Compile => print_compile(),
        CliFlavor::Emit => print_emit(),
    }
}

fn print_compile() {
    eprintln!(
        "Usage: actionc {ARGUMENTS}

Compile Action! for Atari 8-bit, Motorola 68000 or Amiga.
The default build uses Atari MIR6502 (-O2) and the standalone runtime.
For experimental WDC 65816 builds, see actionc-65816 --help.

Examples
  actionc hello.act
  actionc -Os --wait-for-key -o game.xex game.act
  actionc --target motorola-68000 --runtime amiga hello.act

Options
  -o, --output <file>       Set the output path. Atari builds default to
                            <source-stem>.xex in the current directory.
  --target <name>           atari-6502 (default) or motorola-68000.
  --origin <addr>           Set the code origin, e.g. 12288 or 0x3000.
{GENERAL}

Atari 6502
{ATARI}
{OPTIMIZATION}
                            Requires modern MIR6502.
  --listing <file>          {MADS}

Motorola 68000 (modern profile, MIR68K, bare runtime by default)
  --runtime bare            Write <source-stem>.native.json and binary
                            payloads. The default origin is 0x10000.
  --runtime amiga           Write a relocatable <source-stem>.amiga executable.
                            The OS sets the address, so omit --origin.
  --listing <file>          Write physical MIR68K instructions.
{NATIVE}

Compiler settings (omit --mode to set a profile or backend)
{ADVANCED}

{MIR6502}"
    );
}

fn print_emit() {
    eprintln!(
        "Usage: actionc-emit {ARGUMENTS}

Write one compiler result to stdout. Choose at most one --emit-* option.

Examples
  actionc-emit --emit-nir hello.act
  actionc-emit --emit-source-listing game.act > game.asm

Generated code
  --emit-code               Machine code in hex (default).
  --emit-map                Code and symbol map.
  --emit-listing            MADS assembly (Atari) or MIR68K instructions.

Atari output
  --emit-source-listing     {MADS}
  --emit-load               Binary Atari load file. Redirect to a .xex file.
  --emit-link-plan          Retained and discarded code and data.
  --emit-proofs             Facts used by the compiler.
  --emit-proof-attempts     Diagnostics for attempted proofs.

Compiler stages
  --emit-tokens                 Lexer tokens.
  --emit-semir                  Semantic IR.
  --emit-nir                    Verified NIR before optimization.
  --emit-optimized-nir          NIR after optimization.
  --emit-nir-stats              Compare NIR before and after optimization.
  --emit-mir6502                MIR6502 before materialization.
  --emit-materialized-mir6502   MIR6502 after materialization.

Options
  --target <name>           atari-6502 (default) or motorola-68000.
                            wdc-65816-native and wdc-65816-small support
                            SemIR and NIR inspection only.
  --runtime <name>          Atari uses standalone (default) or cart.
                            68000 uses bare (default) or amiga.
  --origin <addr>           Set the code origin. Omit for Amiga.
{GENERAL}

Compiler settings (Atari defaults to modern and mir6502)
{ADVANCED}
{OPTIMIZATION}
                            Use with materialized MIR6502 or final 6502 code.

{MIR6502}

MIR6502 tracing (requires full code generation)
  --trace-mir6502 <dir>     Write a trace to a new directory.
  --trace-routine <name>    Filter by routine name or rID. Repeat as needed.
  --trace-max-bytes <n>     Limit trace size in bytes.
  --trace-core-layout       Include core layout statistics.

Motorola 68000
{NATIVE}"
    );
}

pub(crate) fn print_run() {
    eprintln!(
        "Usage: actionc-run {ARGUMENTS}

Compile Action! to a bootable Atari disk image and launch an emulator.

Examples
  actionc-run --wait-for-key hello.act
  actionc-run --no-run --out-atr game.atr game.act

Emulator and disk image
  --emulator <name>         auto (default), atari800 or altirra.
  --emulator-path <path>    Use this emulator executable.
  --no-run                  Save <source-stem>.atr and skip the emulator.
  --out-atr <file>          Save the disk image here, even when running.
  --keep                    Keep the run directory after the emulator exits.

Atari compiler
{ATARI}
{OPTIMIZATION}
                            Requires modern MIR6502.
  --cart <path>             Select cart and replace the bundled cartridge.
  --no-cart                 Same as --runtime standalone.

General options
{GENERAL}"
    );
}
