# Implementing checked Atari CIO

**Implemented.** See the [design](ATARI_CIO_LIBRARY_DESIGN.md) and
[standalone results](ATARI_CIO_LIBRARY_RESULTS.md). The slices below
describe the migration from `b2f20a1d`. Each checked operation carries the same
one-byte `CIO.IOError`. A caller can inspect a result, forward a failure
with `?` or handle it with a routine-local `ON CIO.IOError(e)`.

Before slice 1, record the starting revision and [baseline measurements](#6-publish-and-measure).
Commit each slice after its focused checks pass. Slice 2 changes the
public API. Land all affected callers with it so every commit builds
without temporary aliases or a second block-read API.

| Slice | Deliverable | Evidence before committing |
| --- | --- | --- |
| 1 | Shared result types | A copied compiler builds a type-only client and an existing `RESULTS` client. |
| 2 | One error type and one block read | Existing channel, reader, digit and picture programs retain their observable behavior. |
| 3 | Checked `GetD` and `PutD` | All character values cross CIOV independently of status. |
| 4 | Direct digit sample | Every successful open has one close. The first failure wins. |
| 5 | Checked `XIO` | A controlled handler observes the exact command, auxiliary bytes and specification. |
| 6 | Examples and measurements | Published examples compile and the size and cycle comparisons are reproducible. |

Keep the compiler, ABI, runtime error vector and [SYS](../../embedded/modules/sys.act)
unchanged. Use explicit `CASE` in the core modules for both Atari backends.
Use checks, handlers and generic routines in MIR6502 clients. Leave
`Note`, `Point`, `Status`, separate buffer and option type modules, and
automatic cleanup outside this revision.

## 1. Share the result definitions

Add `embedded/modules/results/types.act` declaring `MODULE RESULTS.TYPES`
with only the public [Result and Status definitions](ATARI_CIO_LIBRARY_DESIGN.md#share-the-types-keep-the-operations-optional).
The [build script](../../build.rs) already discovers nested modules.
In [RESULTS](../../embedded/modules/results.act), import it as `RT` and
export `Result<T,E>=RT.Result<T,E>`. Preserve all six operations and their
signatures. Neither type needs a dependency on CIO or OPTIONS.

Extend the [embedded module tests](../../tests/embedded_modules.rs) to
show that bundled `RESULTS.TYPES` takes precedence over a same-named host
file. Check an empty project and unused imports. A classic client must
be able to construct and match both types
without importing generic routines. Keep the existing diagnostic for
classic clients importing the full operations module. In the
[type tests](../../tests/option_result.rs), use both spellings of a
concrete result in calls to the same generic routine and check that the
second spelling adds no specialization.

## 2. Migrate the current API and all consumers together

Work through the following changes in one commit. Keep the digit program
on its existing single-byte reader until slice 4. That gives a separate
measurement of the type change before changing how the byte is read.

### Public types and transfers

In [ATARI.CIO](../../embedded/modules/atari/cio.act), import
`RESULTS.TYPES AS RT` directly. Declare the [32 numbered errors](ATARI_CIO_LIBRARY_DESIGN.md#one-byte-for-every-error)
and the four public types below.

| Type | Definition | Atari bytes |
| --- | --- | ---: |
| `Result` | `RT.Status<IOError>` | 2 |
| `Value<T>` | `RT.Result<T,IOError>` | 2 for `BYTE` or `CHAR`, 3 for `CARD` |
| `Block` | `[CARD count BYTE atEnd]` | 3 |
| `BlockResult` | `Value<Block>` | 4 |

1. Check channels before indexing the volatile IOCB table. Preserve
   `.INVALID_CHANNEL` for channels above 7 and `.ALREADY_OPEN` for a busy
   open. Test bit 7 of the raw Y status. A clear bit means success.
   A set bit yields `.ERROR(IOError(status))` even for unnamed codes,
   with one exception for block EOF.
2. Move `Open`, `Close` and `BPut` to the new `Result`. Change `BGet` to
   return `BlockResult`. Snapshot the actual IOCB count immediately.
   Status `$88` yields a successful block with `atEnd=1`, including when
   the count is zero. Ordinary success sets `atEnd=0`. After channel
   validation, zero-sized requests succeed without CIOV or a position
   change. An empty `BGet` request returns `count=0` and `atEnd=0`.
   Remove `ReadBlock` and `ReadResult`.
3. Have `Refill` match `BGet` once. Drain the final bytes before exposing
   EOF. Store the cause in `Reader.error` as `IOError`. Keep the flag
   routines and capacity-zero storage. Return `Value<BYTE>` from
   `NextByte` and `Result` from `ReadExact` and `SkipExact`. Preserve a
   copied prefix and snapshot a failure before reader reuse. Remove
   `ReadError`, `ReadStatus` and `ReadValue<T>`. Use contextual `.OK` and
   `.ERROR` in `NextByte` because its local `value` shadows `Value`.

### Consumers in the same commit

| Consumer | Required change |
| --- | --- |
| [Channel](../../tools/vm-runtime-tests/fixtures/cio.act) and [burst](../../tools/vm-runtime-tests/fixtures/cio-burst.act) fixtures | Replace the sole `ReadBlock` call and both three-way matches. Report the same count and EOF labels. Copy the final five bytes of the 261-byte input. |
| [Flag reader](../../tools/vm-runtime-tests/fixtures/cio-reader.act) and [typed reader](../../tools/vm-runtime-tests/fixtures/cio-typed.act) | Match EOF by name and print other codes with `BYTE(e)`. Check two independent readers, a partial exact read and a saved failure after reinitialization. |
| [ATARI.IMAGE](../../embedded/modules/atari/image.act) and [Koala](../../samples/graphics/koala/koala.act) | Carry `IOError` in Koala's `READ_FAILED`. Only EOF during a required read means `TRUNCATED`. Convert to `BYTE` at each public `IO_ERROR` boundary, including open and close. Preserve cleanup and palette installation rules. |
| [Koala test generator](../../tools/vm-runtime-tests/tests/support/typed_koala.rs) | Migrate the generated header, run and length helpers in both `CASE` and `?` forms. Compare screen, palette, device requests and first failure with the flag version, including runs split across refills. |
| [Digit sample](../../samples/option-result/main.act) and [paired reader fixtures](../../fixtures/runtime/option-result) | Remove the handler that wraps `BYTE` in a second error. Keep `Digit(BYTE ch)` here. Update both seeded errors and nested patterns. Preserve callback counts and equal specialization counts in the [paired comparison](../../tools/vm-runtime-tests/tests/support/option_result_cost.rs). |
| [Selective imports](../../tests/option_result.rs) | Import `IOError` instead of `ReadError`. Update the negative source substitutions too, including the private `Refill` test. |

Update the [Koala guide](../../samples/graphics/koala/README.md),
[digit guide](../../samples/option-result/README.md), [Chapter 18](../../manual/chapters/18-errors.md)
and [variant tutorial](../tutorials/VARIANTS.md) with the source migration.
Replace the [nested validation example](../VARIANT_CASE_VALIDATION.md#dispatch-for-nested-variants)
with a genuinely nested variant. Koala's new enum accepts every byte and
has no inner tag to validate.

### Check the error and control-flow contracts

Extend the [CIO tests](../../tools/vm-runtime-tests/tests/cio.rs).
Use the [existing CIOV interception technique](../../tools/vm-runtime-tests/tests/action_error.rs)
to supply Y to a real checked call such as `Close`. Compile once per
goal and vary the status at execution time. Check all 256 codes, the
32 named values, an `ELSE` path for unnamed errors, byte recovery and
the layouts above. Reuse this harness for slices 3 and 5.

Check forwarding across success types, a matching local handler taking
precedence over forwarding, and skipped effects after failure. Verify
that `ON BYTE` alone cannot handle CIO. Replace the old `ReadResult`
diagnostic test with independent cases. Accept a bound `BGet(...)?`
and a statement `Close(...)?`. Reject a discarded `BGet(...)?` with
a valid failure path in scope, and reject `SkipBytes(...)?` on a flag.

## 3. Add character transfers

Keep register handling in the [driver](../../embedded/modules/atari/cio/driver.act)
and its independently linked input and output modules.
Preserve the status-only entry. Add narrow receive and send calls using
X equal to the channel times 16 and IOCB length zero. Capture A and Y
immediately after command `$07`. Supply A immediately before calling
CIOV for `$0B`. Expose `GetD(channel)` as `Value<CHAR>` and
`PutD(channel,ch)` as `Result`. Publish a character only on success.

Round-trip all 256 values through the controlled handler. Include real
file transfers containing `$00`, `$88`, `$9B` and `$FF`, empty input,
closed and invalid channels, write failure, and untouched neighboring
IOCBs. Verify that only status `$88` signals EOF. Check a two-byte
[ReadWord](ATARI_CIO_LIBRARY_DESIGN.md#start-with-a-channel) that fails
on either read and performs no second call after the first fails.

Exercise `R.Map` and `R.AndThen` across `CIO.Value<CHAR>` and
`R.Result<CHAR,CIO.IOError>`. Check specialization reuse, reject a
`BYTE` callback or a different error type, and keep `NextByte` byte-based.
Inspect a block-only listing for newly retained assembly routines as
described in the [earlier linking measurements](TYPED_ERROR_PROPAGATION_RESULTS.md#existing-clients).

## 4. Switch the digit sample to GetD

Use the [direct example](ATARI_CIO_LIBRARY_DESIGN.md#read-a-digit-and-close-the-channel).
Check the open, save the read, close once, then check the read before
the close. Convert a successful character once. Handle errors in `Main`
and keep absence inside `.OK`. Update the sample guide and the
[conversion counter](../../tools/vm-runtime-tests/tests/option_result.rs)
to match the new `Digit(CHAR ch)` declaration exactly once.

Verify output, conversion count and the ordered channel calls for
`0`, `7`, a letter, the four special bytes from slice 3, empty input,
a failed open, a failed read, a failed close and both failures together.
A failed open has no close. A read failure skips conversion and wins
over a close failure. A successful read followed by a failed close
still runs the conversion once.

## 5. Add five-argument XIO

Implement `CIO.XIO(channel,command,aux1,aux2,spec)` returning `Result`.
Validate the channel first. Reject commands below `$0E` with
`.INVALID_COMMAND` before dispatch. Stage the counted specification
using the same copy convention as `Open`. Leave room for `$9B` after
255 bytes. Set the IOCB pointer, clear its length and write both
auxiliaries literally. Dispatch once through the existing driver.

Inspect the staged bytes at CIOV while the copy is live. Cover `$0D`
and `$0E`, zero and nonzero auxiliaries, empty and maximum-length
strings, an unchanged caller string, success and an unnamed device
failure. Invalid calls leave IOCBs untouched. Keep the six-argument
`SYS.XIO` tests and bindings intact.

## 6. Publish and measure

Compare the baseline, the migrated reader from slice 2 and the final
library using standalone MIR6502 at `-O2` and `-Os`. Keep each compiler
binary paired with the sources from its revision because the compiler
embeds the modules. Use the same origin, inputs and stop points. Check
observable results first, then time builds without instrumentation.

* Measure the digit sample through return after printing `7`, the
  261-byte copy through `Finished`, and both Koala viewers through the
  first wait for a key. Reuse the [Koala comparison](TYPED_ERROR_PROPAGATION_RESULTS.md#reproducing-the-checks)
  for matched flag, explicit and checked reader paths.
* Report revisions, commands, whole XEX bytes, static storage, device
  requests and VM cycles in `ATARI_CIO_LIBRARY_RESULTS.md`. Compare with
  the [prototype](ATARI_CIO_LIBRARY_DESIGN.md#prototype-measurements).
  Check that a character-only client pulls in no reader buffer or unused
  generic routines. Investigate differences without setting exact size
  or cycle thresholds in CI.
* Update the design status, link the results and align current examples
  in the [Option and Result](OPTION_RESULT_LIBRARY_DESIGN.md),
  [expression syntax](MODERN_EXPRESSION_AND_TYPE_SYNTAX_DESIGN.md) and
  [typed propagation](TYPED_ERROR_PROPAGATION_DESIGN.md) notes. Preserve
  historical measurements with their revision labels. Compile the
  published channel, cleanup, block and buffered examples.
* Follow the [manual build instructions](../../manual/README.md#build-the-preview).
  Commit the source first, then regenerate and commit the PDF and HTML
  together so their links point to the source revision.

## Focused checks

Run the relevant rows from the repository root as each slice lands.
Use `--case` for individual cases during development. Register new VM
cases with `#[atari_test::case]`. Keep the existing [mode matrix](../../tools/vm-runtime-tests/tests/support/io_modes.rs)
in CI, including cartridge coverage for explicit clients. Local Atari
checks use standalone. The full local suite remains opt-in.

| Slices | Command |
| --- | --- |
| 1 | `python3 tools/test-standalone.py --test embedded_modules --case option_result` |
| 1–3 | `python3 tools/test-standalone.py --test option_result` |
| 1–4 | `python3 tools/test-standalone.py --vm --test option_result` |
| 2, 3, 5 | `python3 tools/test-standalone.py --vm --test cio` |
| 2 | `python3 tools/test-standalone.py --vm --test koala` |
| 3, 5 | `python3 tools/test-standalone.py --test embedded_modules --case sys_io_` |
| 6 | `python manual/build.py check` |

For source transformations, normalize host CRLF before matching. Run
LF and CRLF through the actual digit instrumentation, reader comparison
and Koala generator. Rebuild changed embedded inputs from an isolated
CRLF checkout where needed. Keep binary pictures, ATASCII and XEX bytes
exact. Follow the [repository checks](../../AGENTS.md) if a compiler
issue requires a separate fix.
