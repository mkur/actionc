# Buffered input with ATARI.CIO.BUFFER

**Proposed library change.** Move the reader out of
[ATARI.CIO](ATARI_CIO_LIBRARY_DESIGN.md)
and give it one checked interface. Keep the familiar names `ReadByte`,
`ReadBytes` and `SkipBytes`. A successful call always completes the request.
The [shipped library](../../embedded/modules/atari/cio.act) still exposes
both the flag and checked interfaces.

The [implementation plan](ATARI_CIO_BUFFER_IMPLEMENTATION_PLAN.md)
separates the Koala migration from the change to the reader itself.

## Where buffering belongs

`ATARI.CIO` owns channels, device commands and Atari status codes. Keep
`Open`, `Close`, `GetD`, `PutD`, `BGet`, `BPut` and `XIO` there. A file
copier can use `BGet` to process whatever the device returned, including
a short final block. A decoder asking for a two-byte field needs both bytes.
It should be able to read them across two blocks in one call.

Put that policy in `embedded/modules/atari/cio/buffer.act`. The new module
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
Each public function constructs its result directly. Remove the flag
interface and the extra calls through `NextByte`, `ReadExact` and `SkipExact`.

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

This is a breaking change. Move the bundled callers with the reader.
Do not re-export the old names from `ATARI.CIO` or add a second error type.

| Currently shipped | Proposed |
| --- | --- |
| `CIO.Reader`, `CIO.InitReader(...)` | `Buf.Reader`, `Buf.InitReader(...)` |
| `b=CIO.NextByte(p)?` or a flag check on `CIO.ReadByte(p,@b)` | `b=Buf.ReadByte(p)?` |
| `CIO.ReadExact(p,d,n)?` or a flag check on `CIO.ReadBytes(p,d,n)` | `Buf.ReadBytes(p,d,n)?` |
| `CIO.SkipExact(p,n)?` or a flag check on `CIO.SkipBytes(p,n)` | `Buf.SkipBytes(p,n)?` |

Keep the buffer library usable with explicit `CASE` on both modern Atari
backends. The `?` and `ON` examples require MIR6502.
Migrate the [explicit](../../fixtures/runtime/option-result/reader-explicit.act)
and [modern](../../fixtures/runtime/option-result/reader-modern.act)
examples together. They currently seed reader fields directly. Keep their
input, EOF and device-error cases independent of the new record layout.
Update the [Koala guide](../../samples/graphics/koala/README.md),
[variant tutorial](../tutorials/VARIANTS.md) and
[manual](../../manual/chapters/18-errors.md) when the module ships.

### One Koala decoder

Keep the [KOALA decoder](../../samples/graphics/koala/koala.act) and use
the current high-level viewer as `samples/graphics/koala/viewer.act`.
This preserves the [documented disk build](../../samples/graphics/koala/README.md#run-from-disk).
Retire the low-level viewer and the bundled `ATARI.IMAGE` module. Its only
in-tree caller is that viewer. Both decoders already handle raw pictures
and horizontal and vertical runs, including runs that cross columns.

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

## Cost and verification

A temporary embedded module built from `02fc0fe9` used the existing refill
and span loops, returned typed results directly and checked for stalled
refills. The comparison used the program above and the same program with
the current checked names. Sizes cover the complete standalone XEX.
Cycles cover the VM call through printing 300 and returning, with the
five-byte input above and no physical disk latency.

| MIR6502 | Current XEX bytes | Proposed XEX bytes | Current cycles | Proposed cycles |
| --- | ---: | ---: | ---: | ---: |
| `-O2` | 4,080 | 4,023 | 7,366 | 7,056 |
| `-Os` | 4,052 | 3,937 | 7,861 | 7,483 |

Both versions passed ten cases per goal, including a split score, a skip
across two refills, early EOF and simultaneous read and close failures.
An eleventh case simulated a successful device status with zero bytes
for a 64-byte request. The prototype returned `.ERROR(.DEVICE_ERROR)` and
closed once. A separate caller using explicit `CASE` passed all eleven cases
on the standalone classic backend in modern mode.

These numbers compare two checked interfaces. The [previous Koala
comparison](ATARI_CIO_LIBRARY_RESULTS.md#matched-koala-readers) also changed
how the decoder read run lengths. Use the current high-level viewer as
the baseline for the migrated Koala sample.

Verify the split with the [CIO tests](../../tools/vm-runtime-tests/tests/cio.rs)
and [picture tests](../../tools/vm-runtime-tests/tests/koala.rs).

- Check explicit matches and checked calls against the same bytes,
  untouched destination suffixes, channel isolation and refill counts.
  Include zero capacity, zero counts, exact boundaries, final partial
  blocks, stalled devices and saved errors after reader reuse.
- Replace the old negative test for `CIO.SkipBytes(...)?`. A checked
  `Buf.SkipBytes` is a valid statement. A checked `Buf.ReadByte` must
  supply a value. Keep a plain `BYTE` rejection case for the language rule.
- Compare the Koala viewer before and after migration at `-O2` and `-Os`
  on standalone MIR6502. Keep the 2 KiB buffer and the single two-byte
  read for extended lengths. Check the expected pixels and palette for
  all three layouts, runs split across refills, device requests and
  failures during both reading and closing. Record linked bytes, storage
  and cycles. Verify that direct channel clients link no buffer routines.

Buffered output, line input, typed number readers and a portable stream
interface are separate proposals. This split requires no compiler changes.
