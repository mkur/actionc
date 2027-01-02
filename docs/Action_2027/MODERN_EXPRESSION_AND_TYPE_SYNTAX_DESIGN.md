# Type aliases and expression syntax for modern Action!

**Implemented in modern Action!** The [score example](../../samples/option-result/score.act)
uses all nine features on Atari MIR6502. See the
[implementation plan](OPTION_RESULT_SYNTAX_IMPLEMENTATION_ORDER.md) and
[standalone measurements](OPTION_RESULT_LIBRARY_RESULTS.md#type-aliases-and-expression-syntax)
for comparisons with the explicit forms.

A programmer should be able to name a type once, use its members where the
type is known and read a sequence of calls in execution order. Keep early
returns visible at the point of use. Resolve the shorter spellings during
compilation so the Atari pays for the same operations as the explicit program.

## A digit read from CIO

The [file reader](../../samples/option-result/main.act) gives a short
name to `R.Result<O.Option<BYTE>,CIO.IOError>`. Here the caller supplies
an initialized reader and the program also scores the digit.

```text
MODULE DIGITS
USE ATARI.CIO
USE ATARI.CIO.BUFFER AS Buf
USE OPTIONS AS O
USE RESULTS AS R
USE Result FROM RESULTS
USE SYS

TYPE MaybeDigit=O.Option<BYTE>
TYPE Checked<T>=Result<T,CIO.IOError>

MaybeDigit FUNC Digit(BYTE ch)
  IF ch<'0 OR ch>'9 THEN RETURN(.NONE) FI
RETURN(.SOME(ch-'0))

Checked<MaybeDigit> FUNC ReadDigit(Buf.Reader POINTER input)
  LET ch=Buf.ReadByte(input)?
RETURN(.OK(Digit(ch)))

O.Option<CARD> FUNC Points(MaybeDigit item)
  LET n=item?
RETURN(.SOME(CARD(n)*100))

Checked<O.Option<CARD>> FUNC ReadScore(Buf.Reader POINTER input)
  USE ALL FROM R
RETURN(ReadDigit(input) |> Map(Points))

PUBLIC PROC ShowScore(Buf.Reader POINTER input)
  CASE ReadScore(input) OF
    WHEN .OK(.SOME(n)) THEN SYS.PrintCE(n)
    WHEN .OK(.NONE) THEN SYS.PrintE("No digit")
    WHEN .ERROR(e) THEN
      CASE e OF
        WHEN .END_OF_FILE THEN SYS.PrintE("End of file")
        ELSE SYS.PrintBE(BYTE(e))
      ESAC
  ESAC
RETURN
ENDMODULE
```

| Input | Does `Points` run? | Result of `ReadScore` |
| --- | --- | --- |
| Character `7` | Once | `.OK(.SOME(700))` |
| Character `0` | Once | `.OK(.SOME(0))` |
| Character `A` | Once, returning early at `item?` | `.OK(.NONE)` |
| End of file | No | `.ERROR(.END_OF_FILE)` |
| Device error 134 | No | `.ERROR(.INVALID_CHANNEL)` |

`.ERROR(e)` binds the [`CIO.IOError`](../../embedded/modules/atari/cio.act)
code. The inner `CASE` uses this enum to resolve `.END_OF_FILE`.
Its `ELSE` also handles device codes that have no declared name.

## Type identity

Allow a type reference on the right of `TYPE Name=...` wherever a type
declaration is legal. Keep existing record, enum, union and variant
definitions nominal. An alias gives an existing type another spelling.

```text
TYPE PlayerId=BYTE
TYPE ScreenBuffer=BYTE POINTER
TYPE ByteStack<CONST BYTE N>=Stack<BYTE,N>
TYPE InputStack=ByteStack<16>
```

Given the [stack template](../../samples/generic-routines/stacks.act),
`InputStack`, `ByteStack<16>` and `Stack<BYTE,16>` denote one type.
Calling the same generic routine through any of them selects one instance
and one set of `OWN` variables. A separately declared record with identical
fields remains distinct. Likewise `PlayerId` accepts a `BYTE` directly.

Resolve the alias body in its defining scope. Resolve supplied type and
constant arguments in the caller's scope using the existing
[generic parameter rules](GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_DESIGN.md).
Substitute before matching formal types. Use the underlying identity for
layout, assignment, callback signatures, constructors, patterns and `ON`
selection. Keep the alias spelling and definition site for diagnostics.

Check arity, argument kinds, bounds and visibility. A public alias must
respect the same visibility rules as a public signature. Allow finite
nesting such as `Checked<Checked<BYTE>>`. Reject cycles through alias
definitions, including `TYPE Loop<T>=Loop<O.Option<T>>`, and report the
chain. Recursive records reached through pointers keep their existing rules.

## Imports and local scope

Header imports establish module dependencies. A local opening uses an
existing binding and never loads a module.

| Form | Effect |
| --- | --- |
| `USE RESULTS AS R` | Introduce the module alias `R`. |
| `USE Result FROM RESULTS` | Introduce just the public type template `Result`. |
| `USE ALL FROM R` inside a routine | Make public members of `R` visible from here to the end of the routine or enclosing `BEGIN` block. |

Use the [module system's](MODULE_SYSTEM_DESIGN.md) public symbol identities.
In the example, both imports and the local opening reach the same `Result`.
Coalesce identical declarations. Diagnose collisions between distinct
declarations, including `Map` from `OPTIONS` and `RESULTS`, at the opening.
Preserve existing shadowing, qualification and local variant openings.
Importing a type alone introduces no bare constructors.

Start selective imports with one public type per clause. The same lookup
can later support routines, constants and storage. Multiple names and
renaming can be considered separately.

## Contextual member syntax

**A leading dot selects a member of the expected concrete type.** Use it
at every level where context supplies the qualifier, for both expressions
and patterns. This applies equally to library types and user-defined types.

In `.OK(.NONE)` the inner pattern tests for absence. In `.OK(item)` the
name binds the entire option, including a possible `SOME`. Keeping the dot
in patterns lets a reader tell these operations apart and ensures a
misspelled member can never silently become a binding.

```text
TYPE RunState=ENUM [Idle Running Stopped]
RunState mode

PROC Stop()
  CASE mode OF
    WHEN .Running, .Idle THEN mode=.Stopped
    ELSE RETURN
  ESAC
RETURN
```

- A function result, assignment destination, annotated `LET` or known
  parameter supplies the expected type. For example, `LET MaybeDigit d=.NONE`
  is sufficient. Diagnose `LET d=.NONE` and suggest an annotation or
  `MaybeDigit.NONE`.
- In a `CASE` statement or expression, the selector supplies the type of
  each label. Each constructor field supplies the type of its nested
  expression or pattern. Resolve aliases before lookup. Check the exact
  member, payload arity and field types.
- Look up a dotted name only in that type. Reject `.NNOE` even with an
  `ELSE` arm. Preserve ordinary `Error(status)` calls, qualified names and
  [explicitly opened constructors](../tutorials/VARIANTS.md). The wildcard
  in `.OK(_)` discards the payload.
  The selector does not implicitly open any names.
- Preserve guards, reachability, exhaustiveness and immutable snapshots.
  [Enum labels](ENUM_AND_CASE_DESIGN.md) retain nominal identity and the
  possibility of unnamed byte values. A dotted spelling grants no new
  conversions or [selection result types](../tutorials/IF_CASE_EXPRESSIONS.md).

## Calls, callbacks and pipelines

The call in `ReadScore` has the same meaning as
`R.Map(ReadDigit(input),@Points)`. Resolve it in this order.

1. Insert the pipeline input as the first argument of the named call.
   Resolve the callee by ordinary lexical and module lookup.
2. Collect generic arguments from independently typed values and callback
   signatures. `ReadDigit` fixes `T=MaybeDigit` and `E=CIO.IOError`.
   `Points` confirms `T` and fixes `U=O.Option<CARD>` in
   [`Map<T,E,U>`](../../embedded/modules/results.act).
3. Check context-dependent arguments against the concrete signature.
   Neither a dotted member nor the expected result of the call supplies
   missing generic arguments. For example, `R.Map(.OK(.NONE),Points)`
   still lacks an error type. Supply explicit type arguments or a typed
   input. Report conflicts at the arguments before lowering.

A bare named routine can stand for its address in a routine-pointer
parameter position. Preserve `@Points`, existing pointer values and
ordinary calls such as `Points(item)`. A generic callback still requires
explicit specialization. Check its complete signature and calling
convention. The callback address stays a value argument.

`|>` has the lowest binary precedence and groups left to right.
`x |> F(a) |> M.G(b)` means `M.G(F(x,a),b)`. Initially require a call
on the right, including `F()` for a unary stage. Allow qualified names
and explicit specializations. Write `x? |> F(a)` to check the input and
`(x |> F(a))?` to check the result. Diagnose `x |> F(a)?` and suggest
parentheses around the pipeline.

Evaluate the input once before the other arguments, in ordinary
[left-to-right order](../SEMANTIC_INVARIANTS.md#evaluation-order).
A failed `?` skips the remaining evaluation.
A value carrying an error still enters the next call. The library decides
whether to invoke a callback. In particular,
`item |> O.UnwrapOr(ReadKey())` always evaluates `ReadKey()`.

## Propagating absence

Extend [typed propagation](TYPED_ERROR_PROPAGATION_DESIGN.md) on modern
Atari MIR6502. A concrete option has exactly two alternatives, `SOME`
with one field and `NONE` with none. Match names case-insensitively
regardless of declaration order, tag numbers or defining module.

Evaluate the operand once. On `SOME`, yield the active value as a snapshot,
including zero. On `NONE`, construct the enclosing function's own `NONE`
and return immediately. The payload types may differ, as in `Points`.
Read no absent payload and invoke no `ON` handler. Reject an option check
in a procedure or a function whose result cannot represent absence.

Result checks give a matching `ON` handler priority over forwarding.
In `ReadDigit`, the operand has type `CIO.Value<BYTE>` and the function
returns `Checked<MaybeDigit>`. These are distinct variants. The function
can forward a failed read because the error type is exactly `CIO.IOError`
on both sides. Converting absence to an error or the reverse requires
an explicit decision in the program.

## Compiler boundaries and acceptance

Keep these additions in the modern profile. Preserve existing explicit
forms and target support. The parser records syntax and source spans.
Semantic analysis resolves names, type identities and calls. SemIR makes
evaluation order and early exits explicit. Apply the existing
[variant validity rules](../VARIANT_CASE_VALIDATION.md) at every depth.
Reuse validity established by construction and preserved by safe operations.
Where validity is uncertain, check the tag before using the payload or
entering an arm or handler. A corrupt tag faults even in an ignored field.

Lower to existing typed NIR operations. No backend needs to recognize an
alias, a pipeline, a dotted name or the library names `Option` and `Result`.
The syntax adds no runtime metadata, allocation or helper calls.

Compare the example with its fully qualified equivalent at `-O2` and `-Os`.
Use an exhaustive `CASE` in place of `item?` and call
`R.Map(ReadDigit(input),@Points)` directly in the reference program.
Check all five outcomes, reader and callback counts, evaluation order,
specialization counts and storage. Compare linked bytes and cycles with
the equivalent explicit calls in the same build. Investigate extra copies,
checks or calls. A pipeline carries the cost of the calls it expresses.
The [callback measurements](KNOWN_CALLBACK_FRAME_RESULTS.md) show where a
handwritten match can still be faster.
