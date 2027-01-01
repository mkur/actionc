# MIR6502 and MIR68K gap audit

**1 January 2027 · Initial baseline `6b90b03f` · Before the P0 and P1 changes**

Nine of ten modern Action! samples ran unchanged on 68K with both raw and
optimized NIR. The tenth exposed two independent compiler defects. The
next language gap was typed error propagation, which the frontend disabled
for 68K even though the target already supported variant values and returns.

## What already transferred

Both backends consume typed NIR. MIR68K already supported byte, word and
long integer arithmetic, pointers, control flow, direct and typed indirect
calls, records, embedded arrays, unions, variants and generic aggregate
types. Its [native ABI](MIR68K_EXECUTION_CONTRACT.md) uses reentrant frames,
four-byte pointers and big-endian storage. Bare images and relocatable
Amiga HUNK executables both had execution tests.

The [September checkpoint](MIR68K_CHECKPOINT.md#aggregate-execution-audit)
recorded temporary aggregate probes. Permanent execution coverage was thin
for nested variants, unions, by-value calls, recursion and invalid tags.
A successful compile alone could miss a bad copy, return or relocation.

## P0 · Correctness and execution coverage

The audit compared default optimization with `--no-opt`, holding machine
options fixed. The Amiga cases ran in r68k with the independent HUNK loader
and OS shim. The nonprinting lexical-block case used bare-image globals.

| Sources under [samples](../samples) | Raw NIR | Optimized NIR |
|---|---|---|
| `algebraic-types.act`, `generic-types.act`, `enum-case.act` | Expected output | Expected output |
| `let-bindings.act`, `if-case-expressions.act`, `union-views.act` | Expected output | Expected output |
| `fixed-point/q8_8.act`, `long-integers/long-integers.act` | Matched documented output | Matched documented output |
| `lexical-blocks.act` | Expected globals | Expected globals |
| [`variant-tree.act`](../samples/variant-tree.act) | Return-width rejection in `Allocate` | Undefined copy operands in `Insert` and `Traverse` |

Two controls isolated the tree failures.

1. Replacing the declared `CARD` zero `NIL` with contextual `NULL` in a
   temporary copy let raw NIR produce the sorted sequence
   `1 2 3 5 6 7 8 9`. The original returned a 16-bit value through a
   four-byte data-pointer signature.
2. That same copy succeeded with conservative promotion and still failed
   under `NativeLoops`. [Promotion](../src/nir/promotion.rs) removed loads
   without rewriting embedded addresses in `CopyBytes`. A reduced list
   traversal reproduced the dangling copy source.

Prioritize both shared fixes and permanent bare and Amiga execution tests.
Keep the original sample, native ABI and default promotion policy intact.

## P1 · Typed error propagation

Modern Atari MIR6502 accepted postfix `?` and routine-local `ON` handlers.
The [target options](../src/semantic.rs) disabled them for 68K. The
[shared inspection path](../src/compiler/mod.rs) also required the Atari
MIR6502 backend. The existing [language design](Action_2027/TYPED_ERROR_PROPAGATION_DESIGN.md)
lowers checks to ordinary captures, branches and returns. Qualify those
paths on both native runtimes, including evaluation order, exact error
types and the distinction between a valid `FAILED` and a terminal fault.

## Other gaps

| Area | Finding at the baseline |
|---|---|
| REAL | Atari uses six-byte packed decimal. [MIR68K lowering](../src/mir68k/lower.rs) rejected REAL operations. A native representation and arithmetic contract were still open. |
| Machine code | Atari machine blocks and inline assembly had no 68000 equivalent. Native placement and external calls also needed explicit target contracts. |
| Runtime | [Amiga support](AMIGA.md) covered Shell startup, cleanup, console output and terminal faults. General file I/O, input, graphics and Workbench launch remained separate platform work. |
| Optimization | MIR6502 had target-specific constant arithmetic and inlining decisions. The 68K listing for [`inline_routine.act`](../fixtures/nir/inline_routine.act) retained a call to `Mix`. |

### Constant arithmetic measurements

Each probe captured a volatile `CARD` input initialized to 12345 once in
`LET x=input`, then assigned the expression to a global `CARD`. The figures
are read-only code segment bytes from the bare 68K image. They exclude
writable data, metadata and runtime timing.

| Expression | Bytes | Equivalent unsigned expression | Bytes |
|---|---:|---|---:|
| `x / 8` | 104 | `x RSH 3` | 50 |
| `x MOD 8` | 106 | `x & 7` | 52 |
| `(x / 8)+(x MOD 8)` | 212 | `(x RSH 3)+(x & 7)` | 104 |

The combined 68K listing contained two division loops. For each of the
first two pairs, the corresponding MIR6502 standalone XEX files were
byte-identical within the pair. This makes unsigned power-of-two reduction
a measurable candidate. Signed arithmetic and fault behavior require
separate checks. See the [MC68000 C comparison](MIR68K_C_COMPARISON.md)
for larger workloads measured on the same processor.
