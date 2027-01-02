# Typed error propagation on Atari MIR6502

These are the **original measurements at `4ae12ac0`**. The
[follow-up results](TYPED_RESULT_OPTIMIZATION_RESULTS.md) cover single
dispatch and bounded call specialization on standalone MIR6502.

The [Koala decoder](../../samples/graphics/koala/koala.act) used the
flag API at this revision. See the [buffer measurements](ATARI_CIO_BUFFER_RESULTS.md)
for the current viewer using [checked results](../tutorials/VARIANTS.md#returning-early-with-a-checked-result).
In the original comparison the typed header checks add fewer than 750 cycles on
`ISLAND.PIC`. The two typed byte reads in the run loop cost about 20–22%
of the original decode time. Most of that cost is present with explicit
matches too.

The [optimization design](TYPED_RESULT_OPTIMIZATION_DESIGN.md) breaks
down the cost per byte and measures a direct buffer read on a hit.

## Matched standalone builds

The [harness](../../tools/vm-runtime-tests/tests/support/typed_koala.rs)
compiles the high-level viewer at the default Atari origin with its 2 KiB
buffer. Each stage adds just one change to the preceding stage.

- **Flags** uses the unmodified reader.
- **Header** calls `ReadExact` and `SkipExact` in `ReadPicture`.
- **Run** also calls `NextByte` for the control byte and repeat value.
  An extended length still uses the original two-byte block read.
- **Length** also calls `ReadLength`, which reads high and low separately.
  The checked and explicit versions use identical reader calls in every pair.

XEX sizes include the standalone runtime. Private bytes count emitted
`__actionc_value_*` storage in the listing, including argument captures.
They exclude user locals, zero page and register spills. Compile times
are the median of three local release builds of each Action! program
through `compile_file`, excluding Rust build time, listing and VM execution.
Cycles run from entry to the first `WaitForKey` write to `CH`.
The split input is a single 7,680-byte repeat whose length crosses the
2 KiB refill boundary. It exercises a path absent from `ISLAND.PIC`.

| Goal | Stage | Form | XEX bytes | Private bytes | Compile ms | Island cycles | Split cycles |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| `-O2` | Flags | Original | 6,337 | 163 | 385.2 | 1,137,980 | 95,309 |
| `-O2` | Header | `CASE` | 6,880 | 191 | 415.1 | 1,138,736 | 96,065 |
| `-O2` | Header | `?` | 6,902 | 191 | 409.2 | 1,138,726 | 96,055 |
| `-O2` | Run | `CASE` | 7,217 | 211 | 461.7 | 1,401,994 | 96,441 |
| `-O2` | Run | `?` | 7,274 | 207 | 445.4 | 1,389,498 | 96,415 |
| `-O2` | Length | `CASE` | 7,624 | 233 | 528.1 | 1,401,994 | 96,511 |
| `-O2` | Length | `?` | 7,653 | 223 | 471.9 | 1,389,498 | 96,444 |
| `-Os` | Flags | Original | 6,010 | 163 | 1,882.2 | 1,182,981 | 95,512 |
| `-Os` | Header | `CASE` | 6,519 | 191 | 2,101.2 | 1,183,717 | 96,248 |
| `-Os` | Header | `?` | 6,530 | 191 | 2,122.1 | 1,183,707 | 96,238 |
| `-Os` | Run | `CASE` | 6,841 | 211 | 2,309.3 | 1,436,321 | 96,610 |
| `-Os` | Run | `?` | 6,864 | 207 | 2,273.1 | 1,422,861 | 96,582 |
| `-Os` | Length | `CASE` | 7,238 | 233 | 2,467.9 | 1,436,321 | 96,630 |
| `-Os` | Length | `?` | 7,202 | 223 | 2,391.4 | 1,422,861 | 96,561 |

On the complete typed reader, checks save ten bytes of private storage
and 12,496 cycles at `-O2` or 13,460 cycles at `-Os` compared with explicit
matches. XEX size grows 29 bytes at `-O2` and falls 36 bytes at `-Os`.
The typed dispatch consumes the captured success field directly, while
the equivalent `CASE` also binds a pattern variable. Failure paths expand
the handler at each check. These results give no consistent size advantage
to either spelling.

## Existing clients

The initial adapters exposed an existing linker rule. Inline assembly
keeps its provider module together, which linked unused readers into both
viewers. Moving the IOCB layout and the CIOV call into a small
[driver](../../embedded/modules/atari/cio/driver.act) lets normal call
reachability remove unused routines without relaxing the assembly rule.

| Viewer | Goal | Original XEX | Adapters beside ASM | Separate driver | Cycles in all three |
| --- | --- | ---: | ---: | ---: | ---: |
| `viewer.act` | `-O2` | 6,210 | 6,775 | 5,864 | 940,735 |
| `viewer.act` | `-Os` | 6,056 | 6,572 | 5,727 | 984,834 |
| `high-level.act` | `-O2` | 6,683 | 7,248 | 6,337 | 1,137,980 |
| `high-level.act` | `-Os` | 6,339 | 6,855 | 6,010 | 1,182,981 |

## Reproducing the checks

```sh
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test koala -- mir6502_standalone --include-ignored --nocapture --test-threads=1
```

The matched builds compare every screen byte, the palette, screen guards
and channel 2 requests. The full readers also cover raw, vertical and
horizontal layouts, truncated data, malformed runs and open errors.
The VM can override the returned Y status immediately after a real
read or close. A failed open causes no close. A successful open causes
one close, including on failure. When both decoding and closing fail,
the decoder reports the first error. No failed load installs the palette.
