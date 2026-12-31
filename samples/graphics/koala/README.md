# Koala picture viewer

Both viewers display [`ISLAND.PIC`](ISLAND.PIC), an original four-color
sunset, in full-screen Graphics 15. Press a key to return to DOS.

| Viewer | Loader | How it draws the picture |
| --- | --- | --- |
| [`high-level.act`](high-level.act) | [`KOALA`](koala.act) | Matches a `Run` variant and draws the whole run, even when it crosses columns. |
| [`viewer.act`](viewer.act) | [`ATARI.IMAGE`](../../../embedded/modules/atari/image.act) | Decodes into a contiguous block, one column at a time for vertical pictures. |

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
To build the high-level viewer, substitute `high-level.act` for `viewer.act`
in the `actionc-run` command and pass `-o build/koala/high-level.atr` to
`atrcopy-rs`. Boot `high-level.atr` the same way.

## Use the loader

After `SYS.Graphics(31)`, call `KOALA.LoadPIC(fileName,OS.SAVMSC)` or
`IMAGE.LoadPIC(fileName,OS.SAVMSC)` with a counted `STRING` and a writable
7,680-byte destination. `USE KOALA` finds the module beside the viewer.
`USE ATARI.IMAGE` loads the compiler's built-in module. Leave channel 2 free.
MyDOS can still be using channel 1 when it starts the viewer.

Both loaders support full-screen
160 × 192 [Atari Koala MicroIllustrator files](https://ftp.pigwa.net/stuff/collections/atari_forever/Tools%20-%20atr/KOALA%20PICTURE%20FILES.txt)
with raw, vertical RLE or horizontal RLE data. Both read 2 KB at a time.
`ATARI.IMAGE` also uses a 192-byte buffer for vertical decoding.

Match the return value with `CASE`. On `OK` the loader has installed the five
palette colors. `IO_ERROR(status)` carries the Atari CIO status. The other
results are `INVALID_HEADER`, `UNSUPPORTED_FORMAT`, `TRUNCATED` and
`INVALID_RUN`. A failed read can leave part of the picture in the destination.

## Read and write binary blocks

Both loaders use [`ATARI.CIO`](../../../embedded/modules/atari/cio.act) for
disk access. To use it independently, add `USE ATARI.CIO` and choose a free
channel from 0 to 7. Declare `STRING fileName="D:ISLAND.PIC"` as in the
viewer. The optimized classic backend rejects a string literal passed
directly to `CIO.Open` in a `CASE`.

| Call | Result |
| --- | --- |
| `CIO.Open(channel,fileName,CIO.READ_ONLY,0)` | `OK` or `ERROR(status)` |
| `CIO.Open(channel,fileName,CIO.WRITE_ONLY,0)` | `OK` or `ERROR(status)` |
| `CIO.BGet(channel,@buffer(0),size)` | `DATA(count)`, `END_OF_FILE(count)` or `ERROR(status)` |
| `CIO.BPut(channel,@buffer(0),size)` | `OK` or `ERROR(status)` |
| `CIO.Close(channel)` | `OK` or `ERROR(status)` |

`BGet` and `BPut` transfer raw bytes, including zero and the ATASCII
end-of-line byte. Each nonempty block takes one CIO call. A zero-size
request returns `DATA(0)` or `OK` without touching the device.
`CIO.ReadBlock` remains available as another name for `CIO.BGet`.

Match `BGet` with `CIO.ReadResult` and the other calls with `CIO.Result`.
Write the full pattern, such as `WHEN CIO.Result.ERROR(status) THEN`.
Importing every constructor would clash with the built-in `Error` routine.
Older callers using `.FAILED` must change those CIO patterns to `.ERROR`.

When copying a file, pass the actual count to `BPut`, including the count
in `END_OF_FILE`. For example, the 3,590-byte island picture yields
`DATA(2048)` then `END_OF_FILE(1542)`. Write those last 1,542 bytes before
closing the file. Check the result of `Close` on each opened channel.

## Read through a buffer

Both loaders use `CIO.Reader` to read small fields and large runs from the
same file. Give each open channel its own reader and storage.

```action
CIO.Reader input
BYTE ARRAY buffer(2048)
```

After opening channel 2, call
`CIO.InitReader(@input,2,@buffer(0),SIZEOF(buffer))`. The first request
fills the buffer. Keep it available until you finish reading. A capacity
of zero uses one byte inside the reader instead.

| Call | Operation |
| --- | --- |
| `CIO.ReadByte(@input,@value)` | Read one byte. |
| `CIO.ReadBytes(@input,@bytes(0),n)` | Copy exactly `n` bytes, refilling as needed. |
| `CIO.SkipBytes(@input,n)` | Advance by `n` bytes without copying them. |

Each call returns `1` on success. On `0`, match `input.error` against
`CIO.ReadError.END_OF_FILE` or `CIO.ReadError.ERROR(status)`. A short
read can leave a prefix in the destination. The reader delivers every
byte of the final block before reporting EOF.

Use the reader for all reads on that channel. Calling `CIO.BGet` or
`CIO.ReadBlock` directly would bypass any bytes still in the buffer.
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
after `03`, the result is `READ_FAILED(CIO.ReadError.END_OF_FILE)`. The
picture loader translates these into `INVALID_RUN` and `TRUNCATED`,
respectively. A device failure keeps its CIO status in `IO_ERROR(status)`.

The `Bitmap` union gives two views of the same screen memory. Horizontal
runs use `linear(offset)` for block copies and fills. Vertical runs use
`pixels(row,column)`. `DrawVertical` visits the even rows of a column, then
the odd rows, then moves to the next column.

## Follow the same run through ATARI.IMAGE

Start at `LoadPIC` in [image.act](../../../embedded/modules/atari/image.act).
It opens the file, calls `ReadPicture` and closes the file. The `CASE` in
`ReadPicture` selects the layout from the header.

| Layout | What the loader does |
| --- | --- |
| Raw | `CIO.ReadBytes` copies 7,680 bytes to the screen. |
| Horizontal | `DecodeBytes` fills the whole screen in one call. |
| Vertical | `DecodeColumns` asks `DecodeBytes` for 192 bytes at a time. `WriteColumn` puts the first 96 on even rows and the next 96 on odd rows. |

Suppose a vertical column has room for only one more byte when `03 55`
arrives. The decoder writes one `55` and leaves `run.remaining` at 2.
The next column starts with the other two copies.
