# Codegen Profiles

`actionc` has two profiles:

- `legacy`, also accepted as `compat`, is the default profile.
- `modern` is an opt-in profile for source and code generation choices that do
  not need to preserve the original compiler's byte shape.

Profiles are separate from backends. The default backend is `classic`, the
original AST code generator. `mir6502` is the newer MIR6502 backend; it is the
future direction for `actionc`, but it is experimental today. The old backend
spelling `legacy` is still accepted as an alias for `classic`.

Supported combinations:

- `--profile legacy --backend classic`: default compatibility path.
- `--profile modern --backend classic`: optimized mature-output path.
- `--profile modern --backend mir6502`: experimental MIR6502 path.

`--profile legacy --backend mir6502` is intentionally rejected. The legacy
profile is about compatibility-oriented classic code generation, while MIR6502
is an experimental modern backend path.

Both classic profiles and MIR6502 support signed `LONGINT` and unsigned
`LONGCARD` computation, storage, calls and SYS I/O with either runtime. INT and
CARD remain 16-bit; destination width does not widen intermediate arithmetic.
Modern-only source constructs retain their profile requirements. Classic wide
programs use the typed SemIR projection and compiler-owned 6502 helpers; they
are not routed through MIR6502. See the
[classic LONG contract](CLASSIC_LONG_INTEGER_IMPLEMENTATION_PLAN.md).

## MIR6502 optimization goals

Choose one goal for a modern Atari MIR6502 build on either runtime.
Both `--optimize-for size` and `--optimize-for=size` work. The option
leaves the selected backend, profile, runtime and origin unchanged.

[Optimizations that save both bytes and cycles](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#common-optimizations)
are shared by all three goals. For example, each can keep a byte index
in Y for an [indirect store](MIR6502_INDIRECT_BYTE_STORES_DESIGN.md).
The goal controls tradeoffs such as how much code growth to allow for
faster calls.

| Goal | Alias | Inlining policy |
|---|---|---|
| `size` | `-Os` | Require a smaller linked image or a faster tie. Keep the end of allocated storage from growing. |
| `balanced` | `-O2` | Keep the default growth limits and timing thresholds. |
| `speed` | `-O3` | Allow larger automatic expansions within a shared budget for proved cycle savings. |

Size can also share the address calculation for repeated word indexing.
This can free space for program data. Each shared calculation adds a
12-cycle call and return. The index evaluation and actual read or write
stay at the call site. The [qualification results](benchmarks/6502-optimization-goals/README.md)
include TN's copy space and directory timings for both runtimes.

`INLINE` remains a preference. Later layout choices can affect both
bytes and branch timing. Compare final images at the intended origin.
Use `CompileOptions::with_optimization_goal` and `OptimizationGoal` from
`actionc::compiler` for the same choices in the library.

`actionc` and `actionc-run` accept these flags with `--mode mir6502`.
For `actionc-emit`, use `--profile modern --backend mir6502` with
materialized MIR or final code inspection. Source-selected MIR6502
works too. Conflicting goals, unsupported backends and earlier IR
dumps report configuration errors even for explicit `-O2`.

## Legacy Profile

The legacy profile should stay close to the original Action! compiler.
Compatibility fixes may change it, but new optimizations should not.

Compatibility is a goal, not a guarantee. The new compiler accepts many
original Action! idioms in this profile, including some undocumented pointer and
routine-address patterns. That is the main source-surface difference from
`modern`: legacy tolerates more old code, while modern asks source to make
ambiguous pointer and callable intent explicit. Old source code can still depend
on parser quirks, cartridge library behavior, memory layout, or machine-code
side effects that are not yet fully reproduced. When preserving old source
matters, keep the original source and libraries available as fixtures and add a
focused compatibility test or probe before changing semantics or codegen.

The legacy profile rejects these expression shapes:

- function calls nested inside routine-call arguments;
- arithmetic that reaches another function call while an earlier raw function
  result is still pending;
- compound assignments where the target contains a function call;
- indexed assignments where both sides contain function calls.

The arithmetic rule follows source precedence and grouping. The original
compiler uses `$A0/$A1` for function results and rejects a new call while that
return area is occupied. An arithmetic operation consumes the result into a
temporary that survives later calls. Thus `F()+G()` and `F()+(G()+1)` are
rejected, while `(F()+1)+G()` and `F()+1+G()` are accepted. Parentheses around a
call alone do not consume its result. A BYTE shift by zero also leaves it
pending; a CARD/INT shift by zero consumes it through the word-shift helper.

Single-call arithmetic is allowed on either side of an operator. In particular,
puLse's `(Rand(2)*2-1)*(Rand(3)+1)` is accepted: the left-hand multiplication
and subtraction consume the first return value before the second call.
Accepted call-bearing operands execute left to right and each call executes
once. The existing support for calls on both sides of a conditional comparison
remains a compatibility extension. See the
[original compiler probes](../surveys/probes/original-compiler/EVALUATION_ORDER.md)
for the evidence and boundaries.

## Modern Profile

The modern profile keeps Action! source semantics, but it may move away from
the original compiler's physical layout, temporary placement, and instruction
sequence when the observable behavior is preserved. For generated programs,
`--profile modern --backend classic` is the recommended optimized path and will
generally produce the smallest binaries.

Modern is also the profile used by maintained modernized sources under
`samples/`, such as Toolkit and TN ports.

### BREAK on Atari

Modern classic and MIR6502 leave pending BREAK events alone when copying
parameters, on cartridge and standalone. A compute loop that relied on
the old entry check can now run indefinitely. With `USE SYS`, call
[`SYS.CheckBreak()`](ATARI_RUNTIME_ERRORS.md#explicit-break-checks)
once per frame or batch, when the program is ready to handle an event.
Use `compatibility` to preserve the original SArgs polling points.
An explicit `SET $4EE` still selects the program's own helper.

## Source Surface Changes

Most syntax extensions documented in
[SYNTAX_EXTENSIONS.md](SYNTAX_EXTENSIONS.md) are accepted by `actionc` in both
profiles. They include typed casts, explicit address values, function pointer
declarations, and machine-block label-byte syntax. They are not the switch that
makes a source file "modern"; they are available so source can express intent
explicitly.

Explicit lexical `BEGIN`/`END` blocks, fixed-length arrays embedded inside
records, BYTE enums, CASE statements, and comparison-as-value expressions
require the modern profile. In compatibility source, `BEGIN` and `END` remain
ordinary identifier spellings and do not acquire cartridge token IDs.

Modern classic and MIR6502 materialize comparisons as BYTE 0/1 values, including
arguments, returns, indexes, composed expressions and scalar CONST definitions.
Widening zero-extends the result; operand promotion is unchanged. Value-context
AND/OR/XOR remain eager bitwise operators, not new short-circuit operators.
Compatibility accepts comparisons in conditional contexts, but rejects numeric
comparison values during semantic analysis with a modern-profile diagnostic.
See [comparison values](SYNTAX_EXTENSIONS.md#comparison-values).

Modern classic and MIR6502 support inline record arrays on Atari with both
runtimes, including aggregate initialization, static subobject addresses and
overlap-safe whole-record copies. Compatibility still rejects array fields.
Classic's existing pointer-valued record-field restriction is unchanged. See
[embedded arrays](SYNTAX_EXTENSIONS.md#fixed-length-arrays-inside-records).

CASE evaluates its integer or enum selector once and supports singleton and
comma-separated labels; inclusive ranges are integer-only. Both modern backends and runtimes
support it; compatibility rejects it. See [CASE statements](SYNTAX_EXTENSIONS.md#case-statements).

Enums retain nominal identity through semantic checking, including parameters,
FUNC/FUNC POINTER results, pointers, and record/array initializers. Both modern
backends use the existing BYTE representation and ABI. All byte values are
defined, including unnamed values. See [BYTE enums](SYNTAX_EXTENSIONS.md#byte-enums).

Modern classic and MIR6502 also support nominal untagged unions in both Atari
runtimes: overlapping typed members, generic definitions, immutable snapshots,
aggregate calls, RAM aliases and object-level VOLATILE. Actual LONGINT/LONGCARD
operations require MIR6502, including writes through record/union fields. Byte/
word views and opaque copies do not require wide scalar operations. Compatibility
rejects union definitions. Native targets have layout/access/ABI canaries, not
native runtime acceptance. See [untagged unions](tutorials/UNIONS.md).

Legacy accepts many old Action! idioms that depend on implicit address-taking or
loose routine-address handling. Modern prefers the explicit extension forms for
those cases.

Some old idioms are rejected in both profiles. For example, a plain `CARD`
value is not a typed pointer for arbitrary dereference or indexing (`p^` or
`p(0)`). Modernize those sites by declaring the intended pointer type, such as
`BYTE POINTER p`, or by casting an explicit address at a call boundary, such as
`BYTE POINTER(@menuData)`. The maintained Toolkit and TN samples use this style
for old menu/data-block patterns.

Modern also rejects direct retargeting of routine names:

```action
DrawMenu = OtherProc      ; rejected in modern profile
handler = @OtherProc     ; use an explicit function pointer instead
```

For new or modernized source, prefer the explicit extension forms:

- typed cast expressions such as `BYTE POINTER(expr)`;
- explicit address values such as `@buffer` and `@DrawMenu`;
- `PROC POINTER` and `FUNC POINTER` declarations;
- `<label` and `>label` inside machine blocks for low/high address bytes.

These forms make intent visible to the compiler instead of relying on loose
original-compiler typing or ambiguous machine-block operands.

## Layout Changes

The modern profile does not preserve every physical layout artifact of the
single-pass cartridge compiler. Current layout differences include:

- string literals used inside a routine can be pooled in routine hidden storage
  instead of being emitted inline behind a local jump;
- dynamic `FOR` end-bound caches can be allocated in routine hidden storage
  instead of being embedded at the loop site;
- routine entry can be emitted directly after its parameter/local storage when
  the routine does not need a patchable entry trampoline; this also applies to
  public routine addresses and descriptor-backed local arrays;
- an internal routine's one- or two-byte parameter storage can be omitted when
  proof-guided classic lowering consumes every incoming A/X byte without a
  physical storage reference;
- an extra final `RTS` can be removed when the preceding routine already ended
  with one.

Externally visible calls and public Action! ABI boundaries remain part of the
observable contract. The modern profile may use internal facts about registers
or temporaries, but generated code must still accept the public A/X argument
placement and materialize public return behavior where user code can observe
it. Direct entry changes only the physical `JMP`: calls, `@routine`,
machine-block routine addresses, and `RUNAD` still resolve to the stable
executable entry.

The classic backend's parameter-storage elision is deliberately narrower than
the public ABI. It applies only to modern, direct A/X parameter frames with at
most two bytes. The emitted body must contain no reference to the parameter
cells, no parameter address may escape, and the routine may not contain machine
blocks, effect annotations, current-location expressions, locals, or hidden
storage. Otherwise the normal parameter cells and entry stores remain.

The classic emitter shares protected argument staging across profiles, but
compatibility validation rejects nested routine-call arguments in both statement
and function-value contexts. Modern nested arguments are evaluated once, from
left to right, at the public ABI base and immediately saved on the stack. Only
after evaluation are they restored to their final argument slots and A/X/Y.
Using the ABI base avoids an overlapping word-return copy when a word argument
follows a byte argument. Call detection traverses casts as well as other
expression wrappers. This is a correctness contract, not a modern optimization;
the single-result forwarding shortcut remains modern-only. Legacy source must
stage nested results in explicit variables before the outer call. Ordinary
no-call staging paths are unchanged.

Inferred accumulator return-byte facts require a proven equality at every
value return. Memory-content aliases use the processor tracker's equality
proof; matching `Unknown` descriptions never establish equal runtime bytes.
Known low/high-byte return forwarding remains available, while unproven
results are read from their public ABI slots.

## Codegen Optimizations

Modern-only optimizations are guarded by
`CodegenProfile::enables_modern_optimizations()` and are reported in map output
when they fire.

Current optimization categories include:

- removing redundant register reloads and constant stores;
- reusing already prepared pointer and effective-address values;
- lowering proven indexed byte-array access to direct 6502 addressing modes;
- lowering proved byte-indexed two-byte elements by keeping `2 * index` in
  `Y`, carrying the scale overflow into the pointer high byte, and using
  `(zp),Y`;
- removing unnecessary call-result materialization;
- removing call-argument stores or forwarding arguments through the stack;
- inverting short branches when that avoids extra jumps;
- turning suitable call/return sequences into tail calls;
- removing jumps to an immediately following `RTS`;
- removing proved-unused internal parameter cells and their ABI capture stores;
- preserving known call facts for later local lowering.

The processor-state tracker records known immediate values in `A`, `X`, and
`Y`. It is deliberately conservative: values are invalidated across calls,
jumps, label joins, stack pulls, and memory loads unless a local proof says the
value is still safe to use.

Indexed word loads must preserve their address pointer until both bytes have
been read. This includes arithmetic operands materialized into the same
zero-page pair used for addressing. The scaled and general effective-address
paths share an overlap-safe consumer: overlapping destinations stage the low
byte on the stack until the high-byte read completes, without borrowing `X` or
another scratch pair. Partial overlaps and fixed absolute aliases of zero-page
storage obey the same rule; non-overlapping loads require no staging.

Full word-valued pointer indexes use the same two-carry schedule as array
indexes in both classic profiles. The carry from doubling the index low byte
is saved across the base low-byte addition; that addition's carry feeds the
high-byte rotation, and the saved scale carry feeds the final high-byte add.
Neither carry may be discarded or substituted for the other. After index
evaluation, this address arithmetic preserves X/Y and balances its status-stack
save/restore with either scratch pointer pair. Index expressions retain their
existing evaluation and clobber contracts.

The general pointer-index fallback also retains its captured base across a
computed index. A different final index home is not a scratch-disjointness
proof: nested arithmetic, indirect loads, and calls can overwrite the base
pair while materializing the index. The existing materialization predicate
selects stack preservation around that evaluation. This keeps the original
base-before-index read order, including when a call changes the pointer
variable, and leaves constant and simple-scalar fast paths unchanged.

An indexed assignment must retain its selected destination across RHS
evaluation, including casts and runtime arithmetic without source-level calls.
Multiply, divide, remainder, and shifts may use `X` for operands or results;
the existing index-preserving assignment path stages the result before
restoring the destination index in both classic profiles.

Unknown operand values are not reusable identities, including when embedded in
logic or subtraction results. The tracker must not equate computations over
different indexed bytes just because both inputs are unknown. Destructive
accumulator operations also cannot retain an old-`A` identity, and subtraction
facts require an identified carry input (no borrow, or a tracked low-byte
comparison). Without these proofs, normal reloads remain.

Signed subtract-based comparisons must test N xor V, not N alone. Both classic
profiles correct overflow before the sign branch, including staged, indirect
and call-return operands. This is an intentional correctness divergence from
the original subtract/sign byte shape at signed-word limits.

## Proof-Guided Lowering

Some modern optimizations are backed by explicit proof records. The current
proof consumers include:

- `index-address`, used for byte-array/index addressing choices;
- `parameter-storage`, used to prove that direct A/X parameter bytes have no
  physical storage consumers or observable addresses;
- `value-availability`, used for call-result and scalar byte materialization.

Use `--emit-proofs` to see accepted proof-guided lowering events:

```sh
cargo run --bin actionc-emit -- \
  --profile modern \
  --backend classic \
  --emit-proofs path/to/source.act
```

Use `--emit-proof-attempts` when investigating why a proof-guided lowering did
not fire.

## Observing Differences

Compare source listings:

```sh
cargo run --bin actionc-emit -- \
  --profile legacy \
  --backend classic \
  --emit-source-listing samples/hello-world.act

cargo run --bin actionc-emit -- \
  --profile modern \
  --backend classic \
  --emit-source-listing samples/hello-world.act
```

Use `--emit-map` to include routine addresses, optimization records, and effect
summaries:

```sh
cargo run --bin actionc-emit -- \
  --profile modern \
  --backend classic \
  --emit-map samples/hello-world.act
```

For larger profile comparisons, use `actionc-compare`; archived snapshots such
as [TN_MODERN_GAP_SNAPSHOT.md](archive/snapshots/TN_MODERN_GAP_SNAPSHOT.md)
show the kind of size and optimization deltas it can capture.
