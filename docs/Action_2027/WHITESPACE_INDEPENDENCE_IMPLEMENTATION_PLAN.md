# Whitespace independence in Action!

The implementation started from [8b51d3ea](https://github.com/mkur/actionc/commit/8b51d3eabe2b915fba1b722b857e2884f92e8162).
The [syntax reference](../SYNTAX_EXTENSIONS.md#source-layout-and-org)
describes the remaining line conventions. See the [CASE tutorial](../tutorials/IF_CASE_EXPRESSIONS.md#case-values)
for inline and wrapped values.

## Implementation results

All six slices are complete. The shared compiler checks passed in a clean
tree, including the NIR sweep over all 52 fixtures. All 28 tests in the
four VM targets passed. The seven focused integration targets also passed
in a separate checkout with CRLF sources. The checks below describe how
to repeat this verification.

The [fixture sweep](../../tests/nir_fixture_support/whitespace.rs) now checks
every in-scope gap directly. All 3,076 edits preserved the syntax tree on
both LF and CRLF inputs across the original 52 fixtures. This recovers the
338 CASE gaps and six block operand gaps. The remaining 22 gaps touch
structural BEGIN or END markers. The temporary failure inventory is gone.

The targeted audit compared 120 program pairs with both line endings.
All original programs compiled. The 104 pairs that compiled in both layouts
produced identical executable bytes. The other 16 edits affected a block
marker, a MODULE name, an ORG directive, an assembler boundary or an
annotation. The joined numeric ORG now produces a diagnostic in all three
Atari modes. No NIR snapshot required an update.

## Design contract

For valid Action! source, changing whitespace between tokens must preserve
the parse and program meaning whenever the lexer produces the same tokens
and the edit respects the explicit line conventions below. This includes
joining lines, wrapping an expression and changing indentation. Retain
physical positions for diagnostics, source maps and the documented exceptions.

These are equivalent layouts for a statement, assuming `key` and
`out` are bytes.

```action
CASE key OF WHEN 1,2 THEN out=7 ELSE out=3 ESAC
```

```action
CASE key OF
WHEN 1,2 THEN
  out=7
ELSE
  out=3
ESAC
```

The same rules apply to a value, including its guard and enclosing expression.
Here `ready` is a byte used as a condition.

```action
out=CASE key OF WHEN 1 TO 5 IF ready THEN 7 ELSE 3 ESAC
```

Keep the existing delimiters and the contextual meaning of `CASE`, `OF`,
`WHEN` and `ESAC`. Preserve existing profile gates, including the compatibility
diagnostic for modern `CASE` syntax. The parser owns token boundaries and
spans. Semantic analysis owns callable validity, typing, scopes, coverage
and evaluation order. Reuse the current AST, SemIR and NIR forms. No target
or optimizer change is expected.

| Construct | Retained convention and reason |
|---|---|
| [MODULE](MODULE_SYSTEM_DESIGN.md) | The first name on the MODULE line selects named syntax. A bare MODULE can precede a legacy declaration such as `Pair p`. |
| [BEGIN and END](LEXICAL_BLOCKS_IMPLEMENTATION_PLAN.md) | Keep structural markers on their own lines. With `TYPE Begin=[BYTE field]` in scope, `BEGIN END` can declare a variable named `End`. Two separate markers create a block. See the [delimiter design note](LEXICAL_BLOCK_DELIMITERS_DESIGN.md) for a case that changes memory writes. |
| `ORG` | One complete root placement directive per line. Diagnose misplaced or incomplete directives before code generation. |
| [Inline assembler](../../src/lexer.rs) | Keep the ASM header, assembly body and ENDASM terminator rules. Assembly has its own grammar. |
| Comments, annotations and literals | Preserve comment termination, source settings, literal contents and token boundaries. Never reflow embedded data or treat a newline inside a token as an ordinary gap. |

## Baseline and completion target

The audit changed one token gap at a time in the 52 Action! sources under
[fixtures/nir](../../fixtures/nir). The same results held for LF and CRLF.

| Outcome | Gaps |
|---|---:|
| Unchanged syntax tree | 2,732 |
| Parser rejected the edited source | 316 |
| Different tree followed by a compilation error | 50 |
| Total edits preserving tokens | 3,098 |

Of the 366 sensitive gaps, 338 involved `CASE`, six split operands inside
blocks, and 22 moved structural `BEGIN` or `END` markers. **Recover all 344
in-scope gaps and preserve the original 2,732.** On this corpus that means
3,076 equivalent parses and 22 explicitly classified exceptions. Check the
individual edits so that a new failure cannot cancel out a fix. These counts
describe the baseline revision only.

A separate audit of 120 targeted pairs found a silent origin change outside
this corpus. Keep the reproducer below in normal compiler tests. The
implementation must work from a clean checkout without local audit files.

## Slice 0 — Establish the regression tests

- Add a `whitespace_independence` test to the existing
  [NIR fixture target](../../tests/nir_fixtures.rs) with a helper in
  [its support module](../../tests/nir_fixture_support/). Reuse this test
  binary to keep the extra CI linking cost small.
  Read fixtures in stable order. Normalize host CRLF with
  `.replace("\r\n", "\n")` before deriving both LF and CRLF versions. Feed
  both forms through the real lexer and parser.
- For each pair of adjacent non-EOF tokens, edit only the intervening gap.
  Replace a line break and its indentation with one space, or insert a
  line break at a gap without one. Skip non-whitespace gaps. Keep only
  pairs with the same token kinds and payloads, including assembler text.
- Compare the full syntax trees after normalizing source locations alone.
  One approach is to align token spans and inline assembly source offsets
  with the original after checking the tokens, while retaining the edited
  line numbers. Separately test unmodified offsets through the CLI for
  diagnostics. Preserve syntax IDs, node order, names and literal values.
- Report the fixture, token position, edit, surrounding tokens and first
  diagnostic or tree difference. Classify exemptions by the construct and
  boundary involved. A whole file containing a block still needs coverage.
- Start with passing controls and a temporary inventory of known failing
  gaps by fixture and token pair. Fail on any new difference. Remove each
  inventory entry when its positive regression assertion passes. Run
  the exhaustive sweep at parser level and compile a small representative
  set of pairs. Avoid thousands of full backend compilations in CI.

**Exit check.** Reproduce the baseline on the audited revision. Include
ordinary IF statements and values, LET, declarations, generics, calls and
field access as controls. Confirm that comments after headers preserve
the next token and that intentional line conventions remain distinguishable.

## Slice 1 — Reject misplaced ORG and invalid executable calls

This source places the first XEX segment at `$4000` with default options.

```action
BYTE key,out
ORG $4000
PROC Main()
  out=key
RETURN
```

Joining the first two lines gives `BYTE key,out ORG $4000`. At the baseline,
compatibility and optimized modes silently emit at `$3000`. The MIR6502
pipeline panics in [NIR lowering](../../src/nir/lowerer.rs). The statement
parser consumes `ORG $4000` as a raw expression in a call statement.
[SemIR lowering](../../src/semantic/ir.rs) then constructs an indirect call
with an invalid target. `Foo $4000` reproduces the same invalid call path
independently of origin handling.

1. In [the parser](../../src/parser.rs), coordinate `is_org_directive_at`,
   `parse_org` and named-module prefix recognition. Require a complete
   expression on the directive line. Diagnose an unambiguous misplaced
   numeric directive at `ORG`, a missing address, trailing tokens and
   broken continuations. Preserve legitimate identifiers, including
   `Org()`, `Org=1`, fields and named types. Resolve ambiguous names through
   the existing declaration rules.
2. In [semantic analysis](../../src/semantic.rs), close the
   `validate_call_statement` fallback that lets a missing, raw or
   error-typed executable target through without a diagnostic. Check
   module-level and routine statements. Preserve valid bare calls,
   callable pointers, machine blocks and supported DEFINE expansion.
   Report the error before constructing executable SemIR. Keep the NIR
   materialization invariant intact.
3. Extend the [compiler API](../../tests/compiler_api.rs) and
   [CLI](../../tests/actionc_cli.rs) tests. Use fresh output paths. Check
   the API origin and the actual first XEX segment, a constant address,
   explicit override precedence, duplicate directives, included fragments,
   named modules and the ordinary identifier controls.

**Exit check.** In compatibility, optimized and MIR6502 modes, the valid
example honors `$4000`. The joined numeric directive and malformed call
both produce source diagnostics, with no executable, panic or fallback to
the default origin. An explicit origin override cannot hide invalid syntax.

## Slice 2 — Share CASE recognition and arm parsing

Refactor [statement CASE parsing](../../src/parser/case.rs) and
[selection parsing](../../src/parser/selection.rs) together. Preserve
today's accepted layouts in this slice. Isolate the existing line checks
so slice 3 can remove them in one change.

- Give `is_case_start_at` and `starts_selection` a shared recognition rule.
  At a statement or operand boundary, recognize a selector expression
  followed by contextual `OF` and a structural arm. Keep `Case(1) Of()`
  as two calls. Once the opener is unambiguous, diagnose a missing or
  malformed arm locally. Avoid falling back to an unknown type named `CASE`.
- Have the shared header parser return the next token position, patterns,
  optional guard and diagnostics. Reuse the label parser for lists, `TO`
  ranges, qualified names, generic arguments and nested constructors.
  Parse guards as expressions, so an inner `THEN`, `FI` or `ESAC` belongs
  to its own construct.
- Keep lookahead bounded. Probe without consuming caller tokens, emitting
  duplicate diagnostics or allocating scope IDs. In particular,
  `build_value_expr` currently probes every token with `starts_selection`.
  Avoid parsing the entire remaining expression at every probe. Preserve
  the 64-level limits on mixed selection expressions and nested patterns.
  Assign syntax IDs once when committing the parse.

**Exit check.** Existing positive and negative CASE tests still pass. Verify
nested IF and CASE values, variant binders and generic patterns. Malformed
input must make progress and leave the next routine or enclosing closer
available to its owner.

## Slice 3 — Accept inline and wrapped CASE layouts

Remove the physical-line requirements from the opener, arm headers,
guards, ELSE and ESAC in both parsers. Update declaration lookahead,
statement termination and selection operand collection in the same patch.
Keep the separate rules for structural `END`.

| At this point | Required behavior |
|---|---|
| After a selector or pattern | Accept breaks on either side of `OF`, commas, `TO`, guard `IF` and the matching `THEN`. |
| At a statement arm | Consume a statement list, including an empty one, up to the next structural `WHEN`, `ELSE` or `ESAC` at the current depth. ELSE stays optional. |
| At a value arm | Consume exactly one expression. Preserve required ELSE for integer and enum values and existing exhaustiveness rules for variants. |
| While an operand is required | Preserve uses such as `out=When` and `out=Esac` even when the name begins a line. |
| At the next statement boundary | Distinguish the call `When(1)` from the header `WHEN (1) THEN`. Keep `When=key` and `Esac()` legal inside arms. |
| After a closer | Resume the enclosing grammar, including `ESAC RETURN`, `ESAC FI`, `ESAC THEN`, `ESAC)`, commas and binary operators. |

Move four layout-only rejections into positive tests. In
[case_statements.rs](../../tests/case_statements.rs) these are
`WHEN 1 THEN value=2` and `ESAC RETURN`. In
[if_case_expressions.rs](../../tests/if_case_expressions.rs) they are
a result followed on its line by `WHEN 2 THEN` and the inline result
`WHEN 1 THEN 2`. Keep the other malformed cases negative, including missing
labels, missing THEN, a missing value, repeated ELSE, WHEN after ELSE,
missing ESAC, `ENDCASE` and excessive nesting.

**Exit check.** Recover the 338 CASE gaps. Test compact, expanded, mixed
and comment-separated forms. Include a parenthesized selector, nested
selection inside a guard, guarded wildcard, overlapping labels, a variant
payload binding and a following ordinary identifier call. Check one selector
evaluation, guard ordering, no fall-through and evaluation of only the
selected value. Preserve existing diagnostics for typing and exhaustiveness.
Use [the guard tests](../../tests/case_guards.rs) to distinguish a legal
unguarded fallback after a guard from illegal overlapping unguarded labels.

## Slice 4 — Finish pending operands inside lexical blocks

In this layout the baseline reports that block declarations must
precede statements. The declaration probe reads `key END` as a possible
type and variable.

```action
BYTE key,out
PROC Main()
  BEGIN
    out=
      key
  END
RETURN
```

In [statement collection](../../src/parser.rs), review
`is_statement_boundary`, `collect_statement_expr_tokens` and the target
collector together. Defer declaration lookahead while an operand or field
name is pending, including after assignment, a binary operator or a dot.
Recognize late declarations at a complete statement boundary regardless
of wrapping. The [DATA operand check](../../src/parser/data.rs) demonstrates
an existing use of operand context.

Restrict the bare-marker test to actual structural positions. Check a
wrapped `out=End` and calls with a line break before the parentheses in
`Begin()` and `End()`. Where the token sequence also has an existing valid
block interpretation, retain that interpretation and record the ambiguity
for the separate delimiter decision.

**Exit check.** Recover the six operand gaps. Test a final assignment,
a following assignment, a wrapped LET initializer and a split field access.
Keep the error for `BYTE late` following a completed statement. Preserve
shadowing, scope IDs, genuine named-type declarations and both interpretations
of `BEGIN END` described in the contract. Retain the 22 delimiter exceptions.

## Slice 5 — Document and qualify the change

Update the [CASE design](ENUM_AND_CASE_DESIGN.md),
[syntax reference](../SYNTAX_EXTENSIONS.md) and
[expression tutorial](../tutorials/IF_CASE_EXPRESSIONS.md) when the syntax
ships. Document ORG placement and the remaining line conventions. Keep
the separate block delimiter decision out of this change.

Run the relevant subset during each slice. The first command becomes
available in slice 0.

```sh
cargo test --test nir_fixtures whitespace_independence
cargo test --lib parser::
cargo test --test case_statements --test case_guards \
  --test if_case_expressions --test let_bindings
cargo test --test compiler_api --test actionc_cli
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test case_statements --test case_guards \
  --test if_case_expressions --test lexical_blocks
```

Use the cross-target cases in the shared tests for 6502, both 65816 targets
and 68000. For representative Atari pairs compare exact executable bytes
within each mode, runtime and origin. Exercise modern classic and MIR6502
with cartridge and standalone runtimes, including VM checks with side
effects. Retain compatibility-mode rejection of modern constructs. Compare
diagnostic locations against the actual edited source. Rebuild affected
embedded fixtures in an isolated CRLF checkout where needed.

Run the [shared compiler contract checks](../../AGENTS.md) before submitting
changes affecting semantic lowering or IR contracts.

```sh
cargo test nir_fixtures_match_snapshots
cargo run --bin actionc-nir-sweep -- fixtures/nir
cargo test
```

**Done when** the temporary inventory is empty, the sweep enforces
equivalence for every in-scope gap, every retained exception has a focused
compatibility test, and the origin and malformed-call regressions pass.
Previously valid programs must retain their verified IR and executable
behavior. Investigate any snapshot change and record its cause before
accepting it.
