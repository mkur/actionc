# Checked Atari CIO on standalone MIR6502

The [digit sample](../../samples/option-result/main.act) saves **1,565 bytes
and 2,397 cycles** at `-O2`. At `-Os` it saves **1,525 bytes and 2,130
cycles**. Most of the saving comes from reading a single character directly.
Programs that already use block reads show smaller changes in both directions.

[Library design](ATARI_CIO_LIBRARY_DESIGN.md) · [Implementation plan](ATARI_CIO_LIBRARY_IMPLEMENTATION_PLAN.md)

These figures predate the [separate buffer module and single Koala viewer](ATARI_CIO_BUFFER_RESULTS.md).
Use the revisions below to reproduce the original comparisons.

## Matched programs

* **Original** uses `b2f20a1d`, before the library changes.
* **Unified** uses `76911c55`, with the shared types, `IOError` and
  `BlockResult`. The digit sample still initializes a one-byte reader.
* **Final** uses `dc0f300b`, with `GetD`, `PutD`, the direct digit sample
  and `XIO`. Open and special commands share the specification copy.

Each build uses that revision's bundled modules and sources at `$3000`.
XEX size includes the runtime and load headers. Data counts emitted
`.BYTE` values under `DATA` headings in the source listing, including
constants and static value storage. These bytes are already in the XEX.
The column excludes zero page and uninitialized storage outside the load
image, including the 256-byte specification buffer. All measurements use
the same input and stopping point for each program. The VM models device
calls without physical disk latency.

### Balanced optimization

| Program | Version | XEX bytes | Data bytes | VM cycles |
| --- | --- | ---: | ---: | ---: |
| Digit | Original | 3,612 | 278 | 6,363 |
| Digit | Unified | 3,372 | 270 | 6,172 |
| Digit | Final | 2,047 | 188 | 3,966 |
| Block copy | Original | 2,894 | 480 | 20,682 |
| Block copy | Unified | 2,912 | 481 | 21,089 |
| Block copy | Final | 2,908 | 480 | 20,708 |
| ATARI.IMAGE | Original | 5,703 | 610 | 940,628 |
| ATARI.IMAGE | Unified | 5,604 | 598 | 940,534 |
| ATARI.IMAGE | Final | 5,600 | 597 | 940,315 |
| High-level Koala | Original | 6,189 | 522 | 1,126,733 |
| High-level Koala | Unified | 6,143 | 512 | 1,132,231 |
| High-level Koala | Final | 6,139 | 511 | 1,132,012 |

### Size optimization

| Program | Version | XEX bytes | Data bytes | VM cycles |
| --- | --- | ---: | ---: | ---: |
| Digit | Original | 3,496 | 280 | 6,364 |
| Digit | Unified | 3,372 | 273 | 6,371 |
| Digit | Final | 1,971 | 191 | 4,234 |
| Block copy | Original | 2,826 | 480 | 20,631 |
| Block copy | Unified | 2,867 | 481 | 21,055 |
| Block copy | Final | 2,870 | 483 | 21,207 |
| ATARI.IMAGE | Original | 5,566 | 621 | 984,727 |
| ATARI.IMAGE | Unified | 5,590 | 610 | 984,782 |
| ATARI.IMAGE | Final | 5,593 | 612 | 984,858 |
| High-level Koala | Original | 5,869 | 531 | 1,173,132 |
| High-level Koala | Unified | 5,952 | 522 | 1,177,815 |
| High-level Koala | Final | 5,955 | 524 | 1,177,891 |

## Where the differences come from

**One character.** The original and unified samples issue one open,
one single-byte buffer transfer and one close. The final sample makes
the same three calls with IOCB length zero for the read. CIOV delivers
the character in A. The final listing omits `InitReader`, `Refill`,
`BGet`, `ReadByte`, `NextByte` and `R.IsOk`. The measured interval starts
at the call to the program and ends on return after printing `7` and an
ATASCII end of line. The final `-O2` build is four bytes smaller and
200 cycles faster than the [direct prototype](ATARI_CIO_LIBRARY_DESIGN.md#prototype-measurements).

**Block copy.** The [fixture](../../tools/vm-runtime-tests/fixtures/cio-burst.act)
copies 261 bytes through `Finished`. It includes two opens, two closes,
two 256-byte reads, writes of 256 and five bytes, and two deliberate
one-byte attempts on closed channels. Empty requests and an invalid channel
make no device call. All three builds reproduce the complete file.

The final copy grows 14 bytes at `-O2` and 44 at `-Os`. The `-O2` listing
shows 109 extra bytes in `BGet` and 89 fewer in `CopyBlock`. The block
result now carries a three-byte success record. On failure it carries
one byte, leaving two unused payload bytes. The generated code clears
those bytes in a loop. A shared successful return avoids duplicating
the record copy. Keeping input and output assembly in independent modules
also avoids linking either character entry into this program.

**Pictures.** Both [viewers](../../samples/graphics/koala/README.md)
issue one open, two 2,048-byte requests and one close. The final request
delivers 1,542 bytes. The measurement ends at the first key wait and
checks the 7,680-byte image against the known checksum.

At `-O2` the viewers shrink by 103 and 50 bytes. At `-Os` they grow by
27 and 86 bytes. In the high-level viewer `ReadRun` grows by 177 bytes
at `-O2` and 183 at `-Os`. Each `READ_FAILED` now stores one error byte.
The generated loop clearing the two remaining payload bytes takes more
space than the previous tag check and single clear. At `-O2` this also
moves the first success target beyond short branch range. The shipped
high-level viewer takes 5,279 more cycles on the island picture at
`-O2` and 4,759 more at `-Os`. A follow-up compiler experiment could
compare direct stores with the loop for small constant fills.

## Matched Koala readers

The [reader comparison](../../tools/vm-runtime-tests/tests/support/typed_koala.rs)
keeps the flag version as the reference. The full typed versions read the
header, run fields and two individual length bytes with identical calls.
The split input crosses a buffer boundary between the two length bytes.
Private storage here counts only emitted `__actionc_value_*` homes, a
subset of the data measured above.

| Goal | Reader | XEX bytes | Private bytes | Island cycles | Split cycles |
| --- | --- | ---: | ---: | ---: | ---: |
| `-O2` | Flags | 6,139 | 153 | 1,132,012 | 94,880 |
| `-O2` | Full `CASE` | 7,040 | 215 | 1,324,196 | 95,824 |
| `-O2` | Full `?` | 7,135 | 190 | 936,560 | 94,954 |
| `-Os` | Flags | 5,955 | 153 | 1,177,891 | 95,527 |
| `-Os` | Full `CASE` | 6,802 | 215 | 1,388,693 | 96,495 |
| `-Os` | Full `?` | 6,735 | 196 | 1,378,007 | 96,415 |

With `-O2` the full checked version reaches neither the `NextByte` nor
the `ReadByte` entry on the island picture. The explicit version enters
each 1,398 times. Both refill twice. At `-Os` both versions still enter
each routine 1,398 times. For this picture, the checked version wins
on cycles at `-O2` and the shipped flag version remains the smallest
at either goal.

## Reproduction

Run these opt-in measurements from the repository root. For an older
revision, use a separate checkout and copy only the [measurement
driver](../../tools/vm-runtime-tests/tests/cio_cost.rs) to the same path
there. Build in that checkout so the compiler embeds its own library.

```sh
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test cio_cost -- --ignored --nocapture
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test koala -- mir6502_standalone_typed_qualification --ignored --nocapture
```

The regular [CIO tests](../../tools/vm-runtime-tests/tests/cio.rs) check
the status and character domains, block counts, short reads, handler
dispatch and special commands. The [digit tests](../../tools/vm-runtime-tests/tests/option_result.rs)
count conversions and closes separately from the timed program. The
instrumented digit, paired reader and generated Koala cases also passed
after rebuilding in a CRLF checkout. Local runs used standalone only.
