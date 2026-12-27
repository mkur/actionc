# Toolkit SORT code generation audit

> **Historical evidence.** See the [follow-up results](../6502-branching-tail-calls/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

24 December 2026 · MIR6502 at `2ccbfa84` · [Images and cycles](matrix.csv)
· [Routine profile](profile.csv) · [Placement blockers](homes.csv)

**Start with forwarding incoming argument bytes through the dispatch
routines.** Removing redundant X and Y saves and reloads in `Compare` and
`Swap` alone saved 52 bytes and 5.84–5.94% of the byte sort's cycles.
Consuming the original arguments directly in the comparison routines
roughly doubled the gain. Both changes leave the choice of element
type and direction intact.

The [previous placement estimate](../6502-zp-placement-after-policy/README.md#sort)
also holds. Resolving four routines' writes could save 90 bytes per
image, but it recovers about a third of the byte sort cycles saved by
the two register changes. For image size the biggest opportunity is
removing unreachable comparisons and swaps.

## Measurements

[DM1](../../../samples/toolkit/modern/SORT.DM1) sorts 500 bytes ascending,
then sorts the resulting array descending. [DM2](../../../samples/toolkit/modern/SORT.DM2)
sorts pointers to counted strings. The timed calls use 500 deterministic
bytes and 40 directory-style strings respectively. Times include entry
through return, excluding printing and disk I/O. DM1 percentages cover
both calls together. All sizes include the complete XEX.

| Baseline | Bytes | Ascending cycles | Descending cycles | Total cycles |
|---|---:|---:|---:|---:|
| DM1 cartridge | 3,900 | 1,706,715 | 1,449,954 | 3,156,669 |
| DM1 standalone | 4,689 | 1,736,277 | 1,471,110 | 3,207,387 |
| DM2 cartridge | 2,250 | 201,528 | — | 201,528 |
| DM2 standalone | 2,663 | 203,154 | — | 203,154 |

These are **experimental savings** against those baselines. Each pair
gives cartridge first and standalone second. The combined rows were
measured separately.

| Experiment | DM1 cycles saved | DM2 cycles saved | Bytes saved per image |
|---|---:|---:|---:|
| X and Y through dispatch (`xy`) | 5.94% / 5.84% | 2.36% / 2.35% | 52 |
| Direct use in comparisons (`leaf`) | 5.98% / 5.88% | 2.61% / 2.59% | 42 |
| Both register changes (`regs`) | **11.92% / 11.73%** | **4.98% / 4.94%** | **94** |
| Also keep the fourth byte in `$A3` in `Swap` (`regs4`) | 11.92% / 12.53% | 4.98% / 5.34% | 94 / 110 |
| Assume the three swaps write ordinary data (`swaps`) | 3.59% / 3.54% | 1.43% / 1.42% | 75 |
| Assume the same for `AddList` (`list`) | 0.19% / 0.19% | 0.10% / 0.10% | 15 |
| All four assumptions (`writes`) | 3.78% / 3.72% | 1.53% / 1.52% | 90 |
| Combined placement and register changes (`writes-regs`) | 15.70% / 15.45% | 6.50% / 6.45% | 184 |
| Select the element type in source (`typed`) | 2.97% / 2.92% | 3.18% / 3.15% | 751–926 |

## Where the cycles go

The two DM1 calls entered [`Compare`](../../../samples/toolkit/modern/SORT.ACT#L173)
13,479 times and [`Swap`](../../../samples/toolkit/modern/SORT.ACT#L196)
2,142 times. In the first cartridge sort alone, `BAscend` consumed
33.36% of cycles, `Partition` 25.69% and `Compare` 14.43%. DM2 spent
84,183 cycles in `SCompare` on either runtime, about 42% of its total.
Its 329 comparisons and 68 swaps still make forwarding worthwhile.
Each wide sort entry executed just one 148-cycle SArgs capture.

### 1. Preserve X and Y through tail calls

The two CARD arguments arrive as `i.lo` in A, `i.hi` in X, `j.lo` in
Y and `j.hi` in `$A3`. The type and direction tests change A and flags.
X and Y still contain their original arguments at every tail jump.
For example, the cartridge byte-ascending path through `Compare` has
the following instructions. The other arms share the entry.

```asm
STA.Z param_Compare_i
STX.Z $E1
STY.Z param_Compare_j
LDA.A global_SortKind
BNE loc_Compare_2
LDA.A global_SortDescending
BEQ loc_Compare_1
; descending arm and jump to proc_BDescend omitted
loc_Compare_1:
LDA.Z param_Compare_i
LDX.Z $E1
LDY.Z param_Compare_j
JMP.A proc_BAscend
```

The `xy` trial removed `STX` and `STY` at both entries and the matching
`LDX` and `LDY` at all eight comparison and three swap exits. Each visit
saves twelve cycles. The measured saving is exactly 187,452 cycles in
DM1 and 4,764 in DM2. A still needs its save and reload.

On standalone, `Swap.j` occupies `$E2–$E3`. The routine also copies
`$A3` to `$E3` on entry and back before each jump. The cartridge places
`j` at `$A2–$A3` and avoids the round trip. Removing just this extra
traffic on top of `regs` saved another 25,704 cycles in DM1 and 816 in
DM2. The remaining standalone overhead comes from six extra cycles per
visit to the active swap implementation, `AddList` and `GetFirst`.

The [current handoff analysis](../../../src/mir6502/parameter_homes/handoff.rs#L205)
requires one block and a void terminal call. Both dispatchers branch,
and `Compare` returns a byte. A first compiler change should recognize
unchanged incoming bytes at each outgoing call in the expanded MIR.
Reuse [parameter register availability](../../../src/mir6502/analysis/param_availability.rs)
where its facts apply. Require agreement at every join, private
unobserved saves, canonical calls, and proof that removing loads
preserves live N/Z flags at each target. Keep the A reload and the
fourth byte's existing placement initially. Cover a branch that
clobbers X or Y and a callee that consumes entry flags.

### 2. Consume argument bytes directly in the comparison routines

In [`BAscend` and `BDescend`](../../../samples/toolkit/modern/SORT.ACT#L42)
the original A can feed the first index addition. `TXA` supplies the
high byte without changing carry. `TYA` supplies the second low byte
before Y becomes the indirect index. Removing three saves, the first
reload and replacing two loads saves 14 cycles per comparison. Both
result paths still store the Boolean byte in `$A0`.

The string comparisons can likewise use A and X. Keep the Y save because
the first indirect read needs Y before the second index is consumed.
Read `j.hi` from `$A3` before preparing the `SCompare` call. This saves
16 cycles per comparison, including the avoided copy of `$A3`. The
[existing register candidate](../../../src/mir6502/parameter_homes.rs#L293)
allows one live formal in a single block. These examples need separate
lifetimes for bytes of two words. Check carry, register clobbers and
result definitions before dropping any capture.

## Zero page and indexed writes

All four builds reject the same six `Partition` words before allocation.
Five call sites reach `Swap`. The first failing descendant is `BSwap`,
even in DM2, where the executed swap is `CSwap`. Proving any one or two
of `BSwap`, `CSwap` and `ISwap` left all four XEX files byte-identical.
The [matrix](matrix.csv) labels those size-only controls `B`, `C`, `I`,
`BC`, `BI` and `CI`.

| Conditional evidence | Placement | Code and storage saving |
|---|---|---|
| All three swaps | `Partition.i` and `mid` share `$E7`, `j` uses `$E9`, `pivot` uses `$EB` and `high` uses `$ED`. `low` stays inline. | `Partition` shrinks from 348 to 283 bytes plus ten data bytes saved. |
| `AddList` | `QuickSort.middle` moves to `$E0` on cartridge or `$E4` standalone. | `QuickSort` shrinks from 234 to 221 bytes plus two data bytes saved. |

The [storage contract](../../MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#ordinary-pointer-writes-across-calls)
already protects unrelated private words from ordinary program-data
accesses. The missing fact is the destination of each write. The
[swap routines](../../../samples/toolkit/modern/SORT.ACT#L130) load
mutable global pointer cells. Even after specializing the type, the
selected routine still lacks a proven base. A first store can also
redirect a later reload. Keep numeric, exposed and wrapping accesses
visible. The [earlier investigation](../6502-private-home-writes/README.md#why-sort-still-keeps-six-words-inline)
describes the intervening calls and joins.

[`AddList`](../../../samples/toolkit/modern/SORT.ACT#L211) is the simpler
independent case. It addresses an inline `CARD ARRAY List(64)` using
`2 × ListSize` and two byte stores per word. The
[paged store proof](../../../src/mir6502/analysis/known_callees/native_writes/paged_index.rs)
recognizes scale-one addresses. Investigate preserving the typed
scale-two origin and the address pair through both bytes before pursuing
the mutable globals. Its measured speed benefit alone is small.

## Image size

The `typed` source control kept both directions and replaced the type
tests in `Compare` and `Swap` with the reachable implementations for each
demo. DM1 kept byte comparisons and `BSwap`. DM2 kept string comparisons
and `CSwap`. The normal entry-reachable link then discarded six comparator
bodies and two swap bodies per image. The `compare` and `swap` controls
changed just one dispatcher apiece.

| XEX | Baseline | Typed | Saved |
|---|---:|---:|---:|
| DM1 cartridge | 3,900 | 3,046 | 854 |
| DM1 standalone | 4,689 | 3,763 | 926 |
| DM2 cartridge | 2,250 | 1,499 | 751 |
| DM2 standalone | 2,663 | 1,896 | 767 |

This is a separate opportunity for constant propagation across calls.
A compiler must establish all reaching values of `SortKind`, including
possible writes through aliases and callbacks. Programs using multiple
sort types need the corresponding alternatives. Neither the placement
experiment nor observed execution counts justify deleting those paths.

## Validation and reproduction

The release builds used origin `$3000`, the modern profile, optimized
MIR6502 and the stock error handler. All four clean XEX hashes matched the
[previous matrix](../6502-sargs-joint/matrix.csv) and the compiler with
the pending workspace changes. An isolated diagnostic build changed
only the fallback for unresolved ordinary-pointee stores in
[native write summaries](../../../src/mir6502/analysis/known_callees.rs#L1068).
For the selected routine IDs it assumed ordinary storage and retained
the physical writes. It excluded opaque operations and temporary
definitions. With no IDs selected it reproduced every baseline.
These assumptions measure potential savings. No production flag or
compiler rule changed.

The [VM harness](../../../tools/vm-runtime-tests/tests/placement_trials.rs)
checked both directions of the full DM1 demo and timed direct calls to
`SortB` and `SortS`. The [profile](profile.csv) charges each executed
instruction to its routine, with cartridge ROM counted separately.
Instruction totals matched the call clocks. DM2 directory I/O was
outside the test. For each of 12 timed variants, both demos and both
runtimes also passed 96 direct cases per image, **4,608 cases** in all.
They covered both directions and lengths 0, 1, 2, 3, 7, 17, 31 and
either 257 bytes or 63 strings. The patterns used equal keys, increasing
and decreasing byte counters, alternating 0 and 255, five repeating
keys and pseudorandom keys. Arrays began at `$6FF7` to exercise page
crossings. DM2 used three-digit counted strings at `$7400`.
Checks included sorted keys, exact pointer permutation for duplicate
strings, string data, guards and stack balance.

To reproduce the four register trials and their stock control, run from
the repository root with MADS on PATH. The [script](registers.py) checks
the original image, identical LF and CRLF edits, reassembled hashes and
relocated entry labels. It requires the audited baseline. The unmodified
VM tests reproduced all 30 direct timings across these five groups.

```sh
cargo build --locked --release --bin actionc
work=$(mktemp -d)
python3 docs/benchmarks/6502-sort/registers.py target/release/actionc "$work/images"
for trial in base xy leaf regs regs4
do
    ACTIONC_PLACEMENT_IMAGES="$work/images/$trial" cargo test --locked --release \
        --manifest-path tools/vm-runtime-tests/Cargo.toml --test placement_trials \
        -- --ignored --nocapture --test-threads=1
done
```
