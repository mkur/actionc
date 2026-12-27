# Direct word-result stores in the compiler

25 December 2026 · [Plan](../../archive/implementation-plans/mir6502/MIR6502_DIRECT_WORD_RESULTS_IMPLEMENTATION_PLAN.md)
· [Original audit](README.md) · [Linked images](linked.csv)
· [VM at normal origins](linked-vm.csv) · [VM at `$3080`](linked-alt.csv)
· [py65](linked-demos.csv)

**18 of 30 images shrank.** The other 12 stayed byte-identical.
KALSCOPE saved about 4% in the drawing pass. Two flight benchmarks
lost less than 1% at specific origins because hot branches crossed
page boundaries.

## Linked images

Across both runtimes the rule removes 86 of the 88 copies proposed
in the audit.
These comprise 30 additions, 28 subtractions, 18 XORs, eight ANDs and
two doublings. OR uses the same proof. The one OR in the sample set
has a later reader. The pointer restriction keeps `Burst` in MUSIC
unchanged in both runtimes. No live or fixed-destination site was taken.

| Program | Arithmetic slice, bytes saved | Final compiler, bytes saved |
|---|---:|---:|
| Lander | 106 | 126 |
| KALSCOPE | 16 | 80 |
| Boing | 40 | 40 |
| Mr. Robot, practice | 32 | 40 |
| MUSIC | 24 | 24 |
| PMG.DM1 and PMG.DM2, each | 12 | 20 |
| CIRCLE.DM2 | 10 | 10 |
| Plasma, cartridge | 8 | 8 |
| Unlimited Bobs, standalone | 8 | 8 |

Each saving applies to both runtimes unless specified. The compiler
saved 736 bytes across 18 images. The remaining 12 matched their
[pre-change hashes](../6502-register-value-reuse/fused-compare-repair.csv),
including both TN images. Disabling the rule reproduced all 30 hashes.
The [original listing experiment](sizes.csv) predicted 24 more bytes
in aggregate. The two retained pointer copies account for 16. Two
additional zero-page loads in `PMMove` cost four bytes per PMG image.
`PLAY.MoveEnemy` shed four spill bytes per Mr. Robot image.

## Runtime effects

The table includes taken-branch page costs omitted by the pinned VM.
The [method](reproduce.md) uses each executed branch's actual address,
displacement and taken count. The first frame includes setup. Flight
covers the following 119 updates.

| Workload | Origin | Runtime | Control cycles | Final cycles | Change |
|---|---|---|---:|---:|---:|
| KALSCOPE draw | $5000 | Cartridge | 1,467,663 | 1,408,859 | −4.01% |
| KALSCOPE draw | $5000 | Standalone | 1,470,164 | 1,410,140 | −4.08% |
| Lander first frame | $3000 | Cartridge | 3,312,481 | 3,262,386 | −1.51% |
| Lander flight | $3000 | Cartridge | 859,629 | 866,356 | +0.78% |
| Lander flight | $3080 | Cartridge | 859,560 | 854,793 | −0.55% |
| Lander flight | $3000 | Standalone | 860,125 | 855,294 | −0.56% |
| Boing flight | $3000 | Cartridge | 2,031,866 | 1,957,694 | −3.65% |
| Boing flight | $3000 | Standalone | 1,958,288 | 1,958,288 | 0% |
| Boing flight | $3080 | Standalone | 1,958,404 | 1,968,162 | +0.50% |
| Mr. Robot, four enemies | $3000 | Standalone | 664,456 | 662,219 | −0.34% |
| Mr. Robot, empty room | $3000 | Standalone | 295,281 | 294,552 | −0.25% |

KALSCOPE executed 5,002 forwarded XORs, saving 60,024 instruction
cycles. The cartridge image added 1,220 branch page crossings.
Mr. Robot executed 136 forwarded stores in `DrawRow` with four enemies.
The empty room only gained from placement. The [PAL replay](../../../tools/mr-robot/pal.py)
completed all 22 rooms in 38,481 frames on both builds with zero misses,
the same score and reserves in each room, and a peak VCOUNT of 110.
The full standalone image shrank from 17,587 to 17,547 bytes.

Two flight workloads slowed down. Both still saved cycles over the
complete 120 frames.

* At `$3000` Lander cartridge saved 4,664 raw flight cycles but added
  11,391 branch page crossings. Moving `BlitXor` eight bytes earlier
  put two taken branches across a page 8,568 and 2,618 times.
  The aligned blit rose from 1,787 to 1,834 cycles in py65. At `$3080`
  the same optimization saved 4,767 flight cycles overall.
* At `$3080` Boing standalone executed the same number of raw flight
  cycles. In `MoveBlock` the loop from `$4A06` to `$49FF` crossed a
  page 9,520 times. Two further branches in `MoveBlock` and `MultB`
  each added 119 crossings. At `$3000` standalone was unchanged and
  the cartridge blitter benefited from placement.

The [py65 checks](linked-demos.csv) also confirm 96 cycles saved per
eight-bob frame and 12 in the Action! Plasma updater. The default
assembly updater stayed at 6,756 cycles. Placement remains a separate
optimization opportunity. The compiler does not use a program name,
origin exception or speculative padding to make these choices.

## Selection

Optimized MIR6502 uses the same rule for cartridge and standalone.
Setting `Mir6502Config::enable_direct_word_results` to false restores the
previous rules. Disabling peepholes also disables the new rule.

The [matcher](../../../src/mir6502/materialize/peepholes/word_results.rs)
keeps the original low operation, moves the low destination store up,
and retains the original high load, operation and destination store.
Both high operands must be independent of the two changed low writes.
The high byte of the old destination and the old high temporary remain
valid inputs. Private bytes can be in spills, ZP or one of each. The
[driver](../../../src/mir6502/rewrite/posthome.rs) checks the lifetime
of each overwritten temporary through successors and loop backedges.
The rule rejects fixed or volatile high reads and destinations, globals
without proven bounds, global descriptors and unresolved placements.

Three interactions affected the final choice.

* Operand placement needs to see both temporary stores to eliminate
  a staged bitwise operand. Forwarding first left KALSCOPE with just
  16 bytes saved. The rule now runs after operand placement in the
  [same fixed point](../../../src/mir6502/materialize/peepholes.rs).
  Both copies disappear and the saving reaches 80 bytes.
* Repeated shifts retain their [widened shift selection](../../../src/mir6502/materialize/memory_shifts/widened.rs).
  Forwarding the last doubling in isolation displaced the shorter
  register sequence in five Mr. Robot expressions.
* An immediate copy to the indirect pointer pair remains part of
  address setup. In the [stride-20 fixture](../../../surveys/tn/reproducers/escaping-record-address.act)
  the multiply path dropped from 112 to 100 bytes of code and homes
  against 107 for the expanded stride. Keeping the multiply then
  retained the full standalone helper, growing the measured program
  from 605 to 727 bytes. Leaving this choice to indexed address
  selection yields 593 bytes. The [existing test](../../../src/mir6502/materialize/address_values.rs#L913)
  still checks both runtime choices.

No new cost trial, placement search or emission was added. Existing
selectors can change winners. For [two constant products](../../../src/mir6502/byte_products.rs#L860)
the inline version now wins at 79 linked bytes against 87. With the
switch off, the selector still declines the larger alternative.

## Verification

The MIR6502 and code-generation library filters passed 2,793 tests.
The MIR6502 and MADS integration targets passed 224, plus 15 explicit
assembly and relocation checks. VM qualification passed 664 active
tests across the library and 147 integration targets, plus the TN
panel and copy-cycle check.

The [driver tests](../../../src/mir6502/materialize/direct_word_result_tests.rs)
exercise both high operands, aliases, live bytes, flags, record bounds
and competing selectors. The [VM test](../../../tools/vm-runtime-tests/tests/modern_arithmetic.rs)
checks the final instructions, arithmetic boundaries, branch outcomes
and neighboring bytes on both runtimes.

The 30 standard builds and four extra builds at `$3080` per variant gave
identical binaries and listings on a second run. MADS reassembled all
18 changed programs byte-for-byte from fresh listings at their normal
origin and 512 bytes higher with both LF and CRLF line endings.

Changing only `ACTIONC_ORIGIN` worked for 16 of those 18 images. In both
MUSIC builds the existing listing writer decodes [DL15 display-list
data](../../../samples/toolkit/modern/MUSIC.DEM#L39) as instructions,
including branches to numeric addresses. Those branches are out of
range after moving the listing. The same issue reproduced on both
control images. Regenerate the listing at the desired origin.

## Reproduce the comparison

Use the [audit prerequisites](reproduce.md) and the same working tree
for the compiler, libraries and samples. These measurements include the
pending compiler and runtime-contract changes already present during
the audit. The control SHA-256 check detects a different starting point.

Place three release `actionc` binaries in an empty work directory.
Use the final compiler for `all-bin` and an otherwise identical build
with `enable_direct_word_results` false in `Mir6502Config::optimized()`
for `control-bin`. For `arithmetic-bin`, use the arithmetic slice
`b3097ed6` with that switch set to true. The arithmetic column measures
the first implementation, including its earlier pass order.

Run from the repository root with `work` set to the absolute path of
the directory. Use Python with py65 installed.

```sh
audit=docs/benchmarks/6502-word-results
cargo build --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --lib --target-dir "$work/vm"
python3 "$audit/linked.py" "$work"
python3 "$audit/replay.py" "$work"
python3 "$audit/replay.py" "$work" --alternate-origin
python3 "$audit/demos.py" "$work"
cmp "$work/linked.csv" "$audit/linked.csv"
cmp "$work/vm.csv" "$audit/linked-vm.csv"
cmp "$work/alt/vm.csv" "$audit/linked-alt.csv"
cmp "$work/demos.csv" "$audit/linked-demos.csv"
```

[linked.py](linked.py) invokes the compiler for all images, without
editing any instructions. [replay.py](replay.py) and [demos.py](demos.py)
use the same execution checks as the audit. The `visits` and
`removed_cycles` columns count visits and predicted instruction savings
from the original audit. Measure the actual change using the raw cycle
and page columns.
