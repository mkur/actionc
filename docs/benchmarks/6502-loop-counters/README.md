# MIR6502 register-resident loop measurements

[Implementation plan](../../MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_IMPLEMENTATION_PLAN.md)
· [Original comparison](calls.csv)

The clean compiler at `f63c7a8a` reproduced the standalone measurements
for both blitters and the two experimental demo inputs. The demos use
the local Action! alternatives described in the
[measurement notes](../../MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md#measurement-scope).
The [28-image comparison](../6502-codegen-refresh/images.py) uses committed inputs.

## Final results

All four loops use ordinary Action! variables with automatic placement.
Each row counts the selected loop once, using the final listing. The
blitters have identical timings on cartridge and standalone. Plasma
also measured 9,662 cycles on cartridge, with a 1,099-byte image.

| Kernel | Register | Routine bytes | Call cycles | Crossing cycles | Cycles saved |
|---|---|---:|---:|---:|---:|
| Lander XOR | Y | 62 → 58 | 2,171 → 1,787 | 2,184 → 1,800 | 17.7% |
| Boing copy | X | 90 → 84 | 42,388 → 37,396 | 42,396 → 37,404 | 11.8% |
| Plasma list update | X | 102 → 89 | 13,340 → 9,662 | — | 27.6% |
| Bobs compositor | Y | 99 → 84 | 4,036 → 2,884 | 4,041 → 2,889 | 28.5% |

[Per-slice measurements](slices.csv) include linked load-file sizes.
Rows after the baseline show only changes. The counters and pointer
decisions are independent. Boing cannot use direct indexed indirection
because it could introduce a hardware read during a page crossing.
Its loop still benefits from X.

## Slice 1

The read-only loop and counter ownership analysis kept all 28 images
byte-identical, including procedure sizes and the classic controls.

## Slice 2

Lander's BlitXor fell from 62 to 58 bytes. The two measured calls fell
from 2,171 to 1,787 cycles and from 2,184 to 1,800 on each runtime.
The cartridge and standalone images fell to 7,751 and 8,551 bytes.
The scratch store remains before the three indirect accesses. The
column now has one write per row. The three other kernels kept
their previous times.

## Slice 3

Boing's blitter fell from 90 to 84 bytes on both runtimes. Aligned calls
fell from 42,388 to 37,396 cycles and crossing calls from 42,396 to
37,404. The cartridge image is 6,296 bytes and standalone is 7,027.
Both address additions and their scratch outputs remain. Tests with
overlapping buffers in both directions preserved sequential copy order.
Lander and the two demo inputs kept their slice 2 results.

## Slice 4

Plasma's Action! update dropped from 102 to 97 bytes and 13,340 to
11,741 cycles using X for the row and Y for display-list offsets.
The standalone image is 1,185 bytes. The pointer setup after the join
is still present. Both lists, all wave bytes and stray pointer bits
passed the VM checks. The other three kernels kept their slice 3 times.

## Slice 5

The joined store through Plasma's resident pair saved another 8 bytes
and 2,079 cycles. The standalone image is 1,177 bytes, the routine 89
bytes and the update 9,662 cycles. The row still uses X.

Bobs still has two memory counters. Using the resident pair for all 48
masked merges brought the routine to 90 bytes, the image to 4,367 bytes,
the call to 3,412 cycles (3,417 crossing) and the first eight sprites
to 29,823. Removing the pair copy saves 12 cycles per byte. Replacing
the index reload with TAY saves one more. The temporary at $E3 overlaps
BuildShiftedBobs.maskCarry, so the selector cannot prove a private
store. Keeping STA and TAY costs 5 cycles per byte over the fixed-pointer
trial's direct LDY, or 240 cycles per sprite. An independent fixture
with a private temporary selects LDY. Both blitters kept their times.

## Slice 6

Bobs now loads X for the mask and pixel tables. The sprite index still
increments in memory across the 16 rows. Y restarts at zero on each row,
supplies the scratch write at $E3 and indexes the bitmap. This saved a
further 528 cycles per sprite and 6 bytes. Drawing the first eight
sprites fell from 34,815 to 25,615 cycles overall. All four shift
variants use tables at page offset $0B. The assembly paths and demo
defaults are unchanged.

## Qualification

The final counters, stack pointer and processor flags matched the
baseline across 28 calls. Lander writes scratch values 0 through 3
and saves 4 to the column home at each exit. Boing writes back 12.
Plasma writes back 160. Bobs writes scratch values 0 through 2 and
saves 3 each row, advancing the separate sprite index by 48 per call.

The [image matrix](../6502-codegen-refresh/images.py) changed only
Boing and Lander on each runtime. All 24 other MIR6502 images and all
28 classic controls were byte-identical. The named ZP bindings also
matched in all six measured standalone and cartridge listings. The
[seven CPU kernels](../6502-codegen-refresh/reproduce.md#cpu-measurements)
retained their body sizes and both local and total cycle counts.
All 30 [compiler work measurements](../6502-multiplication-specializations/measure.py)
kept the same materialization, emission, probe, storage inventory,
callee analysis and placement trial counts, including TN and Mr. Robot.

For a selected attempt, follow the trace's final snapshot to the loop
or inspect the linked listing. Verbose peephole reports include placement
trials. Summing those reports would count the same loop multiple times.
The [self-contained regression fixtures](../../../tools/vm-runtime-tests/tests/address_generation.rs)
cover the two demo shapes without the experimental sources. The MADS
oracle passed all 228 listings. Reassembling the four focused loop
fixtures at $3000 and $41C7 also reproduced direct compilation on both
runtimes, with and without source annotations.

The release run passed 1,799 MIR6502 library tests, 260 integration
tests and 630 VM tests. The VM count includes four workspace checks
for the experimental demos. The additional stale-map regression passed
separately. All 16 opt-in MADS library and integration checks also passed.
Other opt-in benchmark and historical artifact tests were outside this run.

## Indexed masked updates

[Design](../../MIR6502_INDEXED_MASKED_UPDATES_DESIGN.md) · [Plan](../../MIR6502_INDEXED_MASKED_UPDATES_IMPLEMENTATION_PLAN.md)
· [Hand-edited listing trials](masked-updates.csv)

The [input generator](action_compositor.py) inserts the experimental
compositor in a temporary copy. At `81ddf61f` the generated input
produced a byte-identical XEX to the workspace version. The 84-byte
routine took 2,884 cycles (2,889 crossing) and the first eight-sprite
draw took 25,615. The [guarded VM fixture](../../../tools/vm-runtime-tests/tests/fixtures/masked_rows.act)
uses a smaller destination range to leave the code and tables at $3000
clear on both runtimes.

Slices 2 and 3 kept the guarded fixture and compositor byte-identical.
The 28-image matrix also matched the baseline after slice 3. Slice 4
retained the per-byte X load, memory increment and staging write. Direct
operands reduced the routine to 76 bytes and 2,308 cycles (2,313 crossing).
The eight-sprite draw took 21,007 cycles. Across four effects Atari800
reported 3,992 single-blank intervals on PAL and 2,396 doubles on NTSC.

Slice 5 kept X across rows. The 73-byte routine took 2,020 cycles
(2,025 crossing), with one final STX. The draw took 18,703 cycles.
The PAL and NTSC publication intervals remained unchanged from slice 4.

Slice 6 writes the final scratch value once after both guard branches.
At 75 bytes this beat the 73-byte loop by 139 cycles per sprite.
One sprite took 1,881 cycles (1,886 crossing) and the draw took 17,591.
Forcing the exit alternative in a diagnostic build produced 79 bytes,
1,886 cycles (1,891 crossing) and a 17,631-cycle draw. The exit form
reloads the row and repeats its comparison. Normal selection prefers
entry when both placements fit.

### Generated results

The [generated measurements](masked-generated.csv) cover the standalone
Action! compositor at $8000. Each image uses mask and pixel tables at
$810B and $820B. The pointer occupies $A0–$A1, row and column $A2–$A3,
index $E0, mask and pixel $E1–$E2 and staging byte $E3. All 44 named
local and parameter ZP bindings stayed the same.

| Compiler choice | XEX bytes | Sprite bytes | Sprite cycles | Crossing | Draw eight | PAL / NTSC active rate |
|---|---:|---:|---:|---:|---:|---:|
| Original Y column | 4,361 | 84 | 2,884 | 2,889 | 25,615 | 25 / 30 Hz |
| Direct AND/ORA | 4,353 | 76 | 2,308 | 2,313 | 21,007 | 50 / 30 Hz |
| Carry X across rows | 4,350 | 73 | 2,020 | 2,025 | 18,703 | 50 / 30 Hz |
| Write scratch on exit, diagnostic | 4,356 | 79 | 1,886 | 1,891 | 17,631 | 50 / 60 Hz |
| **Write scratch on entry** | **4,352** | **75** | **1,881** | **1,886** | **17,591** | **50 / 60 Hz** |

The generated loop saved 8,024 cycles per draw (31.3%). The shipped
assembly compositor at `81ddf61f` took 1,781 cycles per sprite (1,793
crossing) and 16,657 for the first draw. Action! now takes 934 extra
cycles for eight sprites (5.6%). The 75-byte Action! procedure is five
bytes shorter than the assembly procedure. The experimental XEX contains
both procedures, so its total size still exceeds the 4,231-byte shipped
build. Both builds produced identical shifted tables and frame bytes.

The Action! compositor had no page-crossing branches. All five Action!
draws include 16 indexed read crossings in StampBob and seven taken
branches crossing a page in DrawFrame. Those account for the difference between the
fixed-cost VM's 17,568 and py65's 17,591 cycles. CPU timings exclude
DMA, interrupts and the caller.

Atari800 used normal demo DMA and the XL AltirraOS. Across the first
four effects, the entry build published at all 3,992 active PAL and
4,792 active NTSC intervals. Neither system had a double or longer gap.
Each run sampled 5,100 blanks at the linked branch after the ready flag
load. Counts exclude startup, screen clears and the last black
publication of each effect. The results are specific to this layout and emulator.
The demo continues to use assembly by default.

### Reproduce the compositor run

From the repository root, build with the locked dependencies. The
[generator](action_compositor.py) accepts the committed demo and the
workspace variant with the compositor switch off. The
[measurement script](measure_masked.py) needs Python 3.10 or later,
py65 1.2.0 and, for `--frames`, Atari800 7.3.1 on PATH. Emulator runs
use a temporary home and configuration to isolate ROM discovery.

```sh
cargo build --locked --release --bin actionc
bench=docs/benchmarks/6502-loop-counters
work=$(mktemp -d)
python3 "$bench/action_compositor.py" "$work/bobs.act"
target/release/actionc --mode mir6502 --runtime standalone \
  --listing "$work/bobs.asm" -o "$work/bobs.xex" "$work/bobs.act"
git show 81ddf61f:samples/demoscene/unlimited-bobs.act > "$work/assembly.act"
target/release/actionc --mode mir6502 --runtime standalone \
  --listing "$work/assembly.asm" -o "$work/assembly.xex" "$work/assembly.act"
python3 "$bench/measure_masked.py" --frames --assembly "$work/assembly" "$work/bobs"
```

Use the committed assembly-default source for the assembly control.
To compare Action! versions, keep the same generated input and pass multiple
listing and XEX stems in build order to the script. It checks all 256
starting indices at five accepted and rejected addresses, the complete
bitmap and guard area, final counters, staging byte, stack and comparison
flags. It compares both shifted tables and the full first frame across
builds. To reproduce the diagnostic exit row, temporarily restrict the
[selector's](../../../src/mir6502/materialize/cfg/rotated/masked.rs)
placement loop to `[Stage::Exit]` in a separate build of `2ea0be78`.
The other four results use the unmodified compiler at the indicated
commits. All measurements use unedited compiler output.

### Regression checks

The [matrix](../6502-codegen-refresh/images.py) matched `81ddf61f`
byte-for-byte in all 28 MIR6502 cases and 26 available classic controls.
Classic cannot build the two Robot cases. Named ZP placements matched
throughout. All seven CPU kernels retained their body sizes and local
and total cycles. The 30 work records, including TN and Mr. Robot,
matched across materializations, emissions, probes, inventories, callee
analysis and placement trials. Lander, Boing and Plasma retained their
[previous timings](#final-results) on both runtimes.

Release checks passed 1,810 MIR6502 library tests, 247 integration
tests, 627 VM tests and 16 opt-in MADS tests. The
[MADS oracle](../../../tools/check-mads-listings.sh) matched all 236
listings, including both runtimes and both origins ($3000 and $41C7)
for the guarded fixture. The additional changed-winner replay regression,
15 tracked emitter tests and four workspace demo checks passed separately.
The input generator, listing reader and rebuilt embedded fixture passed
with both LF and CRLF text. Unrelated opt-in artifact and benchmark
tests were outside this run.
