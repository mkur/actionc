# Checked-result optimization on standalone MIR6502

On `ISLAND.PIC` the checked run decoder takes **948,152 cycles** at
`-O2`, down 31.8% from 1,389,498. Its XEX grows by 36 bytes. All 1,398
byte reads use the buffer directly. Both refills still execute. At
`-Os` the compiler keeps the calls and saves 68 bytes and 12,600 cycles
by dispatching on the outer tag once.

These results apply to the generated comparison readers. The
[viewer](../../samples/graphics/koala/viewer.act) and
[decoder](../../samples/graphics/koala/koala.act) have since migrated to
[direct checked reads](ATARI_CIO_BUFFER_RESULTS.md).

## Separating the changes

The **Run** stage checks the header, skip, control byte and repeat value.
It uses the original block read for extended lengths. The first row for
each goal comes from the [original measurements](TYPED_ERROR_PROPAGATION_RESULTS.md#matched-standalone-builds).

| Goal | Compiler | XEX bytes | Private bytes | ISLAND cycles | Split cycles |
| --- | --- | ---: | ---: | ---: | ---: |
| `-O2` | Original `4ae12ac0` | 7,274 | 207 | 1,389,498 | 96,415 |
| `-O2` | One dispatch `addff717` | 7,212 | 207 | 1,379,694 | 96,383 |
| `-O2` | With specialization `64a41c01` | 7,310 | 203 | 948,152 | 95,766 |
| `-Os` | Original | 6,864 | 207 | 1,422,861 | 96,582 |
| `-Os` | One dispatch | 6,796 | 207 | 1,410,261 | 96,546 |
| `-Os` | Final | 6,796 | 207 | 1,410,261 | 96,546 |

Dispatch alone saves 9,804 cycles at `-O2`. Exposing both calls and
forwarding the byte saves another 431,542 cycles for 98 additional
bytes. The compiler emits the ordinary call on each miss. Moving the
constant address calculation there and removing its unused private copy
saves two bytes of storage per site. The [two-site source experiment](TYPED_RESULT_OPTIMIZATION_DESIGN.md#what-the-compiler-should-aim-for)
still runs 34,988 cycles faster, with a 79-byte larger XEX.

The [indexed assignment test](../../tools/vm-runtime-tests/tests/typed_error_propagation.rs)
isolates a scalar producer without an inner helper. Compiling its optimized
NIR at `$3000` with `Mir6502Config::optimized()` and toggling only
`enable_checked_results` gives the following measurements through the
stop address `$07F0`.

| Direct producer | XEX bytes | Success, input 4 | Failure, input 0 |
| --- | ---: | ---: | ---: |
| Original call | 258 | 272 cycles | 243 cycles |
| Forwarded value | 290 | 201 cycles | 259 cycles |

The hit saves 71 cycles. A miss costs 16 extra cycles because the
original function repeats the guard. On either path the index runs once.
The failure handler runs once on failure and the destination stays intact.
This isolates the direct optimization on a different program. In the CIO
wrapper the proof of the returned byte depends on exposing the output
store, so the two savings cannot be measured independently there.

## Matched standalone builds

The [harness](../../tools/vm-runtime-tests/tests/support/typed_koala.rs)
uses the same [stage definitions and measurement boundaries](TYPED_ERROR_PROPAGATION_RESULTS.md#matched-standalone-builds)
as the baseline. Each compile time is the median of three release runs
through `compile_file`. VM cycles are deterministic. Host times vary,
so small timing differences give little evidence about compiler speed.

| Goal | Stage | Form | XEX bytes | Private bytes | Compile ms | ISLAND cycles | Split cycles |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| `-O2` | Flags | Original | 6,337 | 163 | 364.9 | 1,137,980 | 95,309 |
| `-O2` | Header | `CASE` | 6,880 | 191 | 418.2 | 1,138,736 | 96,065 |
| `-O2` | Header | `?` | 6,868 | 191 | 400.8 | 1,138,708 | 96,037 |
| `-O2` | Run | `CASE` | 7,217 | 211 | 462.4 | 1,401,994 | 96,441 |
| `-O2` | Run | `?` | 7,310 | 203 | 440.5 | 948,152 | 95,766 |
| `-O2` | Length | `CASE` | 7,624 | 233 | 527.3 | 1,401,994 | 96,511 |
| `-O2` | Length | `?` | 7,689 | 217 | 474.4 | 948,152 | 95,462 |
| `-Os` | Flags | Original | 6,010 | 163 | 1,910.9 | 1,182,981 | 95,512 |
| `-Os` | Header | `CASE` | 6,519 | 191 | 2,144.7 | 1,183,717 | 96,248 |
| `-Os` | Header | `?` | 6,496 | 191 | 2,119.2 | 1,183,689 | 96,220 |
| `-Os` | Run | `CASE` | 6,841 | 211 | 2,341.8 | 1,436,321 | 96,610 |
| `-Os` | Run | `?` | 6,796 | 207 | 2,253.1 | 1,410,261 | 96,546 |
| `-Os` | Length | `CASE` | 7,238 | 233 | 2,535.5 | 1,436,321 | 96,630 |
| `-Os` | Length | `?` | 7,080 | 223 | 2,334.9 | 1,408,429 | 96,497 |

The trace's selected final layout gives the occupied span from `$3000`
through the last allocation, including deferred arrays. These spans are
independent of XEX packaging. Entry counts below are for `ISLAND.PIC`.

| Reader | `-O2` span | `-Os` span | `NextByte` / `ReadByte` entries at `-O2` | At `-Os` |
| --- | ---: | ---: | ---: | ---: |
| Flags | 8,631 | 8,304 | 0 / 1,398 | 0 / 1,398 |
| Run `CASE` | 9,511 | 9,135 | 1,398 / 1,398 | 1,398 / 1,398 |
| Run `?` | 9,604 | 9,090 | 0 / 0 | 1,398 / 1,398 |
| Length `?` | 9,981 | 9,372 | 0 / 0 | 1,398 / 1,398 |

## Selection and limits

Each `checked-result` event identifies a caller, block and callee. The
screen considers direct aggregate calls two operations before a block
terminator. On checked Run, eight of 15 candidates fail the consumer
proof and five fail the producer proof. The remaining two each cost an
estimated 63 bytes for the wrapper and helper together. Both fit the
128-byte caller allowance. No per-site emission trial runs.

On checked Length the compiler accepts three of 18 candidates at
`-O2`. The fourth byte read shares a block with the first length
continuation, so it remains a call. On the split input one call remains
out of four. At `-Os` all four lack a proof that occupied extent and XEX
size will hold or shrink. The explicit Run reader has 12 consumer skips
and three producer skips. Its nested validation precedes the dispatch.
A flat immediate `CASE` can qualify under the same rules as `?`.

The [VM comparisons](../../tools/vm-runtime-tests/tests/koala.rs) check
all 7,680 bitmap bytes, palette, guard bytes, channel requests
and cleanup. They force a refill at control, length and repeat bytes,
truncate before the control and repeat bytes, and exercise bad lengths,
device errors and competing cleanup errors. The source instrumentation
is exercised with LF and CRLF. To repeat the measurements, run the
[standalone qualification command](TYPED_ERROR_PROPAGATION_RESULTS.md#reproducing-the-checks)
three times. For layout measurements use the final layout ID in the
MIR6502 trace manifest. A truncated trace can contain layouts of rejected
trials.
