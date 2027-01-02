# Checked Atari CIO with familiar Action! calls

**Design proposal for Modern Action!** The baseline is `93fb2c9d` on
`main`, with the bundled `RESULTS` and `OPTIONS` libraries and the
`OK` / `ERROR` convention. The examples below assume the
[Option and Result syntax plan](OPTION_RESULT_SYNTAX_IMPLEMENTATION_ORDER.md).
They describe the proposed interface.

## Start with a channel

A programmer who has already opened channel 2 should be able to read a
big-endian word with two calls to `GetD`. The caller owns the channel.
The function below borrows it and returns immediately if either read fails.

```text
USE ATARI.CIO

CIO.ReadValue<CARD> FUNC ReadWord(BYTE channel)
  USE ALL FROM CIO
  LET high=GetD(channel)?
  LET low=GetD(channel)?
RETURN(.OK((CARD(high) LSH 8)%low))
```

The [Action! reference manual](https://www.noniandjim.com/Jim/atari/ACTION_REF_MANUAL.pdf#page=167)
uses `GetD` and `PutD` for character I/O and `XIO` for device commands.
The [Action! Toolkit](https://www.atarionline.pl/biblioteka/materialy_ksiazkowe/Action_Toolkit,_The.pdf#page=9)
adds `BGet` and `BPut` for blocks. Keep these names and put the channel
first. A reader object becomes useful when the application wants read-ahead.

Keep [`SYS`](../../embedded/modules/sys.act) and its existing runtime and
error-vector behavior intact. [`ATARI.CIO`](../../embedded/modules/atari/cio.act)
returns checked values for local handling. A program can qualify both
interfaces as `SYS.GetD` and `CIO.GetD`. Open only one set of overlapping
names in a scope. In particular, keep `RESULTS` qualified as `R` when
opening `CIO` because both export a type named `Result`.

## Channel operations

| Proposed call | Result | Meaning of success |
| --- | --- | --- |
| `Open(channel,path,mode,aux)` | `CIO.Result` | The caller owns the open channel. |
| `Close(channel)` | `CIO.Result` | The close completed. |
| `GetD(channel)` | `CIO.ReadValue<CHAR>` | One character, including any of the 256 byte values. |
| `PutD(channel,ch)` | `CIO.Result` | One character written. |
| `BGet(channel,dest,size)` | `CIO.BlockResult` | A byte count and an indication of whether CIO reported EOF. |
| `BPut(channel,src,size)` | `CIO.Result` | The block write completed. |
| `XIO(channel,command,aux1,aux2,spec)` | `CIO.Result` | The handler completed the special command. |

Channels, modes, commands and auxiliary values are `BYTE`. Paths and
specifications are counted `STRING` values. Block transfers use a
`BYTE POINTER` and a `CARD` byte count. Preserve `READ_ONLY` and
`WRITE_ONLY`. Callers supply valid storage for the requested extent.
Keep `Note`, `Point` and `Status` for a follow-up covering device position
and status data. Existing `SYS.Note` and `SYS.Point` remain available.

## Share the type, keep the operations optional

Today `CIO.NextByte(input)?` works, while
`R.Map(CIO.NextByte(input),@Digit)` fails with `expected an instance of Result`
even for a matching byte callback. Checked propagation recognizes the
variant's shape. Generic calls require the defining type's identity.

Put the single public definition of `Result<T,E>` in `RESULTS.TYPES`.
In `RESULTS`, import that module as `RT` and expose
`PUBLIC TYPE Result<T,E>=RT.Result<T,E>` alongside the existing operations.
Use the same definition in `ATARI.CIO`.

```text
USE RESULTS.TYPES AS RT

PUBLIC TYPE Result=VARIANT [OK ERROR [BYTE status]]
PUBLIC TYPE ReadError=VARIANT [END_OF_FILE DEVICE [BYTE status]]
PUBLIC TYPE ReadStatus=VARIANT [OK ERROR [ReadError reason]]
PUBLIC TYPE ReadValue<T>=RT.Result<T,ReadError>

PUBLIC TYPE Block=VARIANT [DATA [CARD count] END_OF_FILE [CARD count]]
PUBLIC TYPE BlockResult=RT.Result<Block,BYTE>
```

The aliases share constructor identities, layout and generic specializations
with `RESULTS.Result`. A named alias introduces no conversion. Keep the two
variants with payload-free `OK` for operations checked as statements.
`R.Map` and `R.AndThen` operate on value-bearing results. `AndThen` requires
the same error type at each step.

This dependency split matters on Atari. The classic backend accepts
generic types but rejects a module containing generic routines, even when
the caller never invokes them. A selective import controls visibility.
The shared module must compile without those routines. Keep the core CIO
bodies usable with explicit `CASE` in modern classic and MIR6502. Client
examples using `?` and generic operations target MIR6502.

The library has no dependency on `OPTIONS`. A client decides when absence
is meaningful. A matching `OPTIONS.TYPES` split can serve clients needing
only that type. No compiler rule should recognize any of these module names.

## End of file depends on the request

| Operation | Device reports EOF | Other failure |
| --- | --- | --- |
| `GetD` or buffered `GetD` | `.ERROR(.END_OF_FILE)` | `.ERROR(.DEVICE(status))` |
| `ReadExact` or `SkipExact` | Same failure if the requested count cannot be satisfied | `.ERROR(.DEVICE(status))` |
| `BGet` | `.OK(.END_OF_FILE(n))` with `n` usable bytes | `.ERROR(status)` |

A character request needs one character. A block request can end normally
with a short block. Preserve the actual count from the IOCB, even when
it is zero. Only the status identifies EOF. A successful character with
value `$88` is data. For an exact read, a copied prefix and the advance
of the input position survive a failure.

### Copy a block without losing its tail

This function borrows two open channels. Both operations have `BYTE`
errors, so either check can forward a device failure. The caller gets
the original block description after the write succeeds.

```text
CIO.BlockResult FUNC CopyBlock(BYTE src,dst BYTE POINTER buffer CARD size)
  LET part=CIO.BGet(src,buffer,size)?
  LET count=CASE part OF
    WHEN .DATA(n) THEN n
    WHEN .END_OF_FILE(n) THEN n
  ESAC
  CIO.BPut(dst,buffer,count)?
RETURN(.OK(part))
```

For a 261-byte file and 256-byte requests, the existing
[burst transfer test](../../tools/vm-runtime-tests/fixtures/cio-burst.act)
copies 256 bytes, then five more. The second call must write those five
bytes before the caller stops. For a zero-byte request on a valid channel,
`BGet` returns `.OK(.DATA(0))` and `BPut` returns `.OK`. Neither advances
the stream. On a device error, do not assume the device rolled back a
partial transfer.

## Read a digit and close the channel

The first character can be a digit, another character, or missing. A
device failure needs its status. The following proposed replacement for
the digit sample uses one direct character read and no reader allocation.

```text
MODULE DIGITS
USE ATARI.CIO
USE RESULTS AS R
USE Option FROM OPTIONS
USE SYS

CONST BYTE DIGIT_CHANNEL=2
TYPE DigitRead=CIO.ReadValue<Option<BYTE>>

Option<BYTE> FUNC Digit(CHAR ch)
  IF ch<'0 OR ch>'9 THEN RETURN(.NONE) FI
RETURN(.SOME(BYTE(ch-'0)))

DigitRead FUNC ReadDigit(BYTE channel)
  USE ALL FROM CIO
RETURN(GetD(channel) |> R.Map(Digit))

DigitRead FUNC FirstDigit(STRING path)
  ON BYTE(status) RETURN(.ERROR(.DEVICE(status)))

  CIO.Open(DIGIT_CHANNEL,path,CIO.READ_ONLY,0)?
  LET outcome=ReadDigit(DIGIT_CHANNEL)
  LET closed=CIO.Close(DIGIT_CHANNEL)
  IF R.IsOk(outcome) THEN closed? FI
RETURN(outcome)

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

`Map` calls `Digit` once for a character and skips it on failure. The
input character `0` yields `.OK(.SOME(0))`. A letter yields `.OK(.NONE)`.

`FirstDigit` owns the channel. A failed open returns without closing.
After a successful open, save the read result, close exactly once and
report a close failure only if the read succeeded. The `ON BYTE` handler
converts open and close statuses to `ReadError`. A check on `ReadDigit`
before the close would bypass cleanup. There is no implicit resource
management in [checked propagation](TYPED_ERROR_PROPAGATION_DESIGN.md).

### Where Option propagation fits

To turn a digit into points, apply `?` inside the function responsible
for absence. Applying it to an option inside `FirstDigit` would be a
type error because that function returns a result.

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

Offer `ATARI.CIO.BUFFER` for repeated small reads such as decoding a
[Koala picture](../../samples/graphics/koala/koala.act). A reader borrows
one open channel and caller-owned storage. It never opens or closes the
channel. Use a separate reader and storage for each concurrent stream.

```text
USE ATARI.CIO.BUFFER AS BUF

BUF.Reader input
BYTE ARRAY cache(2048)

BUF.Init(@input,channel,@cache(0),SIZEOF(cache))
LET first=BUF.GetD(@input)?
BUF.SkipExact(@input,1)?
BUF.ReadExact(@input,dest,count)?
```

This fragment assumes an enclosing routine that can forward or handle
`CIO.ReadError`. `BUF.GetD` returns `CIO.ReadValue<CHAR>`. The exact
operations return `CIO.ReadStatus`. Keep the existing byte-oriented
`CIO.NextByte` result as `CIO.ReadValue<BYTE>`. A capacity of zero uses
the reader's single-byte storage. An exact request for zero bytes succeeds
without a refill.

Drain the last block before reporting EOF. Once a reader has prefetched
bytes, a direct `GetD` or `BGet` on its channel would skip those bytes.
Use one read path for the stream. After reopening or explicitly repositioning
the channel, reinitialize the reader to discard stale data. Keep allocation
under caller control.

Initially let `ATARI.CIO.BUFFER` depend on `ATARI.CIO` and alias its
`Reader`. Forward to the existing implementation so the old and new names
share one position and one error state. This keeps module dependencies
acyclic and lets existing `CIO.InitReader`, flag-returning reads and checked
exact reads continue to work.

## CIOV boundary

Keep the volatile IOCB table and the call to `$E456` in the
[driver](../../embedded/modules/atari/cio/driver.act). The channel routines
validate channel 0 through 7 before preparing its IOCB. Preserve status 134 for an
invalid channel and 129 for opening a busy one. Use the returned status
in Y, with bit 7 set for failure, and snapshot any count before the next
operation. The [Atari Technical Reference Notes](https://www.atarimania.com/documents/atari-800-technical-reference-notes.pdf#page=41)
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

## Migration decisions

Introduce the shared type and direct character calls first. Provide the
buffered interface without removing the current reader entry points.
Two proposed changes require targeted source migrations. Land each with
its affected library code, samples, tests and manual changes.

| Existing use on `main` | Proposed migration |
| --- | --- |
| `CASE CIO.BGet(...) OF` with three `CIO.ReadResult` arms | Change the call to `CIO.ReadBlock(...)` to retain those arms, or adopt `CIO.BlockResult` and match the nested block. |
| `CIO.ReadError.ERROR(status)` | Rename this inner case to `CIO.ReadError.DEVICE(status)`. The outer result still uses `ERROR`. Update `ATARI.IMAGE`, both reader fixtures, the digit example and Koala together. |

Keep `CIO.ReadResult` as the original three-way type for `ReadBlock`.
Implement that adapter by matching one `BGet` result and returning
`DATA(n)`, `END_OF_FILE(n)` or `ERROR(status)`. Keep `ReadBlock(...)?`
invalid. Check that `BGet(...)?` now succeeds in a value context with a
valid `BYTE` failure path. Do not overload `BGet` by expected return type.

The `DEVICE` rename is a separate readability decision. It avoids nested
`.ERROR(.ERROR(status))`. It can be deferred without affecting either
the shared type or the block protocol. A transparent alias cannot provide
two spellings for a constructor.

## Acceptance before switching the examples

1. Check that `CIO.ReadValue<CHAR>` and `R.Result<CHAR,CIO.ReadError>`
   select one specialization. Compare the pipeline with a direct checked
   read and conversion. Reject a callback expecting the wrong nominal type.
2. Extend the [CIO VM tests](../../tools/vm-runtime-tests/tests/cio.rs).
   Cover `$00`, `$88`, `$9B` and `$FF` as data, EOF with zero and nonzero
   counts, closed and invalid channels, a busy open, empty requests,
   short exact reads and two independent buffers. Check the actual IOCB
   commands, counts, auxiliary bytes and untouched neighboring channels.
3. Use a controlled handler for `XIO`. Check zero auxiliaries, empty and
   maximum-length specifications, preserved caller strings, a rejected
   ordinary command and a device error. Compare the legacy `SYS` fixtures
   unchanged.
4. Run the digit example for `0`, `7`, a letter, an empty file, failed open,
   failed read, failed close and both failures together. Verify conversion
   counts, exactly one close per successful open and the first error.
5. Exercise explicit `CASE` clients on both Atari backends and runtimes.
   Check the modern examples on standalone MIR6502 at `-O2` and `-Os`.
   Compare linked bytes, static storage, device calls and cycles against
   the current reader and block examples. Verify a direct character-only
   program pulls in no reader buffer or unused generic operations.
