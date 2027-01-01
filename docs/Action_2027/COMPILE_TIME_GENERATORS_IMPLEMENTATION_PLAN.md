# Compile-time generators implementation plan

**Status — slices 0–7 implemented.** The modern profile supports generated
initializers and read-only arrays across targets. Initialized `AT` placement
uses Atari XEX records. The [Mode D demo](../../samples/demoscene/kefrens-mode-d.act)
loads a 294-byte display list and two 256-byte sine tables directly.
See the [measurements](../KEFRENS_MODE_D.md#timing-and-checks) and
[placement tests](../../tests/placed_arrays.rs).

The [design note](COMPILE_TIME_GENERATORS_DESIGN.md)
defines the language and the two examples. This plan separates generator
evaluation, read-only storage and Atari placement so each can be tested
on its own. Each slice should leave existing programs working.

## Delivery order

| Slice | Depends on | Demonstrable result |
| --- | --- | --- |
| 0. Baselines | Existing compiler | Literal arrays and address patches provide independent expected results. |
| 1. First generator | 0 | A writable array mixes literals, two calls and a symbolic address. |
| 2. Bounded control flow | 1 | `RepeatedRows` builds the complete Mode D list at a compiler-chosen address. |
| 3. Integer sine and cosine | 2 | `SineWave` reproduces the manual and Plasma tables. |
| 4. Read-only arrays | 0 | Both literal and generated tables support `CONST`. |
| 5. Atari load segments | 0 | The writer and artifact tools handle disjoint images with relocations. |
| 6. Initialized placement | 4, 5 | Literal arrays support `AT`. Combine with 2 for the placed display list. |
| 7. Kefrens Mode D | 2, 3, 4, 6 | Remove the two startup builders in separate changes and qualify the demo. |

Compatibility mode and existing identifier uses are preserved. Modern
mode enables all four features without an additional CLI switch.

## 0. Establish the comparisons

- Use paired source fixtures in [the integration tests](../../tests/compile_time_generators.rs).
  Start with literal inputs that compile today. Record logical elements,
  address targets and loaded bytes separately. Read arrays through a
  runtime index and write back to a mutable one.
- Include byte and word arrays, an ordinary short list with its existing
  padding behavior, a fixed-address view and a self-referencing list larger
  than 256 bytes. Check that the selectors name the first element even
  when the array has a descriptor.
- Preserve [listing 9–4](../../manual/chapters/09-arrays.md#plotting-an-enemy-flight-path)
  and [Plasma](../../samples/demoscene/plasma.act) as literal references.
  Record existing single-payload XEX bytes with and without the wait-for-key
  launcher. Keep pre-existing test failures separate from regressions.

## 1. Expand a straight-line generator end to end

**First test.** Define a `BYTE GENERATOR Pair` that yields its argument
and its successor. For a seven-byte array named `table`, compare
`[1 Pair(10) Pair(20) <table >table]` with `[1 10 11 20 21 <table >table]`.
Patch offsets 5 and 6 with the low and high bytes of the address of element zero.
Insert a call that immediately returns and expect identical output.
A zero-output call still needs binding and validation.

1. In `src/ast.rs` and `src/parser.rs`, retain declarations, parameter
   types, `YIELD(expr)` and initializer invocations with source spans.
   Extend `initializer_list_expr` to consume balanced arguments while
   preserving whitespace and comma separators. Recognize `GENERATOR` and
   `YIELD` contextually. Test a following module declaration, qualified
   calls, casts, nested parentheses and malformed lists.
2. In `src/semantic.rs`, bind the generator under routine visibility rules
   and introduce the destination array before resolving its selectors.
   Require explicitly sized, one-dimensional module arrays, bracketed
   calls and matching `BYTE`, `CHAR`, `CARD` or `INT` element types.
   Diagnose wrong arity, nonconstant arguments, ordinary calls, indexing,
   calls in value position, misplaced yields and value-bearing returns.
3. Give SemIR a small typed evaluator, for example in
   `src/semantic/ir/generators.rs`. Bind every body before execution.
   Use symbol identities, existing integer conversions and fresh parameter
   and local slots per call. Evaluate and convert each argument once.
   Convert each yield once, append it and continue. A bare return ends
   the invocation.
4. Run expansion during fallible semantic analysis for both single-source
   and loaded-module paths. Store the resolved sequence and producing
   spans by declaration identity in the semantic model. The current
   `lower_program` and `lower_compilation` return a `SemProgram` directly.
   They should consume a checked result without re-executing the body.
5. Change `validate_initializer_elements` for these lists. Its current
   `elements.len()` check counts syntax items. Check the declared byte
   extent with checked arithmetic before allocating. Append ordinary
   elements, symbolic references and yields through one bounded operation.
   Reject the first excess element and check for a short result only at
   the closing bracket. Discard partial output on any failure. Preserve
   existing rules for ordinary lists, records and multidimensional arrays.
6. Pass the expanded elements through the existing static initializer
   layout in `src/semantic/ir.rs`. Compute offsets after expansion. Use the
   same result in `src/codegen/semir.rs` and `src/nir/lowerer.rs`. Keep
   logical integer and address fragments in `NirDataImage` until target
   projection. Preserve [relocation ownership](../RELOCATABLE_STATIC_INITIALIZER_IMPLEMENTATION_PLAN.md#boundary-ownership).

**Exit check.** Generated and literal arrays agree in verified NIR and
loaded memory, including opposite target byte orders for words. Inspect
linked output under `EntryReachable` and `RetainAll`. A generator declared
after the last `PROC` must leave the entry point unchanged. Check for the
absence of a runtime routine, frame, helper, call or executable NIR
representation. Diagnose unsupported constructs throughout.

## 2. Add bounded control flow and build the display list

- Implement scalar assignments and compound updates, comparisons, casts,
  `IF`, `FOR`, `WHILE`, `DO ... UNTIL`, innermost `EXIT` and early
  `RETURN`. Follow the [loop rules](../SEMANTIC_INVARIANTS.md#control-flow-scope).
  Assign the start before capturing the inclusive limit once. Require a
  constant nonzero step. Test both directions, empty ranges, a changed
  limit variable and termination at signed and unsigned boundaries.
- Reject unsupported effects even on unselected paths. Cover mutable
  globals, array reads, volatile memory, pointers, addresses, assembly,
  runtime calls, recursion and nested generator calls. Evaluate only the
  chosen path. Check uninitialized reads and arithmetic faults there,
  preserving existing constant-expression diagnostics.
- **Current work limit.** Allow 1,000,000 units per complete
  initializer. Charge one per executed statement, expression visit,
  loop test and backedge, including empty loops. Count before optimization
  and share the budget across calls. Use a smaller test limit to exercise
  exact exhaustion, one step over, repeated calls and a loop without yields.
  Measure both examples before settling the public limit.
- Report the failing span, invocation site, array and next zero-based
  index for evaluation errors. Test short and long destinations, a final
  literal supplying a missing element and overflow on a selector.

**Exit check.** Compile the [display list](COMPILE_TIME_GENERATORS_DESIGN.md#a-display-list-with-a-self-reference)
first as a mutable, unplaced array. Check three `70` bytes, 96 copies of
`4D 00 54`, then `41` and selectors at offsets 292 and 293 targeting the
array backing. Relocate the program and check the final jump again.

## 3. Add deterministic integer trigonometry

Implement [`SIN256` and `COS256`](COMPILE_TIME_GENERATORS_DESIGN.md#integer-trigonometry)
as pure compile-time operations with two `BYTE` inputs and an `INT` result.
Share the typed arithmetic path. Diagnose runtime uses that would need a
target implementation.

- Start with 65 quarter-wave magnitudes scaled by `2^24`. Reflect phase,
  multiply by amplitude in a wide integer, add `2^23`, shift right by 24
  and apply the sign. Cosine adds 64 to the phase with byte wrap.
- Run `python3 tools/generate_trig256.py --check` to verify the checked-in
  table and compare the Rust evaluator against independently rounded
  high-precision values for all 65,536 input pairs per operation. Run
  the same command without `--check` to regenerate the table. The
  mathematical rounding rule remains the acceptance criterion.
- Run [`SineWave`](COMPILE_TIME_GENERATORS_DESIGN.md#a-sine-table-with-a-natural-period)
  with strides 0, 8, 4 and 13 for lengths 1, 32, 64 and 256. Compare the
  two smaller nontrivial tables byte for byte with the literal references.
  Check two consecutive calls, phase wrap, amplitude 255 and explicit
  narrowing. Verify that no target REAL package or startup code appears.

## 4. Make array storage read-only when requested

Disambiguate `CONST scalar ARRAY` from scalar constants in the declaration
parser. Require an explicit size and use the exact count check from slice 1
even for literal-only lists. If this slice lands first, extract the shared
count check here. Keep scalar constants storage-free. Propagate separate
facts for element writes and descriptor rebinding through semantic places,
argument checks and `SemDeclarationStorage::Array`.

**Exit check.** Accept indexing, static address selectors and numeric
hardware addresses. Reject direct and compound element writes, loop-target
writes, rebinding, implicit writable pointer conversion and mutable array
arguments. Pair each with a legal mutable case. Check that aliases, calls,
machine code and DMA still constrain load optimization. Document the
[semantic invariants](../SEMANTIC_INVARIANTS.md) with the change.

## 5. Support disjoint Atari load ranges

Exercise this change with synthetic output before enabling source placement.

- Extend `CodegenOutput` and relocation records in `src/codegen.rs`.
  Keep the primary payload and its offsets stable. Give additional ranges
  explicit identities, origins and bytes. Identify both the patch location
  and target for relocations between movable and fixed ranges.
- Update `format_load_file` and `load_file_len` in `src/codegen/output.rs`
  together with MIR6502 size costing. Emit one XEX marker, the primary
  segment, additional ranges in deterministic address order and the final
  `RUNAD` segment. Include each header in the measured file size.
- Audit launcher insertion, `src/compiler/artifacts.rs`, CLI output, maps,
  listings, MADS and VM loaders. Reconstruct memory from actual load
  records. Preserve gaps and diagnose output formats that would drop data.

**Exit check.** Round-trip disjoint segments, test every fixed/movable
source and target combination at two program origins, and compare the
entry and launcher addresses. Ordinary XEX output remains byte-identical.

## 6. Place initialized arrays with AT

1. Parse contextual `AT` on initialized arrays. Resolve the constant address
   of element zero. Check the full range using the target element width.
   Reuse exact counting for literal and generated lists.
   Keep `=address` as a view that contributes no image. Reject unsupported
   targets and formats through both library and CLI entry points.
2. Carry ownership through SemIR and [NIR static data](../NIR_TARGET_SHAPE.md#static-data).
   Update `src/nir/ir.rs`, lowering and the verifier together. Reject
   missing owned images, image-bearing views, inconsistent extents,
   out-of-bounds fragments and invalid targets. Keep descriptors separate.
   Update the boundary document and add malformed-NIR tests in this slice.
3. Retain owners in `src/linker.rs`, `src/linker/reselect.rs` and
   `src/nir/storage_optimizer.rs` even if only the numeric address escapes.
   Have classic and MIR6502 emission consume the resolved storage facts.
4. Validate final byte ranges after code, runtime, trampolines, launcher
   and loader reservations are known. Check adjacent ranges, wrapping,
   overlap with another owner, code and `RUNAD`. Allow an aliasing view.

**Exit check.** Verify both mutable and read-only images. At `$5000` the
294-byte list ends at `$5125` with `41 00 50`. At `$6000` it ends with
`41 00 60`. Moving code alone leaves all list bytes fixed. Check maps,
listings and loaded memory with only `OS.SDLST=LIST_BASE` retaining the
hardware use. No startup fill or duplicate backing is permitted.

## 7. Migrate the pure Action! Mode D demo

The baseline is `feature/kefrens-bars` at `95d277a6`, including the
[indexed byte operations](../MIR6502_STATIC_BYTE_ARRAY_UPDATES_DESIGN.md)
from `0869c066`. Keep the mirrored GTIA demo and its tests intact.

1. **Display list only.** Replace the view and `BuildList` in
   `samples/demoscene/kefrens-mode-d.act` with the placed read-only list.
   Keep the original motion and pixel reference. Assert the one-KiB ANTIC
   boundary in the demo test. Extend the range checks in
   `tests/sample_build_matrix.rs` to allow exactly the expected data
   segment within the current `$5000–$5FFF` exclusion. Continue rejecting
   code and stray payloads throughout that region.
2. **Sine motion.** Add the two 256-byte tables at `$5500` and `$5700`
   to the expected ranges. Remove `BuildWave`, `BuildWaves`, the scratch
   array and the two zero-page window pointers. In `PrepareFrame`, increment
   two wrapping byte indices from `fastPhase` and `frame`. Keep phase
   advances 59 and 1, the 96 positions, `BuildStrokes` and `Raster`.
   Update the Mode D pixel reference independently of the compiler.

For frame `t` and row `i`, expect `68 + S(13*i-t,22) + S(3*(i+t),46)`,
where `S` uses directly rounded sine with phase modulo 256. Check the
0–136 range and a maximum step of 11 across all 24,320 within-frame
transitions. This preserves two pixels of overlap for a 13-pixel stroke.

Run both Atari runtimes at `-O2` and `-O3` for 256 frames each. Check
192 scanlines per frame, packed pixels, palette, WSYNC values, four
ordered writes per repeat, none during fetch and display restoration.
Count page-crossing penalties. Keep the 5,200-cycle setup and 85/45-cycle
repeat/fetch limits. Measure XEX size and cycle maxima after each change.
Check PAL and NTSC before publishing visual or timing claims in
`docs/KEFRENS_MODE_D.md`.

## Validation and release

Run affected tests per slice. The first command covers existing regressions.
The remaining commands cover generator semantics, emitted data and VM execution.

```sh
cargo test --locked --test const_expressions --test fixed_array_backing --test labeled_data --test nir_absolute_arrays
cargo test --locked --lib generator
cargo test --locked --test compile_time_generators --test placed_arrays
python3 tools/generate_trig256.py --check
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test compile_time_generators
python3 tools/native65816-runtime-tests/qualify.py --test compile_time_generators
cargo test --locked --manifest-path tools/vm68k-runtime-tests/Cargo.toml --test compile_time_generators
```

Exercise modern classic and MIR6502 with ActionCart and Standalone.
Check unplaced byte and word tables on both 65816 targets and 68k through
NIR and MIR. Execute the native 65816 and 68k images in their VM harnesses.
Test LF and CRLF through the parser and any fixture extraction. Normalize
host text only, preserving binary and ATASCII bytes.

For semantic lowering, NIR, verifier, printer or shared contract changes,
add lowered and optimized snapshots where applicable, explain fixture
changes and run the required repository checks.

```sh
cargo test nir_fixtures_match_snapshots
cargo run --bin actionc-nir-sweep -- fixtures/nir
cargo test
```

For placement, run `cargo test --locked --test mads_listing` and qualify
the affected emission and runtime suites. Once the demo is integrated, run
the sample matrix and VM tests. With MADS on `PATH` or its path in
`ACTIONC_MADS`, include the reassembly and relocation check.

```sh
cargo test --locked --test mads_machine_data -- --include-ignored
cargo test --locked --test sample_build_matrix
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test kefrens
```

Publish the supported syntax, evaluation limit, diagnostics and target
matrix in the manual once verified. Keep [future consumers](COMPILE_TIME_GENERATORS_DESIGN.md#future-consumers),
inferred sizes, symbolic generator arguments, general compile-time functions
and ROM placement outside this implementation.
