# Implementation plan for type aliases and expression syntax

**Completed for modern Action!** See the
[language design](MODERN_EXPRESSION_AND_TYPE_SYNTAX_DESIGN.md) and
[standalone measurements](OPTION_RESULT_LIBRARY_RESULTS.md#type-aliases-and-expression-syntax).
The steps below give the acceptance criteria for each slice.
Use the bundled `OPTIONS` and `RESULTS` modules as examples. Implement each
feature for user-defined types and routines too. Keep each slice usable
with the existing explicit spellings and commit it with its focused tests.

## Contextual member syntax

**Decision.** Use a leading dot at every level where the expected type
supplies the qualifier. Keep implicit payload bindings and `_`. Slices 7
and 8 share [one lookup rule](MODERN_EXPRESSION_AND_TYPE_SYNTAX_DESIGN.md#contextual-member-syntax)
for expressions, patterns and enum labels.

| Source | Required interpretation |
| --- | --- |
| `RETURN(.OK(.SOME(7)))` | Construct both variants using the declared return type and its payload type. |
| `WHEN .OK(.SOME(n)) THEN` | Test both constructors and bind the inner value to `n`. |
| `WHEN .OK(.NONE) THEN` | Match only an absent option inside a successful result. |
| `WHEN .OK(item) THEN` | Bind the entire option, including a possible `NONE`. |
| `WHEN .OK(_) THEN` | Match either option and discard it. |
| `mode=.Idle` and `WHEN .Idle THEN` | Select the same member of the expected enum. |

Keep ordinary names case-insensitive. Preserve qualified names and
[explicit constructor openings](../tutorials/VARIANTS.md). A selector
never implicitly opens its type. Do not introduce `WHEN LET`, `SOME(LET n)`
or a capitalization rule for bindings.

## Delivery order

| Slice | Feature | First acceptance check |
| --- | --- | --- |
| 0 | Diagnostics and reference programs | Invalid callback and constructor expressions produce source diagnostics without a compiler panic. |
| 1 | Local module opening | Inside a routine or block, `USE ALL FROM R` makes `Map` available until the scope ends. |
| 2 | Implicit callback addresses | `R.AndThen(x,F)` infers the same specialization as `R.AndThen(x,@F)`. |
| 3 | Pipeline operator | `x \|> R.AndThen(F) \|> R.Map(G)` agrees with the nested calls, including side effects. |
| 4 | Selective type imports | `USE Result FROM RESULTS` brings in the type template and leaves `Map` out of scope. |
| 5 | Concrete type aliases | `TYPE MaybeDigit=Option<BYTE>` makes `MaybeDigit.SOME(7)` a value of the original type. |
| 6 | Generic type aliases | `TYPE Checked<T>=Result<T,BYTE>` makes `Checked<CARD>` share the underlying specialization. |
| 7 | Dotted constructors and enum values | `RETURN(.OK(.SOME(7)))` and `mode=.Idle` resolve like their qualified equivalents. |
| 8 | Dotted patterns and enum labels | `WHEN .OK(.SOME(n)) THEN` and `WHEN .Idle THEN` match like their qualified equivalents. |
| 9 | Option propagation with `?` | A function returning `Option<CARD>` can check an `Option<BYTE>` and return its own `NONE` early. |
| 10 | Combined examples and manual | Compare the score and CIO examples with explicit equivalents at `-O2` and `-Os`. |

The first three features deliver shorter calls. Slices 4–6 shorten type
signatures before slices 7–8 remove repeated types at construction and
matching sites. Slice 9 has a separate control-flow contract and can be
tested with qualified constructors as soon as slice 0 lands.

## 0. Establish the baseline

Keep explicit programs as controls throughout the work. Use `@F` and
`@G` in a chain of `R.AndThen` and `R.Map`. For the score example below
use fully qualified types, `R.Map(input,@Points)` and an exhaustive `CASE`
in `Points`. For the [CIO example](MODERN_EXPRESSION_AND_TYPE_SYNTAX_DESIGN.md#a-digit-read-from-cio)
start from the [explicit reader](../../fixtures/runtime/option-result/reader-explicit.act)
and call `R.Map(ReadDigit(input),@Points)`. Record output and call counts
before adding shorter spellings.

Exercise missing type evidence in a nested aggregate return, a mismatched
callback and an unresolved leading dot in a return or pattern. Stop on
semantic errors before lowering incomplete calls. Keep the existing
successful explicit specialization with a bare callback working. Update
each temporary rejection test when its syntax becomes valid.

## 1–3. Calls and pipelines

1. Extend [local variant opening](../tutorials/VARIANTS.md) to accept
   an existing module alias. Keep module loading in the header. Open only
   public names from that statement to the end of the routine or
   `BEGIN` block. Coalesce identical symbols. Diagnose conflicting
   `Map` declarations when both modules are opened together. Test sibling
   blocks, qualified access, and unchanged variant openings.
2. Recognize a named routine in a callback parameter position during
   [generic inference](../../src/semantic/routine_instances/inference.rs).
   Collect input and output types from its signature. Check the calling
   convention and report conflicts at the argument. Preserve `@F`, pointer
   variables and ordinary calls such as `F()`. Require explicit
   specialization of generic callbacks. Verify that two callbacks of
   the same signature still share one generic routine instance.
3. Give `|>` the lowest binary precedence and group left to right.
   Require a named call on the right, including `F()` for a unary stage.
   Translate `x |> F(a,b)` to `F(x,a,b)` before ordinary call checking.
   Evaluate the input once, before the other arguments. Test an effectful
   input, a failing `?`, qualified calls, explicit specializations and
   conditions ending in `THEN`. Distinguish `x? |> F()` from `(x |> F())?`
   and diagnose `x |> F()?`. Verify that `UnwrapOr` evaluates its fallback
   even on success and that `Map` skips its callback on failure.

## 4–6. Imports and transparent aliases

4. Import one public type per clause in the
   [module header](../tutorials/MODULES.md). Test a concrete type and a
   generic template. Import the public definition by identity
   before applying type arguments. Allow a separate qualified import of
   the same module. Check privacy, collisions, wrong arity and two
   import paths reaching one template. Importing a type alone introduces
   neither its constructors as bare names nor unrelated routines.
5. Add a type reference on the right of `TYPE Name=...` alongside the
   existing definitions. Resolve alias chains to the target identity for
   layouts, callback signatures, constructors, patterns and `ON` handlers.
   Cover scalar, pointer and aggregate aliases. Report cycles with the
   alias chain. Enforce public visibility and preserve distinct nominal
   types with equal layouts.
6. Resolve the alias body in its defining scope and supplied arguments
   in the caller's scope. Substitute type and constant parameters before
   matching a formal such as `Checked<T>`. Test `ByteStack<16>` against
   `Stack<BYTE,16>`, including wrong argument kinds and bounds. Accept
   `Checked<Checked<BYTE>>` and reject expanding cycles. Verify that
   equivalent spellings share one specialization and its `OWN` storage.

## 7. Dotted constructors and enum values

1. Parse a leading dot at the start of an operand. Retain the member
   span for diagnostics. Keep postfix field access, module qualification
   and qualified constructors working.
2. Resolve against the concrete expected type after expanding aliases.
   Take that type from a return, assignment, annotated `LET` or known
   parameter. Pass each declared payload type to its nested expression.
   Reuse existing constructor and enum identities. Check arity and field
   types, including two distinct enums that both declare `Idle`.
3. Defer dotted arguments during generic inference. Collect evidence from
   independently typed arguments and callbacks, then check the dotted
   arguments against the resulting signature. In the score example,
   `R.Map(.OK(.NONE),Points)` still lacks `E`, even inside a typed return.
   Test the successful call with a typed input or explicit specialization.

**Exit check.** Compare qualified and dotted forms in the same routine.
Keep ordinary `Error(status)` calls working alongside `.ERROR(status)`.
Diagnose `LET item=.NONE` at the member and suggest a type annotation or
qualification. Never search unrelated types for a matching spelling.

## 8. Dotted patterns and enum labels

1. Update [CASE arm recognition](../../src/parser/case.rs). Today a dot
   following `WHEN` can continue an ordinary name. Recognize a dotted
   label from the arm header while preserving `When.field` and `When(1)`
   in statement bodies. Cover the first and subsequent arms, guards,
   comma-separated enum labels and [CASE expressions](../../src/parser/selection.rs).
2. Reuse slice 7 lookup with the selector type, then with each nested
   field type. Exercise `.ERROR(.ERROR(status))` where the two constructors
   have different owners. Pass resolved identities to the existing
   [coverage analysis](../../src/semantic/patterns.rs).
3. Test the patterns in the decision table independently. Check that
   `.OK(item)` captures an immutable, arm-local snapshot and `.OK(_)`
   discards it. Keep explicit openings working. Reject `.OK(.NNOE)` at
   the misspelled member even with an `ELSE` arm or a visible `NNOE`.

**Exit check.** Mixed qualified and dotted arms agree on duplicates,
guard order, reachability and missing cases. Enum labels keep nominal
identity and still allow unnamed byte values. A corrupt active nested
tag faults before the arm runs, including when its payload is ignored.

## 9. Option propagation with `?`

Extend [checked propagation](TYPED_ERROR_PROPAGATION_DESIGN.md) on
modern Atari MIR6502. In [semantic analysis](../../src/semantic/propagation.rs)
recognize exactly two alternatives, unary `SOME` and nullary `NONE`,
case-insensitively and in either order. Resolve the source and destination
independently. Record the destination's `NONE` constructor explicitly.

In [SemIR lowering](../../src/semantic/ir/aggregate/propagation.rs), evaluate
the operand once. Yield a snapshot on `SOME`. On absence, return the
destination's `NONE` immediately, with no error field access or `ON` call.
Preserve [tag validity checks](../VARIANT_CASE_VALIDATION.md) and existing
Result handler precedence and exact error forwarding.

**Exit check.** Cover `SOME(0)`, different payload types and tag orders,
skipped effects, invalid tags and malformed shapes. Reject implicit
conversion between absence and a Result error in either direction.
Update two existing rejections to distinguish a valid option from an
invalid use of `?`.

- In the [option tests](../../tests/option_result.rs), keep `LET x=key?`
  in a `PROC` invalid and explain the required return type.
- In the [propagation tests](../../tests/typed_error_propagation.rs),
  move `NONE SOME [BYTE value]` out of the malformed shapes table. Test
  it in an option-returning function and retain the rejection of a
  standalone `result?` statement that discards its value.

## 10. Qualify the combined syntax

The [score example](../../samples/option-result/score.act) exercises all
nine features. The two imports from
`RESULTS` deliberately test that the same public type can be reached twice.

```text
MODULE SCORES
USE RESULTS AS R
USE Result FROM RESULTS
USE Option FROM OPTIONS
USE SYS

TYPE MaybeDigit=Option<BYTE>
TYPE Checked<T>=Result<T,BYTE>

Option<CARD> FUNC Points(MaybeDigit digit)
  LET n=digit?
RETURN(.SOME(CARD(n)*100))

Checked<Option<CARD>> FUNC Score(Checked<MaybeDigit> input)
  USE ALL FROM R
RETURN(input |> Map(Points))

PROC Show(Checked<MaybeDigit> item)
  CASE Score(item) OF
    WHEN .OK(.SOME(n)) THEN SYS.PrintCE(n)
    WHEN .OK(.NONE) THEN SYS.PrintE("No digit")
    WHEN .ERROR(code) THEN SYS.PrintBE(code)
  ESAC
RETURN

PROC Main()
  Show(.OK(.SOME(7)))
  Show(.OK(.SOME(0)))
  Show(.OK(.NONE))
  Show(.ERROR(42))
RETURN
ENDMODULE
```

Expect four lines, `700`, `0`, `No digit` and `42`. The first three calls
enter `Points` and the fourth skips it. Then run the
[CIO example](MODERN_EXPRESSION_AND_TYPE_SYNTAX_DESIGN.md#a-digit-read-from-cio)
with `7`, `0`, a non-digit, EOF and device error 134. Check one
`NextByte` call per input and no callback on either read failure.

Compare each program with its slice 0 control on standalone MIR6502 at
`-O2` and `-Os` using the same build and inputs. Verify output and call
order first. Measure linked bytes, private storage and cycles without
test counters. Check specialization counts and investigate extra copies,
checks or calls. Reuse the [VM harness](../../tools/vm-runtime-tests/tests/option_result.rs).
Update the manual and library examples with the accepted forms.

## Checks for each slice

Keep resolution, typing and propagation decisions in semantic analysis
and SemIR. Lower to existing concrete calls, constructor identities and
control flow. Preserve verifier-clean NIR and existing backend coverage.
Select focused compiler and standalone VM cases from the affected targets.

| Slices | Starting test targets |
| --- | --- |
| 0–3 | `option_result`, `local_variant_use`, `generic_routines`, `if_case_expressions` |
| 4–6 | `type_aliases`, `embedded_modules`, `generic_types`, `generic_parameters`, `generic_routines` |
| 7–8 | `type_aliases`, `variants`, `enum_types`, `case_statements`, `if_case_expressions`, `nested_patterns`, `case_guards`, `variant_case_validation` |
| 9–10 | `typed_error_propagation`, `option_result`, `variant_case_validation`, VM `cio` |

For example, run `python3 tools/test-standalone.py --test option_result`
and `python3 tools/test-standalone.py --vm --test option_result` for the
paired compiler and VM checks. Exercise LF and CRLF through the loader
when changing newline-sensitive fixtures. Follow the
[repository checks](../../AGENTS.md) for affected consumers. For shared
compiler contract changes also run `cargo test nir_fixtures_match_snapshots`,
`cargo run --bin actionc-nir-sweep -- fixtures/nir` and `cargo test`.
