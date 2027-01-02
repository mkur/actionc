# Koala picture viewer

[The viewer](viewer.act) displays [`ISLAND.PIC`](ISLAND.PIC), an original
four-color sunset, in full-screen Graphics 15. Press a key to return to DOS.
The [KOALA module](koala.act) matches a `Run` variant and draws the whole
run, even when it crosses columns. Its checked reads and local error
handlers require MIR6502.

## Run from disk

From the repository root, build a standalone MyDOS disk and add the picture.

```sh
mkdir -p build/koala
cargo run --bin actionc-run -- --mode mir6502 --runtime standalone --no-run \
  --out-atr build/koala/viewer.atr samples/graphics/koala/viewer.act
cargo run --manifest-path crates/atrcopy-rs/Cargo.toml --bin atrcopy-rs -- \
  build/koala/viewer.atr add -o build/koala/island.atr samples/graphics/koala/ISLAND.PIC
```

Boot `build/koala/island.atr` as drive 1 with BASIC disabled. To try a different
picture, replace the last argument to `add` with `your-file.pic=ISLAND.PIC`.

## Use the loader

After `SYS.Graphics(31)`, call `KOALA.LoadPIC(fileName,OS.SAVMSC)` with
a counted `STRING` and a writable 7,680-byte destination. Leave channel 2
free. MyDOS can still be using channel 1 when it starts the viewer.

To migrate from the retired `ATARI.IMAGE` module, put `koala.act` beside
your source or on the module search path. Change `USE ATARI.IMAGE` to
`USE KOALA` and use `KOALA.LoadPIC` and `KOALA.Result`. The arguments
and result cases are unchanged.

The loader supports full-screen
160 × 192 [Atari Koala MicroIllustrator files](https://ftp.pigwa.net/stuff/collections/atari_forever/Tools%20-%20atr/KOALA%20PICTURE%20FILES.txt)
with raw, vertical RLE or horizontal RLE data. It reads 2 KiB at a time.

Match the return value with `CASE`. On `OK` the loader has installed the five
palette colors. `IO_ERROR(status)` carries the Atari CIO status. The other
results are `INVALID_HEADER`, `UNSUPPORTED_FORMAT`, `TRUNCATED` and
`INVALID_RUN`. A failed read can leave part of the picture in the destination.

## Read and write binary blocks

The loader uses [`ATARI.CIO`](../../../embedded/modules/atari/cio.act) for
disk access. To use it independently, add `USE ATARI.CIO` and choose a free
channel from 0 to 7. Declare `STRING fileName="D:ISLAND.PIC"` as in the
viewer. The optimized classic backend rejects a string literal passed
directly to `CIO.Open` in a `CASE`.

| Call | Result |
| --- | --- |
| `CIO.Open(channel,fileName,CIO.READ_ONLY,0)` | `OK` or `ERROR(e)` |
| `CIO.Open(channel,fileName,CIO.WRITE_ONLY,0)` | `OK` or `ERROR(e)` |
| `CIO.BGet(channel,@buffer(0),size)` | `OK(part)` or `ERROR(e)` |
| `CIO.BPut(channel,@buffer(0),size)` | `OK` or `ERROR(e)` |
| `CIO.Close(channel)` | `OK` or `ERROR(e)` |

`BGet` and `BPut` transfer raw bytes, including zero and the ATASCII
end-of-line byte. Each nonempty block takes one CIO call. A zero-size
request succeeds without touching the device. Both `part.count` and
`part.atEnd` are zero for an empty request.

Use `CIO.BGet` in place of the former `CIO.ReadBlock`. Match
`.OK(part)` or `.ERROR(e)` on the new `CIO.BlockResult`. The other
operations in the table return `CIO.Result` with an empty `.OK`.
All carry the same `CIO.IOError` on failure.

When copying a file, pass `part.count` to `BPut` before testing
`part.atEnd`. The 3,590-byte island picture yields 2,048 bytes and
then 1,542 bytes with `atEnd=1`. Write those last 1,542 bytes before
closing the file. Check the result of `Close` on each opened channel.

## Read through a buffer

Import [ATARI.CIO.BUFFER](../../../embedded/modules/atari/cio/buffer.act)
alongside `ATARI.CIO`. The loader uses one reader for small fields and
large runs. Give each open channel its own reader and storage.

```action
USE ATARI.CIO
USE ATARI.CIO.BUFFER AS Buf

Buf.Reader input
BYTE ARRAY buffer(2048)
```

After opening channel 2, call
`Buf.InitReader(@input,2,@buffer(0),SIZEOF(buffer))`. The first request
fills the buffer. Keep it available until you finish reading. A capacity
of zero uses one byte inside the reader instead.

| Call | Operation |
| --- | --- |
| `Buf.ReadByte(@input)?` | Get the next byte. |
| `Buf.ReadBytes(@input,@bytes(0),n)?` | Copy exactly `n` bytes, refilling as needed. |
| `Buf.SkipBytes(@input,n)?` | Advance by `n` bytes without copying them. |

Each `?` either consumes the successful result or passes a `CIO.IOError`
to the enclosing routine's handler or caller. `ReadPicture` and `Decode`
map a premature EOF to `TRUNCATED` and preserve other device codes in
`IO_ERROR`. A short read can leave a prefix in the destination. The reader
delivers every byte of the final block before reporting EOF.

Use the reader for all reads on that channel. Calling `CIO.BGet`
directly would bypass any bytes still in the buffer.
Call `CIO.Close` when finished and initialize the reader again after
reopening the file.

## Follow a run through KOALA

Start at `Decode` in [koala.act](koala.act). Each trip through the loop
draws one run. For example, the five bytes `03 55 82 10 20` describe two
runs. The numbers in the file are shown in hex.

| File bytes | What `ReadRun` returns | What `Decode` does |
| --- | --- | --- |
| `03 55` | `REPEAT(3,$55)` | `FillPixels` writes `55 55 55`. |
| `82 10 20` | `LITERAL(2)` | `CopyPixels` reads and writes `10 20`. |

The high bit of `82` tells `ReadRun` to leave the next two bytes for
`CopyPixels`. If a disk block ends after `10`, the buffered reader gets
`20` from the next block. Even a raw picture fits this model. It is one
`LITERAL(7680)` run.

`Decode` tells `ReadRun` how much room is left. If only two bytes remain,
`03 55` gives `INVALID_LENGTH` before anything is drawn. If the file ends
after `03`, the result is `READ_FAILED(CIO.IOError.END_OF_FILE)`. The
picture loader translates these into `INVALID_RUN` and `TRUNCATED`,
respectively. A device failure keeps its CIO status in `IO_ERROR(status)`.

Keeping `READ_FAILED` in `Run` lets `Decode` distinguish malformed data
from a failed transfer with one match. A [comparison on the island
picture](../../../docs/Action_2027/ATARI_CIO_BUFFER_RESULTS.md) also
found it smaller and faster than wrapping each run in a second result.

The `Bitmap` union gives two views of the same screen memory. Horizontal
runs use `linear(offset)` for block copies and fills. Vertical runs use
`pixels(row,column)`. `DrawVertical` visits the even rows of a column, then
the odd rows, then moves to the next column.
