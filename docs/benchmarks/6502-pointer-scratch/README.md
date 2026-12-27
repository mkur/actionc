# MIR6502 native indexed byte copies

23 December 2026 · [Design](../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md) · [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_POINTER_SCRATCH_OBSERVATION_IMPLEMENTATION_PLAN.md)

The compiler now generates a **58-byte Blit** for the unchanged
[Boing source](../../../samples/reaction/boing.act#L170). It saves 26
bytes and 59% of animation update cycles on both runtimes. No guard,
second loop or final scratch restoration is needed.

## Where the savings come from

Release builds used the modern profile, MIR6502 and origin $3000.
Measurements started from a clean checkout of `844cf2c6` to isolate the
change from other pending workspace edits. The intermediate measurements
enabled `enable_native_indexed_copy` in the optimized configuration at
each indicated revision. The final row uses the shipping default.
The calls include RTS. Cart and standalone agree.

| Build | Blit bytes | Aligned cycles | Crossing cycles | Fixed row bytes / cycles |
|---|---:|---:|---:|---:|
| Baseline and switch off | 84 | 37,396 | 37,404 | 63 / 712 |
| Scratch lifetimes, `116ee548` | 84 | 37,396 | 37,404 | 43 / 386 |
| Ordinary pointer indexing, `17db1968` | 64 | 19,936 | 19,953 | 43 / 386 |
| Column in Y, `f16fa309` and optimized default | 58 | 13,696 | 13,713 | 37 / 266 |

The fixed row keeps the other procedures linked. Its source at $74FE
and destination at $70FF already satisfy the RAM checks. The first
saving comes from proving that the two MakeFrames locals and nine
generated pair reads have their own definitions. The original Blit
also needs the rule for ordinary runtime pointers. With direct indexing
alone the loop still transfers the column to Y, increments the memory
counter and reloads it. Keeping Y removes another 6 bytes and 6,240
cycles per call. The final inner loop uses the current source pair at
$A2 and destination at $A0 on every iteration.

```asm
        LDY #$00
loc_BOING_Blit_2:
        LDA (param_BOING_Blit_source),Y
        STA (param_BOING_Blit_dest),Y
        INY
        CPY #$0C
        BCC loc_BOING_Blit_2
        STY.A local_BOING_Blit_col
```

| Runtime | Baseline XEX bytes | Final XEX bytes | Baseline update cycles | Final update cycles |
|---|---:|---:|---:|---:|
| Cart | 6,296 | 6,270 | 4,779,358 | 1,957,630 |
| Standalone | 7,027 | 7,001 | 4,780,072 | 1,958,348 |

The [animation test](../../../tools/vm-runtime-tests/tests/reaction.rs)
checks the bitmap hash `b69c935a29564729` over 120 frames. The timings
exclude the first frame and cover 119 updates. The generated code
matches the [assembled target](../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#boing-selection-and-measured-alternatives)
on both runtimes. These are emulated CPU cycles. Display timing and
device bus effects require separate checks.

## Checks and boundaries

* The [control harness](check.py) checks row padding, the source buffer,
  stack balance and final counters `col=12` and `row=53`. Fixed and
  numeric aliases of $510A both read $BE. Scratch residue has no required
  value. Source and listing extraction cover LF and CRLF.
* The [call harness](../6502-codegen-refresh/calls.py) checks aligned
  and crossing addresses and overlap at offsets −1, 0 and +1 against
  sequential execution. [VM checks](../../../tools/vm-runtime-tests/tests/address_generation.rs)
  cover access order, all 256 indices, 16-bit wrap and a store that
  redirects the next iteration. Device cases check opcodes because
  an effective-address trace misses the preliminary read.
* A volatile screen-address read can feed an ordinary pointer. The
  [origin check](../../../src/mir6502/lower/indexed_bases.rs) admits
  this case for a distinct global input. It declines a program-written
  or aliased carrier, including declarations overlapping just one byte.
  Taking the address of volatile data or forwarding a device address
  through a wrapper or callback blocks selection. A physical page check
  applies to the actual base. An unresolved adjustment to a literal
  retains full addresses, including a stride across rows. For example,
  $5100 plus $7FFF reaches $D0FF. Ordinary runtime row pointers still
  qualify. Opaque producers, missing bindings after inlining and
  exhausted analysis budgets also decline.
* The unguarded path requires both resident pairs. An exposed pointer
  cell or mixed placement still needs the older RAM proof. The
  independent zero-index optimization remains available on fallback.
* Only Boing changed among 28 MIR6502 images. The 26 available classic
  images and seven CPU kernels were unchanged. Classic cannot build
  the two Mr. Robot cases. All 28 compiler work records matched,
  including placement trials, materializations and emission counts.

Qualification included 1,838 MIR6502 library tests, 211 integration
tests, 632 VM tests and 13 opt-in MADS tests. The listing oracle checked
268 assembled listings. For Boing, plain and source-annotated listings
also matched direct output at $3000 and $41C7 on both runtimes. After
tightening operand checks, the focused reruns covered the selector,
address generation, Boing and Lander. The shared NIR checks passed all
52 sweep inputs and 4,776 tests. Both local storage view snapshots now
identify the address of volatile storage.

## Reproduction

Run from the repository root with Python 3, py65 1.2.0 and assertions
enabled. Use a fresh directory per build. Pass `--compiler PATH` to
the control harness to measure a second compiler on the same inputs.

```sh
cargo build --release --locked --bin actionc --bin actionc-emit
python3 -B docs/benchmarks/6502-pointer-scratch/check.py
out="$(mktemp -d)"
bench=docs/benchmarks/6502-codegen-refresh
python3 -B "$bench/images.py" "$out/images"
python3 -B "$bench/calls.py" "$out/images"
cargo test --locked --release --lib mir6502
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --test address_generation --test reaction -- --nocapture
tools/check-mads-listings.sh
```

Compare the hashes in `images.csv`. Use the
[kernel runner](../6502-codegen-refresh/reproduce.md#cpu-measurements)
on the resulting `mir6502` directory. For each
[image input](../6502-codegen-refresh/images.py) repeat the same source,
origin, runtime and module arguments with `target/release/actionc-emit
--profile modern --backend mir6502 --trace-mir6502 DIR --trace-routine r0
--trace-max-bytes 0 --emit-load`. Use a fresh trace directory per case
and compare the `work` objects in `manifest.json`.
