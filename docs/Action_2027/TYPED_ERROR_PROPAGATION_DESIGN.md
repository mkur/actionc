# Typed error propagation with `?` and `ON`

**Implemented for modern Atari MIR6502.** See the
[language reference](../tutorials/VARIANTS.md#returning-early-with-a-checked-result),
[implementation plan](TYPED_ERROR_PROPAGATION_IMPLEMENTATION_PLAN.md)
and [standalone measurements](TYPED_ERROR_PROPAGATION_RESULTS.md).

- `?` checks one result. On `OK(value)` it yields the value. On
  `ERROR(reason)` it returns early from the current routine.
- `ON` defines that early return once per error type. Without a handler,
  a function can forward the error if its result carries the same error type.
- Omit `?` and use `CASE` to recover locally or keep processing.

## Start with a picture

[KOALA](../../samples/graphics/koala/koala.act) reads a header, skips
any comments and decodes the picture. Today the skip looks like this.

```action
IF CIO.SkipBytes(@input,extra)=0 THEN
  RETURN(ReadFailure(input.error))
FI
```

The same conversion appears after reading the header. With typed reads,
the two operations can share one decision about what a failed read
means. `ReadExact`, `SkipExact` and `NextByte` are [CIO adapters](#cio-adapters).
`ValidHeader` and `SupportedFormat`
stand for the two existing checks on the header.

```text
Result FUNC ReadPicture()
  ON CIO.ReadError(e) RETURN(ReadFailure(e))

  CIO.InitReader(@input,CHANNEL,@buffer(0),SIZEOF(buffer))
  CIO.ReadExact(@input,BYTE POINTER(@header),SIZEOF(PicHeader))?

  IF ValidHeader()=0 THEN RETURN(Result.INVALID_HEADER) FI
  IF SupportedFormat()=0 THEN RETURN(Result.UNSUPPORTED_FORMAT) FI

  LET extra=header.lastHeaderByte-(SIZEOF(PicHeader)-1)
  CIO.SkipExact(@input,extra)?
RETURN(Decode())
```

If the skip fails, `ReadPicture` returns immediately. `Decode` never runs.
`LoadPIC` still owns the channel. It receives the ordinary picture result,
calls `CIO.Close` even after a read failure, preserves the first error and
installs the palette only after success. Putting `?` on a call that must
be followed by cleanup would skip that cleanup on failure.

### A handler can use `CASE`

The programmer can write the conversion at the start of `ReadPicture`
instead of calling `ReadFailure`. The handler body is one statement.
Here it is an ordinary exhaustive `CASE`.

```text
  ON CIO.ReadError(e)
    CASE e OF
      WHEN CIO.ReadError.END_OF_FILE THEN
        RETURN(Result.TRUNCATED)
      WHEN CIO.ReadError.ERROR(status) THEN
        RETURN(Result.IO_ERROR(status))
    ESAC
```

The same error can mean something else in another routine. The run
decoder can preserve the reason and let the picture loader interpret it.

```text
Run FUNC ReadRun(CARD remaining)
  CARD count
  USE ALL FROM Run
  ON CIO.ReadError(e) RETURN(READ_FAILED(e))

  IF header.compression=RAW THEN RETURN(LITERAL(remaining)) FI

  LET control=CIO.NextByte(@input)?
  count=control&$7F
  IF count=0 THEN
    count=ReadLength()?
  FI

  IF count=0 OR count>remaining THEN RETURN(INVALID_LENGTH) FI
  IF control&$80 THEN RETURN(LITERAL(count)) FI
RETURN(REPEAT(count,CIO.NextByte(@input)?))
```

A literal run leaves its bytes for `CopyPixels`. A repeat run reads its
value only after checking the length. With three bytes left to fill,
`03 55` yields `REPEAT(3,$55)`. With two bytes left, `03` alone yields
`INVALID_LENGTH` without asking for the next byte. With three bytes left
and EOF immediately after `03`, the result is
`READ_FAILED(CIO.ReadError.END_OF_FILE)`.

## Which values accept `?`

Modern Atari MIR6502 supports two conventions on ordinary
[variants](../tutorials/VARIANTS.md). For an
[option](MODERN_EXPRESSION_AND_TYPE_SYNTAX_DESIGN.md#propagating-absence)
with exactly `SOME [T value]` and `NONE`, a check yields the value or
returns the enclosing function's own `NONE`. The function must return
an option. No handler runs on absence.

For a result, the operand's concrete type must
have exactly two alternatives. Use `OK` for success and `ERROR` for failure.
For compatibility, `?` also accepts an existing variant declared with
`OK` and `FAILED`. Resolve names case-insensitively within each type.
Declaration order, tag numbers, field names and local constructor imports
do not matter. Constructors and `CASE` patterns use the declared spelling.

| Variant shape | Use | Success | Failure |
| --- | --- | --- | --- |
| `OK [T value]` and `ERROR [E error]` | `LET n=read()?` | The expression yields a value of type `T`. | Pass the value of type `E` to the failure path. |
| `OK` and `ERROR [E error]` | `skip()?` | Continue with the next statement. | Take the same failure path. |

A value-producing check needs a value context. A check with a nullary
`OK` stands alone. To disregard a successful value deliberately, use an
explicit `CASE`. A result failure always carries exactly one value. A record or
variant can group several fields into that value.

This convention gives existing types such as `CIO.Result` and
`IOResult<T>` a meaning for `?` without reserving a type name, changing
their representation or adding a declaration modifier. Calls without
`?` keep their ordinary meaning. Other shapes continue to use `CASE`.
For example, `ReadRun()?` would be invalid even though `ReadRun`
itself uses `?`. Its caller must decide what to do with a literal run,
a repeat run, an invalid length or a read failure.

## Choosing the failure path

Resolve each `?` using the concrete failure payload type `E`.

1. If this routine declares `ON E(reason)`, run that handler. It takes
   precedence even when the routine could forward the error unchanged.
2. Otherwise, if the enclosing `FUNC` returns an eligible two-alternative
   variant with exactly the same failure payload type, construct its
   failure alternative using the destination's constructor and layout.
   The success types and failure spellings may differ.
3. Otherwise reject the check. A `PROC` always needs a matching handler.

For example, the extended run length consists of two bytes, high byte
first. A failed byte read can leave this function as a failed word read.

```text
CIO.ReadValue<CARD> FUNC ReadLength()
  LET high=CIO.NextByte(@input)?
  LET low=CIO.NextByte(@input)?
RETURN(CIO.ReadValue<CARD>.OK((CARD(high) LSH 8)%low))
```

On failure of the first call, the second call never executes. Failure
of either call constructs `CIO.ReadValue<CARD>.ERROR(e)`. The `?` on
`ReadLength()` in `ReadRun` then invokes that routine's own handler.
The caller sees only the value returned by its direct callee.

A generic variant such as `TYPE Result<T,E>=VARIANT [OK [T value] ERROR [E error]]`
uses these same rules after ordinary type instantiation. The compiler
needs no generic routines. Different nominal error types stay distinct
even if their members or layouts coincide. An alias of the same type
resolves to the same handler. Numeric widening and user-defined
conversions never take part in handler selection.

## Scope of `ON`

An `ON` declaration belongs to one routine. Place it after local
declarations and any initial `USE ALL FROM` statements, before the first
executable statement. It does nothing on entry. Only a failed `?` in
this routine transfers control to it, including from inside a loop,
conditional, `CASE` guard or lexical block. Neither the caller's nor
the callee's handlers participate in that choice.

```text
on-declaration = "ON" error-type "(" name ")" statement
```

The name binds an immutable snapshot of the failure payload for that
statement. The body sees the names available at the declaration, including
parameters and declared locals. It cannot refer to a later `LET` binding
or to a name local to a loop body. Check local initialization across all
failure sites that can reach the handler.

A routine can have several handlers, one per distinct error type. For
example, `ON BYTE(status)` covers every marked operation whose failure
payload is a `BYTE`. It cannot distinguish two libraries that use raw
byte codes. Give their errors distinct types or use a local `CASE` when
the source matters. `ON CIO.ReadError(e)` handles the entire variant,
including EOF, even though one of its alternatives carries a `BYTE`.

Every path through a handler must return from this routine. Use
`RETURN(value)` in a `FUNC` and `RETURN` in a `PROC`. Use an ordinary
`BEGIN … END` block for several statements. Here the caller owns the
open channel and the procedure reports a failed write.

```text
PROC WriteBlock(BYTE channel BYTE POINTER data CARD size)
  ON BYTE(status)
    BEGIN
      SYS.PrintBE(status)
      RETURN
    END

  CIO.BPut(channel,data,size)?
RETURN
```

A handler cannot resume the failed expression or `EXIT` its enclosing
loop. The compiler rejects nested `ON` declarations and `?`
inside a handler. If reporting can itself fail, inspect that result with
`CASE`. Ordinary coverage and guard rules apply.

## When EOF is a successful read

A picture requires a specific number of bytes. EOF before the last one
means truncation. A checksum, on the other hand, is complete at EOF.
The [checksum example](../../tools/vm-runtime-tests/fixtures/io-result.act)
already uses `IOResult<NextByte>`. Its `ReadByte` is a separate routine
from the buffered `CIO.ReadByte`. With `?` its loop becomes shorter.

```text
IOResult<CARD> FUNC Checksum(BYTE channel)
  CARD sum
  sum=0
  DO
    CASE ReadByte(channel)? OF
      WHEN NextByte.DATA(b) THEN sum==+b
      WHEN NextByte.END_OF_FILE THEN EXIT
    ESAC
  OD
RETURN(IOResult<CARD>.OK(sum))
```

`?` checks only the outer result. `OK(END_OF_FILE)` reaches the `CASE`.
`ERROR(status)` returns `IOResult<CARD>.ERROR(status)` without
publishing a partial checksum. For recovery at the call site, omit `?`
and match the [complete result](../../tools/vm-runtime-tests/fixtures/io-result.act#L47-L54).

At the block level, `CIO.BGet` and `CIO.ReadBlock` return three alternatives.
`DATA(n)` and `END_OF_FILE(n)` both carry a count of usable bytes.
`ERROR(status)` reports a device error. The caller must handle the count
even on EOF. For example, the 3,590 bytes of `ISLAND.PIC` fit in one
2,048-byte read and a final 1,542-byte read. `Refill` keeps the last
bytes available and remembers EOF. `BGet(...)?` is a type error. Keep
the explicit `CASE` in `Refill`.

## Meaning at the point of use

`?` is a postfix operator on a runtime value. It binds to the preceding
call, field, indexed element, dereference or parenthesized expression,
before prefix and binary operators. Thus `Next()?+1` adds one only after
a successful check. The extracted value is a snapshot. It cannot itself
be assigned to or have its address taken. Reject checks in constants,
static initializers and unevaluated operands such as `SIZEOF`.

For example, `CIO.SkipExact(@input,extra)?` in `ReadPicture` has the
same effect as the following statement.

```action
CASE CIO.SkipExact(@input,extra) OF
  WHEN CIO.ReadStatus.ERROR(e) THEN RETURN(ReadFailure(e))
  WHEN CIO.ReadStatus.OK THEN
ESAC
```

For a value expression, replace the successful arm with a binding and
continue the surrounding expression with that value. Preserve the
[ordinary evaluation order](../SEMANTIC_INVARIANTS.md#evaluation-order).

- Evaluate the operand exactly once, only when execution reaches it.
  An unselected branch or a skipped short-circuit operand performs no read.
- Establish [variant validity](../VARIANT_STORAGE_CONTRACT.md#variant-validity)
  as for a match. On Atari an invalid tag still faults with `Error(105)`.
  An `ON` handler receives only a valid `ERROR` payload. It cannot catch
  runtime faults or intercept a transfer to the Atari error handler.
- On failure, skip the rest of the expression and return through the
  chosen path. In `Draw(Advance(),Next()?,Tail())`, `Advance` has already
  run. A failure skips both `Tail` and `Draw`. In a guard it also skips
  the remaining arms. A failure in `RETURN(REPEAT(count,Next()?))`
  prevents construction of `REPEAT`.
- Preserve earlier effects, including input consumed and any destination
  address evaluation. Do not perform the pending assignment or publish a
  partially constructed value. There is no rollback or automatic cleanup.

### Validity through propagation

The decision to continue or return is separate from checking for corrupt
storage. A valid result may be either `OK` or `ERROR`. Knowing that it
is valid permits ordinary two-way dispatch. If only the `ERROR` tag
is known, validate any uncertain inline error variant before binding,
conversion or forwarding.

The [reuse of validity](TYPED_RESULT_OPTIMIZATION_DESIGN.md#reuse-validity-across-checked-operations)
applies to the successful value, the private `ON` binding and an unchanged
error copied into a new `ERROR`. Each inherits validity for its own
type. Forwarding still constructs the destination result with its own
resolved tag. A handler that reads mutable storage again needs evidence
for that new read. No handler can catch an invalid tag.

## CIO adapters

[ATARI.CIO](../../embedded/modules/atari/cio.act) currently returns a
`BYTE` success flag from `ReadByte`, `ReadBytes` and `SkipBytes`. The
failure reason lives in the reader. `CIO.SkipBytes(@input,extra)?` would
therefore be a type error. The compiler cannot infer which object to
inspect from a flag.

The typed adapters capture the reason immediately and reuse the caller's
buffer. All five CIO variants name their error alternative `ERROR`.
When migrating existing source, change the CIO constructor or pattern
from `.FAILED` to `.ERROR`. Qualify it with its type, for example
`CIO.ReadError.ERROR(status)`. A local `USE ALL FROM` can otherwise
collide with the built-in `Error` routine. Tags and payloads are unchanged.

```action
PUBLIC TYPE ReadStatus=VARIANT [
  OK
  ERROR [ReadError reason]
]

PUBLIC TYPE ReadValue<T>=VARIANT [
  OK [T value]
  ERROR [ReadError reason]
]

PUBLIC ReadValue<BYTE> FUNC NextByte(Reader POINTER input)
  BYTE value
  IF ReadByte(input,@value)=0 THEN
    RETURN(ReadValue<BYTE>.ERROR(input^.error))
  FI
RETURN(ReadValue<BYTE>.OK(value))

PUBLIC ReadStatus FUNC ReadExact(Reader POINTER input BYTE POINTER dest CARD count)
  IF ReadBytes(input,dest,count)=0 THEN
    RETURN(ReadStatus.ERROR(input^.error))
  FI
RETURN(ReadStatus.OK)

PUBLIC ReadStatus FUNC SkipExact(Reader POINTER input CARD count)
  IF SkipBytes(input,count)=0 THEN
    RETURN(ReadStatus.ERROR(input^.error))
  FI
RETURN(ReadStatus.OK)
```

`NextByte` can return `OK(0)` or `OK($88)`. Both are data. A failed
exact read can already have copied a prefix. Returning an error leaves
that prefix and the reader position as they are.

## Implementation

- **Frontend.** Accept both forms for modern Atari MIR6502. Diagnose
  their use with other backends at the source. Recognize
  `ON` contextually in the routine header. Existing uses such as
  `on=1` and `On(x)` remain ordinary statements. Parse the entire
  handler statement, including its `RETURN`, before parsing the normal
  body. Keep spans for each `?` and handler.
- **SemIR.** Resolve the operand's concrete constructors, payload types,
  handler binding and return target. Use the same checked match, binding
  and return semantics as handwritten `CASE` statements. Split expression
  evaluation at the check so only the success path produces a value.
  This also works for aggregate payloads without extending the result
  types of `CASE` expressions. Preserve the callee's return boundary
  during inlining.
- **NIR.** Lower to existing typed temporaries, validation, branches,
  blocks and returns. Each payload read must be dominated by evidence
  for its active constructor, from a tag test or a proved construction.
  SemIR expands each resolved handler at its failure sites.
  Lexical storage retains a single identity across those sites. NIR
  needs no executable handler lookup or new operation.
- **Code generation.** MIR6502 owns result placement, register use and
  branch selection. Programs built with the classic backend can continue
  to use explicit `CASE` and `RETURN`.
  Respect the [variant storage contract](../VARIANT_STORAGE_CONTRACT.md),
  including active fields, aliasing and writing the destination tag last.
  This needs no dynamic handler stack, unwinding or heap allocation.
  Calls, validation and payload copies can still be expensive.

## What the typed reads cost on the 6502

For the implemented feature, see the [matched comparisons](TYPED_ERROR_PROPAGATION_RESULTS.md).

An earlier experiment at `447639b6` used the
[high-level viewer](../../samples/graphics/koala/high-level.act) with the
adapters above. Every proposed check was written out as a `CASE` statement
with an early `RETURN`. All builds used `--runtime standalone`. The VM
loaded `ISLAND.PIC`, counted CPU cycles from entry until `WaitForKey`
cleared `CH` and checked all 7,680 screen bytes.

| Viewer | Optimized XEX bytes | Optimized cycles | MIR6502 XEX bytes | MIR6502 cycles |
| --- | ---: | ---: | ---: | ---: |
| Existing reader | 10,041 | 1,354,671 | 6,479 | 1,167,077 |
| Typed header read and skip | 11,628 | 1,357,451 | 7,173 | 1,167,789 |
| Also use typed reads in `ReadRun` and `ReadLength` | 13,061 | 1,789,433 | 7,726 | 1,396,627 |

The middle version changed only `ReadPicture`. The last version also
replaced the two-byte block read for an extended length with two calls
to `NextByte`. All versions kept `CopyPixels` and the 2 KiB buffer.
The header checks added 712 cycles on MIR6502. Moving typed reads
into the run loop added a further 228,838 cycles on this picture.

These figures include the adapters, the extra calls and the changed
read strategy. To measure the cost of `?` itself, compare identical
typed calls written with `?` and with explicit `CASE`. Keep the existing
flag API available while evaluating the generated code for the loop.

## Diagnostics and acceptance tests

| Rejected source | Diagnostic at the relevant use |
| --- | --- |
| `CIO.SkipBytes(@input,extra)?` | Operand is `BYTE`. A check requires a result or option variant. |
| `CIO.BGet(channel,dest,n)?` | `CIO.ReadResult` has three alternatives. Match them with `CASE`. |
| `LET n=CIO.Close(channel)?` | `OK` carries no value. Use a statement. |
| `CIO.NextByte(@input)?` as a statement | `OK` carries a value. Bind it or match explicitly. |
| Missing handler and no compatible return | Show the actual failure type and the routine's return type. Suggest `ON` or a local `CASE`. |
| Two handlers for the same canonical type | Point to the duplicate and the first declaration. |
| Handler that falls through | Identify the path that needs a `RETURN`. |
| `?` inside a handler | Handle this result explicitly with `CASE`. |

For a compiler implementation, check the following before adopting the
syntax in library examples.

1. Test contextual parsing, both success forms, invalid arities, reversed
   alternatives, aliases, distinct nominal errors, generic instances,
   handler precedence and scope across routine boundaries.
2. Trace two effectful checks in one expression. Fail each in turn.
   Check call order, skipped branches, volatile reads, invalid nested
   tags and an unchanged assignment destination. Compare verified NIR and
   MIR6502 execution with the explicit match.
3. Exercise the [CIO tests](../../tools/vm-runtime-tests/tests/cio.rs)
   and [Koala tests](../../tools/vm-runtime-tests/tests/koala.rs) with
   the checked forms on standalone MIR6502 at `-O2` and `-Os`.
   Cover EOF with data, a split extended length, truncated
   input, a bad run, a device error and closing the channel exactly once.
   Check that a close error cannot replace an earlier decode failure.
4. Compare XEX bytes, temporary storage and cycles against the equivalent
   hand-written matches and the original reader separately. Inspect
   repeated tag checks and aggregate copies in the run loop.
