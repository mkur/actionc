# Checked Atari CIO with one error type and local handlers

**Adopted design for modern Action!** Every checked CIO operation uses
`CIO.IOError`, a one-byte enum that preserves the Atari status code.
A caller can inspect the result with `CASE`, forward a failure with `?`
or handle it locally with `ON CIO.IOError(e)`. Only an explicit check
can transfer control to a handler.

The [bundled library](../../embedded/modules/atari/cio.act) still uses
the [earlier interfaces](#migration-decisions). The examples below show
the target API. It uses the [existing language features](MODERN_EXPRESSION_AND_TYPE_SYNTAX_DESIGN.md)
and requires no compiler changes. Explicit `CASE` works on both modern
Atari backends. Checks, handlers and [generic operations](OPTION_RESULT_LIBRARY_DESIGN.md#operations)
require MIR6502 on Atari.

## Start with a channel

The caller opens the channel and remains responsible for closing it.
`ReadWord` borrows the channel, reads a big-endian word with two calls
to `CIO.GetD` and returns immediately if either read fails.

```text
USE ATARI.CIO

CIO.Value<CARD> FUNC ReadWord(BYTE channel)
  LET high=CIO.GetD(channel)?
  LET low=CIO.GetD(channel)?
RETURN(.OK((CARD(high) LSH 8)%low))
```

The [Action! reference manual](https://www.noniandjim.com/Jim/atari/ACTION_REF_MANUAL.pdf#page=167)
uses `GetD` and `PutD` for character I/O and `XIO` for device commands.
The [Action! Toolkit](https://www.atarionline.pl/biblioteka/materialy_ksiazkowe/Action_Toolkit,_The.pdf#page=9)
adds `BGet` and `BPut` for blocks. Keep these names and put the channel
first. A reader object becomes useful when the application wants read-ahead.

Keep [`SYS`](../../embedded/modules/sys.act) and its existing runtime and
error-vector behavior intact. Write `SYS.GetD` for the system routine
and `CIO.GetD` for the checked call. Keep the `CIO.` qualifier even inside
a routine. With the default Atari bindings, `USE ALL FROM CIO` collides
with the resident names `Open` and `Close` even before adding `GetD`.
Ordinary [import rules](../tutorials/MODULES.md#control-the-imported-names)
apply. Use `USE RESULTS AS R` when calling `R.Map` alongside `CIO.Result`.

## Handling a failure locally

A procedure that borrows a channel can handle the failures of several
checked calls in one place. This procedure reads words until the caller's
limit or the end of the stream. `ReadWord` forwards a failure from either
byte. `PrintWords` decides what to do with it.

```text
PROC PrintWords(BYTE channel CARD remaining)
  ON CIO.IOError(e)
    CASE e OF
      WHEN .END_OF_FILE THEN RETURN
      WHEN .TIMEOUT THEN
        SYS.PrintE("Device timed out")
        RETURN
      ELSE
        SYS.Print("CIO error ")
        SYS.PrintBE(BYTE(e))
        RETURN
    ESAC

  WHILE remaining>0 DO
    SYS.PrintCE(ReadWord(channel)?)
    remaining==-1
  OD
RETURN
```

Add `USE SYS` to the module header for the printing routines. Here a
trailing single byte is consumed before EOF and yields no word. A decoder
that requires complete words can report a truncated input instead.

The behavior resembles a local exception handler. The compiler resolves
each [failure path](TYPED_ERROR_PROPAGATION_DESIGN.md#choosing-the-failure-path)
from the concrete error type in the current routine.

1. An ordinary call returns a value. Saving or matching that value leaves
   the caller in control, even on failure.
2. A failed `?` skips the rest of the expression and enters this routine's
   matching `ON` handler. It takes precedence over forwarding. `ON BYTE`
   and handlers for other one-byte enums cannot intercept a CIO failure.
3. Without a matching handler, a function can forward the error in its
   own result if its error type is exactly `CIO.IOError`. Its success type
   may differ. A procedure needs a matching handler to use `?`.

Declare `ON` after local declarations and before the first executable
statement. The handler receives an immutable error value and every path
must return from the routine. Use `CASE` at the call site for recovery
that continues execution. The caller's handler is reached only if the
caller checks a returned failure. There is no dynamic handler search,
stack unwinding or automatic channel cleanup.

## Channel operations

| Checked call | Result | Meaning of success |
| --- | --- | --- |
| `CIO.Open(channel,path,mode,aux)` | `CIO.Result` | The caller owns the specified channel. |
| `CIO.Close(channel)` | `CIO.Result` | The close completed. |
| `CIO.GetD(channel)` | `CIO.Value<CHAR>` | One character, including any of the 256 byte values. |
| `CIO.PutD(channel,ch)` | `CIO.Result` | One character written. |
| `CIO.BGet(channel,dest,size)` | `CIO.BlockResult` | A byte count and an indication of whether CIO reported EOF. |
| `CIO.BPut(channel,src,size)` | `CIO.Result` | The block write completed. |
| `CIO.XIO(channel,command,aux1,aux2,spec)` | `CIO.Result` | The handler completed the special command. |
| `CIO.NextByte(input)` | `CIO.Value<BYTE>` | One byte from a reader. |
| `CIO.ReadExact(input,dest,count)` | `CIO.Result` | All requested bytes copied. |
| `CIO.SkipExact(input,count)` | `CIO.Result` | All requested bytes skipped. |

Channels, modes, commands and auxiliary values are `BYTE`. Both `GetD`
and `PutD` use `CHAR`. Paths and specifications are counted `STRING`
values. Block transfers use a `BYTE POINTER` and a `CARD` byte count.
Preserve `READ_ONLY` and `WRITE_ONLY`. Callers supply valid storage for
the requested extent.

Keep `Note`, `Point` and `Status` for a follow-up covering device position
and status data. Existing `SYS.Note` and `SYS.Point` remain available.

## One byte for every error

Declare this public type in `ATARI.CIO`. The 32 named values follow
[Appendix B of the Atari Technical Reference Notes](https://www.atarimania.com/documents/atari-800-technical-reference-notes.pdf#page=182).
The first group covers general CIO and device errors. The second covers
disk errors. Explicit numbers keep the interface stable when more devices
supply codes.

```text
PUBLIC TYPE IOError=ENUM [
  BREAK_ABORT=$80
  ALREADY_OPEN=$81
  UNKNOWN_DEVICE=$82
  CHANNEL_WRITE_ONLY=$83
  INVALID_COMMAND=$84
  NOT_OPEN=$85
  INVALID_CHANNEL=$86
  CHANNEL_READ_ONLY=$87
  END_OF_FILE=$88
  TRUNCATED_RECORD=$89
  TIMEOUT=$8A
  DEVICE_NAK=$8B
  FRAMING_ERROR=$8C
  CURSOR_OUT_OF_RANGE=$8D
  OVERRUN=$8E
  CHECKSUM_ERROR=$8F
  DEVICE_ERROR=$90
  INVALID_SCREEN_MODE=$91
  UNSUPPORTED_FUNCTION=$92
  NO_SCREEN_MEMORY=$93

  INVALID_DRIVE=$A0
  TOO_MANY_OPEN_FILES=$A1
  DISK_FULL=$A2
  DISK_IO_ERROR=$A3
  FILE_NUMBER_MISMATCH=$A4
  INVALID_FILENAME=$A5
  INVALID_POINT_LENGTH=$A6
  FILE_LOCKED=$A7
  INVALID_DISK_COMMAND=$A8
  DIRECTORY_FULL=$A9
  FILE_NOT_FOUND=$AA
  INVALID_POINT=$AB
]
```

Action! [byte enums](../SYNTAX_EXTENSIONS.md#byte-enums) preserve all 256
bit patterns. Keep device-specific codes unchanged even if the library
has no name for them. An `ELSE` arm can report `BYTE(e)` numerically.
There is no catch-all enum value that would discard the original status.

The driver returns a raw `BYTE`. Test the status before constructing a
result. A clear high bit indicates success. A set high bit yields
`.ERROR(IOError(status))`, subject to the [block EOF rule](#end-of-file-depends-on-the-request).
The conversion preserves the byte. Use `.ERROR(.INVALID_CHANNEL)` for a
library check that fails before dispatch. Neither conversion nor membership
in the list determines whether a call succeeded. `IOError` contains only
the failure payload. The surrounding result carries the success tag.

## Share the types, keep the operations optional

The existing `CIO.ReadValue<T>` has a shape accepted by `?` but its own
nominal identity. Generic operations such as `R.Map` require an instance
of their own `Result` definition. Define the two success forms once in
a type-only module.

```text
MODULE RESULTS.TYPES
PUBLIC TYPE Result<T,E>=VARIANT [OK [T value] ERROR [E error]]
PUBLIC TYPE Status<E>=VARIANT [OK ERROR [E reason]]
ENDMODULE
```

In [`RESULTS`](../../embedded/modules/results.act), add
`USE RESULTS.TYPES AS RT` and replace the old definition with
`PUBLIC TYPE Result<T,E>=RT.Result<T,E>`. In `ATARI.CIO`, import the
same module as `RT` and declare these types after `IOError`.

```text
PUBLIC TYPE Result=RT.Status<IOError>
PUBLIC TYPE Value<T>=RT.Result<T,IOError>
PUBLIC TYPE Block=[CARD count BYTE atEnd]
PUBLIC TYPE BlockResult=Value<Block>
```

| Type | Successful value | Atari bytes including the tag |
| --- | --- | ---: |
| `CIO.Result` | `.OK` | 2 |
| `CIO.Value<CHAR>` or `CIO.Value<BYTE>` | `.OK(ch)` | 2 |
| `CIO.Value<CARD>` | `.OK(word)` | 3 |
| `CIO.BlockResult` | `.OK(part)` | 4 |

Check a payload-free result as a statement, as in `CIO.Close(channel)?`.
Check a value in an expression, as in `LET ch=CIO.GetD(channel)?`.
Both can forward the same one-byte failure. There is no second error tag.
`CIO.Value<T>` and `R.Result<T,CIO.IOError>` share constructors, layout
and specializations. `R.Map` changes the success type. `R.AndThen` chains
operations with the same error type.

Both `RESULTS` and `ATARI.CIO` depend on `RESULTS.TYPES`. Keep that
module free of routines. A selective import such as `USE Result FROM RESULTS`
limits visible names, but the classic backend still checks the generic
routines in the imported module and rejects them. Use explicit `CASE`
inside the core library to keep both modern Atari backends supported.

CIO has no dependency on `OPTIONS`. The client decides when absence is
meaningful. Defer `OPTIONS.TYPES` until a classic client needs the type
independently of its operations.

## End of file depends on the request

| Operation | Device reports EOF | Other failure |
| --- | --- | --- |
| `GetD` or `NextByte` | `.ERROR(.END_OF_FILE)` once no character or buffered byte remains | `.ERROR(e)` |
| `ReadExact` or `SkipExact` | `.ERROR(.END_OF_FILE)` if the request cannot be satisfied | `.ERROR(e)` |
| `BGet` | `.OK(part)` with `part.atEnd=1` and `part.count` usable bytes | `.ERROR(e)` |

In every row, `e` has type `CIO.IOError`. A successful character with
value `$88` is data. Only `$88` in the returned status denotes EOF.
If an exact read fails after copying a prefix, the copied bytes remain
in the destination and the input position has advanced.

A block request may succeed with a short final block. Both ordinary
and final blocks carry a count, so put the count and EOF flag in one
record. Set `count` from the actual IOCB transfer length. Set `atEnd`
to 1 only when CIO reports EOF and to 0 on ordinary success. A zero
count alone says nothing about EOF. On Atari, the record takes three
bytes and the complete `BlockResult` takes four.

### Copy a block without losing its tail

This function borrows two open channels. Both operations carry
`CIO.IOError`, so either check can forward a device failure. The caller gets
the original block description after the write succeeds.

```text
CIO.BlockResult FUNC CopyBlock(BYTE src,dst BYTE POINTER buffer CARD size)
  LET part=CIO.BGet(src,buffer,size)?
  CIO.BPut(dst,buffer,part.count)?
RETURN(.OK(part))
```

For a 261-byte file and 256-byte requests, the
[burst transfer test](../../tools/vm-runtime-tests/fixtures/cio-burst.act)
copies 256 bytes, then five more. Write all five before acting on
`part.atEnd`. If EOF arrives on a later transfer with zero bytes, the
same code works because `BPut` accepts a zero count.

After channel validation, a zero-byte `BGet` returns a successful block
with `count=0` and `atEnd=0`. A zero-byte `BPut` returns `.OK`. Neither
calls CIOV or advances the stream. On a device error, a partial transfer
may already have taken place.

## Read a digit and close the channel

The [current digit sample](../../samples/option-result/main.act) sets up
a reader for a single byte. This proposed replacement makes one direct
character request. The key is to save the read result, close the channel,
then check the saved results in order of priority.

```text
MODULE DIGITS
USE ATARI.CIO
USE Option FROM OPTIONS
USE SYS

CONST BYTE DIGIT_CHANNEL=2
TYPE DigitRead=CIO.Value<Option<BYTE>>

Option<BYTE> FUNC Digit(CHAR ch)
  IF ch<'0 OR ch>'9 THEN RETURN(.NONE) FI
RETURN(.SOME(BYTE(ch-'0)))

DigitRead FUNC FirstDigit(STRING path)
  CIO.Open(DIGIT_CHANNEL,path,CIO.READ_ONLY,0)?
  LET input=CIO.GetD(DIGIT_CHANNEL)
  LET closed=CIO.Close(DIGIT_CHANNEL)

  LET ch=input?
  LET value=Digit(ch)
  closed?
RETURN(.OK(value))

PROC Main()
  ON CIO.IOError(e)
    CASE e OF
      WHEN .END_OF_FILE THEN
        SYS.PrintE("Empty file")
        RETURN
      ELSE
        SYS.Print("CIO error ")
        SYS.PrintBE(BYTE(e))
        RETURN
    ESAC

  CASE FirstDigit("D:DIGIT.TXT")? OF
    WHEN .SOME(n) THEN SYS.PrintBE(n)
    WHEN .NONE THEN SYS.PrintE("No digit")
  ESAC
RETURN
ENDMODULE
```

The character `0` yields `.OK(.SOME(0))`. A letter yields `.OK(.NONE)`.
An empty file yields `.ERROR(.END_OF_FILE)`. The check in `Main` leaves
only the option for the success arms to inspect.

| Operation | Effect on ownership and error reporting |
| --- | --- |
| `Open(...)?` | Forward an open failure immediately. The caller has no channel to close. |
| `GetD(...)` then `Close(...)` | Save both results. Every successful open has exactly one close, even on EOF or a device error. |
| `input?` | Forward the read failure first, including EOF, even if the close also failed. |
| `Digit(ch)` then `closed?` | Convert a successful read once. Forward a close failure or return the converted value. |

All three checks in `FirstDigit` forward the same error type without
a handler or conversion. Checking the read before closing would leak
the channel. If a caller needs to distinguish which operation failed,
match its saved result locally or add that detail to a domain error.

### Composing a read on a borrowed channel

For a helper that borrows an open channel, add `USE RESULTS AS R` in
the module header. The caller remains responsible for closing it.

```text
DigitRead FUNC ReadDigit(BYTE channel)
RETURN(CIO.GetD(channel) |> R.Map(Digit))
```

This means `R.Map(CIO.GetD(channel),@Digit)`. The callback runs once
on success and skips EOF and device failures. Its input must match
`CHAR`. A callback for the buffered `CIO.NextByte` takes `BYTE`.

### Where Option propagation fits

With the same `R` import, add these functions after `FirstDigit`.
Apply `?` to an option inside `Points`, which can return its own `.NONE`.
`FirstDigit` returns a result, so it must preserve absence inside `.OK`.

```text
Option<CARD> FUNC Points(Option<BYTE> item)
  LET n=item?
RETURN(.SOME(CARD(n)*100))

CIO.Value<Option<CARD>> FUNC FirstScore(STRING path)
RETURN(FirstDigit(path) |> R.Map(Points))
```

For a letter, `Points` returns `.NONE` and `Map` preserves it inside
`.OK`. For an empty file, `Map` skips `Points` and preserves the EOF error.

## Buffered input

Keep the existing `CIO.Reader` interface for repeated small reads such
as decoding a [Koala picture](../../samples/graphics/koala/koala.act).
A reader borrows an open channel and caller-owned storage. It never
opens or closes the channel. Give each stream its own reader and buffer.

```text
CIO.Reader input
BYTE ARRAY cache(2048)

CIO.InitReader(@input,channel,@cache(0),SIZEOF(cache))
LET first=CIO.NextByte(@input)?
CIO.SkipExact(@input,1)?
CIO.ReadExact(@input,dest,count)?
```

The enclosing routine must handle or forward `CIO.IOError`.
`NextByte` returns `CIO.Value<BYTE>`. The exact operations return
`CIO.Result`. Keep the flag-returning `ReadByte`, `ReadBytes` and
`SkipBytes` interfaces. A capacity of zero selects the reader's
single-byte storage. An exact request for zero bytes succeeds without
a refill. Store `Reader.error` as `IOError`. Inspect it only when a
flag-returning operation fails. Snapshot the cause for a checked failure
before reusing the reader.

When refilling, expose all `part.count` bytes before reporting the EOF
recorded in `part.atEnd`. Once a reader has prefetched bytes, a direct
`GetD` or `BGet` on its channel would skip those bytes. Use one read path
per stream. Reinitialize the reader after reopening or repositioning
the channel.

Defer `ATARI.CIO.BUFFER`. The existing routines already share one
position and one error state. A separate module would add another set
of names for the same operations.

## CIOV boundary

Keep the volatile IOCB table and the call to `$E456` in the
[driver](../../embedded/modules/atari/cio/driver.act). The channel routines
check that the channel number is between 0 and 7 before accessing its IOCB.
Preserve status 134 for an invalid channel and 129 for opening a busy
one. Test bit 7 of the status returned in Y for failure. Snapshot any
count before the next operation. The [Atari Technical Reference Notes](https://www.atarimania.com/documents/atari-800-technical-reference-notes.pdf#page=41)
describe the IOCB fields and actual transfer count.

- **Character transfers.** Use commands `$07` and `$0B` with IOCB length
  zero. Extend the driver to capture A for `GetD` and supply A for `PutD`.
  The existing status-only entry loses the returned character. Test the
  status before exposing a character. A read status of `$88` means EOF.
- **Block transfers.** After channel validation, short-circuit zero size
  in the library. Every nonempty request uses one CIO transfer. Preserve
  the status and the actual count separately. The reader can refill
  repeatedly to satisfy an exact request.
- **Special commands.** Expose five arguments in checked `XIO`. Leave
  the historical six-argument `SYS.XIO` intact. Use the
  [CIO special command range](https://www.atarimania.com/documents/CIO.pdf#page=17)
  starting at `$0E`. Reject lower commands with status 132. Pass both
  auxiliary bytes literally, including zero. Stage a copy of the input
  specification with an ATASCII `$9B` terminator, as for `Open`. Set the
  IOCB buffer pointer to the copy and clear the transfer length. An empty
  specification supplies just the terminator and still dispatches. Limit
  this interface to commands accepting that input convention. Commands
  requiring extra IOCB fields or output buffers need dedicated wrappers.

Keep these operations in the library. The compiler resolves aliases,
calls and checks using ordinary language rules. Preserve the existing
target ABI and conservative treatment of device effects.

## Prototype measurements

These are whole-program measurements from temporary library modules
on standalone Atari MIR6502 with the compiler at `3c1f956d`. Sizes
cover the entire XEX file, including the linked runtime. Cycles cover
the VM run through printing the answer for the character `7` and
returning to the caller.

| Digit program | XEX bytes at `-O2` | XEX bytes at `-Os` | Cycles at `-O2` |
| --- | ---: | ---: | ---: |
| [Current single-byte reader](../../samples/option-result/main.act) | 3,612 | 3,496 | 6,363 |
| `GetD`, `R.Map(Digit)` and `R.IsOk` before checking the close | 2,621 | 2,539 | 4,672 |
| Same helper with `LET ch=CIO.GetD(channel)?` and a direct call to `Digit` | 2,462 | 2,377 | 4,484 |
| One direct read and two saved results with separate error types | 2,201 | 2,114 | 4,228 |
| [Same read and cleanup with one `IOError`](#read-a-digit-and-close-the-channel) | 2,051 | 1,968 | 4,166 |

The first four rows predate the unified error type. In the second row,
the pipeline and the explicit call `R.Map(CIO.GetD(channel),@Digit)`
produced byte-identical XEX files at both goals. The last two rows
use neither a separate read helper nor `R.IsOk`. The final version
also removes the handler that wrapped open and close errors.

The final example passed 12 standalone VM cases at both goals, including
a simultaneous read and close failure. A separate probe injected all
256 status values into the result construction logic. It checked the
high-bit test, enum round trips, selection of `ON CIO.IOError` over
`ON BYTE`, all 32 named cases and the fallback for unnamed codes.

Temporary versions of the channel, burst and buffered reader fixtures
used `BGet` as the only block read. They passed the existing standalone
[VM assertions](../../tools/vm-runtime-tests/tests/cio.rs) on the classic
backend and on MIR6502 at both goals, including the final five bytes of
the 261-byte copy. The typed reader passed at both MIR6502 goals.

A separate block-copy comparison predates the enum. It used both
the byte count and EOF flag.
The record version measured 2,105 bytes at `-O2` and 2,078 at `-Os`.
Using a nested variant with `DATA(n)` and `END_OF_FILE(n)` measured
2,172 and 2,140 bytes respectively. Both complete results take four
bytes of data. The record lets the caller read the count directly.

Repeat these comparisons with the bundled implementation. Use these
figures to investigate extra calls and copies. Keep acceptance tests
focused on behavior and report size changes separately.

## Migration decisions

The [implementation plan](ATARI_CIO_LIBRARY_IMPLEMENTATION_PLAN.md)
groups the source changes with their callers and verification steps.

Use `BGet` as the sole block read. Remove `ReadBlock` and the three-way
`ReadResult` when `BGet` adopts `BlockResult`. The only in-tree call to
`ReadBlock` is in the [channel fixture](../../tools/vm-runtime-tests/fixtures/cio.act).
Migrate it and the [burst fixture](../../tools/vm-runtime-tests/fixtures/cio-burst.act)
together. Both can still report `DATA n` or `EOF n` from the flag and
count. Document the source change for external users in the
[Koala guide](../../samples/graphics/koala/README.md) and
[Chapter 18](../../manual/chapters/18-errors.md).

| Current use | Migration |
| --- | --- |
| `CIO.ReadBlock(...)` or three-way `CIO.BGet(...)` | Match `.OK(part)` and `.ERROR(e)` on `CIO.BGet(...)`, or bind `LET part=CIO.BGet(...)?`. Consume `part.count` bytes before acting on `part.atEnd`. |
| `CIO.ReadStatus` and `CIO.ReadValue<T>` | Use `CIO.Result` and `CIO.Value<T>`. |
| `CIO.ReadError` in a field, parameter or generic argument | Use `CIO.IOError`. This includes `Reader.error`. |
| `CIO.ReadError.END_OF_FILE` or `CIO.ReadError.ERROR(status)` | Use `CIO.IOError.END_OF_FILE` or `CIO.IOError(status)` for a known failure. Match `.ERROR(e)` and inspect `e` directly. |
| `ON BYTE(status)` for CIO and `ON CIO.ReadError(reason)` | Use one `ON CIO.IOError(e)` for local handling. Omit a handler that only repackaged the failure for forwarding. Leave unrelated `BYTE` handlers alone. |

Use a local `CASE` when the operation matters. In
[ATARI.IMAGE](../../embedded/modules/atari/image.act) and
[Koala](../../samples/graphics/koala/koala.act), only EOF during a
required read means `TRUNCATED`. Carry `IOError` in `READ_FAILED` and
convert with `BYTE(e)` when constructing the public `IO_ERROR` payload.
Preserve the distinction between an incomplete image and a device error.

### Delivery order

1. Introduce `RESULTS.TYPES` and preserve `RESULTS.Result` through an alias.
2. Introduce `IOError`, `Result`, `Value<T>` and the block record. Migrate
   the channel calls, reader refill and exact reads together with their
   consumers. Include the [reader fixtures](../../fixtures/runtime/option-result)
   and [Koala test source generator](../../tools/vm-runtime-tests/tests/support/typed_koala.rs).
3. Add checked `GetD` and `PutD` with their CIOV driver support. Switch
   the digit example and its test instrumentation to `CHAR`.
4. Add the five-argument checked `XIO` and test it separately.
5. Publish the channel and reader examples and repeat the measurements.

## Acceptance checks

1. Confirm that `CIO.Value<CHAR>` and `R.Result<CHAR,CIO.IOError>`
   select one specialization of the same generic routine. Check
   `R.Map` and `R.AndThen` across the alias boundary. Reject a `BYTE`
   callback for `GetD` and mismatched error types for `AndThen`.
   Confirm that `CIO.Close(channel)?` works as a statement and a
   value-bearing check requires a value context.
2. Exercise all 256 status bytes, including unnamed device failures.
   Verify a one-byte error payload, exact numerical recovery and correct
   dispatch. Check that `ON BYTE` cannot handle a CIO failure, a matching
   handler wins over forwarding, and a failed check skips later effects.
3. Extend the [CIO VM tests](../../tools/vm-runtime-tests/tests/cio.rs).
   Cover `$00`, `$88`, `$9B` and `$FF` as data, closed and invalid channels,
   a busy open, short exact reads and two independent buffers. Check
   actual commands, counts, auxiliary bytes and untouched neighboring
   channels. Verify that empty block requests bypass CIOV.
4. Exercise EOF with zero and nonzero counts, including the 261-byte
   copy. Verify that the reader drains the final block. Accept
   `LET part=CIO.BGet(...)?` with a `CIO.IOError` failure path. Reject
   `SkipBytes(...)?` because it returns a flag. Reject a standalone
   `BGet(...)?` statement because it discards the block.
5. Use a controlled handler for `XIO`. Check zero auxiliaries, empty and
   maximum-length specifications, preserved caller strings, a rejected
   ordinary command and a device error. Keep the legacy `SYS` fixtures
   unchanged.
6. Run the [digit cases](../../tools/vm-runtime-tests/tests/option_result.rs)
   for `0`, `7`, a letter, an empty file, failed open, failed read, failed
   close and both failures together. Verify conversion counts, exactly
   one close per successful open and the first error.
7. Exercise explicit `CASE` clients on both modern Atari backends and
   runtimes. Check the modern examples on standalone MIR6502 at `-O2`
   and `-Os`. Compare linked bytes, static storage, device calls and
   cycles. Verify that a direct character-only program pulls in no
   reader buffer or unused generic operations.
