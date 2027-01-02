# Why TN lost the zero-page byte for PopUp.d

1 January 2027 · `972f9247` · Standalone MIR6502 `-O2` · [Previous placement](README.md)

**Fixed in `5b1c8005`.** The [standalone build](#standalone-results) now
places `PopUp.d` at `$EF` and keeps the captured `FOR` limit in RAM.
The original keyboard and placement assertions pass. The investigation
below describes the earlier loss of that byte.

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
| 20, 26, 44, 52, 70 | Five comparison results stay in flags. The [branch analysis](../../../src/mir6502/materialize/branch_storage.rs) excludes them. |
| 28, 29, 54, 55 | Two temporary pointer pairs remain possible scratch users. Later cleanup removes them. |
| 6 | The saved limit crosses blocks. The store in block 1 and compare in block 2 both use `$2F3F` in the final image. |

The [scheduler](../../../src/mir6502/parameter_homes/cross_call.rs#L550-L571)
reserves the [first five free bytes](../../../src/mir6502/materialize/zp.rs),
`$E2–$E5` and `$EF`. The trace rejects `d` with `no suitable contiguous pool bytes`.
The final `Range` uses none of those five bytes for spills. Its only
surviving spill is the saved limit. The earlier analysis of writes through
`@c` still succeeds.

## Controlled experiment

In an isolated compiler copy I changed only the count returned by
[Published::queue](../../../src/mir6502/selection/interface/compiled.rs#L113-L138).
For this measurement I excluded each distinct spill read by a flags
comparison and stored in another block. This matched 13 TN routines.
The [block-local allocator](../../../src/mir6502/materialize/spills.rs)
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

## Standalone results

The [scheduler](../../../src/mir6502/parameter_homes/cross_call.rs)
records the additional bytes reserved for each routine. During late
[local allocation](../../../src/mir6502/materialize/spills.rs) only
reserved bytes that are still free can be assigned. This applies on
both attempts at callee cleanup. Frame storage and the independent
cross-block allocator keep their existing responsibilities.

In `Range`, `cross-call-planned-subtree` reports 10 provisional cells,
5 frame cells after branch fusion and 4 potential local scratch users.
The four reservations are `$E2–$E5`. The real limit stays at `$2F3F`.
The [placement test](../../../src/mir6502/parameter_homes/initial/study/wide.rs#L129-L162)
accepts `d` at `$EF` and rejects an injected store to `$EF` in `Range`.

I compared the 32 [standalone programs](../6502-standalone-release/cases.csv)
against `4ba45ebe` at each goal. All 64 `-Os` and `-O3` XEX files and
28 of the 32 `-O2` files matched byte for byte. All 32 `-O2` builds
matched the baseline optimized NIR. Each needed one materialization
and none fell back to the conservative zero-page allocator.

| Changed `-O2` images | Before | After | Change in the listing |
|---|---:|---:|---|
| TN | 9,298 | 9,294 | Three shorter operands in `PopUp` and one fewer data byte |
| TNDBG | 12,308 | 12,304 | Same four-byte saving |
| Mr. Robot practice | 15,531 | 15,531 | Zero-page operands in `TitleMenu`, `LoadError` and `Show` |
| Mr. Robot full | 24,895 | 24,895 | Zero-page operands in `TitleMenu` and `LoadError` |

Across the implementation slices, 39 focused MIR6502 tests and 21
standalone VM test runs passed. The [TN](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs) and
[Mr. Robot](../../../tools/vm-runtime-tests/tests/mr_robot.rs) VM replays
matched the captured XEX files at all three goals. They exercised menus,
directory, panels and copies, practice frames, ladder paths and a full
game frame. The standalone keyboard, TNDBG, title, bounded records and
[FOR checks](../../../tools/vm-runtime-tests/tests/for_limits.rs) passed.
A separate VM probe called `LoadError(17,48,12345)` and checked all
three numbers on screen in both `-O2` games.

| TN VM cycles | Before at `$2C00` | After at `$2C00` | Before at `$2C04` | After at `$2C04` |
|---|---:|---:|---:|---:|
| 12 menus | 60,395 | 60,343 | 60,388 | 60,331 |
| Initialize panels, 64 files | 635,118 | 635,070 | 635,078 | 635,118 |
| Short copy | 35,957 | 35,957 | 35,957 | 35,957 |
| Long copy | 233,964 | 233,988 | 233,940 | 233,964 |

Menus saved cycles at both origins. The long copy cost 24 extra cycles
at each fixed origin. Moving the smaller image up four bytes realigned
the code after `PopUp`. Panel and copy timings then matched the original
`$2C00` image. Only the diagnostic timing run of the earlier image
omitted the failing placement assertion.

Median release CLI times over eight alternating pairs after warmup were
573.5 → 574.5 ms for TN and 881.4 → 882.0 ms for Mr. Robot practice.
Both differences were below 0.2%. See the [remaining TN costs](TN_FOR_GROWTH.md#remaining-101-bytes).

## Reproduce the failure and trace

Run at `972f9247` for the failure or at `5b1c8005` for the fix. In
`events.jsonl`, inspect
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
