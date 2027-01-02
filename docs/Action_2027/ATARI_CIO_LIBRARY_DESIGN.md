# Checked Atari CIO with familiar Action! calls

**Proposed library revision for modern Action!** The compiler at
`3c1f956d` already implements the [type aliases, dotted members, pipelines
and option checks](MODERN_EXPRESSION_AND_TYPE_SYNTAX_DESIGN.md) used below.
The proposed API builds on the [current CIO module](../../embedded/modules/atari/cio.act).
It requires no compiler changes.

Use a channel for a single character or block. Add a caller-owned reader
when read-ahead helps. A caller can handle each result with `CASE` on
either modern Atari backend. On MIR6502 the caller can also use `?`
and the [generic library operations](OPTION_RESULT_LIBRARY_DESIGN.md#operations).

## Start with a channel

The caller opens the channel and remains responsible for closing it.
`ReadWord` borrows the channel, reads a big-endian word with two calls
to `CIO.GetD` and returns immediately if either read fails.

```text
USE ATARI.CIO

CIO.ReadValue<CARD> FUNC ReadWord(BYTE channel)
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

## Channel operations

| Proposed call | Result | Meaning of success |
| --- | --- | --- |
| `CIO.Open(channel,path,mode,aux)` | `CIO.Result` | The caller owns the open channel. |
| `CIO.Close(channel)` | `CIO.Result` | The close completed. |
| `CIO.GetD(channel)` | `CIO.ReadValue<CHAR>` | One character, including any of the 256 byte values. |
| `CIO.PutD(channel,ch)` | `CIO.Result` | One character written. |
| `CIO.BGet(channel,dest,size)` | `CIO.BlockResult` | A byte count and an indication of whether CIO reported EOF. |
| `CIO.ReadBlock(channel,dest,size)` | `CIO.ReadResult` | Preserve the three-way match for existing callers. |
| `CIO.BPut(channel,src,size)` | `CIO.Result` | The block write completed. |
| `CIO.XIO(channel,command,aux1,aux2,spec)` | `CIO.Result` | The handler completed the special command. |

Channels, modes, commands and auxiliary values are `BYTE`. Both `GetD`
and `PutD` use `CHAR`. Paths and specifications are counted `STRING`
values. Block transfers use a `BYTE POINTER` and a `CARD` byte count.
Preserve `READ_ONLY` and `WRITE_ONLY`. Callers supply valid storage for
the requested extent.
Keep `Note`, `Point` and `Status` for a follow-up covering device position
and status data. Existing `SYS.Note` and `SYS.Point` remain available.

## Share the types, keep the operations optional

Today `CIO.NextByte(input)?` works because [checked propagation](TYPED_ERROR_PROPAGATION_DESIGN.md)
recognizes the variant's shape. Yet `CIO.NextByte(input) |> R.Map(F)`
fails with `expected an instance of Result` even for a matching `BYTE`
callback. The current `CIO.ReadValue<T>` and `R.Result<T,CIO.ReadError>`
are separate nominal types. Generic calls require the same definition.

Give the two success forms one definition each in a type-only module.

```text
MODULE RESULTS.TYPES
PUBLIC TYPE Result<T,E>=VARIANT [OK [T value] ERROR [E error]]
PUBLIC TYPE Status<E>=VARIANT [OK ERROR [E reason]]
ENDMODULE
```

In [`RESULTS`](../../embedded/modules/results.act), add
`USE RESULTS.TYPES AS RT` and replace the old definition with
`PUBLIC TYPE Result<T,E>=RT.Result<T,E>`. Existing `R.Result` spellings
and operations stay available. In `ATARI.CIO` use the following declarations.

```text
USE RESULTS.TYPES AS RT

PUBLIC TYPE Result=RT.Status<BYTE>
PUBLIC TYPE ReadError=VARIANT [END_OF_FILE DEVICE [BYTE status]]
PUBLIC TYPE ReadStatus=RT.Status<ReadError>
PUBLIC TYPE ReadValue<T>=RT.Result<T,ReadError>

PUBLIC TYPE Block=[CARD count BYTE atEnd]
PUBLIC TYPE BlockResult=RT.Result<Block,BYTE>
```

* `Status<E>` has a payload-free `OK`. Check it as a statement, as in
  `CIO.Close(channel)?`. A status can forward its error to a value-returning
  function with exactly the same error type.
* `Result<T,E>` carries a value on success. A check yields that value.
  `R.Map` changes the success type. `R.AndThen` chains operations with
  the same error type. The CIO aliases share type identity, layout and
  specializations with their targets and require no conversion.
* `CIO.ReadError` distinguishes EOF from a status code. The inner
  `.DEVICE(status)` carries the original byte, including a failure
  detected by the channel checks in the library.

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
| `GetD` or `NextByte` | `.ERROR(.END_OF_FILE)` once no character or buffered byte remains | `.ERROR(.DEVICE(status))` |
| `ReadExact` or `SkipExact` | `.ERROR(.END_OF_FILE)` if the request cannot be satisfied | `.ERROR(.DEVICE(status))` |
| `BGet` | `.OK(part)` with `part.atEnd=1` and `part.count` usable bytes | `.ERROR(status)` |
| `ReadBlock` | `.END_OF_FILE(n)` with `n` usable bytes | `.ERROR(status)` |

A character request needs one character. A successful character with
value `$88` is data. For an exact read, a copied prefix and the advance
of the input position survive a failure.

A block request may succeed with a short final block. Both ordinary
and final blocks carry a count, so put the count and EOF flag in one
record. Set `count` from the actual IOCB transfer length. Set `atEnd`
to 1 only when CIO reports EOF and to 0 on ordinary success. A zero
count alone says nothing about EOF. On Atari, the record takes three
bytes and the complete `BlockResult` takes four.

### Copy a block without losing its tail

This function borrows two open channels. Both operations have `BYTE`
errors, so either check can forward a device failure. The caller gets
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
TYPE DigitRead=CIO.ReadValue<Option<BYTE>>

Option<BYTE> FUNC Digit(CHAR ch)
  IF ch<'0 OR ch>'9 THEN RETURN(.NONE) FI
RETURN(.SOME(BYTE(ch-'0)))

DigitRead FUNC FirstDigit(STRING path)
  ON BYTE(status) RETURN(.ERROR(.DEVICE(status)))

  CIO.Open(DIGIT_CHANNEL,path,CIO.READ_ONLY,0)?
  LET input=CIO.GetD(DIGIT_CHANNEL)
  LET closed=CIO.Close(DIGIT_CHANNEL)

  LET ch=input?
  LET value=Digit(ch)
  closed?
RETURN(.OK(value))

PROC Main()
  CASE FirstDigit("D:DIGIT.TXT") OF
    WHEN .OK(.SOME(n)) THEN SYS.PrintBE(n)
    WHEN .OK(.NONE) THEN SYS.PrintE("No digit")
    WHEN .ERROR(.END_OF_FILE) THEN SYS.PrintE("Empty file")
    WHEN .ERROR(.DEVICE(status)) THEN
      SYS.Print("CIO error ")
      SYS.PrintBE(status)
  ESAC
RETURN
ENDMODULE
```

The character `0` yields `.OK(.SOME(0))`. A letter yields `.OK(.NONE)`.
An empty file yields `.ERROR(.END_OF_FILE)`.

| Operation | Effect on ownership and error reporting |
| --- | --- |
| `Open(...)?` | On failure, the `ON BYTE` handler returns a device error. The caller has no channel to close. |
| `GetD(...)` then `Close(...)` | Save both results. Every successful open has exactly one close, even on EOF or a device error. |
| `input?` | Forward the saved read failure, including EOF, even if the close also failed. |
| `Digit(ch)` then `closed?` | Convert a successful read once. A failed close goes to `ON BYTE`. Otherwise return the converted value. |

The read carries `CIO.ReadError`, so the `BYTE` handler only receives
open and close failures. Checking the read at the call site would
return before cleanup. The same ordering works for any resource whose
release can fail.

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

CIO.ReadValue<Option<CARD>> FUNC FirstScore(STRING path)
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

The enclosing routine must handle or forward `CIO.ReadError`.
`NextByte` returns `CIO.ReadValue<BYTE>`. The exact operations return
`CIO.ReadStatus`. Keep the flag-returning `ReadByte`, `ReadBytes` and
`SkipBytes` interfaces. A capacity of zero selects the reader's
single-byte storage. An exact request for zero bytes succeeds without
a refill.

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
| [One direct read and two saved results](#read-a-digit-and-close-the-channel) | 2,201 | 2,114 | 4,228 |

The pipeline and the explicit call `R.Map(CIO.GetD(channel),@Digit)`
produced byte-identical XEX files at both goals. The last row also
removes the separate read helper and the call to `R.IsOk`.

A separate block-copy driver used both the byte count and EOF flag.
The record version measured 2,105 bytes at `-O2` and 2,078 at `-Os`.
Using a nested variant with `DATA(n)` and `END_OF_FILE(n)` measured
2,172 and 2,140 bytes respectively. Both complete results take four
bytes of data. The record lets the caller read the count directly.

Repeat these comparisons with the bundled implementation. Use these
figures to investigate extra calls and copies. Keep acceptance tests
focused on behavior and report size changes separately.

## Migration decisions

Two changes require source edits. Ship each with its affected library
code, samples, fixtures and documentation.

| Current use | Migration |
| --- | --- |
| `CASE CIO.BGet(...) OF` with three `CIO.ReadResult` arms | Switch to `CIO.ReadBlock(...)` to retain the arms. For checked code, bind `LET part=CIO.BGet(...)?` and use `part.count` and `part.atEnd`. |
| `CIO.ReadError.ERROR(status)` | Use `CIO.ReadError.DEVICE(status)`. In a nested pattern, write `.ERROR(.DEVICE(status))`. The outer result still uses `ERROR`. |

Give `BGet` a single return type. Keep `ReadBlock` as a compatibility
adapter over one call to `BGet`. On success, return `DATA(part.count)`
when `part.atEnd=0` and `END_OF_FILE(part.count)` otherwise. Forward
`ERROR(status)` unchanged. The adapter keeps `CIO.ReadResult` and
performs no second transfer.

The `DEVICE` rename affects both qualified constructors and nested
dotted patterns. A transparent type alias cannot add a second spelling
for a constructor. Update [ATARI.IMAGE](../../embedded/modules/atari/image.act),
[Koala](../../samples/graphics/koala/koala.act), the reader fixtures,
the [digit example](../../samples/option-result/main.act) and
[Chapter 18](../../manual/chapters/18-errors.md) together.

### Delivery order

1. Introduce `RESULTS.TYPES` and preserve `RESULTS.Result` through an alias.
2. Adopt the shared types for `CIO.Result`, `ReadStatus` and `ReadValue<T>`.
3. Add checked `GetD` and `PutD` with their CIOV driver support.
4. Introduce the block record, migrate `BGet` and the reader refill path,
   and retain the three-way `ReadBlock` adapter.
5. Rename the inner read error constructor to `DEVICE` across consumers.
6. Add the five-argument checked `XIO` and test it separately.
7. Publish the channel and reader examples, update the manual and
   record the final comparisons.

## Acceptance checks

1. Confirm that `CIO.ReadValue<CHAR>` and `R.Result<CHAR,CIO.ReadError>`
   select one specialization of the same generic routine. Check
   `R.Map` and `R.AndThen` across the alias boundary. Reject a `BYTE`
   callback for `GetD` and mismatched error types for `AndThen`.
   Confirm that `CIO.Close(channel)?` works as a statement and a
   value-bearing check requires a value context.
2. Extend the [CIO VM tests](../../tools/vm-runtime-tests/tests/cio.rs).
   Cover `$00`, `$88`, `$9B` and `$FF` as data, closed and invalid channels,
   a busy open, short exact reads and two independent buffers. Check
   actual commands, counts, auxiliary bytes and untouched neighboring
   channels. Verify that empty block requests bypass CIOV.
3. Exercise EOF with zero and nonzero counts, including the 261-byte
   copy. Verify that the reader drains the final block. Accept
   `LET part=CIO.BGet(...)?` with a `BYTE` failure path. Retain the
   rejection of `ReadBlock(...)?` and flag-returning `SkipBytes(...)?`.
   A standalone `BGet(...)?` statement must diagnose a discarded
   success value now that the result has two alternatives.
4. Use a controlled handler for `XIO`. Check zero auxiliaries, empty and
   maximum-length specifications, preserved caller strings, a rejected
   ordinary command and a device error. Keep the legacy `SYS` fixtures
   unchanged.
5. Run the [digit cases](../../tools/vm-runtime-tests/tests/option_result.rs)
   for `0`, `7`, a letter, an empty file, failed open, failed read, failed
   close and both failures together. Verify conversion counts, exactly
   one close per successful open and the first error.
6. Exercise explicit `CASE` clients on both modern Atari backends and
   runtimes. Check the modern examples on standalone MIR6502 at `-O2`
   and `-Os`. Compare linked bytes, static storage, device calls and
   cycles. Verify that a direct character-only program pulls in no
   reader buffer or unused generic operations.
