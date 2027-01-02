# Option and Result for modern Action!

**Bundled with actionc for modern Atari MIR6502.** Import
[`OPTIONS`](../../embedded/modules/options.act) or
[`RESULTS`](../../embedded/modules/results.act) explicitly. Each exports one
public variant and six operations. See the [examples](../../samples/option-result/README.md),
[implementation plan](OPTION_RESULT_LIBRARY_IMPLEMENTATION_PLAN.md)
and [standalone measurements](OPTION_RESULT_LIBRARY_RESULTS.md).
[Generic routines](GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_DESIGN.md)
and [typed error propagation](TYPED_ERROR_PROPAGATION_DESIGN.md) provide
the language support.

## A byte, a digit and a read error

A reader can successfully consume a character that is not a digit. A
digit can have value zero. If the read fails, the caller needs the reason.
Returning `Result<Option<BYTE>,CIO.IOError>` preserves all three answers.

```action
MODULE DIGITS
USE OPTIONS AS O
USE RESULTS AS R
USE ATARI.CIO
USE ATARI.CIO.BUFFER AS Buf

O.Option<BYTE> FUNC Digit(BYTE ch)
  IF ch<'0 OR ch>'9 THEN RETURN(O.Option<BYTE>.NONE) FI
RETURN(O.Option<BYTE>.SOME(ch-'0))

PUBLIC R.Result<O.Option<BYTE>,CIO.IOError> FUNC ReadDigit(Buf.Reader POINTER input)
  LET ch=Buf.ReadByte(input)?
RETURN(R.Result<O.Option<BYTE>,CIO.IOError>.OK(Digit(ch)))

ENDMODULE
```

| Input | Result | What happened |
| --- | --- | --- |
| Character `0` | `OK(SOME(0))` | A digit was consumed. Zero is a valid value. |
| Character `A` | `OK(NONE)` | A byte was consumed. The caller can continue scanning. |
| End of file | `ERROR(CIO.IOError.END_OF_FILE)` | No byte was available. `Digit` never ran. |
| Device error | `ERROR(CIO.IOError(status))` | The outer failure carries the original CIO reason. |

[`Buf.ReadByte`](../../embedded/modules/atari/cio/buffer.act) returns
`CIO.Value<BYTE>`. Its error payload is exactly `CIO.IOError`, so
`?` can construct the enclosing function's failure even though the two
success types differ. The [digit sample](../../samples/option-result/main.act)
uses `GetD` for a single character and the same error type.

## Public types and names

| File | Module | Declaration |
| --- | --- | --- |
| `options.act` | `OPTIONS` | `PUBLIC TYPE Option<T>=VARIANT [NONE SOME [T value]]` |
| [`results/types.act`](../../embedded/modules/results/types.act) | `RESULTS.TYPES` | `PUBLIC TYPE Result<T,E>=VARIANT [OK [T value] ERROR [E error]]` |
| `results/types.act` | `RESULTS.TYPES` | `PUBLIC TYPE Status<E>=VARIANT [OK ERROR [E reason]]` |
| `results.act` | `RESULTS` | `PUBLIC TYPE Result<T,E>=RT.Result<T,E>` |

`RT` names the type-only module `RESULTS.TYPES`. It also works with
explicit `CASE` on the optimized classic backend.

Use `USE OPTIONS AS O` and `USE RESULTS AS R`. The modules are independent.
A program can use either one alone. Qualify calls such as `O.Map` and
`R.Map` to avoid collisions. Use ordinary constructors with all type
arguments, including `O.Option<CARD>.NONE` and
`R.Result<CARD,BYTE>.ERROR(8)`. Qualifying the constructors also avoids
a collision between `ERROR` and the built-in `Error` routine.

The [contextual member syntax](MODERN_EXPRESSION_AND_TYPE_SYNTAX_DESIGN.md#contextual-member-syntax)
uses a leading dot at each level in both `RETURN(.OK(.SOME(7)))` and
`WHEN .OK(.SOME(n)) THEN`. The qualified forms remain valid.

Choose `Option<T>` when an absent value is an expected answer and no
explanation is needed. Choose `Result<T,E>` when callers must be able to
distinguish failure from success and inspect a reason. Keep a domain
variant when its alternatives describe different actions, as in the
[Koala decoder's](../../samples/graphics/koala/koala.act) literal and
repeat runs.

## Operations

The first argument is always the input value. The tables use `A → B`
for an ordinary typed `B FUNC POINTER` with one `A` parameter. The second
argument is a callback or a fallback value. Predicates take only the input.
Type parameters follow the input type's order, with the new type last.

### OPTIONS

| Routine | Second argument | Returns | On `SOME(x)` | On `NONE` |
| --- | --- | --- | --- | --- |
| `Map<T,U>` | `f: T → U` | `Option<U>` | `SOME(f(x))` | `NONE` |
| `AndThen<T,U>` | `f: T → Option<U>` | `Option<U>` | `f(x)` | `NONE` |
| `Filter<T>` | `keep: T → BYTE` | `Option<T>` | Keep `SOME(x)` for any nonzero answer, otherwise `NONE` | `NONE` |
| `UnwrapOr<T>` | `fallback: T` | `T` | `x` | `fallback` |
| `IsSome<T>` | — | `BYTE` | `1` | `0` |
| `IsNone<T>` | — | `BYTE` | `0` | `1` |

### RESULTS

| Routine | Second argument | Returns | On `OK(x)` | On `ERROR(reason)` |
| --- | --- | --- | --- | --- |
| `Map<T,E,U>` | `f: T → U` | `Result<U,E>` | `OK(f(x))` | `ERROR(reason)` |
| `AndThen<T,E,U>` | `f: T → Result<U,E>` | `Result<U,E>` | `f(x)` | `ERROR(reason)` |
| `MapError<T,E,F>` | `g: E → F` | `Result<T,F>` | `OK(x)` | `ERROR(g(reason))` |
| `UnwrapOr<T,E>` | `fallback: T` | `T` | `x` | `fallback` |
| `IsOk<T,E>` | — | `BYTE` | `1` | `0` |
| `IsError<T,E>` | — | `BYTE` | `0` | `1` |

`Map` wraps the callback's answer once. `AndThen` returns the callback's
answer directly. For example, given an optional byte and `Digit` above,
`O.Map(ch,@Digit)` preserves the distinction between no byte and a byte
that failed the digit test. Its type is `O.Option<O.Option<BYTE>>`.
`O.AndThen(ch,@Digit)` collapses both outcomes to `NONE`. Use it when that
distinction is irrelevant.

`R.AndThen` preserves the error type. It stops at the first failure,
including one returned by the callback. Use `R.MapError` to translate a
reason explicitly before composing operations with different error types.
`R.UnwrapOr` discards the reason. Use `CASE` instead when the caller
needs to inspect it.

With pure callbacks, mapping the identity preserves the input. Applying
`AndThen` to `SOME(x)` or `OK(x)` gives the callback's result directly.
Grouping three operations either way preserves the final value or the
first failure. These rules describe values. An expression supplying a
callback or a fallback can still have effects.

## Calls and control flow

In a typed callback position a routine name supplies its address. For
`src` of type `R.Result<BYTE,BYTE>` and `CARD FUNC Score(BYTE digit)`,
`src |> R.Map(Score)`, `R.Map(src,@Score)` and
`R.Map::<BYTE,BYTE,CARD>(src,@Score)` request the same specialization.
Another callback with that signature reuses it. A generic callback
requires explicit type arguments, as in `Convert::<BYTE,CARD>`.

Arguments are evaluated once, left to right. The selected callback runs
exactly once on the indicated branch and zero times on the other branch.
Evaluating an expression that supplies the callback can itself have effects.
`O.UnwrapOr(key,ReadKey())` **always calls `ReadKey()`**, even when `key`
contains a value. Use `CASE` for a fallback that must run only on absence
or failure. The first release has no lazy fallback or unchecked `Unwrap`.

These two library bodies illustrate the difference between
recovering locally and forwarding a failure.

```action
PUBLIC Option<U> FUNC AndThen<T,U>(Option<T> input Option<U> FUNC POINTER next(T item))
  CASE input OF
    WHEN Option<T>.SOME(x) THEN RETURN(next(x))
    WHEN Option<T>.NONE THEN RETURN(Option<U>.NONE)
  ESAC
```

```action
PUBLIC Result<U,E> FUNC AndThen<T,E,U>(Result<T,E> input Result<U,E> FUNC POINTER next(T item))
  LET x=input?
RETURN(next(x))
```

The `?` inside `AndThen` returns from `AndThen` alone. A caller that wants
early return must apply its own `?`. An exact `ON E(reason)` handler takes
precedence over forwarding. In an option-returning function,
[checking an option](MODERN_EXPRESSION_AND_TYPE_SYNTAX_DESIGN.md#propagating-absence)
yields the value or returns the function's own `.NONE` without a handler.
When a routine owns a resource, save the outcome, perform cleanup, then decide
whether to propagate it. [`FirstDigit`](../../samples/option-result/main.act)
shows this pattern for an open CIO channel.

## Representation and interoperability

* Use the [ordinary variant layout and validity rules](../tutorials/VARIANTS.md).
  On Atari, `Option<BYTE>` occupies two bytes and `Result<CARD,BYTE>`
  occupies three. A zero-filled tag is invalid. Construct `NONE` explicitly.
  Invalid active tags still raise `Error(105)`. No helper treats corruption
  as absence or converts it to a recoverable failure.
* Values copy by value. Pointers share their pointees. The library owns no
  heap, global state or `OWN` cells. Existing payload restrictions and
  routine-static re-entry limits apply. Keep callbacks out of active
  recursion through the same specialization.
* Type identity follows the declaration. Two aliases of `OPTIONS` share
  one type. [`STACKS.Option`](../../samples/generic-routines/stacks.act)
  is a different type, even with identical fields. The
  [score stack](../../samples/option-result/stack.act) imports
  `OPTIONS`, returns `O.Option<T>` from `Pop` and uses `O.Map`.
  Existing APIs can match and reconstruct the destination value explicitly.
* Use `OK` and `ERROR` consistently with the [generic types sample](../../samples/generic-types.act)
  and [ATARI.CIO](../../embedded/modules/atari/cio.act). `CIO.Result` is
  `RT.Status<CIO.IOError>` with a nullary `OK`. `CIO.Value<T>` is an alias
  of `R.Result<T,CIO.IOError>`, so `R.Map` and `R.AndThen` accept checked
  values directly. Either form can forward a `CIO.IOError`.

## Qualification and cost

The [standalone VM tests](../../tools/vm-runtime-tests/tests/option_result.rs)
exercise all twelve operations at `-O2` and `-Os`. They check callback
counts and fallback effects separately from the identity and grouping
rules for pure callbacks. The CIO example distinguishes zero, absence,
end of file and device errors. A failed read skips conversion. A successful
open always has a matching close.

The [cost comparison](OPTION_RESULT_LIBRARY_RESULTS.md) measures the calls,
intermediate values and tag checks left after optimization. For a tight
filter-and-score loop, a single `CASE` is cheaper than `Filter` followed by
`Map`. Sequential `?` is the smallest of the tested two-step programs.
`MapError` matches a handwritten converter taking the same function pointer.
