# Why Lander and Printf restarted compilation under `-Os`

31 December 2026 · `ae2604fc` · Standalone MIR6502 · `callee-first` · Origin `$3000`
· [Work counts and XEX hashes](layout-checks.csv) · [Paired timings](layout-timing.csv)

**Matching helpers by block ID eliminated both restarts.** At `ae2604fc`
the checker compared helpers in physical block order. Layout changed
which helper appeared first. Every helper stayed in its original block
with the same storage contract, yet the checker
[restarted the ordinary size search](../../../src/mir6502/mod.rs#L637-L650).
See the [implementation results](#implementation-results) below.

## First divergence

The [planner](../../../src/mir6502/materialize/arithmetic_homes/scheduled.rs#L335-L412)
records helper sites as it walks the original block vector. Both programs
pass the [initial check](../../../src/mir6502/parameter_homes/cross_call.rs#L515-L523)
after procedure lowering. The [late layout pass](../../../src/mir6502/materialize.rs#L1994-L1998)
then selects [reverse postorder](../../../src/mir6502/materialize/cfg.rs#L55-L99)
in both routines. The change is visible before home pruning, ahead of
[helper resolution](../../../src/mir6502/selection.rs#L586-L599).

| Routine | Planned and initially lowered | After layout and after resolution |
|---|---|---|
| Lander `Play` (`r34`) | `b44 MulByte` → `b85 Div, Mul` | `b85 Div, Mul` → `b44 MulByte` |
| Printf `PrintFD` (`r5`) | `b13 MulByte` → `b19 Mul` | `b19 Mul` → `b13 MulByte` |

In Lander, [the collision index](../../../samples/reaction/lander.act#L533-L536)
and [landing score](../../../samples/reaction/lander.act#L574-L578)
remain separate. Printf still uses a byte multiply for
[width](../../../samples/toolkit/modern/PRINTF.ACT#L105-L111) and a word
multiply for [precision](../../../samples/toolkit/modern/PRINTF.ACT#L117-L123).
At the [resolved check](../../../src/mir6502/parameter_homes/initial.rs#L228-L234),
the original `Plan::matches` flattened the current blocks and compared
them against the original sequence. The first block ID already differed
in each case.

## Cost of the restart

An isolated compiler copy tried a second comparison only when the resolved
check failed. It grouped the planned calls by `MirBlockId`, consumed each
block's calls in order and required an exact
[`Call::read`](../../../src/mir6502/materialize/arithmetic_homes/scheduled.rs#L20-L72)
match with a resolved provider. Duplicate block IDs, unmatched calls and
unconsumed entries failed. No instructions, helper choices or block
layouts were edited. Both images passed the remaining compiler checks.

| Program | Materializations | Layout solves | Encodings | Median CLI time | XEX bytes |
|---|---:|---:|---:|---:|---:|
| Lander | 5 → 1 | 30 → 3 | 3 → 3 | 1,724 → 533 ms | 8,330 → 8,333 |
| Printf | 4 → 1 | 10 → 2 | 2 → 2 | 367 → 131 ms | 2,683 → 2,697 |

Each row compares the original scheduled compiler, including its retry,
with the isolated probe. Six warm serial pairs per program on an Apple
M4 Pro alternated which release build ran first. Timings include CLI
startup and XEX writing, with tracing and listings disabled. Median paired
savings were 69% and 64%. Separate traces and untraced runs agreed on
each image. These measurements cover compilation only.

### Where the extra bytes come from

The original compiler returned the ordinary search's image after recovery.
Letting the scheduled request finish exposes different storage choices.

* **Lander adds 3 bytes.** `MakeGround` spill 78 moves from `$EF` to
  memory. `STA` and `SBC` each grow by one byte and the spill needs one
  data byte. `Play` retains its original size.
* **Printf adds 14 bytes.** Extra stores in `PF_ToLower` and `PF_IsDigit`
  cost four and two bytes. In `PrintFD`, two extra reloads of the
  `control` pointer into `$AC/$AD` cost 20 bytes. Moving spill 244 to
  memory costs two instruction bytes and moving `c` to `$E0` saves 14.
  The two data changes cancel. The net increase in `PrintFD` is eight.

## Implementation results

[`Plan::matches`](../../../src/mir6502/materialize/arithmetic_homes/scheduled.rs#L469-L492)
now consumes each block's helpers separately at publication and resolution.
The existing site map gives the original call order within each block.
The provider, effect, result and physical checks remain in force.

In the isolated copy, all 32 mutations of five multi-block routines were
rejected. Each routine lost a call, gained a call, moved one between blocks,
lost an argument, changed its write effects and lost a provider binding in
separate trials. Two routines also swapped distinct calls within one block.
The [regression tests](../../../src/mir6502/materialize/arithmetic_homes/scheduled.rs#L532-L667)
cover a legal block permutation, cross-block movement, duplicate blocks,
call order and contract changes.

The fixed build reproduced both probe XEX files byte for byte. The other
30 standalone `-Os` images were unchanged. A [fresh set of six alternating
pairs](layout-fixed-timing.csv) compared the fixed build with the original
scheduled compiler on the same M4 Pro.

| Program | Median `-Os` CLI time | `-Os` XEX bytes | `-O2` XEX bytes |
|---|---:|---:|---:|
| Lander | 1,704 → 532 ms | 8,330 → 8,333 | 8,388 → 8,387 |
| Printf | 364 → 130 ms | 2,683 → 2,697 | 2,692 → 2,706 |

Both programs completed in one materialization without recovery under
both presets. In the standalone VM, Lander matched the [120-frame
flight reference](../../../tools/vm-runtime-tests/tests/reaction.rs#L105-L107).
Printf matched all 999 expected ATASCII bytes, including numeric bases,
padding, precision and line endings.

## Remaining standalone fallbacks

After the helper fix at `833b7fc3`, three programs still restarted. At
`87f184e7` all 32 standalone `-Os` cases complete in one materialization
each. Total materializations fell from 39 to 32, layout solves from 113
to 70 and routine lowerings from 1,319 to 1,108. Diagnostics were unchanged.
Only Boing and Music changed XEX bytes.

| Program | Median CLI time | Materializations | Layout solves | XEX bytes |
|---|---:|---:|---:|---:|
| [Allocate](../../../fixtures/runtime/allocate_word_load_sharing.act) | 64.5 → 31 ms | 3 → 1 | 10 → 1 | 1,313 → 1,313 |
| [Boing](../../../samples/reaction/boing.act) | 1,099 → 453 ms | 4 → 1 | 26 → 3 | 6,850 → 6,753 |
| [Music](../../../samples/toolkit/modern/MUSIC.DEM) | 146 → 77 ms | 3 → 1 | 14 → 3 | 3,758 → 3,916 |

Both release builds used `ACTIONC_MIR6502_SELECTION=callee-first`.
The [six timed pairs](remaining-fallbacks-timing.csv) followed a warm-up
pair and alternated which build ran first on the same M4 Pro. Each CLI
invocation used `--mode mir6502 --runtime standalone --origin 0x3000 -Os`
and wrote an XEX without tracing or listing. Separate traces reproduced
the timed images.

* **Allocate** keeps the pointer in `AllocInit` inline because a fused
  subtraction through it needs final addresses. `Alloc` and `Free` retain
  their zero-page homes.
* **Boing** keeps the local array in `MakeTools` inline and checks the
  indexed range after relocation. Resetting the cached Y offset at routine
  entry lets the compiler price the indexed copy in `Blit`. Checking a
  single byte's liveness now stops at its first read or definite overwrite.
  That removed the cost of rebuilding full live sets for each pair of
  locals sharing a byte.
* **Music** emits the ANTIC display list as a raw machine block. Its bytes
  prevent a complete inventory of 6502 memory operands. The compiler
  keeps optional homes and spills inline for the whole program. This
  costs 158 bytes under both presets.

The same three programs completed without retries under `-O2`. Allocate
stayed at 1,313 bytes, Boing went from 7,034 to 6,759 and Music from
3,761 to 3,919. Standalone VM checks in both presets covered allocator
initialization, allocation and freeing, Boing’s 120-frame bitmap reference
and Music’s `Graphics15` setup, including all 176 display-list bytes.

## Reproduce the failure

Run from the repository root at `ae2604fc` with a fresh output directory.
The stock trace shows the order change in `before-home-assignment` and
`before-home-pruning`. Check `helper-resolution` and the first
`zp-fallback` event before examining the retry.

```sh
dir=$(mktemp -d)
ACTIONC_MIR6502_SELECTION=callee-first cargo build --locked --release \
  --bin actionc-emit --target-dir "$dir/target"
for id in r34 r5; do
  case "$id" in
    r34) source_file=samples/reaction/lander.act ;;
    r5)  source_file=samples/toolkit/modern/PRINTF.DM1 ;;
  esac
  "$dir/target/release/actionc-emit" --profile modern --backend mir6502 \
    --runtime standalone --origin 0x3000 -Os "$source_file" \
    --trace-mir6502 "$dir/$id" --trace-routine "$id" \
    --trace-max-bytes 536870912 --emit-load > "$dir/$id.xex"
  grep '"kind":"zp-fallback"' "$dir/$id/events.jsonl"
done
```
