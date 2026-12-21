# Boing and Lander for Atari 8-bit computers

These are Action! ports of Sherman White Jr.'s
[Boing](https://github.com/shermanwhite2022/ReAction-Programming-Language/blob/c37919fbe27697a84021000b9366f253e391f3d2/reaction/examples/boing.act)
and [Lander](https://github.com/shermanwhite2022/ReAction-Programming-Language/blob/c37919fbe27697a84021000b9366f253e391f3d2/reaction/examples/lander.act)
from ReAction revision `c37919f`. Both repositories include the same
[GNU GPL v3](../../LICENSE).

## Build and run

With Cargo and Atari800 installed, run the [launcher](run.sh) from the
repository root. Close Boing's emulator window to start Lander.

```sh
./samples/reaction/run.sh
```

Use `./samples/reaction/run.sh boing` or `./samples/reaction/run.sh lander`
to launch just one. The script uses [actionc-run](../../docs/ACTIONC_RUN.md)
with MIR6502, the standalone runtime and the bundled OS.

To keep the XEX files and assembly listings for inspection, run the
following commands from the repository root.

```sh
cargo build --release --locked --bin actionc
mkdir -p build/reaction-ports
for sample in boing lander; do
  target/release/actionc --mode mir6502 --runtime standalone --origin 0x3000 \
    --listing "build/reaction-ports/$sample.asm" \
    -o "build/reaction-ports/$sample.xex" "samples/reaction/$sample.act"
done
```

Both programs also support `--mode optimized` and `--runtime cart`. The latter
requires the Action! cartridge. Both use full-screen Graphics 7 with 160 × 96
pixels and four colors.

- [Boing](boing.act) builds eight views of a tilted sphere. A grey progress
  bar appears during setup. The ball then bounces and rotates continuously.
- [Lander](lander.act) starts at a keyboard prompt. Turn left with **Z** or
  **comma**, right with **X** or **period**, and thrust with **Space**.
  A tap gives a short burn. Land upright with both feet on the same pad
  and both speed indicators white. The narrow red pad triples the score.
  Each crash costs one of three ships.

## What to inspect in the listing

Boing's `MakeTools` uses native `REAL`, `MATH.Tan` and `MATH.Floor` to
preserve ReAction's truncation when converting the angle thresholds.
`MakeTable` uses signed integer arithmetic and `MakeFrames` packs four
pixels per byte. During animation, `Blit` copies 52 rows of 12 bytes into
a bitmap with a 40-byte stride.

Lander's `MakeTables` rotates the ship through 16 directions.
`BuildSprites` precomputes all 128 combinations of angle, flame and pixel
alignment. `Show` and `Hide` use the same four-byte by twelve-row
`BlitXor` loop to draw and erase. `Play` combines fixed-point motion,
keyboard input, collision detection and scoring. The display shows the
low four digits of the score so the font lookup stays in range.

The ports implement ReAction's assembly blitters in Action! to expose
pointer indexing and row stepping to the compiler. Lander retains the
original 16-bit random sequence. It reads buffered key codes from
`OS.CH` and held keys from POKEY. Both programs wait on `OS.RTCLOK_LO`.

## Reproduce the comparison

```sh
cargo test --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test reaction -- --nocapture
```

The [VM tests](../../tools/vm-runtime-tests/tests/reaction.rs) run both
backends with each runtime. They check the first 120 packed bitmaps against
fingerprints from the original Atari XEX files. For the reference builds,
use ReAction's default stack for Boing and `rc -S 0x9c00` for Lander.
The VM supplies screen memory at `$8000` and starts the clock at `$0066`.
Start Lander with Space, then supply Z, X and Space after the first three
frames, with no keys held. Sample 3,840 bytes at each entry to the frame
wait routine, in address order, and accumulate FNV-1a 64 across all frames.

The report separates CPU cycles to the first frame from the following
119 updates. The headless clock advances on reads. These counts exclude
real display timing and cannot predict frames per second on hardware.

### Initial measurements

These are standalone VM cycles on the same input script. The actionc
builds used compiler `5c8e2c24` at `$3000`. ReAction used its Atari
default origin of `$2000`. Each number includes the linked runtime work.

| Program | Build | Through first frame | Next 119 updates |
|---|---|---:|---:|
| Boing | ReAction | 38,579,017 | 2,850,008 |
| Boing | Classic optimized | 10,168,283 | 7,924,161 |
| Boing | MIR6502 | 9,942,367 | 5,685,437 |
| Lander | ReAction | 18,799,348 | 3,178,852 |
| Lander | Classic optimized | 4,065,259 | 2,307,475 |
| Lander | MIR6502 | 3,403,398 | 1,335,354 |

Boing is a useful case for inspecting pointer reuse. MIR6502 places the
source pointer in zero page on both runtimes. The destination pointer
also lives there on cartridge. In both builds the inner loop adds the
column to each pointer, copies both sums into scratch pairs and accesses
them with Y set to zero. ReAction's assembly loop indexes the two
pointers directly with Y.
