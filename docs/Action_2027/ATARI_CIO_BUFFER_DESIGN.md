# Buffered input with ATARI.CIO.BUFFER

**Implemented.** [ATARI.CIO.BUFFER](../../embedded/modules/atari/cio/buffer.act)
provides checked `ReadByte`, `ReadBytes` and `SkipBytes` operations on a
borrowed channel. A successful call always completes the request.
See the [source migration](#source-migration), [implementation plan](ATARI_CIO_BUFFER_IMPLEMENTATION_PLAN.md)
and [standalone results](ATARI_CIO_BUFFER_RESULTS.md).

## Where buffering belongs

`ATARI.CIO` owns channels, device commands and Atari status codes. Keep
`Open`, `Close`, `GetD`, `PutD`, `BGet`, `BPut` and `XIO` there. A file
copier can use `BGet` to process whatever the device returned, including
a short final block. A decoder asking for a two-byte field needs both bytes.
It should be able to read them across two blocks in one call.

The [buffer module](../../embedded/modules/atari/cio/buffer.act)
imports `ATARI.CIO` for `BGet` and the result types, and `SYS` for
`MoveBlock`. The channel module has no dependency on the reader. A program
that only calls `GetD` needs no reader code, storage or initialization.

## Public interface

With `USE ATARI.CIO.BUFFER AS Buf`, callers have access to `Buf.Reader` and
four routines. In the table, `input` is a `Buf.Reader POINTER`, `channel` is a
`BYTE`, `cache` and `dest` are `BYTE POINTER` values, and `capacity` and
`count` are byte counts of type `CARD`.

| Call | Return type | Effect |
| --- | --- | --- |
| `Buf.InitReader(input,channel,cache,capacity)` | `PROC` | Attach to the current channel position and reset the reader. |
| `Buf.ReadByte(input)` | `CIO.Value<BYTE>` | Return the next byte as `.OK(b)`. |
| `Buf.ReadBytes(input,dest,count)` | `CIO.Result` | Copy exactly `count` bytes to `dest`. |
| `Buf.SkipBytes(input,count)` | `CIO.Result` | Consume exactly `count` bytes without copying them. |

Both bulk operations return `.OK` on success. All three functions return
`.ERROR(e)` on failure, with the same `CIO.IOError` that channel calls use.
Callers can match the result with `CASE`, forward it with `?` or handle it
with `ON CIO.IOError(e)`. No caller needs to inspect a mutable error field.

## Example

A file contains a one-byte name length, the name and a big-endian score.
The bytes `02 41 42 01 2C` encode the name AB and the score 300. The reader
skips the name without allocating space for it.

```text
MODULE SCORES
USE ATARI.CIO
USE ATARI.CIO.BUFFER AS Buf
USE SYS

CIO.Value<CARD> FUNC ReadScore(Buf.Reader POINTER input)
  BYTE ARRAY score(2)

  LET length=Buf.ReadByte(input)?
  Buf.SkipBytes(input,length)?
  Buf.ReadBytes(input,@score(0),2)?
RETURN(.OK((CARD(score(0)) LSH 8)%score(1)))

CIO.Value<CARD> FUNC LoadScore(STRING path)
  Buf.Reader input
  BYTE ARRAY cache(64)

  CIO.Open(2,path,CIO.READ_ONLY,0)?
  Buf.InitReader(@input,2,@cache(0),SIZEOF(cache))
  LET result=ReadScore(@input)
  LET closed=CIO.Close(2)
  LET points=result?
  closed?
RETURN(.OK(points))

PROC Main()
  ON CIO.IOError(e)
    BEGIN
      SYS.PrintBE(BYTE(e))
      RETURN
    END

  SYS.PrintCE(LoadScore("D:SCORE.BIN")?)
RETURN
ENDMODULE
```

`ReadScore` borrows the reader. `LoadScore` owns the channel. It saves
the read result, closes the channel exactly once, then checks the results
in order. A failed open skips the close. A read failure takes precedence
over a close failure. The handler in `Main` runs only when the caller
checks the returned result. The sample uses modern Atari MIR6502.

## Reader state and lifetime

- `InitReader` performs no I/O. It borrows an open channel and writable
  cache. A capacity of zero selects one byte inside the reader and ignores
  the cache pointer. Keep the reader at a stable address and the cache
  alive until the last read. Use separate storage for the destination.
- Each reader owns its cursor. Keep one active reader per channel. If a
  refill fetches 64 bytes and the parser consumes one, the next 63 bytes
  are in the cache. A direct `CIO.GetD` or `CIO.BGet` would skip them.
  Reinitialization discards unread bytes without rewinding the channel.
  Reinitialize after reopening or repositioning.
- Keep the cursor, unread extent, pending EOF and failure state in the
  reader. Treat its fields as implementation details. Copying the record
  cannot create an independent stream. Saved results retain their own
  values across later calls and reinitialization.

## Exact reads and end of file

Consume buffered bytes first. Only the private `Refill` routine calls
`CIO.BGet`, always with a positive capacity. Copy contiguous spans with
`SYS.MoveBlock`. Skipping advances the same cursor and refills as needed.
Each public function constructs its result directly.

| Condition | Reader behavior |
| --- | --- |
| Zero-byte read or skip | Return `.OK` without accessing the destination, changing state or calling CIO, even after EOF or failure. |
| Short block without EOF | Consume the bytes and refill if the request still needs data. |
| EOF with bytes | Deliver every byte before reporting EOF. A request ending on the last byte succeeds. |
| EOF before completion | Return `.ERROR(.END_OF_FILE)` until reinitialized. Keep any copied prefix and leave the remaining destination bytes untouched. Skipped bytes stay consumed. |
| Device failure | Preserve the exact error code, including unnamed codes. Return it on subsequent nonempty requests until reinitialized. |
| Nonempty refill request returns zero bytes without EOF | Report `.ERROR(.DEVICE_ERROR)` until reinitialized. This prevents an endless retry without inventing an EOF. `BGet` still reports the actual count and EOF flag. |

For example, if the final block supplies five bytes with EOF, skipping
three and reading two both succeed. The next `ReadByte` reports EOF
without another device call. A byte whose value is `$88` is ordinary data.
Only the device status indicates EOF. Exact reads do not promise rollback
or report a partial count. Choose `CIO.BGet` from the start when the
caller needs a partial count.

## Source migration

Add `USE ATARI.CIO.BUFFER AS Buf` to modules that read through a buffer.
Keep `USE ATARI.CIO` for channel operations and the shared error type.
`ATARI.CIO` no longer exports a reader or flag-returning operations.

| Previous interface | Current interface |
| --- | --- |
| `CIO.Reader`, `CIO.InitReader(...)` | `Buf.Reader`, `Buf.InitReader(...)` |
| `b=CIO.NextByte(p)?` or a flag check on `CIO.ReadByte(p,@b)` | `b=Buf.ReadByte(p)?` |
| `CIO.ReadExact(p,d,n)?` or a flag check on `CIO.ReadBytes(p,d,n)` | `Buf.ReadBytes(p,d,n)?` |
| `CIO.SkipExact(p,n)?` or a flag check on `CIO.SkipBytes(p,n)` | `Buf.SkipBytes(p,n)?` |

Explicit `CASE` works on both modern Atari backends. The `?` and `ON`
examples require MIR6502. The [explicit](../../fixtures/runtime/option-result/reader-explicit.act)
and [modern](../../fixtures/runtime/option-result/reader-modern.act) examples use
the public interface. The [Koala guide](../../samples/graphics/koala/README.md),
[variant tutorial](../tutorials/VARIANTS.md) and
[manual](../../manual/chapters/18-errors.md) show how to handle failures.

### One Koala decoder

The [viewer](../../samples/graphics/koala/viewer.act) uses the
[KOALA decoder](../../samples/graphics/koala/koala.act) for raw pictures
and horizontal and vertical runs, including runs that cross columns.
The [disk build](../../samples/graphics/koala/README.md#run-from-disk)
still uses `viewer.act`. The separate `high-level.act` entry point has
been retired.

Removing `ATARI.IMAGE` breaks external imports. To migrate, put `koala.act`
beside the program or on its module search path, change `USE ATARI.IMAGE`
to `USE KOALA` and use `KOALA.LoadPIC` and `KOALA.Result`. The arguments
and public outcomes stay the same. The migrated decoder requires MIR6502.

Use `?` for reads and skips. Handle `CIO.IOError` where the decoder can
interpret it. Only EOF during a required read means `TRUNCATED`. Preserve
other device codes in `IO_ERROR` and keep invalid runs distinct from
truncated input. Keep channel ownership in `LoadPIC`. Close once after a
successful open, preserve the first failure and install the palette only
after decoding and closing both succeed.

`ReadRun` translates a checked failure into `READ_FAILED(e)`.
`Decode` passes the cause to `ReadFailure`. The [matched comparison](ATARI_CIO_BUFFER_RESULTS.md#matched-viewers)
shows why the decoder keeps this case in `Run`.

## Prototype measurements

A temporary embedded module built from `02fc0fe9` used the existing refill
and span loops, returned typed results directly and checked for stalled
refills. The comparison used the program above and the same program with
the checked names from that revision. Sizes cover the complete standalone XEX.
Cycles cover the VM call through printing 300 and returning, with the
five-byte input above and no physical disk latency.

| MIR6502 | Earlier XEX bytes | Prototype XEX bytes | Earlier cycles | Prototype cycles |
| --- | ---: | ---: | ---: | ---: |
| `-O2` | 4,080 | 4,023 | 7,366 | 7,056 |
| `-Os` | 4,052 | 3,937 | 7,861 | 7,483 |

Both versions passed ten cases per goal, including a split score, a skip
across two refills, early EOF and simultaneous read and close failures.
An eleventh case simulated a successful device status with zero bytes
for a 64-byte request. The prototype returned `.ERROR(.DEVICE_ERROR)` and
closed once. A separate caller using explicit `CASE` passed all eleven cases
on the standalone classic backend in modern mode.

The [final measurements](ATARI_CIO_BUFFER_RESULTS.md) cover the shipped
score example and viewer. The [previous Koala comparison](ATARI_CIO_LIBRARY_RESULTS.md#matched-koala-readers)
also changed how the decoder read run lengths. The new comparison keeps
the 2 KiB buffer and the single two-byte length read unchanged.

Buffered output, line input, typed number readers and a portable stream
interface are separate proposals. This split requires no compiler changes.
