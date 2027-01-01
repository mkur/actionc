# Implementing Option and Result for modern Action!

**All six slices are implemented for modern Atari MIR6502.** See the
[library design](OPTION_RESULT_LIBRARY_DESIGN.md), [tested examples](../../samples/option-result/README.md)
and [standalone results](OPTION_RESULT_LIBRARY_RESULTS.md). The compiler
now bundles [OPTIONS](../../embedded/modules/options.act) and
[RESULTS](../../embedded/modules/results.act). The sample paths in
slices 2–5 describe the development sequence before bundling.

The CIO example also exposed a counted string literal lost during
aggregate argument preparation. A separate fix keeps the static address
as a call argument. The [regression test](../../tools/vm-runtime-tests/tests/aggregate_calls.rs)
checks the length, first byte and last byte at the callee.

| Slice | Deliverable | Acceptance criterion |
| --- | --- | --- |
| 1 | Complete returns through an exhaustive `CASE` | Direct arm returns and a single final return agree for records and variants. |
| 2 | `OPTIONS` | All six operations handle absence and zero correctly. Only `SOME` invokes a callback. |
| 3 | `RESULTS` | All six operations pass their branch tests. A chain stops at the first error. |
| 4 | CIO and collection examples | The examples distinguish missing data, zero and read failures, including cleanup. |
| 5 | Reproducible cost comparison | Outputs agree. The report gives code, storage and cycle differences at both goals. |
| 6 | Bundled source modules | A copied compiler can build each module's client without a module search path. |

Commit each slice after its focused checks pass. Keep the public API from
the design. Use existing generic specialization, typed routine pointers,
variant validity rules and `?`. The library needs no language extension,
runtime entry, implicit import or optimizer knowledge of its names.

## 1. Fix aggregate returns through CASE

At `7ed3c4ab` the following program failed at both `-O2` and `-Os` with
`nir Pick:bb2: aggregate function cannot return without a complete value`.
The direct returns below and a single return of a local after `ESAC` now
both compile. The reproducer needs neither generics nor callbacks.

```action
TYPE Point=[BYTE x CARD y]
TYPE MaybePoint=VARIANT [NONE SOME [Point value]]
Point FUNC Pick(MaybePoint item Point fallback)
  CASE item OF
    WHEN MaybePoint.SOME(p) THEN RETURN(p)
    WHEN MaybePoint.NONE THEN RETURN(fallback)
  ESAC
PROC Main()
  Point a,b
  a.x=1 a.y=258 b.x=3 b.y=516
  LET v=Pick(MaybePoint.SOME(a),b)
  PrintCE(v.y)
RETURN
```

1. Retain the direct and single-return forms as a regression pair. Inspect
   the raw control flow from [SemIR variant dispatch](../../src/semantic/ir/aggregate.rs)
   through [NIR case lowering](../../src/nir/lowerer/case.rs).
   `case_dispatch` currently opens a continuation after dispatch. Check
   its incoming edges when both user arms return and the invalid-tag
   path faults. Avoid opening a continuation when no path can reach it.
2. Preserve genuine fallthrough from a continuing arm or an unmatched
   selector. Cover guards and the shared [value-producing CASE path](../../src/nir/lowerer/selection.rs),
   where successful arms must still deliver values to the join. Keep
   source exhaustiveness in SemIR. Preserve the [verifier's complete
   return requirement](../../src/nir/verifier.rs) before optimization.
3. Check both fields for both choices in the VM. Include an arm returning
   a constructed variant, a scalar control, a real missing return that
   must still fail, and an invalid tag that must still raise `Error(105)`.
   Add a small [NIR fixture](../../tests/nir_fixture_support/mod.rs)
   showing the corrected raw and optimized control flow. Explain any
   existing snapshot changes as part of the bug fix.

## 2. Implement OPTIONS

Create `samples/option-result/options.act` and a small executable
`main.act` using `USE OPTIONS AS O`. Register the executable and its
dependency in the [sample catalog](../../tests/sample_build_matrix.rs)
in this commit. Follow the MIR6502-only entry for the generic stack game.

* Export `Option<T>` with `NONE` and `SOME [T value]`. Implement `Map`,
  `AndThen`, `Filter`, `UnwrapOr`, `IsSome` and `IsNone`. Use qualified
  patterns and exercise direct aggregate returns from slice 1.
* Add compiler and VM targets named `option_result`. Compile the actual
  module sources. Use explicit and inferred calls, byte-to-word mapping,
  a record fallback, and a callback returning an option. Show that
  `Map` can produce `SOME(NONE)` where `AndThen` produces `NONE`.
* Count callback invocations on both alternatives. Use predicate results
  `0` and `255` to test rejection and acceptance. Check that the fallback expression
  runs once even on success. A corrupt tag must fault before a callback.
  Reject mismatched callback signatures and an attempted `?` on `Option`.

## 3. Implement RESULTS

Add `samples/option-result/results.act` and exercise it from the same
executable. Register the dependency. Compile each module alone as well
as together under the aliases `O` and `R`.

* Export `Result<T,E>` with `OK [T value]` and `ERROR [E error]`.
  Implement `Map` and `AndThen` using checked forwarding. Use `CASE` for
  `MapError`, `UnwrapOr`, `IsOk` and `IsError`. Qualify `ERROR` to avoid
  the built-in `Error` routine. Use `reason` for a bound error since
  `e` and the type parameter `E` share a case-insensitive name.
* Exercise success, failure before a callback and failure inside it.
  Check the exact payload, skipped effects, eager fallback and a converter
  that runs once only on failure. Test a record success and a variant
  error. Verify that a matching `ON` takes precedence over forwarding.
* Reject forwarding between distinct equal-layout error types. Accept
  explicit conversion through `MapError`. For both modules test identity
  mapping and equivalent groupings of three pure `AndThen` operations.
  Check effects separately so eager argument evaluation stays visible.

## 4. Exercise both modules in real callers

Extend the sample with the design's `ReadDigit` and a small fixed-capacity
collection. Keep the [existing stack sample](../../samples/generic-routines/stacks.act)
unchanged. Have the new collection return `O.Option<T>` from `Pop`.
Check empty pop, a stored zero and a nonzero digit. Two import aliases of
`OPTIONS` must agree on type identity. A `STACKS.Option<T>` must still
require explicit conversion.

Run the reader against a controlled [CIO](../../embedded/modules/atari/cio.act)
channel. Assert the complete active result for each input.

| Input | Expected result |
| --- | --- |
| Character `0` | `OK(SOME(0))` |
| Character `A` | `OK(NONE)` |
| End of file | `ERROR(CIO.ReadError.END_OF_FILE)` |
| Injected device failure | `ERROR(CIO.ReadError.ERROR(status))` with the original status |

Verify that a failed read skips conversion. The channel owner saves
the result and closes the channel once after a successful open. Test a
read failure followed by a close failure, preserving the read error,
and report a close failure after a successful read. Reuse the
[CIO VM harness](../../tools/vm-runtime-tests/tests/cio.rs) and
[Koala cleanup cases](../../tools/vm-runtime-tests/tests/support/typed_koala.rs).

## 5. Measure abstraction cost

Keep paired drivers in `fixtures/runtime/option-result/`. Pass
`--module-path samples/option-result` until slice 6. Use the same
compiler revision, origin, runtime inputs, observable output and VM stop
point for each pair. Load inputs at execution time so the compiler cannot
fold away the paths being compared. Check outputs and callback counts
before timing. Keep test counters out of timed builds on both sides.

| Workload | Compare | Paths |
| --- | --- | --- |
| Filter and score a digit | Explicit `CASE` against `O.Filter` and `O.Map` | Absent, rejected, accepted zero and nonzero |
| Two fallible calls | Nested `CASE`, sequential `?` and `R.AndThen` | Success, first failure, second failure |
| Translate an error | Explicit `CASE` against `R.MapError` | Success and conversion |
| Reuse one operation | One callback, two callbacks of one signature, then a different payload width | Count specializations before optimization and measure linked growth |

Record absolute values and deltas for XEX bytes, routine bytes, private
storage and VM cycles per path at `-O2` and `-Os`. Follow the
[generic routine measurements](GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_RESULTS.md)
and state what each count includes. Inspect listings for residual indirect
calls, aggregate copies and repeated checks. If callback cost dominates,
add a handwritten control using the same routine pointer to isolate it.

Write `docs/Action_2027/OPTION_RESULT_LIBRARY_RESULTS.md` with reproduction
commands and a recommendation for hot loops. Report measured differences
without assuming parity. Keep optimizer changes separate.

## 6. Bundle the tested modules

Move the two source files into `embedded/modules/options.act` and
`embedded/modules/results.act`. The [build script](../../build.rs)
discovers them and checks their declared names. Remove the sample copies,
their catalog entries and temporary module search paths. Keep the samples
and their imports unchanged.

* Extend [embedded module tests](../../tests/embedded_modules.rs) to build
  clients of each module and both together with a copied compiler in an
  empty project. Assert the embedded origins and verify that unused modules
  add no linked code. Preserve explicit imports and the MIR6502 support
  boundary.
* Test the existing [lookup order](../tutorials/MODULES.md#add-shared-module-directories)
  with same-named host files. Embedded sources take precedence over host
  lookup. Record the impact on projects already using these names in the
  results. Keep resolution rules unchanged.
* Rebuild the sample and paired drivers without `--module-path`. Confirm
  the measured behavior and investigate any cost changes before finalizing
  the report. Link the results from the design and update the status of
  the modules.

## Focused checks

Use the [repository checks](../../AGENTS.md). For slice 1, verify raw
and optimized NIR, run `cargo test nir_fixtures_match_snapshots` and
`cargo run --bin actionc-nir-sweep -- fixtures/nir`, and exercise the
affected aggregate, variant and selection cases. Keep the full
`cargo test` gate in CI under the standalone-only local scope.

Register new standalone cases with `#[atari_test::case]`. Run these
targets as they become relevant, filtering individual cases during
development. Run the catalog checks whenever sample roles change.

```sh
python3 tools/test-standalone.py --test option_result
python3 tools/test-standalone.py --vm --test option_result
cargo test --locked --test sample_build_matrix sample_catalog_
python3 tools/test-standalone.py --test embedded_modules --case option_result
```

Check LF and CRLF through the actual loader and fixture instrumentation.
Rebuild embedded inputs from an isolated CRLF checkout when testing
newline-sensitive handling. Preserve exact XEX and ATASCII expectations.
Run the full local standalone suite only on request.
