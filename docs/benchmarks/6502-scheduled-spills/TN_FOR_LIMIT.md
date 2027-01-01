# Why TN lost the zero-page byte for PopUp.d

1 January 2027 · `972f9247` · Standalone MIR6502 `-O2` · [Previous placement](README.md)

**Keep the placement assertion and the single evaluation of the `FOR`
limit.** The compiler reserves a scratch byte for a saved loop limit
that ends up in ordinary RAM. That reservation displaces `PopUp.d` and
costs four bytes. The keyboard and menu behavior still passes when a
diagnostic copy of the test logs the location of `d` instead of asserting it.

## Which change exposed it

The [TN VM test](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L653-L669)
checks reads in `Print` and `PrintFname` before it checks placement. Updating
the expected read count in `36919140` let the test reach the next assertion.
I built the same [TN source](../../../samples/tn/modern/TN.ACT) at `$2C00`
with each compiler.

| Compiler | XEX bytes | Range bytes | PopUp bytes | PopUp.d |
|---|---:|---:|---:|---|
| `488e8e3c` before the limit change | 9,193 | 122 | 245 | `$EF` |
| `ce41a550` capture the limit once | 9,334 | 130 | 248 | `$2F44` |
| `972f9247` after the pointer retention fix | 9,334 | 130 | 248 | `$2F44` |
| Isolated reservation experiment on `972f9247` | 9,330 | 130 | 245 | `$EF` |

The two 9,334-byte images are byte-identical. Of the 141 extra bytes
since `488e8e3c`, 124 are instructions in 13 other routines and 13 are
new spill cells. Only three instruction bytes and one cell belong to
`PopUp.d`. The [FOR growth audit](TN_FOR_GROWTH.md) accounts for all
141 bytes and measures two ways to reduce the loop overhead.

## How Range takes the last byte

[PopUp](../../../samples/tn/modern/LIB.ACT#L923-L964) saves the old menu
selection in `d`, then calls `Range` with `@c`. When the selection changes,
it needs both values to redraw the highlight. `FindItem` and `Ord` together
exclude `$E2–$E5`. The generic five-byte `SArgs` frame in
[Range](../../../samples/tn/modern/LIB.ACT#L779-L796) occupies `$EA–$EE`.
Source reservations leave just `$EF` available across those calls.

`FOR i=1 TO len STEP 2` must [read the limit once on entry](../../NIR_TARGET_SHAPE.md#L113-L119).
The scheduler sees ten provisional spill slots in `Range`.

| Slots | What happens |
|---|---|
| 20, 26, 44, 52, 70 | Five comparison results stay in flags. The [branch analysis](../../../src/mir6502/materialize/branch_storage.rs#L35-L98) excludes them. |
| 28, 29, 54, 55 | Two temporary pointer pairs remain possible scratch users. Later cleanup removes them. |
| 6 | The saved limit crosses blocks. The store in block 1 and compare in block 2 both use `$2F3F` in the final image. |

The [scheduler](../../../src/mir6502/parameter_homes/cross_call.rs#L550-L571)
reserves the [first five free bytes](../../../src/mir6502/materialize/zp.rs#L444-L448),
`$E2–$E5` and `$EF`. The trace rejects `d` with `no suitable contiguous pool bytes`.
The final `Range` uses none of those five bytes for spills. Its only
surviving spill is the saved limit. The earlier analysis of writes through
`@c` still succeeds.

## Controlled experiment

In an isolated compiler copy I changed only the count returned by
[Published::queue](../../../src/mir6502/selection/interface/compiled.rs#L113-L138).
For this measurement I excluded each distinct spill read by a flags
comparison and stored in another block. This matched 13 TN routines.
The [block-local allocator](../../../src/mir6502/materialize/spills.rs#L2362-L2410)
already excludes spills spanning blocks. The experiment kept the spill
cells and left later allocation and final checks enabled.

Only `PopUp` changed length. Its `STA`, `CMP` and `LDY` use zero-page
operands again. The unmodified keyboard test passed. The
[standalone VM replay](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L959-L969)
also passed directory, panel, copy and [12 menu cases](../../../tools/vm-runtime-tests/tests/support/tn_menus.rs#L202-L253)
on both images. The menus run the real `Range` with simulated input and drawing.

| VM cycles | Current at `$2C00` | Experiment at `$2C00` | Current at `$2C04` | Experiment at `$2C04` |
|---|---:|---:|---:|---:|
| 12 menus | 60,492 | 60,440 | 60,480 | 60,428 |
| Initialize panels, 64 files | 634,097 | 634,973 | 634,097 | 634,097 |
| Short copy | 35,969 | 35,977 | 35,969 | 35,969 |
| Long copy | 233,972 | 233,992 | 233,948 | 233,972 |

At the normal origin the four-byte shift moves a taken branch in
[FormatDirectoryRow](../../../samples/tn/modern/TN.ACT#L407-L418)
from `$4022 → $4003` to `$401E → $3FFF`. The [timing hook](../../../tools/vm-runtime-tests/tests/support/tn_machine.rs#L141-L155)
counts 896 additional page crossings. Other panel work saves 20 cycles,
giving a net cost of 876. Repeating at `$2C04` removed this penalty.

## Recommended fix

See the [implementation plan](../../MIR6502_BLOCK_LOCAL_SPILL_RESERVATION_IMPLEMENTATION_PLAN.md).

Separate the number of live spill cells from the number of bytes needed
for block-local zero-page scratch. Keep the saved limit in the frame.
Reserve scratch for spills that can still use it and keep existing scratch,
descendant reservations and unknown cases conservative. Enforce that
budget during local assignment if later rewrites change eligibility.
Let [cross-block placement](../../../src/mir6502/parameter_homes/spills.rs#L42-L80)
continue checking actual caller lifetimes. The diagnostic comparison
pattern alone cannot guarantee safety after later edits.

Cover the distinction with a small two-block example and the
[Range placement test](../../../src/mir6502/parameter_homes/initial/study/wide.rs#L129-L159).
Keep the [late write check](../../../src/mir6502/parameter_homes/initial/study/branches.rs#L72-L99)
that rejects a real clobber of the caller's byte. Check both origins
before drawing any conclusion about whole-program speed.

## Reproduce the failure and trace

Run from the repository root at `972f9247`. In `events.jsonl`, inspect
`cross-call-planned-subtree` for `Range` and `source-home-inline` for
`PopUp`. The listing shows `spill_Range_6` and `local_PopUp_d`.

```sh
out=$(mktemp -d)
cargo run --locked --bin actionc-emit -- --profile modern --backend mir6502 \
  --runtime standalone -O2 --origin 0x2c00 --trace-mir6502 "$out/trace" \
  --trace-routine Range --trace-routine PopUp --trace-max-bytes 134217728 \
  --emit-source-listing samples/tn/modern/TN.ACT > "$out/tn.asm"
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --features atari-test/standalone --test tn_dispatch -- --exact \
  standalone_suite_opaque_keyboard_returns_a_key_and_preserves_tn_homes
```
