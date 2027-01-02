# Implementing ATARI.CIO.BUFFER and the Koala viewer

**Implemented.** See the [buffer design](ATARI_CIO_BUFFER_DESIGN.md) and
[standalone measurements](ATARI_CIO_BUFFER_RESULTS.md).
Ship one Koala viewer and one checked reader interface. Keep the buffer
library usable with explicit `CASE` on both modern Atari backends. The
Koala sample uses `?` and `ON` and requires MIR6502. Leave the compiler, CIOV
drivers, channel operations and `CIO.IOError` unchanged.

Commit each slice after its [focused checks](#focused-checks) pass.
Use the existing checked calls for the first decoder refactor so we can
measure the decoder change separately from removing the reader wrappers.

| Slice | Change | Evidence before committing |
| --- | --- | --- |
| 1 | Retire `ATARI.IMAGE` | The disk builds with the surviving viewer and all three picture layouts decode correctly in the VM. |
| 2 | Test the reader through its public API | The paired examples reproduce all five outcomes without writing reader fields. |
| 3 | Use checked reads throughout Koala | The real sample passes the split-run, error and cleanup cases with the existing reader. |
| 4 | Move the reader and switch all callers | One public API passes explicit and checked tests, including a stalled refill. |
| 5 | Choose the final run representation | Matched measurements explain the choice at `-O2` and `-Os`. |
| 6 | Refresh the published manual | Both editions point to the committed source revision. |

## 1. Keep one viewer

Before removing anything, record the starting revision and run the
[measurement command](#measurements). The baseline is the current
`high-level.act` using [KOALA](../../samples/graphics/koala/koala.act).
The old `viewer.act` uses a different decoder, so its numbers would
misrepresent the cost of the new API.

- Replace `samples/graphics/koala/viewer.act` with `high-level.act` and
  remove the old filename and `embedded/modules/atari/image.act`. Keep
  `koala.act`, `ISLAND.PIC` and the decoding algorithm unchanged.
- Update the [sample catalog](../../tests/sample_build_matrix.rs), including
  the dependency on `koala.act`. Keep the existing backend coverage until
  slice 3. Point the [picture tests](../../tools/vm-runtime-tests/tests/koala.rs),
  generated comparisons and [cost driver](../../tools/vm-runtime-tests/tests/cio_cost.rs)
  at the surviving viewer. Remove the duplicate workload and the special
  expectations for the old viewer's less specific error message.
- Update the [sample index](../../samples/README.md) and
  [Koala guide](../../samples/graphics/koala/README.md). Explain the
  [external import change](ATARI_CIO_BUFFER_DESIGN.md#one-koala-decoder).
  Fix links to deleted files, retaining revision labels and historical
  measurements. Build the disk using the guide and verify that it
  contains the viewer and the unmodified picture.

## 2. Make reader tests independent of the record layout

Change the [explicit](../../fixtures/runtime/option-result/reader-explicit.act)
and [modern](../../fixtures/runtime/option-result/reader-modern.act)
fixtures together. Initialize the reader normally. Remove assignments
to `atEnd`, `error` and `limit`. In the [paired comparison](../../tools/vm-runtime-tests/tests/support/option_result_cost.rs),
supply input through a controlled CIOV block read. Write any returned
byte to the requested address, set the actual IOCB count and return the
device status in Y. Keep the other Option and Result benchmarks independent
of CIO.

Check `7`, `0`, a letter, empty input and status 134 in both programs.
An ASCII zero is a digit. EOF and a device error each skip the second
callback. Preserve the output bytes, callback counts and equal generic
specialization counts. Use the same device responses for the timed and
instrumented runs. The new timings include a refill.

## 3. Convert the Koala decoder to checked reads

Use the shipped `CIO.NextByte`, `CIO.ReadExact` and `CIO.SkipExact` for
this slice. Keep the 2 KiB cache, output layout and single two-byte
extended-length read fixed through slice 5.

| Routine | Responsibility |
| --- | --- |
| `LoadPIC` | Open, save the decoding result, close once and inspect the results in that order. Install the palette only after both succeed. |
| `ReadPicture` | Check header and skip operations with `?`. Use `ON CIO.IOError(e)` to return `ReadFailure(e)`. Preserve header and format checks. |
| `ReadRun` | Check the control, length and repeat value. Initially translate a failure to the existing `READ_FAILED(e)` in one local handler. Validate the length before fetching a repeat value. |
| `CopyPixels` | Return `CIO.Result`. Forward the linear block result directly. Check each vertical byte before drawing it. |
| `Decode` | Check `CopyPixels` and translate I/O failures through `ReadFailure`. Only EOF during a required read means `TRUNCATED`. |

Remove all reads of `input.error`. Keep the public `KOALA.Result` and
`LoadPIC` signature. Set `mir6502_only_reason` in the sample catalog and
select MIR6502 in the Koala VM cases. Retain both MIR6502 runtimes in CI.
Keep the shared I/O matrix and classic reader coverage in the CIO tests.
Update the Koala guide to explain the checked calls.

Run the cases in `tools/vm-runtime-tests/tests/support/typed_koala.rs`
against the shipped viewer. Retire the source rewriting that builds
alternate readers from flag checks. Keep the opt-in timing case for the
island and the split length. Check the expected pixels, palette, guard
bytes, messages and CIO calls independently of the decoder. Split packets
at the control, between length bytes and before the repeat value.
Exercise failures at open, read and close, including simultaneous read
and close failures. A failed open makes no close call. A decoding error
wins over a close error. Neither failure may install the palette.

## 4. Move the reader and switch all callers together

Create `embedded/modules/atari/cio/buffer.act` with `MODULE ATARI.CIO.BUFFER`,
`USE ATARI.CIO` and `USE SYS`. The [build script](../../build.rs) already
discovers nested modules. Move the record, initialization, private refill
and span loops out of [CIO](../../embedded/modules/atari/cio.act). Remove
its unused `SYS` import. Export only `Reader`, `InitReader`, `ReadByte`,
`ReadBytes` and `SkipBytes`. Construct the typed results directly in the
loops. Remove the public flags and the three wrappers without aliases.

Implement the [refill rules](ATARI_CIO_BUFFER_DESIGN.md#exact-reads-and-end-of-file).
Drain final bytes before reporting EOF. A positive request returning zero
bytes without EOF records `DEVICE_ERROR` in the reader. Check that raw
`CIO.BGet` still reports the original count and EOF flag. Reuse the
controlled device in the [CIO tests](../../tools/vm-runtime-tests/tests/cio.rs).
Allow its response to set the actual length and payload as well as Y.
Exercise short successes, stalled reads and unnamed errors.

In the same commit, use `USE ATARI.CIO.BUFFER AS Buf` and apply the
[name mapping](ATARI_CIO_BUFFER_DESIGN.md#source-migration) throughout.

- Switch Koala and both paired examples. Keep their control flow fixed.
  Convert [cio-reader.act](../../tools/vm-runtime-tests/fixtures/cio-reader.act)
  to explicit matches and [cio-typed.act](../../tools/vm-runtime-tests/fixtures/cio-typed.act)
  to the corresponding checks. Compare outputs and exact refill requests.
  Cover isolated channels, capacity zero, zero counts after failure,
  payload `$88`, exact boundaries, partial copies with an untouched suffix,
  repeated failures without I/O and saved errors after reinitialization.
- Add `cio_buffer` cases to the [embedded module tests](../../tests/embedded_modules.rs)
  for an empty project and a conflicting host file. Update the
  [selective import test](../../tests/option_result.rs)
  to reject private `Refill` from its new home. Check that the old reader
  names are absent from CIO and that a direct channel client links no
  buffer routines or storage.
- Accept checked `ReadBytes` and `SkipBytes` statements. Reject discarded
  checked `ReadByte` and `BGet` values. Keep a plain `BYTE` operand for
  the old flag rejection and a mismatched handler test.
- Update the Koala guide, [variant tutorial](../tutorials/VARIANTS.md),
  [Chapter 18](../../manual/chapters/18-errors.md) and current examples
  in the CIO, Option and Result, syntax and error propagation notes.
  Compile the fragments in small callers and run the [score example](ATARI_CIO_BUFFER_DESIGN.md#example)
  with normal, split, truncated and failed transfers.

## 5. Choose the run representation and publish results

Compare slice 4 with a local version where `ReadRun` returns
`CIO.Value<Run>`. Remove `READ_FAILED` in that version and match
`CASE ReadRun(...)? OF` in `Decode`. Keep `INVALID_LENGTH` a format
outcome. Run identical picture and failure cases first. Prefer the
simpler error path if the measurements support it. If the nested variant
adds substantial copying or storage, keep the direct `Run` with its local
handler. Ship one implementation and align the guide's run example with
the chosen representation.

### Measurements

Run the standalone driver from each revision's own checkout so the
compiler embeds the matching library. Use the same origin and stop at
the first key wait. Keep the digit and 261-byte block copy as controls.

```sh
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test cio_cost -- --ignored --nocapture
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test koala -- mir6502_standalone_typed_qualification --ignored --nocapture
```

For the original revision, take only the shipped flag reader from the
second command. Its generated alternatives change the length read.
Record revisions, whole XEX bytes, emitted data, cache storage, VM cycles
and device requests in `ATARI_CIO_BUFFER_RESULTS.md`. Compare the original
high-level viewer, slices 3 and 4 and the alternative run representation.
For `ISLAND.PIC`, verify the 7,680-byte bitmap, five colors and two
2,048-byte requests with 1,542 bytes in the last response. Also compare
the split-length input for the two run representations. Investigate
regressions without introducing exact size or cycle assertions in CI.
Link the results from the design and mark the completed changes.

## 6. Refresh the published manual

After committing all source edits, follow the [manual build instructions](../../manual/README.md#build-the-preview).
Review the chapter and links in both editions. Copy the generated HTML
and PDF into `manual/` and commit the pair together.

## Focused checks

Run the relevant rows from the repository root. Local Atari runs use
standalone only. Keep the [CI mode matrix](../../tools/vm-runtime-tests/tests/support/io_modes.rs)
for the library. Register new standalone cases with `#[atari_test::case]`.

| Slices | Command |
| --- | --- |
| 1, 3 | `cargo test --locked --test sample_build_matrix sample_catalog_` |
| 1, 3–5 | `python3 tools/test-standalone.py --vm --test koala` |
| 2, 4 | `python3 tools/test-standalone.py --vm --test option_result --case score_and_reader_syntax` |
| 4 | `python3 tools/test-standalone.py --test embedded_modules --case cio_buffer` for the new module cases |
| 4 | `python3 tools/test-standalone.py --test option_result --case selective_import` |
| 4 | `python3 tools/test-standalone.py --vm --test cio` |
| 4 | `python3 tools/test-standalone.py --vm --test manual_core --case error_handling` |
| 4, 6 | `python manual/build.py check` in the manual environment |

Normalize host text before newline-sensitive matching. Exercise LF and
CRLF through the actual reader instrumentation and any changed source
transformations. Rebuild affected embedded fixtures in an isolated CRLF
checkout. Keep ATASCII, picture data and executable bytes exact.
