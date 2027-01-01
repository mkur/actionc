# MIR68K P1 · Typed error propagation

**Implemented · 1 January 2027 · Working tree based on `6b90b03f` with the [P0 changes](MIR68K_MODERN_LANGUAGE_QUALIFICATION_PLAN.md)**

Modern Action! on Motorola 68000 supports postfix `?` and routine-local
`ON` handlers on bare 68K and Amiga. Both use the [shared language rules](Action_2027/TYPED_ERROR_PROPAGATION_DESIGN.md)
and [checked expression contract](NIR_TARGET_SHAPE.md#checked-expression-boundaries).
The native calling convention, runtime fault adapters and image formats
are unchanged. Atari CIO bindings and MIR6502-specific result optimizations
remain platform-specific.

## 1. Public compiler and inspection paths

At baseline, two separate option checks disabled propagation. Both now
preserve the modern profile's capability for the 68000.

- [Bare compilation](../src/compiler/native.rs) and [Amiga compilation](../src/compiler/native/amiga.rs)
  use `prepare_file`. [SemanticOptions::with_target](../src/semantic.rs)
  retains the capability on Atari and 68000 while preserving explicit
  opt-outs and both 65816 exclusions.
- [Shared CLI inspection](../src/cli.rs) uses `Backend::Classic` as a
  placeholder for native targets. [compiler::semantic_options](../src/compiler/mod.rs)
  applies the Atari backend restriction only for the Atari target.

The [CLI tests](../tests/native_cli.rs) compile both runtimes and inspect
SemIR, raw NIR, optimized NIR and NIR statistics. They also load an aliased
module with an exported checked reader, select the target by source annotation
and check an invalid operator's file, line and column with LF and CRLF.
[Semantic tests](../tests/typed_error_propagation.rs) and
[compiler API tests](../tests/compiler_api.rs) cover opt-outs, unsupported
targets, classic and compatibility requests, and Atari backend overrides.

## 2. Forwarding and handler behavior

The [native fixture](../fixtures/native/typed_error_propagation.act)
adapts the [Atari two-read example](../fixtures/nir/typed_error_propagation.act)
using ordinary globals and a returning `Main`. The [68K execution suite](../tools/vm68k-runtime-tests/tests/typed_error_propagation.rs)
compares its output with an explicit `CASE` implementation and the independent
expectations below. Both forms run with raw and optimized NIR on the bare VM
and at two Amiga section layouts. Each input starts on a fresh machine.

`Next` returns `OK($88)` then `OK($55)`, or `FAILED($88)` at a selected
read. The same byte can represent a value or an error. `ReadWord` checks
both calls and forwards errors using the destination's reversed constructor
order. `Main` installs `ON BYTE(e)`, assigns `output=ReadWord()?`, checks
a status-only `Finish()?` and writes the progress marker. The VM seeds
output with `$BEEF`.

| Input | Reads | Output | Handled error | Progress |
|---|---:|---:|---:|---:|
| Success | 2 | `$8855` | 0 | `$A5` |
| First read fails | 1 | `$BEEF` | `$88` | 0 |
| Second read fails | 2 | `$BEEF` | `$88` | 0 |
| Finish fails | 2 | `$8855` | 7 | 0 |

The first failure stops the reads. Either read failure leaves the
destination untouched. A later failure preserves the completed store.
Only full success writes the progress marker. The VM also checks stack
balance and preserved registers on normal return.

## 3. Evaluation order, types and reentrancy

[Semantic analysis](../src/semantic/propagation.rs) resolves the concrete
result and handler. [SemIR](../src/semantic/ir/aggregate/propagation.rs)
captures the operand once and validates the selected payload. The continuing
path supplies the value. MIR68K consumes ordinary branches, copies, calls,
returns and faults.

The explicit comparison exposed a shared NIR bug. An exhaustive statement
whose arms all returned created an empty continuation. At the end of an
aggregate function this became a fallthrough without a result. The
[`IF` builder](../src/nir/lowerer.rs) and [`CASE` builder](../src/nir/lowerer/case.rs)
now create a continuation only when control can reach it. This also covers
checked functions ending in a nested `IF` inside a `CASE`. The verifier
still rejects aggregate returns without complete values.

| Focus | Regression and expected observation |
|---|---|
| Handler selection | An exact handler takes precedence. An unrelated handler permits forwarding. The tests cover aliases, generic instances, reversed tags and distinct nominal errors of equal width. |
| Diagnostics | Reject malformed result shapes, wrong statement/value forms, missing destinations, duplicate or non-returning handlers, checks inside handlers, writes to bindings and reads possibly uninitialized at a failure edge. |
| Effects | An indexed destination is evaluated first. A failure in either argument skips subsequent work, the call and the store. Volatile reads occur once on the selected path. |
| Control flow | Short-circuit and eager operators, a repeated loop condition and a failed pattern guard preserve evaluation order. A failing guard exits before later arms. |
| Native values | Recursive typed indirect calls preserve caller values, aggregate success and error snapshots, and pointers above `$FFFF`. |

## 4. Typed failures and terminal faults

The [independent HUNK loader and OS shim](../tools/vm68k-runtime-tests/tests/amiga_process.rs)
resolve symbols at each load layout. Normal and handled paths restore entry
state, return Shell status 0 and close the opened DOS library once.

A status result has `FAILED` first, carrying a two-alternative error variant,
and nullary `OK` second. Tests inject bytes using target layout offsets.
The program sets `before=7` before checking the value. The handler sets
`handled=99` and returns. Success sets `after=9`.

| Outer tag and payload | Before, handled, after | Bare outcome | Amiga status |
|---|---|---|---:|
| Invalid outer tag 0, payload 1 | 7, 0, 0 | InvalidVariantTag | 20 |
| FAILED, invalid active tag 0 or 255 | 7, 0, 0 | InvalidVariantTag | 20 |
| FAILED, valid active tag 1 | 7, 99, 0 | Completed | 0 |
| OK, inactive byte 255 | 7, 0, 9 | Completed | 0 |

An invalid active success payload also faults before publication. Division
by zero in a checked call bypasses the handler. A [bare fault](../tools/vm68k-runtime-tests/tests/faults.rs)
is terminal on retry. With a working console, the [Amiga adapter](../src/mir68k/amiga_program.rs)
writes exactly `Action! InvalidVariantTag\n` or `Action! DivisionByZero\n`,
restores entry state and closes DOS once. A handled failure emits no fault
message.

## Local qualification

The native fixture adds execution coverage for a newly enabled language
feature. The shared continuation change fixes incorrect lowering. Existing
NIR snapshots remain unchanged. All 54 fixtures passed the NIR sweep.
The repository test run had 5,395 passes, 84 ignored tests and zero failures.
The full 68K workspace passed 144 tests, including seven checked-result
tests and the P0 sample suite. The focused Atari and 65816 runtime runs
passed 44 and 12 tests respectively. Amiga qualification used r68k and the
OS shim. A real AmigaOS run is outside this qualification.

### Focused checks

```sh
cargo test --test typed_error_propagation --test native_cli
cargo test --test compiler_api typed_error_propagation
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test typed_error_propagation --test case_guards --test case_statements --test if_case_expressions --test variant_case_validation
python3 tools/native65816-runtime-tests/qualify.py --test control_flow --test compare_branch
cargo test --locked --manifest-path tools/vm68k-runtime-tests/Cargo.toml --test typed_error_propagation --test aggregate_values --test faults --test amiga_process
```

### Shared checks and complete 68K workspace

```sh
cargo test nir_fixtures_match_snapshots
cargo run --bin actionc-nir-sweep -- fixtures/nir
cargo test
cargo test --locked --manifest-path tools/vm68k-runtime-tests/Cargo.toml
```
