# MIR68K P0 · Modern Action! correctness and qualification

**Implemented · 1 January 2027 · Working tree based on `6b90b03f`**

All ten unchanged Action! samples pass in r68k with raw and optimized NIR.
The two compiler fixes are shared by native targets. The native ABI,
default promotion policy, bare image format and Amiga HUNK format are
unchanged. Typed error propagation, REAL, assembly, new OS services and
code quality work remain separate milestones.

## Baseline diagnosis

Nine programs already passed in both modes. In
[variant-tree.act](../samples/variant-tree.act), loop promotion failed
verification before MIR68K could diagnose an independent return-width
problem. Holding machine options fixed isolated each cause.

| Input and configuration | Baseline observation | What it isolates |
|---|---|---|
| Original tree, default options | NIR reports undefined copy-source temps in `Insert` and `Traverse` | Native loop promotion |
| Original tree, `--no-opt` | MIR68K rejects the return width in `Allocate` | A 16-bit `CARD` reaches a four-byte pointer return |
| Temporary control using `NULL` in place of the declared `NIL`, default options | Same undefined temps | The promotion problem survives the pointer correction |
| Same control, raw NIR or optimized with `Conservative` promotion | Correct sorted output | A working reference for the traversal |

The CLI comparison used `--target motorola-68000 --runtime amiga` with
and without `--no-opt`. [Native compile options](../src/compiler/native.rs)
select the promotion policy independently. `--no-codegen-opt` changes
machine selection and leaves NIR promotion enabled.

## 1. Preserve aggregate copy operands during promotion

[Promotion](../src/nir/promotion.rs) removed pointer and index loads
without replacing their uses inside `CopyBytes`. It now shares the
[value optimizer's exhaustive rewrite](../src/nir/optimizer.rs). This
visits both copy places recursively, including dereferences, field bases,
indexed bases and indices. Capture order, overlap behavior, widths,
volatility, effects and promotion eligibility stay unchanged.

The [reduced fixture](../fixtures/native/promotion_copies.act) covers a
loop-carried cursor in `CASE cursor^` and an indexed field destination.
[Pass tests](../tests/nir_native_promotion.rs) check the promoted definition
and deliberately corrupt a destination index to confirm verifier rejection.
[VM tests](../tools/vm68k-runtime-tests/tests/native_promotion.rs) compare
raw NIR, conservative promotion and `NativeLoops` on empty, one-node and
two-node lists. Totals are 0, 3 and 7 respectively. The indexed stores
leave neighboring bytes intact.

## 2. Normalize accepted data-pointer returns before MIR

[Assignment compatibility](../src/semantic/types.rs) admits a `CARD` raw
address as a data-pointer result. [SemIR](../src/semantic/ir.rs) now makes
that conversion explicit on native targets. Literals become typed null or
address constants in NIR. Computed values widen unsigned through the target's
`ADDRESS` type before conversion to the declared pointer type. This evaluates
the operand once and gives the identifier `NIL` no special meaning.

[Native type tests](../tests/native_type_surface.rs) cover Atari, both
65816 layouts and 68K. Source checks still reject `INT`, `LONGCARD`,
incompatible pointees and callbacks as implicit data-pointer results.
The [NIR verifier](../src/nir/verifier.rs) rejects
a missing pointer result, an unconverted integer, a wrong-width pointer
or a callable address, including equal-width mismatches. The
[MIR68K ABI check](../src/mir68k/verify.rs) remains in place. See
[semantic invariants](SEMANTIC_INVARIANTS.md) and
[NIR target shape](NIR_TARGET_SHAPE.md) for the contracts.

[Call tests](../tools/vm68k-runtime-tests/tests/calls_memory.rs) cover
direct and typed indirect calls. They check contextual `NULL`, a named
`CARD` zero, `$8001` returning as `$00008001`, runtime values through
`$FFFF`, and an actual storage address above `$FFFF`.

## 3. Permanent aggregate execution tests

The [aggregate suite](../tools/vm68k-runtime-tests/tests/aggregate_values.rs)
extends the [checkpoint probes](MIR68K_CHECKPOINT.md#aggregate-execution-audit).
Each bare program compiles once per NIR mode. Each input runs on a fresh
machine. All five cases passed in both modes.

| Case | Required observations |
|---|---|
| Record by value through direct and typed indirect calls | Mutating the parameter leaves the source intact. Check returned fields, embedded arrays and shared pointer targets. |
| Union snapshot | Changing the original preserves the saved bytes. Check the overlapping word and byte views in big-endian order. |
| Nested variants and guarded matches | Exercise empty and populated alternatives, a rejecting guard with a side effect, single selector evaluation and stable bindings. |
| Invalid active tag and inactive storage | An invalid active tag faults before publication. Earlier effects remain and later writes never execute. Inactive bytes do not trigger a fault. |
| Recursive calls with aggregate results | Each invocation retains its own live values. Check results, stack balance and preserved registers on normal return. |

The checks follow the [variant storage contract](VARIANT_STORAGE_CONTRACT.md)
and [execution contract](MIR68K_EXECUTION_CONTRACT.md). An invalid active
tag yields `RuntimeFault::InvalidVariantTag`. A second run executes zero
instructions and reports the same fault.

## 4. Ten-sample qualification

The [sample suite](../tools/vm68k-runtime-tests/tests/modern_samples.rs)
passed every row with raw and optimized NIR and default machine options.
Nine programs ran through the independent HUNK loader and Amiga OS shim
with exact LF output, status 0 and matching library open and close counts.
The bare VM checked the nonprinting lexical-block case by symbol.

| Source under [samples](../samples) | Verified results in both modes |
|---|---|
| `algebraic-types.act` | 65, 0, 9, 10, 7, 5 |
| `generic-types.act` | 7, 1000, 12 |
| `enum-case.act` | 0, 1, 2, 3, 0 |
| `let-bindings.act` | 1, 3, 2, 3, 4 |
| `lexical-blocks.act` | Outer, record, nested, branch and escaped results of 1, 52, 3, 5, 4 |
| `if-case-expressions.act` | 17, 3, 42, 0, 1 |
| `union-views.act` | 30772, 52, 165, 0 on big-endian 68K |
| `fixed-point/q8_8.act` | Exact [Q8.8 output](../samples/fixed-point/README.md) |
| `long-integers/long-integers.act` | Exact [long integer output](../samples/long-integers/README.md) |
| `variant-tree.act` | 1, 2, 3, 5, 6, 7, 8, 9 with no overflow message |

At two different sets of HUNK section bases the tree rejected the ninth
insertion, retained `used=8`, `count=8` and `overflow=0`, and preserved
arena guard bytes 41 and 42. The numeric tests exercise both LF and CRLF
through README extraction and source compilation, comparing executable
bytes exactly. These results cover r68k and the shim. A real AmigaOS run
is outside this qualification.

## Validation

The new native fixture reproduces a promotion bug. Existing NIR snapshots
are unchanged. Both new VM targets are discovered by the existing
[CI workspace](../.github/workflows/ci.yml).

The local repository run had 5,392 passes, 84 ignored tests and zero
failures. All 54 NIR fixtures passed the sweep. The separate runtime
checks passed all 137 tests in the 68K workspace, four Atari recursive
variant tests and seven native 65816 tests.

### Focused checks

```sh
cargo test --test nir_native_promotion --test native_type_surface --test null_values
cargo test --locked --manifest-path tools/vm68k-runtime-tests/Cargo.toml --test native_promotion --test calls_memory --test faults
cargo test --locked --manifest-path tools/vm68k-runtime-tests/Cargo.toml --test aggregate_values --test modern_samples
```

### Shared target checks

```sh
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test recursive_variants
python3 tools/native65816-runtime-tests/qualify.py --test address_returns --test pointer_allocation
```

### Repository and 68K workspace checks

```sh
cargo test nir_fixtures_match_snapshots
cargo run --bin actionc-nir-sweep -- fixtures/nir
cargo test
cargo test --locked --manifest-path tools/vm68k-runtime-tests/Cargo.toml
```
