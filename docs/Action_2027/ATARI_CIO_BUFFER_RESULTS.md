# Buffered input on standalone MIR6502

The [Koala decoder](../../samples/graphics/koala/koala.act) keeps
`READ_FAILED(CIO.IOError)` in its `Run` variant. This saves **157 bytes
at `-O2` and 159 bytes at `-Os`** over returning `CIO.Value<Run>`.
It also saves 48,448 and 44,998 cycles respectively on `ISLAND.PIC`.

The move from the original flag interface to checked reads has a cost.
The final viewer is **860 bytes larger and 21.5% slower** at `-O2`.
At `-Os` it is **742 bytes larger and 17.9% slower**. The disk access
pattern and decoded picture are unchanged.

[Design and migration guide](ATARI_CIO_BUFFER_DESIGN.md) ·
[Implementation plan](ATARI_CIO_BUFFER_IMPLEMENTATION_PLAN.md)

## Matched viewers

| Version | Decoder and reader |
| --- | --- |
| Flags · `02fc0fe9` | Original `high-level.act` and `KOALA`. The old `viewer.act` used the retired `ATARI.IMAGE` decoder and is excluded. |
| Wrappers · `790d8b54` | Same decoder converted to `?` and `ON`, calling `CIO.NextByte`, `ReadExact` and `SkipExact`. |
| Direct · `786362b4` | Same control flow with [ATARI.CIO.BUFFER](../../embedded/modules/atari/cio/buffer.act) returning results directly. This is the shipped version. |
| Nested · local comparison | Direct reader with `ReadRun` returning `CIO.Value<Run>` and the error check in `Decode`. |

| Goal | Version | XEX bytes | Data bytes | Island cycles | Split length cycles |
| --- | --- | ---: | ---: | ---: | ---: |
| `-O2` | Flags | 6,139 | 511 | 1,132,012 | 94,880 |
| | Wrappers | 7,156 | 586 | 1,212,769 | 95,663 |
| | **Direct** | **6,999** | **594** | **1,375,911** | **95,671** |
| | Nested | 7,156 | 624 | 1,424,359 | 95,740 |
| `-Os` | Flags | 5,955 | 524 | 1,177,891 | 95,527 |
| | Wrappers | 6,770 | 599 | 1,655,084 | 96,857 |
| | **Direct** | **6,697** | **597** | **1,388,762** | **96,151** |
| | Nested | 6,856 | 625 | 1,433,760 | 96,242 |

XEX sizes include the runtime and load headers. Data counts emitted
`.BYTE` values under listing data headings and is included in the XEX.
Each viewer also reserves a 2,048-byte cache outside the load image.
The VM counts CPU cycles from entry to the first key wait and models no
physical disk latency. The split case places the high byte of a repeat
length at the end of the first refill. Every version reads the length
with one two-byte request.

## Where the time goes

The island has 916 runs. In the direct version the VM sees 1,398 entries
to `ReadByte`, 435 to `ReadBytes` and two to `Refill` at each goal.
Channel 2 opens once, requests two 2,048-byte transfers and closes once.
The second transfer delivers 1,542 bytes with EOF. The split case has
only one run, two byte reads and the same number of refills.

At `-Os`, removing the wrappers saves 73 bytes and 266,322 cycles.
The earlier version entered both `NextByte` and its byte helper 1,398
times. At `-O2`, removing the wrappers saves 157 bytes but costs 163,142
cycles. The wrapper build made **zero** calls to either byte routine
on this picture. The optimizer had moved the successful buffered read
into the caller.

The [checked-result analysis](../../src/nir/checked_results/producer.rs)
recognizes a wrapper calling a helper before testing its success flag.
The direct form tests the cursor first and calls `Refill` on the empty
path. The current analysis rejects a direct producer containing a call
anywhere in its body. A separate build with `INLINE` on `ReadByte` left
the sizes, entry counts and cycles unchanged at both goals. Recovering
this optimization would require recognizing a successful path with an
out-of-line refill. This migration leaves the optimizer unchanged.

For the nested comparison, remove `READ_FAILED` and its handler from
`ReadRun`, wrap each format outcome in `.OK(...)` and forward read errors.
In `Decode`, use `CASE ReadRun(SIZEOF(Bitmap)-written)? OF` and remove
the `READ_FAILED` arm. The extra result increases emitted data by 30
bytes at `-O2` and 28 at `-Os`. It also adds work on all 916 successful
runs. The shipped code handles the error in `ReadRun` and passes its
cause to `ReadFailure` in `Decode`.

## Controls and verification

The digit reader and 261-byte block copy were identical across all
four builds on the measures below.

| Goal | Program | XEX bytes | Data bytes | VM cycles |
| --- | --- | ---: | ---: | ---: |
| `-O2` | Digit | 2,047 | 188 | 3,966 |
| `-O2` | Copy | 2,908 | 480 | 20,708 |
| `-Os` | Digit | 1,971 | 191 | 4,234 |
| `-Os` | Copy | 2,870 | 483 | 21,207 |

The [score example](ATARI_CIO_BUFFER_DESIGN.md#example) compiled to
4,072 bytes and took 7,067 cycles at `-O2`. At `-Os` it used 3,979 bytes
and 7,494 cycles. It passed eleven cases at each goal, including a
stalled refill and a read failure followed by a close failure.

The [picture tests](../../tools/vm-runtime-tests/tests/koala.rs) check
all 7,680 bitmap bytes, screen guards, five palette colors and ordered
device requests. Both run representations passed the same raw, horizontal,
vertical, split, malformed and cleanup cases. The shipped reader, paired
examples, viewer and Chapter 18 also passed from an isolated CRLF checkout.
The final disk contains a byte-identical copy of the input picture and
the standalone `-O2` viewer.

To reproduce the comparisons, use the [measurement commands](ATARI_CIO_BUFFER_IMPLEMENTATION_PLAN.md#measurements)
in a checkout of each revision. Pair the compiler with its own embedded
modules. For the original revision, take the rows labelled `Koala` and
`flags`. The nested and `INLINE` experiments used temporary copies of
`786362b4` with the changes described above. Their drivers ran under
Cargo's test profile with optimization level 1. The tables measure the
generated Atari programs, independent of host compilation time.
