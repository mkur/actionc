# Propagate a common static address into a pointer parameter

Implement and commit each of the three proposed slices separately.

In Lipsum, every call to `WriteGraphics8` passes the address of the same
counted string. The callee reads the pointer from `text`, then uses it to
read the length and an indexed character. The compiler chooses where to put
the literal and the unexposed parameter cell. Substituting the literal's
address makes the cell unnecessary for those reads. The program and loader
own the choice of a compatible framebuffer region. This transformation
requires no proof of the destinations written by the renderer.
[Renderer and caller](../samples/benchmarks/bench/lipsum.act#L11-L32) ·
[Storage ownership rule](MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#compiler-chosen-addresses-and-programmer-managed-memory)

Before slice 1, record the current renderer bytes, load-file bytes and
renderer cycles at origin `$3000` for ActionCart and Standalone. Use the
same stock-screen harness, compiler options and inputs for the comparison
in slice 3.

## Slice 1 — Substitute the address in verified NIR

1. Analyze the verified whole program before scalar promotion. For each
   candidate `(RoutineId, ParamId)`, collect actuals from direct calls. Start
   with at least one call and require the same typed `NirValue::StaticAddr`
   at every entry. Compare the static ID and pointer type, including address
   space. The first slice handles the object's base address, which covers
   Lipsum. Distinct objects with identical bytes remain distinct.
2. Establish that all incoming calls to the candidate are accounted for.
   Check entry and placement facts, runtime bindings, routine addresses in
   values and initializers, and machine-code references or relocations.
   Skip a routine with an external entry or an unresolved way to call it.
   An outgoing SYS call from the candidate is a different question. Use
   linked entry evidence for the proof. The `target-public` calling
   convention describes the ABI. If verified NIR lacks a necessary
   entry fact, carry that typed fact from lowering and cover it in the verifier.
3. Use the existing storage analysis to identify an ordinary pointer-valued
   formal, including the `Array Char*` cell produced for `STRING`. Require
   ordinary full-width loads, no writes to the cell, and no cell exposure
   through aliases, address-taking, data, or foreign code. Honor volatile
   or explicit physical accesses to the cell. Defer a substitution if an
   explicit potentially aliasing write needs target layout to resolve it.
   An ordinary access through the pointer value exposes the pointed-to data.
4. Replace the results of eligible loads with the existing typed static
   address throughout operations, indexes and control-flow edges. Reuse
   operand rewriting and temp cleanup, then verify the result. Keep the
   pointee accesses in order, including reads after writes to the pointee.
   Retain call operands, their evaluation order, and the formal signature.
   [Raw string fixture](../fixtures/nir/string_static.nir) ·
   [NIR optimizer](../src/nir/optimizer.rs) ·
   [Storage facts](../src/nir/analysis/storage.rs)

**Acceptance.** In optimized NIR, the static object is the base of both
Lipsum reads. A non-Lipsum fixture with two agreeing call sites also qualifies.
Exercise different static IDs, a dynamic actual, an escaped routine address,
a reassigned or address-taken cell, and a write through the pointer followed
by a read. Check the optimized output and retain the raw lowering snapshot.
Run focused lowering checks for MIR6502, MIR65816 and MIR68K with the static
base and a dynamic index, plus the required shared NIR checks below.

## Slice 2 — Omit the unused MIR6502 capture and storage

1. Inspect the materialized entry after slice 1 with parameter-home selection
   enabled and disabled. Reuse the direct capture builder and `ParamAbiOnly`
   representation. The write-only home elider currently accepts up to two
   incoming bytes and skips frames with selected homes. The Action direct
   ABI supports four. For `(BYTE x, BYTE y, STRING text)`, A and X carry the
   live byte parameters. Y and `$A3` carry the low and high pointer bytes.
2. Elide an unused parameter in a direct frame when both its capture and its
   backing can be removed. Use the full-program exposure and physical
   observation checks for storage removal, including data or machine
   references from other routines. If the ABI or an observer requires
   storage, keep the required capture. Account for selected bindings, capture
   order, and register or flag effects of fetching a memory-backed ABI lane.
   Preserve argument offsets, caller staging, live captures, and the
   contiguous descriptor of any frame using `SArgs`.
   [Direct capture builder](../src/mir6502/abi/param_capture.rs) ·
   [Home elision](../src/mir6502/materialize/abi.rs) ·
   [Physical observations](../src/mir6502/parameter_homes/physical.rs)

**Acceptance.** A four-byte direct-entry regression shows correct values for
the two live bytes, with no emitted capture or storage symbol for the dead
word. Also exercise a dead parameter *before* a live argument, an observed
cell that must retain its capture, and the five-byte `SArgs` boundary.
Verify final MIR and the emitted map in the affected MIR6502 tests.

## Slice 3 — Qualify the original renderer

1. Inspect optimized NIR, assembly and the storage map for both the
   isolated renderer and the linked benchmark suite. Confirm that the length and character reads use
   the literal label, the dynamic index selects the correct byte, and
   `WriteGraphics8.text` occupies zero frame bytes. If address selection
   still materializes a pointer for these reads, address the generic
   static-base load in MIR6502 and cover it with a focused lowering test.
2. Reuse the seeded-screen and stock `Graphics(24)` VM regressions for
   ActionCart and Standalone, with home selection on and off. Check all
   7,680 write addresses and values in order, balanced return, and the
   fixed locals at `$E0–$E7`. The two stock origins exercise literal
   relocation. Preserve the existing `Peek` and `Poke` calls.
3. Record before/after renderer bytes, load-file bytes and renderer cycles
   at the same origin for each runtime. Use those measurements to assess
   the benefit. The hand-placed ZP-pointer experiment measured a different
   code sequence.
   [Lipsum VM checks](../tools/vm-runtime-tests/tests/home_admission.rs) ·
   [Benchmark suite](../samples/benchmarks/suite.act) ·
   [Earlier measurements](MIR6502_FIXED_LOCAL_ZP_IMPLEMENTATION_PLAN.md#qualification)

Slice 1 uses the repository's shared-contract checks.

```sh
cargo test nir_fixtures_match_snapshots
cargo run --bin actionc-nir-sweep -- fixtures/nir
cargo test
```

Slice 3 uses the focused VM tests and the advertised sample matrix.

```sh
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test home_admission lipsum
cargo test --locked --test sample_build_matrix advertised_mir6502_sample_builds_produce_valid_load_files
```

## Measured result

The isolated renderer ran at origin `$3000` with stock `Graphics(24)`.
Cycles cover the 24 invocations of `WriteGraphics8`. Image sizes include
the Atari load-file headers. Both settings of parameter-home selection
gave the same measurements.

| Runtime | Renderer bytes, before → after | Load-file bytes, before → after | Renderer cycles, before → after |
|---|---:|---:|---:|
| ActionCart | 347 → 319 | 473 → 443 | 2,048,914 → 2,033,842 |
| Standalone | 345 → 317 | 929 → 899 | 2,033,626 → 2,018,554 |

The isolated and linked-suite listings both load the length with
`LDA literal` and the character with `LDA literal,Y`. Each emits zero
bytes for the `text` capture. The VM regression checks both loads against
the relocated literal, the fixed locals at `$E0–$E7`, all 7,680 ordered
framebuffer writes, and the return stack. The stock-screen test repeats
at origin `$41C7`.

A call that can write through an explicit numeric base such as
`$3000 + index` keeps the parameter load when overlap depends on final
layout. The NIR regression covers addition in both orders, subtraction,
and a call with the same argument to a routine whose body is read-only.
