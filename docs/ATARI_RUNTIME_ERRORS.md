# Atari runtime errors

Compiler/runtime failures use the existing `Error` mechanism, with distinct
codes. No separate fatal-screen runtime is introduced. Target-independent
`RuntimeFault` reasons are mapped explicitly by `atari_runtime_error::code`;
their enum discriminants are not public Atari error numbers.

## Error codes

`SYS.Panic(BYTE code)` is the public non-returning fatal-error API. Legacy
unqualified `Panic(code)` is also available. It accepts a caller-provided byte
unchanged and calls the selected runtime's `Error` with A/Y=code and X=0.
If the handler returns, Panic clears decimal mode, restores the code from the
hardware stack, sets carry, and loops forever. It never resumes subsequent
source statements. The handler must preserve the hardware return stack as
required by the normal calling convention.

The stock cartridge handler reports the code and enters the monitor. Standalone Error
transfers through DOSVEC and does not promise a printed diagnostic. Panic does
not add screen setup, recovery, or rollback. MIR6502 checks the selected shim
before removing code after a call to `Panic`. It retains the call and its
reporting effects.

| Code | Reason | Reported by |
| --- | --- | --- |
| 100 | `InvalidArgument` | Generic invalid runtime argument; existing cartridge convention, not a catchall. |
| 101 | `DivisionByZero` | Division and MOD, all signed/unsigned widths and specialized/shared-divmod helpers. |
| 102 | `InvalidNumber` | Malformed decimal text in checked LONG conversions/input. |
| 103 | `NumberOutOfRange` | Well-formed decimal text outside the requested LONG integer range. |
| 104 | `InputTruncated` | Buffered LONG input record has no terminating EOL. |
| 105 | `InvalidVariantTag` | Zero or out-of-domain active variant tag. |
| 106 | `InvalidVariantOverlap` | Forbidden partial overlap in a checked variant-containing assignment. |

101–106 are actionc extensions, not historical cartridge definitions. The
preserved compiler error table allocates 0–28 and 61, and BREAK/CIO failures
start at 128. The library uses 100 for invalid Sound arguments; 101–106 are
not assigned in these preserved sources. Existing compiler/library/OS errors
are not renumbered or translated into these extension codes. This does not
reserve numbers against arbitrary user-defined handlers or third-party libraries.

Checked conversion syntax takes precedence over range: `4294967296x` reports
102, while `4294967296` reports 103. A minus sign is outside ValLC's accepted
grammar, so `-1` and `-0` report 102 there. Truncated input reports 104 before
parsing its prefix. Ordinary wrapping arithmetic does not acquire overflow
checks. Historical narrow and REAL conversion routines are unchanged.

Modern variant-value validation uses the same mechanism for `InvalidVariantTag`:
tag zero or an out-of-domain tag faults before the value or a matching arm is
exposed, including ELSE. Active inline nested variants are checked; pointers
and inactive alternatives are not traversed. Error 105 describes actionc ADT
validation, not historical cartridge behavior.

Checked variant-containing assignments use InvalidVariantOverlap/Error(106) when
source and destination partially overlap. Identical ranges are allowed, as are
disjoint ranges; uncertain pointer ranges are checked before copying. Source
address-expression effects precede the check, but a failing transfer writes no
destination bytes. This is not general pointer/lifetime validation; see the
[variant storage contract](VARIANT_STORAGE_CONTRACT.md).

The modern `SYS.ValLC`/`SYS.ValLI` and corresponding input routines use codes
102–104. They supply A/Y=code and X=0, then use the same defensive non-return
guard if the handler returns. See [32-bit SYS I/O](LONG_INTEGER_IO.md).

This code allocation does not change when checks are emitted. Moving overlap
guards to debug/checked builds is a separate agreed follow-up; they currently
remain enabled for uncertain checked transfers. It does not implicitly change
division-by-zero, conversion or variant-tag checking policy.

## Verified legacy contract

The preserved archive
`roms/source/action-3.6-source-0b8bcedb.tar.gz` contains these files under
`action-3.6-source-0b8bcedb/JAC/src/`:

| Source | Evidence |
| --- | --- |
| `main/MAIN.BNK.asm` | Public Error has three BYTE argument slots; Run installs the default SPLErr dispatch. |
| `lib/SPL.ERR.asm` | SPLErr invokes SysErr, then enters the monitor. |
| `main/MAIN.IO.asm` | `SysErr(,,errnum)` uses `TYA`, converts the number, and prints `Error: ` plus that number. The code is in Y, not A. |
| `lib/LIB.MSC.asm` | Invalid Sound voice uses `LDY #100; JSR Error`. |
| `ampl/AMPL.MTH.asm` | Original integer division has no explicit divisor-zero fault. |
| `compiler/COMPILER-DEF.asm` | Compiler errors 0–28 and 61; BREAK is 128. |
| `ACTION.DEF.asm`, `lib/LIB.IO.asm` | CIO error status has bit 7 set; existing OS codes are forwarded to Error. |

The standalone source is preserved separately:
[SYSLIB.ACT](../corpora/action-runtime/extracted/SYSLIB.ACT) declares
`PROC Error(BYTE err)[$6C$A$0$1113$8301]`. Its executable entry is
`JMP ($000A)`, i.e. DOSVEC; [SYS.DOC](../corpora/action-runtime/extracted/SYS.DOC)
explicitly describes that behavior. No message formatting is performed there.
Both standalone linking paths omit the four bytes following the jump. The
resident runtime adapter declares the raw A/X/Y entry so the DOS handler
receives all three register arguments directly.

### Explicit BREAK checks

In a modern Atari module with `USE SYS`, call `SYS.CheckBreak()` at a safe
point. Each call tests BRKKEY (`$11`). Any nonzero value returns unchanged.
On zero the routine increments BRKKEY to 1 and enters `SYS.Break()`.
A returning handler resumes after the check. Calling `SYS.Break()`
directly always dispatches and leaves BRKKEY alone.

Only the legacy profile still checks for BREAK during ordinary SArgs
parameter capture. A custom capture routine can implement its own policy.
CIO status `$80` still invokes the existing status handler in both profiles.
See the [migration guidance](CODEGEN_PROFILES.md#break-on-atari).

### Error handlers and zero-page homes

The cartridge entry at `$04CB` is a writable three-byte jump. The standalone
entry reads DOSVEC at `$000A–$000B`. Neither dispatcher uses upper zero page.
`Break` records the stack pointer at `$04C1`, sets A and Y to `$80`, and
transfers to the same handler. For CIO status `$80`, the status wrapper also
writes 1 to BRKKEY at `$11`. The standalone wrapper reaches `Break1` through
a relocated jump, so the linker retains this path at any origin.

Atari MIR6502 builds assume the launch handler exits. MIR6502 checks whether
reachable operations can replace the vector before discarding the continuation
of a direct `Error` or `Break` or using this fact across reviewed CIO calls.
The stock cartridge reporter uses floating-point workspace before entering
the monitor. Those writes have no path back to the caller. When a custom
loader supplies a returning handler, build with
`--initial-error-handler-may-return` or use
`with_initial_error_handler_exits(false)` in the compiler API.

A program that uses the stock exiting handler throughout its run can declare
`;@actionc error-vector default` in the comment header of its root source.
This supplies the whole-program guarantee across calls, machine code, and
indirect accesses. A resolved direct MIR store to the vector or its operand
selects installation analysis instead. A library or textual include cannot
set the root's guarantee. The returning-handler build option also overrides
this declaration.
[KALSCOPE example](../samples/toolkit/modern/KALSCOPE.DEM#L8) ·
[Logo example](../samples/logo.act#L26)

MIR6502 also recognizes a complete installation of `@routine` at program
entry. On cartridge that includes establishing the JMP opcode at `$04CB`
and writing the address at `$04CC`. On standalone it takes a word store to
DOSVEC. For a stable target with bounded reads and writes, the allocator
reserves the handler's ZP inputs and checks its writes against each live
caller value. A later unknown vector write, an indirect call or an unbounded
handler keeps the footprint unknown. Atari CIO preserves application ZP on
return. For character transfers, `Close`, reviewed output and integer input,
the allocator combines wrapper writes with the returning handler’s footprint.
The CARD output wrappers also write the selected formatter’s workspace. Their
installation proof requires that workspace to lie below the loaded image.
For counted-string output, a string literal or a fixed buffer outside the
cartridge bank controls allows the installation proof to continue.
Integer input resumes at the decimal parser after a returning handler. The
wrapper reloads the record pointer at `$0550` and parses the buffer as it then
stands.
[Implementation](../src/mir6502/runtime_contracts/error.rs) ·
[Emitted-program tests](../tools/vm-runtime-tests/tests/action_error.rs)

MIR6502 can [preserve the launch guarantee](MIR6502_ERROR_VECTOR_PRESERVATION_DESIGN.md)
across an exact byte write to COLOR (`$02FD`), checked argument capture,
and reviewed `Graphics`, `SetColor`, `Rand` and `Plot` calls. For example,
the [Toolkit CIRCLE demos](archive/implementation-plans/mir6502/MIR6502_ERROR_VECTOR_PRESERVATION_IMPLEMENTATION_PLAN.md#qualification)
need no root declaration to keep their parameters in zero page. An unknown
pointer write can still change either dispatch vector and invalidate the
guarantee.

There is **no historical divide-by-zero-specific code to reproduce**. actionc
now uses **101**, replacing its earlier generic-100 fallback.
It must not forward the internal fault enum's value 1: cartridge code 1 means
a missing string quote.

## Delivery and linking

All compiler-owned division/remainder helpers (signed, unsigned, narrow, wide,
and shared-divmod) prepare
A=101, X=0, Y=101 before calling Error. Supplying both A and Y supports
A-based custom handlers while satisfying the actual cartridge reporter.
Classic and MIR6502 variant faults use the same convention with 105 or 106.
MIR's generic `Fault(RuntimeFault)` helper carries the reason to the Atari
adapter; all fault helpers have no arguments/results and opaque handler effects.

- Cartridge builds call the existing `$04CB` entry. The default handler prints
  `Error: <code>` and enters the Action! monitor; existing dispatch behavior stays
  intact.
- Standalone builds link the SYSLIB Error jump and therefore transfer
  control through DOSVEC. They do **not** call an uninitialized `$04CB` entry,
  allocate a GR.0 screen, or promise that DOS will print the code.
  Error is recorded in the runtime-dependency map and existing standalone
  runtime-license warning, including for otherwise helper-only programs.
- If a handler returns, the helper clears decimal mode, restores A/Y=code,
  sets carry, and loops at `BCS self`. The failed operation never produces a
  normal result or executes subsequent source effects.
  LONG conversion wrappers preserve their dynamic code on the hardware stack
  across the handler, rather than depending on handler-preserved registers/RAM.
  `SYS.Panic` links those same dynamic-code wrappers; it does not import LONG
  conversion or I/O routines merely to report a panic.

This intentionally delegates screen policy to Error. Cartridge SysErr enables
the display/restores its background, but does not itself allocate a new
`Graphics(0)` screen. Reliable fatal output from an arbitrary custom graphics
state would require a separate, explicit runtime policy change.

The public `SYS.Error` API is unchanged. Its raw arguments are A/X/Y;
`Error(code,0,code)` supplies a deterministic code for both A-based handlers and
the cartridge. A one-argument call alone does not establish Y.

## Optimizer contract and tests

Potentially faulting arithmetic is an observation boundary: the handler can
inspect prior fixed or escaped storage. NIR preserves/synchronizes those writes;
MIR models arbitrary handler memory/OS effects rather than just successful
arithmetic scratch. A proven nonzero divisor needs no NIR fault barrier.

The proposed [runtime and library contracts](MIR6502_RUNTIME_HELPER_CONTRACT_DESIGN.md#program-stop-and-normal-return)
keep those full observation effects while allowing normal-return effects for
caller-home preservation. A program-stop path has no caller continuation, so
its handler clobbers need not block ZP residence across a successful operation.
This does not remove fault checks or weaken the preceding observable-store
requirements above.

TN's checked arena retains `ArenaStop`'s local sink. The range analysis excludes
opaque external calls from non-return certificates, even before a source loop.
Using `Panic` there requires structured non-return/effect facts; the runtime
API guarantee alone does not establish the allocator's bounds proof.

- `tools/vm-runtime-tests/tests/action_error.rs` boots the real ROM and passes
  distinct A/X/Y values, proving that the original formatter reports Y.
- `tools/vm-runtime-tests/tests/panic.rs` exercises dynamic byte codes, both
  runtimes and all three compile modes through LF/CRLF source files at two
  origins. A returning handler overwrites the input byte, clobbers registers,
  and sets decimal mode; Panic preserves the code and prevents continuation.
- `tools/vm-runtime-tests/tests/modern_arithmetic.rs` exercises both link modes
  and all three compile profiles, including the unmodified cartridge handler,
  a returning handler, prior-state observation, and no post-fault effects.
- `tests/modern_integer_arithmetic.rs` checks that optimization retains the
  prior fixed-local store even without an address-taking expression.
- Shared helper tests verify all ten signatures' Error relocation and defensive
  non-return guard, alongside existing nonzero arithmetic/scratch oracles.
  Wide-helper tests cover the four 32-bit division/remainder kernels as well.
- `tools/vm-runtime-tests/tests/long_integer_io.rs` checks codes 102–104 for both
  signednesses and runtimes, syntax/range precedence, preserved result storage,
  and a returning handler that clobbers A/X/Y and sets decimal mode.
- `tools/vm-runtime-tests/tests/variants.rs` checks invalid tags, active nested
  validation, partial-overlap rejection, prior-state observation and returning handlers on both Atari
  backends, both runtimes, and raw/optimized NIR paths. NIR represents a variant
  fault as an opaque terminal call with unknown memory effects; its verifier
  rejects results, arguments, fallthrough or weakened effects.
