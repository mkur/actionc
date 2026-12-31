# Why Lander and Printf restart compilation under `-Os`

31 December 2026 · `ae2604fc` · Standalone MIR6502 · `callee-first` · Origin `$3000`
· [Work counts and XEX hashes](layout-checks.csv) · [Paired timings](layout-timing.csv)

**Both failures come from comparing helpers in physical block order.**
The layout pass changes which block appears first in the routine. Every
helper remains in its original block, in the same execution order within
that block, with the same storage contract. The checker rejects both
programs and [restarts the ordinary size search](../../../src/mir6502/mod.rs#L637-L650).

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
The [resolved check](../../../src/mir6502/parameter_homes/initial.rs#L228-L234)
calls [`Plan::matches`](../../../src/mir6502/materialize/arithmetic_homes/scheduled.rs#L465-L482),
which flattens the current blocks and compares them against the original
sequence. The first block ID already differs in each case.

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

Each row compares the current scheduled compiler, including its retry,
with the isolated probe. Six warm serial pairs per program on an Apple
M4 Pro alternated which release build ran first. Timings include CLI
startup and XEX writing, with tracing and listings disabled. Median paired
savings were 69% and 64%. Separate traces and untraced runs agreed on
each image. These measurements cover compilation only. The probe images
have not been qualified in the VM.

### Where the extra bytes come from

The current compiler returns the ordinary search's image after recovery.
Letting the scheduled request finish exposes different storage choices.

* **Lander adds 3 bytes.** `MakeGround` spill 78 moves from `$EF` to
  memory. `STA` and `SBC` each grow by one byte and the spill needs one
  data byte. `Play` retains its original size.
* **Printf adds 14 bytes.** Extra stores in `PF_ToLower` and `PF_IsDigit`
  cost four and two bytes. In `PrintFD`, two extra reloads of the
  `control` pointer into `$AC/$AD` cost 20 bytes. Moving spill 244 to
  memory costs two instruction bytes and moving `c` to `$E0` saves 14.
  The two data changes cancel. The net increase in `PrintFD` is eight.

## Recommended change

Compare helper sequences by stable block ID in both checks. Keep the
original operation indices for source liveness and preserve the order of
calls within each block. Reject calls moving between blocks, including
when the routine still contains the same set of helper names. Keep the
existing provider, effect, result and physical checks.

In the isolated copy, all 32 mutations of five multi-block routines were
rejected. Each routine lost a call, gained a call, moved one between blocks,
lost an argument, changed its write effects and lost a provider binding in
separate trials. Two routines also swapped distinct calls within one block.
Use these as regression cases alongside a legal block permutation.
Track the spill and pointer reload costs separately.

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
