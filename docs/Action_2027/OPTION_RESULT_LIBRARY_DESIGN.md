# Option and Result for modern Action!

**Proposed library for Atari MIR6502.** Use two ordinary Action! modules,
`OPTIONS` and `RESULTS`. Each owns one public variant and six operations.
Start with source files beside a sample in `samples/option-result/`. The
library needs no implicit import or new runtime service.
[Generic routines](GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_DESIGN.md)
and [typed error propagation](TYPED_ERROR_PROPAGATION_DESIGN.md) provide
the language support.

## A byte, a digit and a read error

A reader can successfully consume a character that is not a digit. A
digit can have value zero. If the read fails, the caller needs the reason.
Returning `Result<Option<BYTE>,CIO.ReadError>` preserves all three answers.

```action
MODULE DIGITS
USE OPTIONS AS O
USE RESULTS AS R
USE ATARI.CIO

O.Option<BYTE> FUNC Digit(BYTE ch)
  IF ch<'0 OR ch>'9 THEN RETURN(O.Option<BYTE>.NONE) FI
RETURN(O.Option<BYTE>.SOME(ch-'0))

PUBLIC R.Result<O.Option<BYTE>,CIO.ReadError> FUNC ReadDigit(CIO.Reader POINTER input)
  LET ch=CIO.NextByte(input)?
RETURN(R.Result<O.Option<BYTE>,CIO.ReadError>.OK(Digit(ch)))

ENDMODULE
```

| Input | Result | What happened |
| --- | --- | --- |
| Character `0` | `OK(SOME(0))` | A digit was consumed. Zero is a valid value. |
| Character `A` | `OK(NONE)` | A byte was consumed. The caller can continue scanning. |
| End of file | `ERROR(CIO.ReadError.END_OF_FILE)` | No byte was available. `Digit` never ran. |
| Device error | `ERROR(CIO.ReadError.ERROR(status))` | The outer failure carries the original CIO reason. |

[`CIO.NextByte`](../../embedded/modules/atari/cio.act) returns
`CIO.ReadValue<BYTE>`. Its error payload is exactly `CIO.ReadError`, so
`?` can construct the enclosing function's failure even though the two
result types have different owners and successful payloads.

## Public types and names

| File | Module | Declaration |
| --- | --- | --- |
| `options.act` | `OPTIONS` | `PUBLIC TYPE Option<T>=VARIANT [NONE SOME [T value]]` |
| `results.act` | `RESULTS` | `PUBLIC TYPE Result<T,E>=VARIANT [OK [T value] ERROR [E error]]` |

Use `USE OPTIONS AS O` and `USE RESULTS AS R`. The modules are independent.
A program can use either one alone. Qualify calls such as `O.Map` and
`R.Map` to avoid collisions. Use ordinary constructors with all type
arguments, including `O.Option<CARD>.NONE` and
`R.Result<CARD,BYTE>.ERROR(8)`. Qualifying the constructors also avoids
a collision between `ERROR` and the built-in `Error` routine.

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

## Calls and control flow

Pass a named routine by address. For `src` of type `R.Result<BYTE,BYTE>`
and `CARD FUNC Score(BYTE digit)`, `R.Map(src,@Score)` and
`R.Map::<BYTE,BYTE,CARD>(src,@Score)` request the same specialization.
Another callback with that signature reuses it. A generic callback itself
requires an explicit address such as `@Convert::<BYTE,CARD>`.

Arguments are evaluated once, left to right. The selected callback runs
exactly once on the indicated branch and zero times on the other branch.
Evaluating an expression that supplies the callback can itself have effects.
`O.UnwrapOr(key,ReadKey())` **always calls `ReadKey()`**, even when `key`
contains a value. Use `CASE` for a fallback that must run only on absence
or failure. The first release has no lazy fallback or unchecked `Unwrap`.

These two proposed library bodies illustrate the difference between
recovering locally and forwarding a failure.

```action
PUBLIC Option<U> FUNC AndThen<T,U>(Option<T> input Option<U> FUNC POINTER next(T item))
  Option<U> output
  CASE input OF
    WHEN Option<T>.SOME(x) THEN output=next(x)
    WHEN Option<T>.NONE THEN output=Option<U>.NONE
  ESAC
RETURN(output)
```

```action
PUBLIC Result<U,E> FUNC AndThen<T,E,U>(Result<T,E> input Result<U,E> FUNC POINTER next(T item))
  LET x=input?
RETURN(next(x))
```

The `?` inside `AndThen` returns from `AndThen` alone. A caller that wants
early return must apply its own `?`. An exact `ON E(reason)` handler takes
precedence over forwarding. `Option` continues to use `CASE`. When a
routine owns a resource, save the outcome, perform cleanup, then decide
whether to propagate it. [`LoadPIC`](../../samples/graphics/koala/koala.act)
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
  is a different type, even with identical fields. Leave the existing sample
  intact. A library-based stack would import `OPTIONS`, return `O.Option<T>`
  from `Pop` and use `O.Map`. An existing public API can convert explicitly
  by matching and reconstructing the destination value.
* Use `OK` and `ERROR` consistently with the [generic types sample](../../samples/generic-types.act)
  and [ATARI.CIO](../../embedded/modules/atari/cio.act). Keep `CIO.Result`
  for operations with a nullary `OK` and `CIO.ReadValue<T>` for reads.
  They remain distinct from `R.Result<T,E>`. A checked return constructs
  the destination's error alternative when the error types match exactly.
  No implicit conversion or unit type is needed.

## Qualification and cost

A temporary standalone prototype exercised all twelve operations at
`-O2` and `-Os`. With a preloaded CIO reader, the VM distinguished zero,
absence, end of file and a simulated device error with status 134.
The proposed modules are not installed.

One current compiler limitation affects the implementation style. With
aggregate results, returning directly from both arms of an exhaustive
`CASE` produced an incomplete-return NIR diagnostic in the probe. For
`O.Map`, `O.AndThen` and `R.MapError`, assign a local in each arm and
return it once, as shown above. Use the same form for both `UnwrapOr`
routines. Direct arm returns passed for scalar payloads but failed for a
record containing a byte and a word. The single return passed for both
payloads at both optimization goals. This is a compiler issue, separate
from the public API.

For pure callbacks, check the following identities by matching the
resulting variants and comparing their active payloads. In these checks
`Wrap` means the corresponding `SOME` or `OK` constructor.

* Mapping the identity function preserves the input.
* `AndThen(Wrap(x),f)` gives the same answer as `f(x)`.
* Grouping three fallible operations either way preserves the final
  value or the first failure. Separately count effects to catch repeated
  calls or work after a failure.

Before publishing the library, compare equivalent programs built from
the same revision, inputs and origin on standalone MIR6502. Use both
optimization goals and identical VM entry and stop points.

| Workload | Compare | Observe |
| --- | --- | --- |
| Optional digit, filter and score | Explicit `CASE` versus `O.Filter` and `O.Map` | Zero, absence, predicate rejection and acceptance. Count each call. |
| Two fallible steps | Nested `CASE`, sequential `?` and `R.AndThen` | Success, first failure and second failure. Verify the exact reason and skipped effects. |
| Error conversion | Explicit `CASE` or a local `ON` handler versus `R.MapError` | A successful value passes unchanged. The converter runs once per failure. |
| Reuse and copies | Two callback addresses of one signature, then a different payload width | Count concrete bodies and measure code growth, intermediate copies and private storage. |

Check typed scalar, record and nested variant payloads, eagerly evaluated
defaults, invalid tags, equal-layout types from different owners and
mismatched callbacks. Record linked XEX bytes, routine bytes, private
storage, and cycles on each path. Inspect residual indirect calls,
aggregate copies and tag checks in the listings. The
[stack and queue measurements](GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_RESULTS.md)
cover specialization costs. Callback chains need their own measurements
before deciding whether to change inlining or callback handling.
