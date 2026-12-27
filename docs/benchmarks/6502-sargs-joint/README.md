# Direct SArgs stores on cartridge and standalone

24 December 2026 · [Design](../../MIR6502_SARGS_DIRECT_STORES_DESIGN.md)
· [Plan](../../archive/implementation-plans/mir6502/MIR6502_SARGS_DIRECT_STORES_IMPLEMENTATION_PLAN.md)
· [Image matrix](matrix.csv) · [VM measurements](ticks.csv)

**Mr. Robot saves eight bytes on each runtime and 11,724 cycles over
64 ticks with four enemies.** The production selector proves both
`Compose` and `DrawRow` can store A, X and Y directly in their frames.
Both XEX hashes match the [two-entry experiment](../6502-sargs-direct/images.csv).
The other 26 MIR6502 images are byte-identical to their previous builds.

| Practice build at `$3000` | Generic | Previous selection | Joint proof |
| --- | ---: | ---: | ---: |
| Cartridge bytes | 12,283 | 12,276 | 12,268 |
| Standalone bytes | 12,551 | 12,544 | 12,536 |
| `Compose` entry bytes | 6 | 33 | 21 |
| `DrawRow` entry bytes | 6 | 17 | 21 |
| Shared capture body bytes | 45 | 0 | 0 |

`Compose` previously used an unrolled staged copy. `DrawRow` used a
loop. The first entry shrinks by 12 bytes and the second grows by four.
All four placement inputs per runtime chose the same two direct forms.
The [selector](../../../src/mir6502/sargs/selector.rs) measured one
proposal for each input.

## What the proof checked

Both direct entries and their four additional transitive callers had
no staging reads. The [practice inventory](../../../src/mir6502/sargs/direct/tests.rs)
found 66 MIR read sites in 16 other routines. The two word decrements in
`ROOM.IndexMarkers` each read the low byte twice in machine code, once
in `LDA` and once in `DEC`. This accounts for all
[68 machine reads](../6502-sargs-direct/native.csv). The inventory uses
the selected multiplication strategy because the choice can change
zero-page placement.

The [VM controls](../../../tools/vm-runtime-tests/tests/cross_call_homes.rs)
run generic, staged and normal selection on each runtime, with both
absolute and ZP frames. The two-entry test includes a word split across
Y and `$A3`, unused arguments and caller storage live across both calls.
A sibling consumes an independent function result. Adding an explicit
`$A1` read in the returning caller produces exactly the staged image.
The single-entry controls check registers, flags and BREAK access at
the continuation.

## Standalone execution

| Enemies | Selection | Play | Draw | Total | Peak tick | Compose visits | DrawRow visits |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | Previous | 173,552 | 126,089 | 299,641 | 5,731 | 0 | 0 |
| 0 | Joint | 173,552 | 126,089 | 299,641 | 5,731 | 0 | 0 |
| 4 | Previous | 224,775 | 485,377 | 710,152 | 12,472 | 264 | 136 |
| 4 | Joint | 224,775 | 473,653 | 698,428 | 12,161 | 264 | 136 |

All savings came from drawing. The four-enemy run used 1.65% fewer
cycles overall and 311 fewer on the busiest tick. Each run checked
stack balance after every tick. For each enemy count the 320,576 bytes
of player, enemy, room and display state matched exactly across the two
images. The practice screen occupies cartridge ROM at `$A000`, so the
cartridge comparison uses linked output. The smaller VM controls execute
in safe RAM on both runtimes.

## Compiler work

Across all 28 images both compilers performed 84 materializations,
42 parameter-home trials, 28 cross-call trials, eight SArgs trials,
379 emission invocations and 2,142 inner emission probes. Every count
matched per image. The [matrix](matrix.csv) records a single untraced
wall time in seconds per build with alternating compile order. Other
tests ran concurrently, so use those times only as a rough reference.

Twenty images retained the helper because the shared provider check
failed. Lander exceeded the group size bound and TN contained opaque
machine code on both runtimes. Allocate had no capture group. All 26
available modern classic controls also matched byte for byte. The
classic compiler cannot compile the practice program's IF conditions.
MADS assembled every new MIR6502 listing with LF and CRLF line endings.
All 56 load files matched the compiler output byte for byte.

## Reproduction

The clean release builds use `ddfbfa06` for `before` and `91d761e6` for
`after`. Both exclude pending compiler, sample and VM changes in the
working tree. The [input list](../6502-byte-products/images.csv) supplies
the clean cases, origins and runtimes. Add the same practice input on
cartridge. The source hashes cover the entry files. The revisions pin
the included modules. `generic_bytes` comes from the matching
[generic control](../6502-break/matrix.csv) at `0c218b21`. All 28 previous
image hashes also match that matrix's selected builds.

Run the following from the root of each clean checkout with `out` set
to a fresh absolute directory outside the tree. Use the same toolchain
and leave `ACTIONC_MIR6502_PEEPHOLES` unset.

```sh
cargo build --locked --release --bin actionc --bin actionc-emit
python3 docs/benchmarks/6502-codegen-refresh/images.py "$out"
cp target/release/actionc-emit "$out/"
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml --test mr_robot --no-run
python3 docs/benchmarks/6502-codegen-refresh/practice.py "$out" --state mir6502
```

From the checkout containing these scripts, set `before` and `after`
to those directories. [measure.py](measure.py) checks traced and
untraced output against each linked image. [ticks.py](ticks.py) counts
entry visits from the matching listings and compares the state files.

```sh
bench=docs/benchmarks/6502-sargs-joint
python3 "$bench/measure.py" "$before" "$after" > matrix.csv
python3 "$bench/ticks.py" "$before" "$after" > ticks.csv
cargo test --locked --release --lib practice_capture_inventory -- --ignored --nocapture
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml --test cross_call_homes sargs
```
