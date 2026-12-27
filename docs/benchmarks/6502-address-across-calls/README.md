# MIR6502 audit of destination addresses across calls

> **Historical evidence.** See the [follow-up results](../6502-pointer-retention-zp-read/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

26 December 2026 · Compiler `0338ccab` · Atari 6502 · Cartridge and standalone
· [Linked images](images.csv) · [Pointer facts](facts.csv) · [VM measurements](timings.csv)
· [Reproduction](REPRODUCE.md)

**Keep the existing call proof. Investigate one narrow change to pointer
tracking.** TN loses the identity of a saved pointer while computing
`12-i`, before it calls `Internal`. Letting the existing proof survive
this read saves **36 bytes per TN image under `-Os`**. Both runtimes
then open two full directory panels about **5.6% faster in CPU cycles**.
The only affected application in the survey is TN, including TNDBG.
A separate Action! example reproduces the cause.

## What is still redundant?

In [`FormatDirectoryRow`](../../../samples/tn/modern/TN.ACT#L403) four
assignments read from `s`, call `Internal` and write through `s`.
The shipped compiler already keeps `$AC/$AD` for `s(1)` and `s(i)`.
The remaining two assignments occur in the same three-iteration loop.

```action
s(13-i)=Internal(s(12-i))
s(17-i)=Internal(s(sectorEnd-i))
```

The offsets differ. Only the **base address** is common. Both assignments
must preserve the destination selected before the call, the source read,
argument setup, the result and the destination index calculation. An
indirect store may change `s`, so the second assignment still refreshes
the pair. Nothing here permits carrying it to the next iteration.

For the first assignment the optimized NIR uses one pointer temporary
for both accesses. The [materialized MIR](windows.csv) captures its
two bytes into spills 52 and 53, prepares the source index and puts
the source base in `$AC/$AD`. After `Internal` the compiler reloads the
two spills into `$AC/$AD`. It computes the destination index,
reloads the result from `$A0` and stores it. The second assignment
has the same extra capture and reload.

## Where the proof fails

1. [`State::observe`](../../../src/mir6502/analysis/record_bases.rs#L358)
   records that each spill holds a byte of `s`. The next subtraction
   reads [`i` at `$E0`](../../../samples/tn/modern/LIB.ACT#L21).
   The [ordinary-memory query](../../../src/mir6502/analysis/record_bases.rs#L244)
   excludes that source-assigned global. The read clears the entire
   state, including both spill origins. The same thing happens on
   `sectorEnd-i`. The [trace](facts.csv) shows two known origins
   dropping to zero at operations 5 and 28 of block 10.
2. Loading `s` again establishes the two origins of `$AC/$AD`. The
   [reviewed `Internal` body](../../../samples/tn/modern/LIB.ACT#L213)
   only writes `$A0`. Its [callee summary](../../../src/mir6502/analysis/known_callees.rs#L304)
   proves pair preservation. [`CallWrites`](../../../src/mir6502/analysis/record_bases/retention.rs#L198)
   resolves the whole call, including argument setup, to the single
   write at `$A0`. Both pointer bytes remain known after the call.
3. [`redundant_setup`](../../../src/mir6502/analysis/record_bases/retention.rs#L872)
   now compares the known origins of `$AC/$AD` with two spills of
   unknown origin. Equal values cannot be proved. The call has
   preserved all the information available when it started.

The [probe](instrument.py) leaves the read and arithmetic in place.
It suppresses the initial reset for a byte binary operation into A
whose left input is A and whose right input is a direct one-byte
global in ZP. The rest of the effect handling still runs. This is a
measurement of a candidate rule in an archived compiler.

With both spill origins retained, the [existing selector](../../../src/mir6502/materialize/pointer_retention.rs#L188)
removes precisely four operations per reload. The two captures remain in
materialized MIR. [Late cleanup](../../../src/mir6502/late_cleanup/mod.rs#L347)
removes their dead stores and producer loads. The two allocated spill
bytes remain. Two controls in the archive independently removed just
the reloads or both captures and reloads at the inspected sites.
All three experiments produced **byte-identical XEX files** in all 12
TN and TNDBG comparisons across goals and runtimes.

## Size and cost

Each image includes its load headers. All TN builds use `$2C00`.
The copy buffer starts after deferred allocations.

| `-Os` image | XEX bytes | Copy buffer | Panel cycles | Copy 256 / 512 cycles after |
|---|---:|---|---:|---:|
| TN cart | 8,995 → **8,959** | `$59F7` → `$59D3` | 743,166 → 701,682 | 39,719 / 264,504 |
| TN standalone | 9,009 → **8,973** | `$5A05` → `$59E1` | 743,286 → 701,802 | 38,921 / 261,981 |
| TNDBG cart | 11,608 → 11,572 | `$642C` → `$6408` | 742,976 → 701,516 | 44,187 / 283,446 |
| TNDBG standalone | 11,622 → 11,586 | `$643A` → `$6416` | 743,063 → 701,608 | 43,394 / 280,938 |

Why did the earlier 44-byte estimate fall to 36? The
[released size selector](../6502-outlining-eligibility-release/README.md)
already shares these four sequences. Removing four three-byte calls
saves 12 bytes inside `FormatDirectoryRow`, shrinking it from 197 to 185.
The capture leaf occupies 13 bytes and the reload leaf 11. Both disappear.
For `-O2` and `-O3` the sequences remain inline. Removing two 12-byte
captures and two 10-byte reloads saves all **44 bytes**, taking the
routine from 284 to 240 and TN to 9,353 / 9,367 bytes.

[Compiler work](work.csv) for each `-Os` build stays at three
materializations, 24 emissions, 144 inner probes, one outlining trial
and 44 pipeline attempts. The [VM workload](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L938)
passed with both compilers on both runtimes in balanced and size modes.
It exercises sorting, tags, swaps, menus, copies and guards. The peak
panel stack remains ten bytes. Balanced TN panel cycles fall about 3.5%.
These are CPU measurements with services stubbed. Real disk latency
and interactive response time are outside the measurement.

## How general is it?

* **Source survey.** The [NIR search](nir.csv) examined 299 entry
  compilations under `samples` and `fixtures/runtime`. It found 22
  same-block instances where an indexed or dereferenced load feeds
  a direct call and its result is stored through an index or pointer.
  Eighteen share the same printed base and 16 of those return a byte.
  Thirteen byte occurrences are TN, TNDBG or the separately compiled
  LIB.ACT. The other three are [late producer cleanup](../../../fixtures/runtime/late_producer_cleanup.act),
  [pointer retention](../../../fixtures/runtime/pointer_retention.act)
  and [the byte rotation test](../../../fixtures/runtime/oscar64/rolrortest.act#L57).
  TN's `Convert` reads `s` and writes `fname`, so its two occurrences
  per build have different bases.
* **Placed code.** A looser [MIR search](windows.csv) found 40
  indirect load/call/store windows in 62 size images. This includes
  controls and false positives. For example, [Mr. Robot's `DrawRow`](../../../samples/mr-robot/machine.act#L158)
  reads a pixel, calls `Compose` and stores `glyph`. It does not store a
  conversion of the read byte. Matching the physical ZP pair cannot
  establish equality of the pointers. TN's `SetWin` and the unmodified
  byte fixtures already avoid a second pair setup. LIB.ACT's `Init`
  directly indexes the frame array.
* **Linked evidence.** Of the 32 release images per goal, four shrink
  and 28 remain byte-identical for each of `-Os`, `-O2` and `-O3`.
  All 22 additional unmodified `-Os` builds are byte-identical.
  They include the full and nongraphics suites, toolkit examples and
  the fixtures found in the NIR survey. Counting debug builds or
  different runtimes as independent applications would overstate demand.

The [controlled fixture](focused.py) changes the existing Action!
`Transform` loop to `text(7-index)=Convert(text(3-index))`. The ordinary
index case already reuses the pair. Assign just `index` to `$E0` and
the extra capture and reload appear. With the probe that XEX falls
from 121 to 99 bytes on both runtimes. Across 256 input seeds the
four-element loop and wrapper take 130,304 → 99,584 cycles. Adding an
indirect write through a second pointer to `Convert` invalidates the
callee proof and retains the reload in both index variants.
The [VM check](fixture.rs) verifies all source and destination bytes,
the second buffer, surrounding guards and the returning stack pointer.

The two searches are screens. They miss other dataflow shapes, including
cross-block calls, conversions between the load and argument, and
equivalent bases with different temporary IDs. No benchmark-specific
matching belongs in the compiler.

## Recommendation

**Use a small implementation plan for pointer retention.** There is
no evidence here for a new cross-call pass, wider callee contracts or
a new IR boundary. Avoid changing the general `ordinary` predicate.
The experimental exception sits in a shared tracker, so narrow the
production change to the consumers and operation shapes with a proof.

* Separate the right to retain existing memory facts across a read
  from the right to track that read's value, eliminate it or move it.
  Start with nonvolatile native byte arithmetic reading a resolved
  direct ZP byte. Keep all register kills, reads, flag effects and
  normal write invalidation. Check the actual emitted operation for
  implicit writes or helpers. Keep barriers for unknown, volatile,
  hardware, indirect and machine operations.
* Reuse the current two-lane equality, call setup, callee and deadness
  checks. Test both operand bytes, intervening writes to a pointer or
  spill, unknown calls, aliasing stores and an observed high-byte load.
  Keep the second base refresh after the first indirect store.
* Use the independent four-way fixture, TN workload and unchanged
  corpus as acceptance checks. Qualify placement replay, linked
  output and relocated listings before shipping. This audit exercised
  original-origin MADS with LF and CRLF for all changed pairs, giving
  56 byte matches. It did not qualify arbitrary placements or run the
  full backend suite.
