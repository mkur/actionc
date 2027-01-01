# Implementing generic routines and constant parameters

**All twelve slices are implemented for modern Atari MIR6502.**
See the [language design](GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_DESIGN.md),
[tested game](../../samples/generic-routines/game.act) and
[paired measurements](GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_RESULTS.md).
Local qualification covers standalone at -O2 and -Os. Existing generic
types keep their earlier target coverage.

The compiler and VM targets cover all four milestones. The new
[scalar calls](../../fixtures/nir/generic_routines.act) and
[checked wrapper](../../fixtures/nir/generic_checked.act) have raw and
optimized snapshots. The 56-program NIR sweep passed. The published
example prints 16384. Full CI and cartridge execution are outside the
local qualification scope.

**First useful milestone.** Declare both `Stack<BYTE,16>` and
`Stack<CARD,8>` from one definition. Each occupies 17 bytes. The last
legal element of each must be writable without touching the next byte.
This tests mixed type and constant arguments and their layouts before
routine specialization enters the picture.

| Milestone | Slices | What works at the end |
| --- | --- | --- |
| A. Constant parameters | 1–4 | Fixed-capacity records, unions and variants, including imported and nested applications |
| B. Explicit routine instances | 5–8 | The stack library with explicit calls, persistent state and module boundaries |
| C. Ordinary call syntax and callbacks | 9–10 | The design's unmodified `game.act`, routine pointers and `Map` |
| D. Qualification | 11–12 | Queue and stack comparisons, compiler cost measurements and published examples |

Commit each slice after its focused checks pass. Keep incomplete forms
diagnosed at their source spans. Each milestone builds on the previous
one. A failure in explicit specialization must be reproducible without
the inference machinery.

## Implementation boundaries

* Extend [the AST](../../src/ast.rs) and [generic parser](../../src/parser/generics.rs)
  with structured parameter and argument nodes. Keep source spans on each.
  Leave the lexer and comparison grammar intact.
* Keep one implementation of argument binding and canonical identity in
  [semantic analysis](../../src/semantic/generics.rs). Type layout and
  routine body checking consume those bindings independently. Store
  instances in discovery order and index them by key.
* Resolve concrete symbols before [SemIR construction](../../src/semantic/ir.rs).
  Generated names are for maps, listings and diagnostics. Reuse ordinary
  [NIR call and storage forms](../NIR_TARGET_SHAPE.md#aggregate-call-boundaries),
  verification, MIR6502 lowering and emission. No target-side template
  expansion, additional ABI parameter, trial compilation or optimizer pass.
* Share the new capability decision between
  [the compiler API](../../src/compiler/mod.rs) and [inspection CLI](../../src/cli.rs)
  through `compiler::semantic_options`. Keep it independent of the existing
  `generic_types` flag. Exercise the direct `SemanticOptions::modern()`
  path used by NIR fixtures and narrow it with `with_target`. Cover
  source-selected options as well as command-line overrides.

## Milestone A — Constant parameters

### 1. Establish concrete controls

Add a small standalone VM target named `generic_parameters` and a compiler
integration target of the same name. Start with two handwritten stack
types, concrete clear, push and pop routines and a common sequence of
operations. Keep input data, observable results and stop conditions shared
between the controls and the eventual generic implementation. Follow the
[checked-result VM harness](../../tools/vm-runtime-tests/tests/typed_error_propagation.rs)
to select MIR6502, the standalone runtime and the optimization goal explicitly.

* Place guard bytes around the stacks. Test empty pop, a successful push,
  exact capacity, one rejected push, LIFO order and reuse after clear.
  Count calls to an effectful item producer on the rejected push.
* Record the concrete layouts and results at `-O2` and `-Os`. Check the
  current [generic type fixture](../../fixtures/nir/generic_types.act) and
  [existing VM cases](../../tools/vm-runtime-tests/tests/generic_types.rs)
  as regression references. Preserve the controls for later paired builds.

**Exit check.** Both controls pass, the guards stay intact and the rejected
push evaluates its item once. No production code changes in this slice.

### 2. Give generic arguments a canonical key

Migrate the current type-only cache while the accepted source language
stays unchanged. Separate parameter declarations, argument syntax and
resolved arguments. Use an ordered sequence of type identities or typed
constant values under the defining `SymbolId`. Preserve the existing
insertion-ordered type instance list and recursive placeholders.

* Replace the linear search in `GenericTypeFacts::instance` with keyed
  lookup. Index owners for reverse lookup during inference. Respect
  [nominal identity](../../src/semantic/types.rs), pointer qualification,
  enum owners and complete callable signatures. Keep display names and
  source spans out of equality and hashing.
* Adapt type application consumers together, including layout queries,
  patterns, constructor heads, callable types and SemIR type attachment.
  Reject unresolved or erroneous arguments before inserting a key.
* Keep the current finite type recursion checks. Test alias reuse, shadowed
  definitions, `CHAR` versus `BYTE`, regular pointer recursion and exact
  budget boundaries using [the type tests](../../tests/generic_types.rs)
  and [union tests](../../tests/unions_generics.rs).

**Exit check.** Old programs retain their instance order and NIR snapshots.
Repeated lookups find the same owner without allocating another instance.

### 3. Carry literal capacities through an inline array

Parse `CONST BYTE N` and `CONST CARD N` in type parameter lists and integer
literals in applications. Recognize `CONST` contextually. Update bounded
lookahead as well as the consuming parser, including nested applications
and the type-context split in `Stack<T,CONST BYTE N>=[...]`.

* Check the parameter namespace, arity and argument kind, including
  constant-only lists and a constant preceding a type parameter. Bind `N` as a
  typed constant in the instance scope before resolving any field.
  Reuse [constant evaluation](../../src/semantic.rs) and check the integer's
  range before narrowing. Keep ordinary `CONST` declaration casts intact.
* Use the existing [layout resolver](../../src/semantic/declarations.rs)
  and [dimension checks](../../src/semantic/multidimensional.rs). Exercise
  byte bounds 0, 1, 255 and 256, word capacity 256, an out-of-range word
  argument and a product that exceeds the target layout. A representable
  zero argument fails only where a positive extent is required.
* Add a mixed-argument stack to the controls. Keep the routines concrete
  for now. Check the new capability through public compile and emit paths.
  Legacy, modern classic and native requests must reject the new syntax
  while retaining their previous handling of type-only applications.

**Exit check.** Both 17-byte stacks work through MIR6502. Their types and
strides differ. `Stack<BYTE,257>` fails at the argument and produces no
one-element layout.

### 4. Resolve named, computed and forwarded constants

Accept simple and qualified names and parenthesized constant expressions.
Resolve a bare name by the expected parameter kind. Evaluate arguments at
the use site and resolve free names in the definition's scope. Reuse
the ordinary dependency checks for visibility, declaration order, cycles
and failed constants.

* Verify that `16`, `$10`, a named 16 and `(8+8)` intern once. Test a
  caller constant shadowing a library constant, a routine-local constant,
  a forwarded parameter and a nested application inside a variant and a
  legal union member. Check an ineligible member after substitution.
* Verify `Grid<BYTE,40,24>` occupies 960 bytes and that row 23, column 39
  reaches the last byte. Check `SIZEOF`, array dimensions and offsets.
  Reject runtime values, division by zero, wrong kinds and forward
  references. Cover malformed delimiters and unchanged `<`, `>` and `>=`.

**Exit check.** Equivalent applications share across imported aliases.
Existing generic applications still parse with the same meaning. The
constant-parameter examples work without any generic routine support.

## Milestone B — Explicit routine instances

### 5. Register templates and protect source entry selection

Teach [routine parsing](../../src/parser.rs) to collect parameters after
the routine name. Register a template in both plain programs and named
module interfaces. Bind its entire list before resolving the result of
`T FUNC Identity<T>(T value)`. Preserve ordinary visibility and forward
reference rules in each source form.

* Validate parameter collisions, known names, application kinds and
  arities even in unused templates. Defer operations whose legality depends
  on substitution. Reject external and fixed-address declarations, machine
  bodies and target-specific ABI proofs at their declarations.
* Keep template bodies out of ordinary `declare_routine` signature
  resolution and SemIR `lower_item`. Select the entry from eligible root
  source procedures before adding generated instances. Preserve the
  existing missing-entry diagnostic when a generic `PROC` is the only one.
* Keep use of an uninstantiated routine explicitly diagnosed until the
  corresponding call or address path is available.

**Exit check.** An unused template after the root entry emits no routine or
storage and leaves the entry unchanged. Invalid declaration-level names
are diagnosed even without a call. A dependent operation waits for use.

### 6. Execute an explicitly specialized scalar call

Recognize the two colon tokens in `Identity::<CARD>(score)` only at a
routine application. Cover call statements and nested expressions, token
collection, visitors and printing. Preserve grouping and whitespace
independence in ordinary comparisons. Reuse the argument parser from A.

* Reserve a routine instance by definition and arguments. Allocate its
  parameter bindings, concrete routine symbol and body scope under the
  defining scope. Resolve and register the concrete signature by symbol
  before checking the body. Require all ordinary arguments.
* Pass the selected symbol into `analyze_routine_body` and `lower_routine`.
  Their current name lookups can select the template instead. Record
  the call site's concrete callee using the scoped `ExpressionSite`.
  Have `lower_call_expr` consume that identity. Keep ordinary calls,
  casts, indexing and indirect calls on their current paths.
* Attach each requested body once in deterministic order for both
  `lower_program` and `lower_compilation`. Check a byte and a word instance
  in the same source with a repeated call to the first. Inspect the raw
  and optimized NIR and execute both widths on the VM. Until slice 7,
  diagnose requests from inside another template body before expanding them.

**Exit check.** Three calls request two concrete signatures and bodies.
The executable arguments contain only the original values. An unused
template stays absent and generated routines cannot replace the entry.

### 7. Isolate state and bound dependent requests

Support constant-only routines, local declarations, nested routine
requests and calls between instances. Save and restore the active module,
routine, lexical path and checking context when entering another body.
Audit casts, `NULL`, array shapes, variant matches, lexical bindings,
return analysis and `?` facts for accidental reuse by source span alone.

* Track pending, checked and failed instances. Permit reuse of a pending
  concrete signature for a same-key call under ordinary recursion rules.
  Check the active chain for re-entry with changed arguments before a
  cache hit can hide it. Cover mutual expansion and `F::<(N+1)>()`.
* Bound active type and routine expansion together at 64. Keep independent
  budgets of 1,024 type and 1,024 routine instances and the type syntax
  depth limit of 64. Test the limit and the first excess request. Use
  semantic tests for these cases, without generating thousands of binaries.
* Emit one primary diagnostic for a failed key with the dependent source
  expression and a short request chain. Check both branches of a folded
  condition. Reject assignment to a constant parameter and taking its
  address. Allow zero when it is a value such as a mask.

**Exit check.** The design's three `Next` calls produce `1,1,2` with two
independent `OWN` cells. Reuse through an alias preserves state, module
globals remain shared and recursive errors terminate deterministically.

### 8. Run the stack across a module boundary

Use the design's `stacks.act` and a caller with fully explicit routine
arguments. Bind `Stack<T,N> POINTER`, indexed fields, record items,
`Option<T>` results and constructor patterns using the same concrete
facts as ordinary [aggregate calls](../../src/semantic/ir/aggregate.rs).

* Exercise `PUBLIC`, two aliases, a private helper shadowed at the use
  site, and a caller-defined record passed to the imported template.
  Verify that a concrete reference in an included ordinary routine still
  requests its instance under the existing module inclusion rules.
* Instantiate a body at two element widths and capacities. Check that the
  same source locations select the correct fields, strides and callees.
  Reject mismatched nominal stacks and illegal operations after substitution.
  Preserve `INLINE` hints and ordinary aggregate validity checks.

**Exit check.** The explicit game prints `16384`. Before optimization it
requests five routine instances, two each of `Clear` and `Push` and one
word `Pop`. The expanded boundary cases match the handwritten controls.

## Milestone C — Inference and callbacks

### 9. Infer complete arguments at direct calls

Add a single structural match against the types of known actuals. Match
nominal definitions before walking their ordered arguments. Handle
pointers, nested applications, callable signatures and constant positions.
Collect exact evidence first and check deferred actuals against the
resulting concrete signature. Reuse the explicit instance request path.

* Infer `T=CARD` from the address stack in `Push(@addresses,1)`. Reorder
  the formals in a separate test so a literal preceding the typed actual
  works too. Check `Identity(CARD(0))`, `NULL` with independent pointer
  evidence and a repeated type parameter with conflicting typed actuals.
* Require an explicit list for `Identity(0)`, a result-only parameter and
  an unknown `N` in `Buffer<T,(N+1)>`. Check that expression once `N`
  is known elsewhere. Exclude widening searches, array decay and result
  context from inference. Suggest the explicit form for missing evidence.
* Check that partial lists and omitted ordinary parameters are rejected,
  including on scalar generic calls. Keep the existing rules for ordinary
  non-generic calls. An explicit valid list uses normal concrete conversions.
* Preserve source evaluation order. Reuse checked actuals or their facts
  without duplicating effects, diagnostics or semantic work. Compare
  explicit and inferred calls with side effects, aliasing and failed pushes.

**Exit check.** The unmodified game from the design prints `16384`.
Mixing explicit and inferred calls creates no additional instance.
The VM observes the same argument order and number of evaluations.

### 10. Resolve routine addresses and typed callbacks

Accept `@S.Pop::<CARD,8>` in ordinary routine pointer assignments and
eligible static initializers. Use the same instance and signature as a
direct call. Reject bare template addresses, partial lists and mismatched
callback signatures. Include a specialization requested only by address.

* Execute the design's `Map::<BYTE,CARD>` with two callbacks. Check the
  returned payload and the number of callback invocations on both `SOME`
  and `NONE`. Changing callback values must reuse one specialization.
* Call `Next::<1>` directly and indirectly and observe one counter. Include
  an indirect aggregate return and a generic wrapper around an existing
  checked result. Verify failure short-circuiting and concrete `ON`
  handler selection with the [existing propagation rules](TYPED_ERROR_PROPAGATION_DESIGN.md).

**Exit check.** Address-only instances are retained. The VM agrees with
ordinary typed callback calls, including the empty option and error paths.
No new callback convention or `Option` propagation rule is introduced.

## Milestone D — Qualification

### 11. Compare handwritten and specialized programs

Add a circular queue with a handwritten control. Check capacity one,
fill, reject, drain, empty and wraparound. Include a 256-entry byte
queue with word counters and check FIFO order and guard bytes. Reuse
the stack controls from slice 1, including a record payload.

Build each pair from the same revision with identical origin, inputs,
optimization settings and VM start and stop points. Keep instrumentation
identical. Report the following separately at `-O2` and `-Os`.

| Question | Evidence |
| --- | --- |
| Is the result correct? | Values, call order, counts, guard bytes, persistence and failure paths agree. |
| What does specialization cost? | Linked XEX bytes, routine code, private storage and VM cycles for successful and failing operations. Inspect extra copies, checks, wrappers or indirect calls. |
| Does compilation scale? | Compare one call, many calls to one key and the same number of calls to distinct keys. Record instance count, body checks, compile time and linked size. Use a release compiler and repeated runs. |

Use the constant-only `Next` example for a controlled comparison. Generate
32 calls with the same argument, then 32 calls with distinct arguments.
Observe each returned value so that the calls remain live. Count successful
body checks in a test harness before optimization. Expect one and 32
respectively, regardless of later inlining or symbol layout.

**Exit check.** A repeated key causes one body check. No extra runtime type
data, capacity parameter or generic dispatch appears. Explain differences
from the concrete controls before accepting the measurements. Keep any
independent code quality work in a separate change.

### 12. Publish and qualify the feature

Add the tested example to the sample catalog and check its documented
output. Update [the syntax reference](../SYNTAX_EXTENSIONS.md),
[generic types chapter](../../manual/chapters/17-generics.md) and
[variant tutorial](../tutorials/VARIANTS.md). Document explicit calls,
inference failures, bounds, instance-local state, callback addresses,
target support and measured costs. Link the results from the design and
update the plan's status only after qualification.

**Exit check.** The published source is the tested source. The compiler
API and CLI agree on supported uses and diagnostics. Existing generic
type programs retain their behavior. The examples require no new standard
library, constructor inference, lambda syntax or pipeline operator.

## Checks and reporting

Use the [repository checks](../../AGENTS.md). Name the new compiler and
VM targets `generic_parameters` for A and `generic_routines` for B–D.
Register standalone cases with `#[atari_test::case]`. Run the affected
targets as they become available, using `--case` for a single family.

```sh
python3 tools/test-standalone.py --test generic_parameters
python3 tools/test-standalone.py --vm --test generic_parameters
python3 tools/test-standalone.py --test generic_routines
python3 tools/test-standalone.py --vm --test generic_routines
```

For shared semantic and lowering changes, add focused raw and optimized
fixtures to the [NIR case list](../../tests/nir_fixture_support/mod.rs).
Verify NIR before and after optimization. Run the contract checks
`cargo test nir_fixtures_match_snapshots` and
`cargo run --bin actionc-nir-sweep -- fixtures/nir`. Explain any intentional
snapshot change and keep unrelated snapshots stable. Check LF and CRLF
through the actual parser and module loader. Preserve binary and ATASCII
expectations byte for byte.

Keep the full `cargo test` gate in CI under the local standalone-only
restriction. Leave the existing CI matrix intact. The full local standalone
suite runs only on explicit request. Record the checks run and any gaps
with each slice.
