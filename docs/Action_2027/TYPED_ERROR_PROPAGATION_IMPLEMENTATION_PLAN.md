# Implementing typed error propagation in modern Action!

This plan implements the [`?` and `ON` design](TYPED_ERROR_PROPAGATION_DESIGN.md).
The starting revision is `92b37f28`. It includes the CIO reader, both Koala
viewers and the [explicit checksum](../../tools/vm-runtime-tests/fixtures/io-result.act).
All eight slices are implemented. The [qualification report](TYPED_ERROR_PROPAGATION_RESULTS.md) covers the typed adapters and the unchanged viewers.

**Scope.** Deliver the feature for modern Atari MIR6502. Use standalone
execution for local validation. Runtime selection remains independent of
language support. Keep the existing CIO entry points and both viewers
usable without the new syntax.

**First executable milestone.** Read two bytes into a word. Use
`LET high=Next()?` followed by `LET low=Next()?`. A failure of the first
read must skip the second. Either failure must reach the caller as the
word result's own `ERROR` alternative. This exercises the language feature
without changing a library or introducing a handler.

## Implementation approach

Use an explicit `CASE` with an early `RETURN` as the reference for each check.
Resolve the result type, failure destination and handler scope in semantic
analysis. SemIR owns typed captures, variant validation, dispatch and
routine returns. NIR lowers those decisions into explicit control flow.
Only success continues evaluation.

For a statement check or a complete `LET` initializer, the SemIR builder
can emit ordinary statements directly. For a nested value, keep the same
ordered statements and the typed success value together at the expression
site. A statement check has no value. Each read above follows this sequence.

1. Capture the read result once and validate it as for a variant match.
2. On `ERROR`, capture the active error, construct the enclosing result
   and return through its ordinary aggregate return path.
3. On `OK`, bind the captured byte and continue to the next statement.

Use the existing [variant capture and dispatch code](../../src/semantic/ir/aggregate.rs)
and [storage contract](../VARIANT_STORAGE_CONTRACT.md). Factor out the parts
that accept resolved constructors, fields and places. Avoid synthesizing
source text or resolving a second set of patterns. Keep the integer and enum
result rules of [`CASE` expressions](../SEMANTIC_INVARIANTS.md#typed-nodes)
unchanged. An aggregate success can use a private typed place.

NIR needs only existing operations, typed edges and returns. MIR6502 keeps
ownership of placement, ABI and instruction choices. Preserve existing
capability diagnostics on other targets. The feature adds no runtime
handler stack, unwinding, implicit cleanup, generic routines or new ABI.

## Commit slices

Commit each slice after its checks pass. While support is partial, diagnose
unsupported positions at the source token. Never silently discard a check or
treat the handler as routine entry code.

### 1. Establish the standalone reference cases

- Add a small deterministic fixture and VM test under `tools/vm-runtime-tests`.
  Implement the two reads with explicit matches. Use different success widths
  and reversed constructor order in the two result types. Record call order,
  payload, destination bytes and the caller's progress after return.
- Run success, first failure and second failure. Arrange a failure payload
  that is also a valid data byte. Keep the hand-written routine as the
  comparison for subsequent slices.
- Make the standalone cases in [CIO](../../tools/vm-runtime-tests/tests/cio.rs),
  [checksum](../../tools/vm-runtime-tests/tests/io_result.rs) and
  [Koala](../../tools/vm-runtime-tests/tests/koala.rs) individually selectable
  for MIR6502 where they share mode or runtime loops. Retain existing CI
  coverage. Record the current standalone viewer sizes and cycles before
  changing the library.

**Exit check.** The reference passes on MIR6502 at `-O2` and `-Os`. A test
failure identifies the read that ran unexpectedly or the result that changed.

### 2. Parse the two forms and protect compatibility

- Add a distinct token for bare `?` in [the lexer](../../src/lexer.rs).
  Preserve quoted characters, escapes, comments and machine source. Add the
  postfix form near call, index, field and dereference in
  [`ExprParser::parse_prefix`](../../src/parser.rs). Update expression-end
  detection, statement collection and printing. Preserve the operator span.
- Represent a checked statement separately from a discarded call. Test
  `Next()?+1`, a checked indexed element, pointer dereference, parentheses,
  adjacent statements on one line and a check in a multiline guard.
- Parse contextual `ON type(name) statement` in the routine prologue after
  locals and initial `USE ALL FROM` openings. Use the existing type parser
  and consume one complete statement, including a block or exhaustive
  `CASE`. Retain its own span and scope identity. Keep `on=1`, `On(x)`
  and `Switch.ON` legal.
- Cover the new [AST](../../src/ast.rs) forms in visitors and printers.
  Check malformed headers and misplaced or nested declarations.
- Gate both forms using the resolved language profile, target and backend.
  The classic backend also uses `SemanticOptions::modern()`. Share one capability
  check between [the compiler API](../../src/compiler/mod.rs) and
  [the emit CLI](../../src/cli.rs), including source-selected settings.
  Report unsupported use at the first feature span before lowering loses
  that information. Cover legacy, classic and native requests with diagnostic
  tests. Keep SemIR and NIR inspection available for modern MIR6502.

**Exit check.** Parser tests preserve statement boundaries with LF and CRLF.
Modern syntax that lacks lowering reports a focused diagnostic. Existing
programs using `ON` as an identifier keep their meaning.

### 3. Deliver automatic forwarding end to end

- Resolve a result shape from [concrete variant facts](../../src/semantic/variants.rs)
  after generic instantiation. Require exactly `OK` with zero or one field
  and `ERROR` with one field. Accept `FAILED` in place of `ERROR` for existing
  variants. Match names case-insensitively. Record the owner, constructor
  IDs, field IDs and canonical payload types at the check
  site using the existing `ExpressionSite` convention. Repeated analysis
  must reuse these identities. Never infer a tag from declaration order.
- Start with a scalar success in a `LET` initializer and a nullary success
  as a statement in a `FUNC`. Require an eligible enclosing result with the
  same canonical failure type. Resolve its own failure constructor and layout.
  Accept aliases. Reject numeric widening, unrelated nominal types, wrong
  arities, an ignored success value and use of a nullary success as a value.
- Lower both forms through the SemIR sequence above. Reuse caller-owned
  aggregate result storage, ordinary checked construction and return
  handling. Verify that an invalid tag follows the terminal fault path.
- Add a checked version beside the reference routine from slice 1. Inspect
  printed SemIR and add a focused NIR fixture for the two reads. Verify
  NIR before and after optimization. A failed read must have no edge to
  the second read or the successful return. A successful check alone
  cannot establish that the enclosing function always returns.

**Exit check.** Compare both programs on standalone MIR6502 at both goals,
including the actual result tag and both word bytes. This is the first milestone.

### 4. Resolve routine-local handlers

- Register handlers after resolving the routine's declarations and initial
  openings. Use a routine-local map keyed by canonical error type. Resolve
  a matching handler before automatic forwarding. A `PROC` needs a handler
  for every checked error type. Diagnose duplicate aliases at both headers
  and report unmatched error and return types at `?`.
- Analyze the handler once in a child scope. Bind the error as an immutable
  snapshot using the existing [binding rules](../../src/semantic/let_binding.rs).
  Preserve declaration-site lookup across later shadowing. Keep the binding
  private to its body. Reject a nested handler, a check inside a handler,
  an escape to a surrounding loop and any path without a routine return.
- Check reads of locals against initialization on **every** incoming failure
  path. Intersect facts at branches, account for zero-trip loops and exclude
  pending assignments. A check before initialization defeats a later safe
  site. If initialization cannot be established, diagnose the read and
  identify the relevant site. Keep this analysis scoped to handler reads.
- Lower the failure path with the captured payload and resolved body.
  Reuse lexical identities and ordinary returns. Start with direct expansion
  at each failure site. Measure repeated bodies before adding shared blocks.
  Include handler-only calls and data in reachability and effect walks.

**Exit check.** Test `ON BYTE(status) RETURN`, a converting `FUNC`, two
different error types, a handler overriding legal forwarding and an
exhaustive handler `CASE`. Check repeated sites, caller/callee isolation
and the absence of handler effects on successful entry.

### 5. Preserve evaluation order in nested expressions

- Extend the same lowering to calls, returns, arithmetic, casts, indexes,
  computed addresses, right-hand sides and constructor arguments.
  Capture an indirect callee, earlier operands and computed destination
  addresses once before the next check. Use the existing ordered call
  preparation and private places. Delay the enclosing call or store until
  every required check succeeds.
- For nested checks, use a typed SemIR expression containing resolved
  preparation statements and a success value. Follow the evaluation-point
  precedent in [selection lowering](../../src/nir/lowerer/selection.rs).
  In the [NIR builder](../../src/nir/lowerer.rs), lower the preparation
  at the current block and consume the value only on the continuing path.
  Return and fault blocks never supply a dummy join argument. Update
  [SemIR traversal](../../src/semantic/ir/walk.rs), effect summaries,
  flow facts, printers and dependency collection in the same slice.
- Keep checks inside the selected branch, short-circuit operand, repeated
  loop test or matching guard. Preserve eager value operators. Evaluate
  a guard check after binding the successful pattern. A failed check
  returns from the routine instead of trying the next arm.
- Reject checks in constants, static initializers and unevaluated operands,
  including indexes inside `SIZEOF`. Reject writing to a checked snapshot
  or taking its address. Check statically skipped source for type errors.

**Exit check.** Trace `Draw(Advance(),Next()?,Tail())` and two checks in
one expression. Fail each independently. Verify volatile read counts,
skipped calls, an unchanged destination, the caller's continuation and
stack pointer after repeated calls. Exercise the same cases with an inline
callee and confirm that an early return exits only that callee.

### 6. Cover aggregate payloads and invalid data

- Extend success snapshots and failures to records and nested variants,
  including concrete generic instances, and exercise other payload types
  supported by ordinary variant bindings. Use `CASE ReadByte(channel)? OF`
  to distinguish successful EOF from a failed read.
- Keep active nested validation before exposing a payload. Invalid outer
  or active inner tags must trigger Atari `Error(105)` even with a returning
  error vector. Neither an `ON` handler nor a successful continuation may
  run. Ignore inactive bytes when checking variant meaning.
- Test aliasing, old-value reads and a failure in a later constructor field.
  Preserve overlap checks and write the tag last during construction.
  Check that earlier I/O effects remain visible while the pending
  replacement leaves its destination untouched.

**Exit check.** Match the explicit checksum on empty input, binary data
including `$88`, and a closed channel. Verify that raw and optimized NIR have
a successful tag check on every path to the corresponding payload read.
Update [semantic invariants](../SEMANTIC_INVARIANTS.md) with the delivered
contract and retain the [NIR boundary](../NIR_TARGET_SHAPE.md).

### 7. Add the typed CIO adapters

- Add `ReadStatus`, `ReadValue<T>`, `NextByte`, `ReadExact`
  and `SkipExact` to [ATARI.CIO](../../embedded/modules/atari/cio.act).
  Retain the existing flag API and the three-way `BGet` and `ReadBlock`
  results. Capture the reader's error immediately. Test the adapters
  first with explicit matches, then with checked calls.
- Exercise zero-length requests, a one-byte buffer, refills, EOF with
  data, partial copies, a device error and separate readers. Verify the
  copied prefix, reader position and CIO request counts. Ensure an unused
  adapter cannot silently change the cost comparison for existing clients.

**Exit check.** A marked `BGet` or flag-returning `SkipBytes` is rejected
with the correct type diagnostic. Compare unchanged clients before and after
adding the adapters to expose any increase in linked library code.

### 8. Qualify Koala and publish the language reference

Keep [the original reader](../../samples/graphics/koala/koala.act) as the
baseline. Compare these standalone builds on the same compiler, origin,
optimization goal, buffer size and input.

| Build | Purpose |
| --- | --- |
| Existing flag API | Measure the original program and any change from linking the adapters. |
| Typed calls with explicit `CASE` | Measure adapter and result representation costs. |
| Identical typed calls with `?` and `ON` | Isolate the language lowering cost. |

Start with the header and skip in `ReadPicture`. Measure `ReadRun` and
`ReadLength` separately. Keep the extended-length read strategy identical
within each pair. The [earlier measurements](TYPED_ERROR_PROPAGATION_DESIGN.md#what-the-typed-reads-cost-on-the-6502)
also changed the number of reads. They cannot establish the cost of `?`.

- Record XEX bytes, temporary storage, compilation time and VM cycles to
  the same `WaitForKey` stop on MIR6502 at `-O2` and `-Os`. Check all 7,680
  screen bytes, palette, guard bytes and CIO observations against the reference.
- Cover raw and both RLE layouts, a length split across refills, malformed
  runs, truncation, open failure, read failure and close failure. Inject
  both a decode and close failure. Verify `LoadPIC` closes exactly once
  after a successful open, preserves the first error and installs the
  palette only on complete success.
- Keep the flag-based hot loop until the measurements justify a switch.
  Investigate differences from equivalent explicit matches before changing
  examples. Publish the MIR6502 scope, syntax, diagnostics, cleanup rules
  and examples in the [variant tutorial](../tutorials/VARIANTS.md) and
  [manual](../../manual/contents.md).
  Mark language support separately from any sample migration.

## Validation during implementation

Use focused tests while developing each slice. Give the new integration
and VM targets the name `typed_error_propagation`. After they exist, run
the relevant targets from the repository root.

```sh
cargo test --locked --test typed_error_propagation
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test typed_error_propagation --test io_result --test cio --test koala -- mir6502_standalone
```

Name MIR6502 standalone VM cases so the filter selects them and verify the counts.
Keep local runtime validation standalone-only. Retain the full CI matrix.
For shared semantic, lowering, verifier or printer changes, follow the
[repository checks](../../AGENTS.md), including `cargo test nir_fixtures_match_snapshots`
and `cargo run --bin actionc-nir-sweep -- fixtures/nir`. The unfiltered
`cargo test` gate includes cartridge cases and belongs in CI under this
local runtime restriction. Check new fixtures with LF and CRLF through
the actual parser or loader. Keep binary pictures and ATASCII byte-exact.
Explain any intentional IR snapshot changes and keep unrelated fixtures stable.
