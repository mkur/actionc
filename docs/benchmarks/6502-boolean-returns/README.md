# MIR6502 Boolean returns

## Baseline

[Plan and source controls](../../archive/implementation-plans/mir6502/MIR6502_BOOLEAN_EXPRESSION_LOWERING_IMPLEMENTATION_PLAN.md#evidence-from-mr-robot)
at `234bd31d`, modern profile, practice module, origin $3000.

| Procedure | Parameter | Typed suffix before load folding | Final spill bytes | Procedure bytes |
|---|---|---|---:|---:|
| ROOM.Known | p0 | 11 loads, 11 compares, 3 AND, 7 OR, result store | 3 | 293 |
| PLAY.Ladder | p0 | 2 loads, 2 compares, 1 OR, result store | 2 | 47 |

Each leaf loads p0 at offset zero, compares with a byte immediate
and defines a private temp. Each logical operation consumes two temps
with no carry input and ignored carry output. The root feeds the single
store to $A0 before return. The linked routines first save the incoming
A to $A0. All thirteen comparisons produce separate 0/1 stores before
the final bitwise combinations. Six calls to Ladder remain, including
one from Jump. The [image matrix](../6502-codegen-refresh/images.py)
reports 12,591 cart bytes and 12,937 standalone bytes. Both use five
materializations, 31 emissions, 248 inner probes, two parameter home
trials and one cross-call home trial.

Generate the separate early returns and shared exits with
`python3 docs/benchmarks/6502-boolean-returns/controls.py "$out/controls"`.
Use a fresh output directory. For each of `early` and `shared`, compile
its `main.act` with its own `practice` module path.

## Generated results

The optimized backend saves **273 bytes per XEX** on unchanged practice
sources. The linked procedures match the shared-return control. Keeping
all six calls to Ladder avoids the control's 14-byte increase in
`PLAY.Jump`, which stays at 184 bytes. The two bodies save 268 bytes
and removing their five spill bytes accounts for the rest.

| Measure at $3000 | Before | After |
|---|---:|---:|
| Cart XEX bytes | 12,591 | 12,318 |
| Standalone XEX bytes | 12,937 | 12,664 |
| ROOM.Known bytes | 293 | 54 |
| PLAY.Ladder bytes | 47 | 18 |
| Known cycles from entry through RTS | 279–281 | 16–56 |
| Ladder cycles from entry through RTS | 45–47 | 16–20 |

The [linked-image check](verify.py) ran both functions for all 256
inputs on both runtimes. It poisons $A0 and checks A, $A0 and the stack
pointer on return. The generated images also passed at $41C7. At the
selection point earlier folding can put the parameter directly in a
comparison operand. The final routines keep the input in A across the
CMP chain. Each of the two exits loads a constant, stores it to $A0 and
returns. No intermediate Boolean store or spill remains.

| Standalone, 64 ticks | Play cycles | Draw cycles | Peak cycles |
|---|---:|---:|---:|
| Without actors, before | 294,768 | 126,089 | 7,600 |
| Without actors, after | 291,568 | 126,089 | 7,575 |
| With actors, before | 355,463 | 529,601 | 15,422 |
| With actors, after | 352,263 | 529,521 | 15,392 |

Ladder drops from 5,760 to 2,560 cycles, accounting for all 3,200 play
cycles saved in each run. Known executes outside the measured interval.
The small drawing difference depends on layout. In `MACHINE.DrawRow`
the shape pointer now crosses a page 16 fewer times. Each taken BCC
costs one extra cycle and skips a six-cycle INC. These VM measurements
exclude video DMA.

## Compiler work and other programs

A trial build estimated inline growth from the new 18-byte Ladder.
An inline copy jumps to a continuation, so its comparisons still produce
numeric values. Three failed trials grew the callers by 196, 59 and 48
bytes against budgets of 128, 32 and 32. The estimate now accounts for
those numeric values in a straight-line template with two emitted
returns. It declines the three automatic expansions before measuring
them. Explicit `INLINE` requests still get measured.

| Practice build, either runtime | Baseline | Initial selection | Final |
|---|---:|---:|---:|
| Materializations | 5 | 11 | 5 |
| Emission invocations | 31 | 40 | 31 |
| Inner probes | 248 | 320 | 248 |

The [28-image matrix](../6502-codegen-refresh/images.py) and the
[Action! Bobs compositor](../6502-loop-counters/action_compositor.py)
at $8000 on both runtimes kept their baseline emission, probe,
materialization and placement trial counts. All seven kernel sizes
and cycle totals matched. The [Boing, Lander and TN call checks](../6502-codegen-refresh/calls.py)
also matched. All 26 available classic images were byte-identical.

Two other programs changed relative to `234bd31d`. A register store
preserves the incoming N/Z flags. Unknown flags cannot justify removing
a comparison with zero. The [flag correction](../../../src/mir6502/analysis/machine_values.rs)
adds a two-byte `CMP #$00` to TN's Sort and Lander's Rumble on each
runtime. Comparing with `086b3050` isolates the fix. Only the two
practice images change after that revision.

Count the selected materialization once per image. The 14 programs
give the same counts for each runtime.

| Programs | Selected | Wrong result destination or ABI | Unsupported expression |
|---|---:|---:|---:|
| Mr. Robot | 2 | 1 | 0 |
| KALSCOPE | 0 | 2 | 0 |
| Lander | 0 | 1 | 0 |
| MUSIC, PMG.DM1 and PMG.DM2 combined | 0 | 3 | 6 |

The seven result rejections are Sample, Plot8, Erase8, SPix and three
copies of PMColor. Both [PMHit returns](../../../samples/toolkit/modern/PMG.ACT#L302)
read a hardware register and extract a bit. Keep this proof limited to
direct returns. The survey found no further comparison trees among
these candidates. A future study of assignments or call arguments
would need to count those consumers directly.

## Reproduction

Use a clean checkout, Python with py65 1.2.0, MADS and the standard
Cargo target directories. Repeat with the compiler at `234bd31d` for
the baseline, using the same measurement scripts. The [corpus table](../6502-byte-products/images.csv)
supplies the sources and origins. The matrix adds the cart practice
build. All runs use the modern profile for MIR6502.

```sh
out=$(mktemp -d)
bench=docs/benchmarks/6502-boolean-returns
audit=docs/benchmarks/6502-codegen-refresh
cargo build --release --locked --bin actionc --bin actionc-emit
python3 "$audit/images.py" "$out/images"
python3 "$bench/verify.py" "$out"/images/mir6502/robot-*.asm
python3 "$audit/calls.py" "$out/images"
cargo test --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --test mr_robot practice_frame_cost -- --nocapture
python3 "$audit/practice.py" "$out" images/mir6502
target/release/actionc-emit --profile modern --backend mir6502 \
    --runtime standalone --module-path samples/mr-robot/practice --origin 0x3000 \
    --trace-mir6502 "$out/trace" --trace-routine r25 --trace-max-bytes 160000000 \
    --emit-listing samples/mr-robot/main.act > "$out/practice.asm"
```

Follow `final_snapshot` in the trace manifest for the selected routine.
For work counters read `work` in `manifest.json`. Use a fresh trace path,
`--trace-routine r0 --trace-max-bytes 0 --emit-load` for each matrix
input and omit the practice module path for other programs. For the
site counts set `ACTIONC_MIR6502_PEEPHOLES=routines` on the individual
`actionc --mode mir6502` builds. Several trials print the same sites.

Run the [kernel checks](../6502-codegen-refresh/reproduce.md#cpu-measurements)
and [listing oracle](../../../tools/check-mads-listings.sh). For practice,
assemble both the plain `actionc-emit` listing and the source-annotated
`actionc --listing` output. Compare the bytes with the direct XEX at
$3000. Change only `ACTIONC_ORIGIN` to $41C7, reassemble and compare
against a fresh direct build there. Both comparisons passed on both
runtimes. The control generator and listing checker also agreed on LF
and CRLF copies of their text inputs.

The release run passed 1,845 MIR6502 and tracked-emitter library tests,
210 integration tests and 629 VM tests. Separate opt-in checks passed
the exhaustive Q4 arithmetic test and 16 MADS tests. The listing oracle
passed 268 assemblies across 69 compiler cases.

```sh
cargo test --release --locked --lib -- mir6502:: codegen::tracked_emitter::
cargo test --release --locked --lib -- --ignored private_compaction_listings \
    pruned_tail_mads_reconstruction checked_range_mads_relocation q4_exhaustive_squares
set --
for file in tests/mir6502*.rs tests/mads*.rs
do
    name=$(basename "$file" .rs)
    set -- "$@" --test "$name"
done
cargo test --release --locked "$@"
cargo test --release --locked "$@" -- --ignored mads late_producer_listings
cargo test --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml
```
