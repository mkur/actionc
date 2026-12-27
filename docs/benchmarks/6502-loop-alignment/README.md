# Page-aware loop alignment on the Atari 6502

27 December 2026 · [62 release images](images.csv) · [Crossing sites](crossings.csv)
· [Execution counts](profiles.csv) · [Linked trials](linked.csv)
· [Reproduction](#measurement-and-reproduction)

**Start with adjacent procedure swaps. Keep the automatic padding budget
at zero bytes, including under `-O3`.** In the full standalone suite,
moving BSORT before SIEVE1899 saved 212,950 cycles in SIEVE1899 and left
BSORT's time unchanged. Two padding bytes saved only 150,020 cycles and
introduced four page crossings in other routines.

This is a layout experiment against `4083b609`. The compiler and source
programs are unchanged. All counts below use `-O3` on the existing
[matrix](../6502-address-across-calls/collect.py) and
[focused cases](../6502-address-across-calls/focused.py). A procedure
linked into different suites can have a different answer in each image.

## What actually costs time

On a taken relative branch, compare the page of **PC + 2** with the
target page. A mismatch costs one cycle each time the branch is taken.
The [inventory](audit.py) found 335 crossings among 5,143 relative
branches. Of 1,045 backward branches, 77 crossed a page in 29 images.

* **44 of 312 backward loop branches crossed a page**, across 20 of the
  62 images. Of those 44, 38 branch to a dominating loop header and six
  branch from the test back to its body. The latter include the
  [rotated sieves](../../MIR6502_LOOP_LAYOUT_DESIGN.md).
* The other 33 backward crossings were in runtime code (9), routines
  containing source assembly (10), local instruction sequences (12) or
  other MIR edges (2). Moving a backward branch is not by itself evidence
  of a loop optimization.
* [75 bounded executions](measure.py) in 16 images exercised 23 of the
  44 sites, including one branch never taken. The remaining 21 have
  unknown frequency. Of the 75 executions, 19 paid a backward page cost.
  Eight paid at least 1,000 cycles each and accounted for 604,946 of
  605,941 backward penalty cycles. Forward branches cost a further
  515,864 cycles. These sums describe this mix of test inputs, which
  repeats kernels and includes fixed iteration counts for timed effects.
  They cannot predict a typical application's speedup.

## Why moving the neighboring routine wins

In the [regressed full suite](../6502-displaced-stores/release/README.md#loop-guards-under-the-speed-goal)
the marking loop branches from `$311D` to `$30FE`. Inserting two unreachable
NOP bytes after the entry jump moves the body to `$3100`. The guard at
`$30C4` still has to skip to the next page. The insertion also moves the
entire suffix of the image. It introduces penalties on branches originally
at `$32FD`, `$36FC`, `$3CE2` and `$3CE8` in Ludolphian, Floating Real and
the multiplication helper.

Swapping the adjacent 174-byte SIEVE1899 and 69-byte BSORT moves the
marking body to `$3143` and the guard to `$3109`. It keeps all later
addresses fixed. The 150,020 marking trips and 62,930 skips both save
one cycle. The same swap in the standalone compatibility suite saves
only the marking trips.

| Independent linked trial | Bytes added | Cycles saved in the named procedures |
|---|---:|---|
| Full standalone, pad SIEVE1899 | 2 | SIEVE1899 150,020 |
| Full standalone, exchange SIEVE1899 and BSORT | 0 | SIEVE1899 212,950 · BSORT 0 |
| Compatibility standalone, exchange the same pair | 0 | SIEVE1899 150,020 · BSORT 0 |
| Full cartridge, pad BSORT | 8 | BSORT 64,516 · GUESSING **−188,919** |
| Compatibility standalone, pad SIEVE1899 | 27 | SIEVE1899 150,020 · GUESSING **−188,919** |
| Compatibility cartridge, exchange the two sieves | 0 | SIEVE1028 147,150 · SIEVE1899 **−212,950** |
| Nongraphics cartridge, exchange both countdowns | 0 | COUNTDOWN_FOR 199,602 · COUNTDOWN_WHILE 0 |

These are [executed procedure deltas](linked.csv), including the costs
of taken forward branches. The eight-byte BSORT trial loses 124,403
cycles over one invocation of each measured procedure. Even a size tie
can lose time, as the cartridge sieve exchange shows. Counting fewer
crossings does not establish a saving if other branches get worse.

## How much space to spend

The [budget screen](budget.csv) tested one insertion at a time, before
a procedure following RTS or JMP, or after an unconditional jump immediately
before a backward target. All later bytes move together. Each row counts
distinct original loop sites a trial could fix, including incidental
improvements later in the image. Sites in a row can require incompatible
layouts. The last column also rejects **any** new page crossing anywhere
in the image, including forward branches and helpers.

| Alternative | Loop sites reachable | Reachable without new crossings |
|---|---:|---:|
| Adjacent swap, 0 bytes | 42 | 21 |
| Up to 1 byte | 1 | 1 |
| Up to 2 bytes | 2 | 1 |
| Up to 4 bytes | 3 | 1 |
| Up to 8 bytes | 10 | 1 |
| Up to 16 bytes | 14 | 1 |
| Up to 32 bytes | 22 | 5 |

Through 16 bytes the one qualifying padding site is in LIPSUM. An
adjacent swap also covers it. Reconsider padding only if a measured
workload still suffers after reordering and the compiler can account
for the rest of the shifted image. Keep `-Os` free of alignment growth.

## Testing a rule without profile input

The [group experiment](group.py) considered neighboring, contiguous
procedures with no fallthrough at their boundaries. It excluded runtime
procedures and routines marked as containing source assembly. It checked
relative reach, retained fixed local displacements and rejected every
new page crossing. Of 229 individual swaps that removed a crossing, 91
passed that last test and assembled to the independently predicted bytes.

Require at least one backward loop improvement. Prefer more such sites,
then more total crossings removed, then earlier addresses. Take disjoint
pairs in that order. Recheck the combined image. This selected **18 swaps
in 13 images**, removing **21 of 44** loop crossings and 31 crossings in
total at unchanged size. [Grouped image hashes](groups.csv) identify
the selected pairs by their original boundary addresses.

The [19 measured paths affected by the groups](grouped-cycles.csv)
matched their projected branch counts and cycle totals. Fourteen were
faster and five tied. Outside the sieves, the full standalone suite
saved 25,500 cycles per 100 iterations of each flame kernel and 17,400
per 100 iterations of QR_1D. Lander saved 47 cycles per BlitXor. Bobs
saved 53 across two setup calls. TN saved two per formatted directory
row and 23 per screen swap on each runtime. TN alone is a weak reason
to pursue this work.

**Recommendation.** Investigate one bounded MIR6502 ordering decision
after loop rotation. Freeze entry and address-sensitive code. Require
replay of the final layout, bindings, relocations and placement proofs.
Only admit a common optimization after proving that affected code and
data references, addressing modes and page costs remain safe. The
experiment checks XEX bytes and selected execution paths. It cannot
prove that a program never observes a code address or that every
unmeasured path is safe to move. A production decision must also
preserve the compiler's maps, listings, debugging and ABI contracts.

## Measurement and reproduction

[Build](build.py) checks stock XEXs against the existing
[MIR inventory hook](../6502-branch-destinations/probe.rs) in an isolated
archive. The screen combines relative fixups with disassembled branches,
including local skips. It checks signed reach from PC + 2. Loop identity
uses the original MIR edges, reachability and dominance. Empty counts in
the site table indicate missing coverage. The detailed `trials.csv` in
the work directory includes original PCs and the delta summed only over
sampled branch visits. Its rows are independent, with positive values
denoting cycles saved.

[Execution](measure.py) uses py65 NMOS timing. The sieves count the
JSR and supply the expected fill without timing SetBlock. The result
arrays and prime counts are checked. InitGr8 excludes display calls
and supplies the multiplication result. The clock-driven kernels run
100 iterations with no display setup or interrupts and a fixed random
byte. Plasma starts after parameter capture. TN uses an 18-byte row
and a prepared 24-row screen swap. These are CPU measurements without
ANTIC contention, disk latency or user input.

[Linked trials](verify.py) reconstruct the payload and RUNAD from the
original fixups. MADS independently assembles the changed listings.
The ten selected individual trials and the grouped images match with
LF and CRLF at the original and `+$0200` origins. The latter checks
relocation at the same page offset. Executions use the original origins.
The screen does not sweep every possible program origin or re-run earlier
compiler choices after changing the order.

From the repository root with MADS on PATH, use a fresh temporary directory.
Keep Python assertions enabled.

```sh
set -eu
A="$PWD/docs/benchmarks/6502-loop-alignment"
W=$(mktemp -d)
export PYTHONDONTWRITEBYTECODE=1 CARGO_INCREMENTAL=0
unset CARGO_TARGET_DIR
mkdir "$W/tree"
git archive 4083b609 | tar -xf - -C "$W/tree"
python3 -m venv "$W/py"
"$W/py/bin/python" -m pip install py65==1.2.0
cd "$W/tree"
cargo build --locked --release --bin actionc
for script in build measure audit verify group
do
    "$W/py/bin/python" "$A/$script.py" "$W"
done
for file in images crossings profiles budget groups grouped-cycles linked
do
    diff -u "$A/$file.csv" "$W/$file.csv"
done
```
