# Remaining size-only optimizations in MIR6502

27 December 2026 · `91e48e4b` · Atari 6502 · Cartridge and standalone
· [Image sizes and hashes](images.csv) · [Trials](trials.csv)
· [CPU measurements](timings.csv) · [Reproduction](#reproduction)

**Prioritize removing unsigned byte comparisons against one.** This is
the only remaining size-only rewrite that consistently saves cycles at
the instruction site. It saves two bytes and one to three cycles per
test. Qualify the loop layout changes before enabling it by default.
Keep outlining and branch inversions under `-Os`. Two narrower branch
changes can save bytes at equal local timing, with little evidence so
far of an application speedup.

## Where the bytes come from

The [62-image matrix](images.csv) totals 190,267 XEX bytes at both
`-O2` and `-O3`, and 186,505 at `-Os`. Size saves **3,762 bytes in
35 images**. The other 27 are byte-identical across goals. Only the two
compatibility suites differ between balanced and speed, both at equal
size. The matrix includes repeated kernels, related applications and
both runtimes. Totals describe these builds, not a typical program.

| Size choice in pipeline order | Images | Bytes saved at this stage | Bytes added if disabled alone |
|---|---:|---:|---:|
| Test Z after a direct byte load | 10 | 176 | 154 |
| Outline repeated code and merge endings | 27 | 3,351 | 3,351 |
| Share destinations through retained jumps | 16 | 174 | 174 |
| Replace a backward jump using known carry | 15 | 61 | 61 |

The stage column sums to the measured gap. The last column comes from
separate `-Os` builds. Without the zero tests, the carry selector
shortens 83 jumps instead of 61. The 22 fallback sites recover one byte
each. Keep the two-byte zero test first.

| Selected program | Zero tests | Outlining | Jump sharing | Carry | Total per XEX |
|---|---:|---:|---:|---:|---:|
| TN, either runtime | 0 | 317 | 18 | 12 | 347 |
| TNDBG, either runtime | 0 | 695 | 15 | 12 | 722 |
| MrRobot, cartridge / standalone | 4 | 90 / 62 | 12 | 2 | 108 / 80 |
| Lander, cartridge / standalone | 2 | 281 / 3 | 3 | 0 | 286 / 8 |
| SORT.DM1, cartridge / standalone | 0 | 149 / 206 | 0 | 0 | 149 / 206 |
| Full suite, either runtime | 34 | 0 | 15 | 0 | 49 |

The three explicit size gates are in [late byte cleanup](../../../src/mir6502/late_cleanup/byte.rs),
[branch sharing](../../../src/mir6502/branch_sharing.rs) and
[outlining](../../../src/mir6502/outline.rs). Disabling all three under
`-Os` reproduced every `-O2` XEX. [Scalar leaf inlining](../../../src/mir6502/materialize/inlining.rs)
also consults the [goal policy](../../../src/mir6502/goal.rs). Size can
accept a smaller expansion with a timing penalty or inconclusive timing
after the cost walk succeeds. No inline group was accepted under any
goal here. Removing that allowance left all 62 size builds unchanged.
Keep the policy for actual tradeoffs. Short Y adjustments and indexed
byte stores are [already shared](../6502-displaced-stores/release/README.md#shared-byte-index-adjustments).
The extra [loop guard allowance](../../MIR6502_LOOP_LAYOUT_DESIGN.md#guarded-loops-under-the-speed-goal)
belongs to speed.

## First priority — test the loaded byte directly

For an unsigned byte, `A < 1` means zero and `A >= 1` means nonzero.
A direct `LDA` sets Z. Drop `CMP #1` and replace `BCC` with `BEQ` or
`BCS` with `BNE`. Keep the [existing safety checks](../../MIR6502_BYTE_LOOP_ENDINGS_AND_INDICES_DESIGN.md#compare-an-unsigned-byte-with-one),
including dead C, N and Z at both successors and preservation of the
routine's entry flags. The trial changed only the goal gate.

Under **each** of `-O2` and `-O3`, [88 sites](comparisons.csv) saved
176 bytes across ten images. The compatibility and full suites saved
34 bytes each, nongraphics 14, MrRobot four and Lander two on each
runtime. TN had no match. The [instruction checks](check.py) ran all
256 inputs at every site. Fallthrough saved two cycles. Taken branches
saved one cycle at four sites, two at 81 and three at three, including
the page penalty. Both directions preserved the expected decision.

### Whole routines can still lose

The [75 bounded paths per goal](timings.csv) reuse the
[alignment audit's inputs and limitations](../6502-loop-alignment/README.md#measurement-and-reproduction).
Under `-O2`, 24 improved, 45 tied and six slowed down. Under `-O3`,
25 improved, 45 tied and five slowed down. Positive numbers below are
cycles saved against the same goal and origin.

| Workload at `$2000` | `-O2` | `-O3` |
|---|---:|---:|
| Full cartridge, COUNTDOWN_FOR | 444,048 | 444,048 |
| Full standalone, each flame kernel, 100 iterations | 6,400 | 6,400 |
| Compatibility cartridge, SIEVE1028 | 438,750 | 147,150 |
| Compatibility standalone, SIEVE1899 | 393,090 | 212,950 |
| Full cartridge, SIEVE1028 | −438,090 | −438,090 |
| Full standalone, SIEVE1899 | −180,140 | 150,020 |
| Nongraphics standalone, BSORT | −128,270 | −128,270 |

Earlier deletions move the loop when the compiler [prices rotation](../../../src/mir6502/loop_layout/cost.rs).
The two compatibility images gain rotations at `-O2`. Full cartridge
and nongraphics standalone lose one at both goals. Full standalone loses
one only at `-O2`. The [trial table](trials.csv) identifies each change
by routine ID and header block ID.

[Recompiling at three adjusted origins](origins.csv) restored the affected
procedure entries and all three missing rotations. In full cartridge
`-O3`, SIEVE1028 moved from `$2F8F` to `$2F6F` and went from 7,004,516
to 7,442,606 cycles. Moving the trial origin to `$2020` put SIEVE1028
back at `$2F8F` and recovered 7,004,516 cycles. Full standalone SIEVE1899
also recovered its original time. BSORT at its old entry ran 508 cycles
faster. These origin changes isolate the layout effect. They are not a
proposed compiler setting.

The [common pipeline rule](../../MIR6502_OPTIMIZATION_GOALS_DESIGN.md#common-optimizations)
applies to the comparison. Keep the three losses as release checks and
investigate retaining profitable rotations at the new addresses. The
[procedure ordering study](../6502-loop-alignment/README.md) measured
layouts after rotation, so it does not establish that reordering alone
will restore these decisions.

## Two smaller opportunities in branch selection

The [linked branches](branches.csv) distinguish the original skip from
the final branch at its actual PC. An extra cycle is charged when a taken
branch's target page differs from the page of PC + 2. Positive deltas in
this table and [other page changes](pages.csv) mean extra cycles.

* **Known carry.** The [guard](../../../src/mir6502/branch_sharing/carry.rs)
  establishes carry on fallthrough and the update preserves it. A taken
  `BCC` or `BCS` saves one byte over `JMP`. Both cost three cycles on the
  same page. Four of the 61 size branches cost four cycles. On top of
  the compare trial, keeping only same-page replacements saved **55 bytes
  in 13 images per goal**, including 11 per TN and TNDBG. Check the
  final displacement again after grouping and rotation.
* **Second jump of a two-jump terminator.** Reuse an existing jump to
  the same destination while preserving branch polarity. The untaken
  path is unchanged. The taken path still executes one jump. Six of
  eight size sites tied and two paid an extra cycle. Independently
  enabling just this form on top of the compare trial removed ten jumps
  in six images per goal. Nine tied and one cost a cycle in TN cartridge.
  At `$4BD9`, the target moved from `$4BDE` to `$4C08`. The nine ties
  represent 27 possible bytes before regrouping. Require the final
  taken penalty to be no higher than the original skip's penalty.
* **Single jump or first jump.** These [forms](../../MIR6502_BRANCH_DESTINATION_SHARING_DESIGN.md#scope-and-machine-semantics)
  invert the condition. A formerly untaken path now takes a branch
  before the jump. All 50 single-jump sites paid one or two extra cycles
  on that path. No first-arm deletion was selected. Keep both forms
  under `-Os` without frequency evidence.

These are independent trials. Their byte counts cannot be added. In
each goal, the carry trial introduced 18 and removed 19 page crossings
on other listed branches. Second-jump sharing introduced ten and
removed seven. Neither changed any of the 75 measured path times
relative to compare alone. Those paths do not exercise every site.
The extra finalization and layout risk make these lower priorities.

## Keep outlining under the size goal

[Outlining](../../MIR6502_GENERALIZED_OUTLINING_DESIGN.md#three-ways-to-share-code)
accounts for 89% of the size advantage. All current forms add control
transfers on redirected executions. The [296 selected groups](outlines.csv)
have the following local estimates.

| Form | Groups | Estimated bytes saved | Extra transfer cycles per redirected execution |
|---|---:|---:|---:|
| Scale-two address or pointer copy | 20 | 1,042 | 12 |
| Returning leaf | 197 | 1,840 | 12 |
| Final direct call | 20 | 176 | 3 |
| Common return or jump ending | 59 | 322 | 3 |

The local estimates sum to 3,380 bytes. The grouped linked result is
3,351 bytes. Individual estimates do not account for all downstream
encoding and layout changes.

## Reproduction

Use a fresh archive with MADS on PATH and Python assertions enabled.
[Build](compile_images.py) checks stock `-Os` and `-O3` hashes against the
previous releases. The [probe](probe.py) edits only the disposable
archive. With its switches off, all 186 XEXs matched the stock compiler.
[Report](report.py) reconciles stage sizes with the independent builds.
[Link checks](link_checks.py) reassemble every changed promotion trial
from LF and CRLF listings and check transfer costs. [Timing](timing.py)
uses py65 NMOS cycles and caches identical inputs. The measured kernels
exclude video DMA and use the same modeled services as the earlier audit.
[Origin checks](origins.py) compile both variants at each adjusted origin.

```sh
set -eu
A="$PWD/docs/benchmarks/6502-size-only"
W=$(mktemp -d)
export PYTHONDONTWRITEBYTECODE=1 CARGO_INCREMENTAL=0
unset CARGO_TARGET_DIR
mkdir "$W/tree"
git archive 91e48e4b | tar -xf - -C "$W/tree"
python3 -m venv "$W/py"
P="$W/py/bin/python"
"$P" -m pip install py65==1.2.0
cd "$W/tree"
cargo build --locked --release --bin actionc
cp target/release/actionc "$W/stock-bin"
"$P" "$A/compile_images.py" "$W" stock
"$P" "$A/probe.py" "$W"
cargo build --locked --release --bin actionc
cp target/release/actionc "$W/probe-bin"
"$P" "$A/compile_images.py" "$W" base plain strict-inline no-compare no-outline no-share no-carry compare same-page second
for script in report check link_checks origins
do
    "$P" "$A/$script.py" "$W"
done
"$P" "$A/timing.py" "$W" stock compare same-page second
for table in images trials comparisons outlines branches pages timings origins
do
    diff -u "$A/$table.csv" "$W/$table.csv"
done
```
