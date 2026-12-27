# MIR6502 multiplication experiments

[Design](../../MIR6502_MULTIPLICATION_SPECIALIZATION_DESIGN.md) ·
[Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_MULTIPLICATION_SPECIALIZATION_IMPLEMENTATION_PLAN.md)

## Release qualification

The optimized backend enables the 32-byte MultB, recognition of the second
byte load and a single optional shift/add comparison. **Eight of 28
images shrank and 20 remained byte-identical.** The final 28 outputs match
the combined helper and operand build exactly. The additional constant
family wins on a separate rectangle program on both runtimes.

The [image inventory](images.csv) records XEX bytes, static multiplication
JSRs and final SHA-256 digests. MultB denotes the compiler-generated
routine. MultB-syslib counts the private calls inside the standalone word
multiplier separately. The [input list](../6502-byte-products/images.csv)
supplies clean sources and origins, with the same practice input also
built for cart.

| Release build | Suite cart bytes | Suite standalone bytes | MONTECARLO standalone cycles |
|---|---:|---:|---:|
| Original compiler at `683bdfcf` | 5,085 | 5,884 | 8,587,153 |
| Shorter helper at `2e0079b5` | 5,081 | 5,873 | 8,587,153 |
| Operand changes with original body | 5,049 | 5,841 | 7,337,517 |
| Both changes at `b7e69e76` | 5,038 | 5,830 | 5,108,882 |
| Final optimized defaults | 5,038 | 5,830 | 5,108,882 |

The controls reproduced the [audited sizes and hashes](../6502-codegen-refresh/changes.csv).
In the cartridge suite, five calls switched to generated MultB and two
kept the ROM MultI. MONTECARLO saved 43 bytes, LIPSUM saved 20 and the
two support routines saved eight each. Linking MultB cost 32, leaving 47
bytes saved. Standalone saved 43 bytes in MONTECARLO and 11 in MultB.
Both Lander builds, both practice builds, standalone Music and standalone
TN each saved 11 bytes. Cartridge TN retained its three ROM calls.

In a separate checkout with the pending compiler and sample edits, the
[workspace baseline](../6502-codegen-refresh/workspace.csv) matched all
28 initial builds. [Eight shrank](workspace.csv) and 20 stayed byte-identical there too.
Only the cartridge suite's saving differed, at 27 bytes. The local
LIPSUM already omitted the second word multiply in WriteGraphics8.

### Target execution

The [linked check](../6502-codegen-refresh/check_helper.py) ran all 65,536
pairs on both runtimes. From helper entry through RTS the mean dropped
from 290 to 171 cycles at the practice addresses and from 301 to 182
with a page-crossing branch. All pairs ran faster. Stack, result, Y,
scratch and guards matched. V differed on 19,299 pairs. Callers must
honor the flag clobber. The in-compiler interpreter checked both carry
states for every general product and every two-bit factor.

| Caller and input | Original cycles | Final cycles |
|---|---:|---:|
| LIPSUM cart, row 0 / 23 | 164,563 / 164,897 | 118,683 / 119,017 |
| LIPSUM standalone, row 0 / 23 | 150,686 / 151,020 | 118,046 / 118,380 |
| Lander DrawDigit, either runtime | 12,769 | 11,345 |
| Lander DrawLives, cart / standalone | 7,220 / 7,222 | 6,953 / 6,955 |
| TN SwapWin, standalone | 963 | 874 |
| TN Copy, three / twenty files, standalone | 38,934 / 249,902 | 37,684 / 245,966 |
| Practice, zero / four enemies, standalone | 455,745 / 924,144 | 420,857 / 885,064 |

Use the [audit timing boundaries and reference checks](../6502-codegen-refresh/reproduce.md#cpu-measurements).
MONTECARLO consumed 20,000 simulated POKEY values with 7,793 hits and
an estimate of 31,172. TN timings use the non-debug panels at $3000.
Practice sums game logic and painting over 64 ticks. A separate Atari800
PAL replay completed all 22 rooms in 38,481 frames with zero missed
deadlines. The original room pack stays local.

The release checks covered 1,786 MIR6502 library tests, 207 integration
tests, 16 opt-in MADS checks and 620 tests in the VM crate. The exhaustive
signed Q4 square and product audit also passed. The two
[arithmetic regressions](../../../tools/vm-runtime-tests/tests/modern_arithmetic.rs)
exercise the widened inputs and shared constant helper on both providers.

The optimized compiler produced the exact 299-byte rectangle XEX from
the experiment below, including all eight calls to one MultBShift3.
All 256 input vectors passed for each runtime. MADS rebuilt the emitted
LF and CRLF listings at $3000 and $41C7. Each result matched a fresh
compile at that origin. The production practice images retain MultB.

### Compiler work

[Trace totals](work.csv) use the bounded journal with full work counters.
Every measured counter stayed unchanged for the 28 original cases from
baseline through final. TN started no product trial. Each practice build
resumed widening once. Each rectangle build added one constant replay to
the combined compiler, taking materializations from two to three, emission
invocations from four to six and inner probes from eight to twelve. No
additional parameter-home trial ran. Diagnostic replay has a separate
counter and never competes with the selected image.

[Warmed release builds](timings.csv) ran serially on macOS arm64 with
one warmup per binary and four measured rounds in alternating order.
The table shows medians in milliseconds per invocation, including
process startup and writing the XEX. Each run reproduced its expected
SHA-256. CPU is user plus system time for the compiler process.

| Input | Original CPU / wall | Combined CPU / wall | Final CPU / wall |
|---|---:|---:|---:|
| bench-standalone | 1,788.4 / 1,794.1 | 1,775.6 / 1,807.7 | 1,775.7 / 1,784.6 |
| rectangle-cart | 33.4 / 34.9 | 33.6 / 35.2 | 42.2 / 43.7 |
| rectangle-standalone | 34.7 / 36.2 | 34.6 / 36.2 | 44.2 / 45.6 |
| robot-standalone | 4,707.5 / 4,766.3 | 4,678.2 / 4,710.5 | 4,672.5 / 4,699.9 |
| tn-cart | 2,682.0 / 2,702.8 | 2,688.6 / 2,696.8 | 2,679.4 / 2,688.0 |

The extra replay cost 8.6–9.6 ms of compiler CPU on the rectangle
workload. The larger cases showed small differences without a change
in compiler work counts. This short run cannot establish a compiler
speedup.

### Reproduce production checks

Use the [audit instructions](../6502-codegen-refresh/reproduce.md) for
the release build, VM, MADS and py65 prerequisites. Run from the final
source root. Point `base` and `combined` at clean checkouts of `683bdfcf`
and `b7e69e76` with release builds of both binaries. Build the baseline
images from its own source root. Use the same input tree for compiler
timings. Run the timing step on an idle host with Python's Unix
`resource` module available.

```sh
set -eu
out="$(mktemp -d)"
report="$PWD/docs/benchmarks/6502-multiplication-specializations"
audit="$PWD/docs/benchmarks/6502-codegen-refresh"
cargo build --locked --release --bin actionc --bin actionc-emit
(cd "$base" && python3 -B "$audit/images.py" "$out/base")
python3 -B "$audit/images.py" "$out/final"
python3 -B "$audit/check_helper.py" "$out/base/mir6502" "$out/final/mir6502"
python3 -B "$report/linked.py" target/release/actionc
python3 -B "$report/measure.py" work "$out/traces" target/release/actionc-emit > "$out/work.csv"
python3 -B "$report/measure.py" time "$out/times" "$base/target/release/actionc" \
    "$combined/target/release/actionc" target/release/actionc > "$out/time.csv"
```

Repeat the work command with each earlier `actionc-emit` and a fresh
directory to compare counts. The [linked test](linked.py) groups all
28 factors by trailing shift on each provider. It alternates operand order
and runs every byte with both initial carry states. All 22 factors with
`q ≤ 3` used the shared body in these groups. The six remaining factors
kept the shorter general MultB.

## Two-set-bit constant trial

Use the combined compiler at `b7e69e76` as the control. Replace the
32-byte generated MultB in a disposable listing with a 30-byte body
shared by ×24 and ×40. The two-byte LDX immediates change to 1 and 2.
The experiment keeps all eight JSRs and the existing branch distances
inside the callers. MADS rebuilds the relocated image. Instruction
comments in trial listings still describe the input.

| Workload | Control bytes | Trial bytes | Control cycles | Trial cycles |
|---|---:|---:|---:|---:|
| Practice cartridge | 12,591 | 12,589 | — | — |
| Practice standalone, zero enemies | 12,937 | 12,935 | 420,857 | 383,225 |
| Practice standalone, four enemies | 12,937 | 12,935 | 885,064 | 842,824 |
| Rectangle corners, either runtime | 301 | 299 | 1,678 | 877.8125 |

Practice uses the [64-tick driver](../6502-codegen-refresh/practice.py),
including its state, stack, screen and peak checks. The [rectangle](rectangle.act)
computes four tile offsets in both row and column order. Measure mean CPU
cycles from Main through RTS across 256 coordinate vectors. Each of the
four coordinates visits every byte. Check all eight word results, stack
and guards. The [isolated results](factors.csv) cover 28 factors, both
carry states and two layouts, one with the loop branch crossing a page.

### Scratch observation

The short body changes the final values of `$82–$84` and `$86–$87`.
A reservation says nothing about a subsequent read through an address.
The following are the first indirect accesses after the multiplies in
the standalone practice listing. None of the paths has already overwritten
all five bytes.

| Caller | JSR addresses | Following access through `($AC),Y` |
|---|---|---|
| ROOM.Change | $3667 | Store at $368E |
| PLAY.MoveEnemy | $3EF2, $4017, $4069 | Loads at $3F23, $4048, $408E |
| PLAY.TakeItem | $4610 | Load at $4639 |
| MACHINE.PrepareSparks | $4E9C | Load at $4EBA |
| MACHINE.Setup | $570F, $575A | Stores at $573B and $5789 |

The five loads through the room and spark pointers lack proven numeric
bounds at the use. An indirect store cannot establish a definite scratch
overwrite. **Keep the general helper for practice.** Its trial gives
an estimate of the potential gain. Lander also fails the common-factor
test. The rectangle has only direct scalar accesses to inputs and outputs
in page six and temporaries at $E0 and $E1. Main returns without further
calls. The helper initializes all its scratch inputs. The
[production check](../../../src/mir6502/byte_products/factors.rs) requires
the entire image to exclude other observers of these bytes. Opaque code,
unresolved accesses and other calls block the group. This deliberately
misses some programs where an intervening overwrite would be sufficient.

### Reproduce the listing trial

Use the [audit build instructions](../6502-codegen-refresh/reproduce.md)
with the combined compiler at `b7e69e76` and its clean inputs. Copy this
report directory into the temporary checkout first. Its original listing
substitution expects a generic MultB in the rectangle program. Build the VM release
test dependencies before invoking the practice driver. Run from the
source root with MADS on PATH and py65 installed.

```sh
set -eu
out="$(mktemp -d)"
report=docs/benchmarks/6502-multiplication-specializations
audit=docs/benchmarks/6502-codegen-refresh
cargo build --release --locked --bin actionc
python3 -B "$audit/images.py" "$out/images"
mkdir "$out/rect"
for rt in cart standalone; do
    dest="$out/rect/rectangle-$rt"
    target/release/actionc --mode mir6502 --runtime "$rt" --origin 0x3000 \
        --listing "$dest.asm" -o "$dest.xex" "$report/rectangle.act"
done
python3 -B "$report/probe.py" > "$out/factors.csv"
cmp "$report/factors.csv" "$out/factors.csv"
python3 -B "$report/probe.py" "$out/rect" "$out/corners" rectangle
python3 -B "$report/probe.py" "$out/images/mir6502" "$out/practice" robot
python3 -B "$audit/practice.py" "$out" images/mir6502 practice/shared
```
