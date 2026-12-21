# MIR6502 zero-page placement after the pointer policy change

21 December 2026 · Compiler and sources at `ef8a53c7` · [Images](images.csv) · [Inline objects](inline.csv) · [Placement trials](trials.csv) · [Local omissions](omissions.csv)

**Keep the current placement order.** Only three of the 161 byte and
word declarations left inline across ten inputs lost a legal slot to
another contender. Two source changes saved **161 bytes** in MUSIC on
each runtime with the stock compiler. For compiler work, prioritize
SORT. Proving which storage four routines write could save **90 bytes**
in each of its four images.

All 20 optimized XEX files matched their earlier SHA-256 digests. The
policy change fixed numeric reads and separated buffer observations
from machine inputs without changing these examples. The table shows
bytes per XEX, cartridge then standalone. Each trial starts from the
baseline unless noted. Savings from different trials can overlap.

| Input | Baseline | Already saved by placement | Remaining opportunity |
|---|---:|---:|---|
| [CIRCLE.DM1](../../../corpora/toolkit/original/extracted/CIRCLE.DM1) | 517 / 969 | 80 / 80 | 32 in the two-word reuse trial |
| [CIRCLE.DM2](../../../corpora/toolkit/original/extracted/CIRCLE.DM2) | 786 / 1,467 | 92 / 92 | Same 32 |
| [TN](../../../samples/tn/modern/TN.ACT) | 9,427 / 9,566 | 477 / 479 | 11 conditional on the destination of `MovePage` |
| [SORT.DM1](../../../samples/toolkit/modern/SORT.DM1) | 3,855 / 4,722 | 331 / 295 | 75 if all three swaps are proven safe, 15 more for `AddList` |
| [SORT.DM2](../../../samples/toolkit/modern/SORT.DM2) | 2,205 / 2,696 | 331 / 295 | Same 90. A separate default error vector trial saved 6 |
| [ALLOCATE client](../../../fixtures/runtime/allocate_word_load_sharing.act) | 827 / 1,313 | 101 / 101 | 22 under a default error vector contract |
| [KALSCOPE](../../../samples/toolkit/modern/KALSCOPE.DEM) | 3,101 / 4,022 | 114 / 114 | 4 by leaving `j` inline, reversed by pending changes |
| [PMG.DM1](../../../samples/toolkit/modern/PMG.DM1) | 1,620 / 2,172 | 149 / 147 | 6 / 8 with a scalar pointer declaration |
| [PMG.DM2](../../../samples/toolkit/modern/PMG.DM2) | 1,675 / 2,361 | 149 / 147 | Same declaration result. A separate buffer proof could save 10 |
| [MUSIC](../../../samples/toolkit/modern/MUSIC.DEM) | 3,117 / 3,829 | 29 / 29 | 153 with a data declaration, 161 with both source changes |

## What keeps storage inline

The [inventory](inline.csv) counts each source parameter or local with
inline storage once per input. The runtimes agreed on inline identities,
widths, categories and direct instruction counts. Addresses can differ.
Shared library routines count once in each image containing them.

| Primary restriction | Objects | Distinct inline bytes | Direct absolute instructions |
|---|---:|---:|---:|
| Unresolved indirect writes | 27 | 45 | 274 |
| Callee clobbers, incomplete call contracts or no surviving range | 14 | 21 | 173 |
| Address exposed, overlaid or named by assembly | 30 | 43 | 126 |
| MUSIC display list prevents layout verification | 34 | 49 | 111 |
| Initial contents, OWN or entry-dependent value | 18 | 25 | 78 |
| Both indirect writes and other call blockers | 8 | 10 | 68 |
| Unsized array cell outside scalar placement | 10 | 20 | 50 |
| ABI or opaque operation | 12 | 16 | 38 |
| Actual competition for a legal start | 3 | 5 | 14 |
| Unresolved indirect reads | 5 | 7 | 10 |
| **Total byte and word declarations** | **161** | **241** | **942** |

These counts describe static storage and instructions. They exclude
execution frequency. A shorter direct operand can save one byte,
but a move can also introduce capture instructions, displace scratch
or eliminate spills. An additional 28 larger declarations are listed
separately as aggregates. Their ranges can include reserved memory
outside the load file.

The trials below measure the **net** change in XEX bytes. Positive
numbers mean smaller images. Zero covers only the named experiment.
For persistent data, opaque operations and the remaining mixed call
blockers the audit found no independent way to measure a safe saving.

| Restriction or decision | Measured saving in an affected XEX | Condition |
|---|---:|---|
| Undecodable machine block | 153 | MUSIC source declares the list as data |
| Indirect writes | 90 in SORT, 11 in TN | Prove the relevant destinations |
| Unresolved error handler | 22 in ALLOCATE, 6 in SORT.DM2 | Guarantee the default vector |
| Indirect reads | 10 in PMG.DM2, 7 in MUSIC after the data change | Exclude the ZP pool from the buffer |
| Address exposure | 0 from placement | Inline SORT's `GetFirst` |
| Unsized array cell | 6 / 8 in PMG, 8 in MUSIC after the data change | Declare `PMCreate.plPtr` as a pointer |
| Slot pressure | 32 in CIRCLE, −1 in TN | Reuse two expired words or swap the last byte's owner |
| Picker decisions | 4 in KALSCOPE, −2 on pending sources | Omit `InitGr8.j` |

### MUSIC and PMG

[DL15](../../../samples/toolkit/modern/MUSIC.DEM#L39-L54) encodes 176
bytes of display data in a machine routine. The physical observation
scan cannot decode it as processor instructions. This blocks placements
in otherwise unrelated routines. To isolate the cost, one scratch build
treated only this block as data during that scan, leaving its bytes and
the linked routines in place. It saved **153 bytes**, comprising 104
instruction bytes and 49 bytes of named storage.

A second build used **unmodified actionc**. In a copy of MUSIC, replace
`PROC DL15=*()` with `BYTE ARRAY DL15(176)=`, keep the bracketed sequence
and make the following substitutions inside it.

| Original | Byte initializer |
|---|---|
| `screen^` | `$10 $80` |
| `$9000` | `$00 $90` |
| `text^` | `$80 $9E` |
| `<DL15 >DL15` | Keep both relocations |

Assign `Dlptr=DL15` in [Graphics15](../../../samples/toolkit/modern/MUSIC.DEM#L56-L73).
This produced **2,964 / 3,676 bytes**. The first 174 display bytes
matched the original and the final two pointed back to the new list at
`$3004`. The two explicit screen addresses depend on the sample's fixed
memory map. Keep them synchronized if the buffers move. A control using
`<screen >screen` and `<text >text` emitted the addresses of the pointer
cells (`$3000` and `$3002`), which would point the display at the wrong
memory despite producing exactly the same file sizes.

Only the 34 objects that actually moved receive the display-list category.
For the rest the inventory reports the next restriction from the typed
data build. For example, `PutFinger.chr` and `tmp` still have no legal
start. Establishing that the [PMMove read](../6502-intra-routine-zp-sharing/pmg-buffer-reads.md)
misses the pool would save another 7 bytes in MUSIC and 10 bytes in
PMG.DM2. In DM2 this moves `x`, `y` and the unused word `CTR1`. The
independent write checks still block `ctr`. PMG.DM1 saved zero under
the same read assumption. Keep the 252-byte observation guard until
the producer and subsequent pointer uses are proven.

The separate pointer declaration trial changed only
[PMCreate.plPtr](../../../samples/toolkit/modern/PMG.ACT#L265-L283)
from an unsized byte array to a `BYTE POINTER`, keeping `miswidth` an
array. Both demos shrank by 6 / 8 bytes. DM2 retains `PMCreate` without
calling it. MUSIC gained nothing with the original display list. With
the list declared as data, changing `plPtr` saved another eight bytes
on each runtime, bringing MUSIC to **2,956 / 3,668 bytes**. This trial
kept the full `PMMove` buffer guard.

### SORT

[Partition](../../../samples/toolkit/modern/SORT.ACT#L238-L274) has six
inline words and 77 direct absolute instructions. Its calls to
[Swap](../../../samples/toolkit/modern/SORT.ACT#L196-L206) can reach
`BSwap`, `CSwap` and `ISwap`. The first diagnostic names `BSwap`.
Testing all seven nonempty subsets showed why that diagnostic alone
is insufficient.

| Conditional write evidence | Saving in each of four SORT images |
|---|---:|
| Any single swap or any pair | 0 |
| All three swaps | 75 |
| `AddList` alone | 15 |
| All three swaps and `AddList` | 90 |

With all swaps covered, `high`, `i`, `j`, `pivot` and `mid` moved.
`i` and `mid` shared a word using the existing local policy. `low`
remained inline. The difference was 65 code bytes and 10 data bytes.
[AddList](../../../samples/toolkit/modern/SORT.ACT#L212-L221) independently
unblocked `QuickSort.middle`, saving 13 code bytes and two data bytes.

**Start compiler work with the smaller independent proof for `AddList`.**
Track the base of [`List(64)`](../../../samples/toolkit/modern/SORT.ACT#L35-L36)
through indexed stores and check the range of `ListSize` at both writes.
For the larger saving, establish the reachable array bases and index
ranges for each [sort entry](../../../samples/toolkit/modern/SORT.ACT#L304-L347)
and narrow the set of possible `Swap` arms where justified.
The [existing write analysis](../6502-private-home-writes/README.md)
explains why a mutable pointer cell requires evidence beyond its type.

An address exposure control replaced `GetFirst(@low,@high)` with its two
decrements and direct loads, assigning `high` first. Both words stayed
inline, even with the four write assumptions. Removing the helper saved
35 / 39 bytes through code changes alone. **Zero bytes came from new ZP
placements** in this control. Combining this change with the four
write assumptions saved 125 / 129 bytes.

### TN, ALLOCATE and call contracts

- [SwapScr](../../../samples/tn/modern/TN.ACT#L772-L799) shrank by 11 bytes
  when unresolved `MovePage` destinations were assumed to be ordinary
  program storage. Only `a` moved, to `$E2–$E3`. Investigate the allocation
  of `linebuf` and its lifetime before generalizing this assumption.
- [Copy](../../../samples/tn/modern/TN.ACT#L859) has eight rejected
  scalars totalling ten bytes and 67 direct absolute operations. Seven
  cross `Bput` without a bounded write contract. Each scalar has at least
  two blocking callees. Assuming an ordinary `Bget` destination saved
  zero. The combined trial with `MovePage`, `Bget`, `Window`, `SetWin`
  and `Range` still saved only the 11 bytes in `SwapScr`.
- Adding the source header `;@actionc error-vector default` to the
  allocator client moved `PrintFreeList.p` over `PrintF` and saved 22
  bytes. `AllocInit.p` still lacked a destination proof. The same header
  moved `SortDirectory.index` in SORT.DM2 for six bytes. CIRCLE and
  SORT.DM1 were unchanged. This requires the default vector guarantee
  from the program and launch environment. The trial leaves the
  compiler's general handler policy unchanged.

### Pressure and placement order

Repeating the [previous CIRCLE trials](../6502-intra-routine-zp-sharing/README.md#circle-has-two-useful-lifetimes-at-entry)
reproduced the 8-byte saving for placing `Phixy` over `r` and 32 bytes
when `Phiy` also took over `c`. All four two-word images matched the
earlier experimental digests. The second move releases a pair for
temporaries. It accounts for 24 of the 32 bytes.

In [PopUp](../../../samples/tn/modern/LIB.ACT#L923-L948), `d` and
`limit` are simultaneously live. Both require `$EF`. Giving it to
`limit` cost one byte. `mp` needs a pair and cannot fit even without
other contenders. Reversing the weighted order under pressure grew
TN by one byte and each CIRCLE demo by 17 bytes.

The [omission sweep](omissions.csv) left one resident local inline at
a time and let the existing picker and temporary allocator run again.
Of 170 trials, **168 grew and two shrank**. Both wins were
`InitGr8.j` in KALSCOPE, four bytes per runtime. A separate build with
the pending checkout's compiler and sample changes produced 3,046 /
3,823 bytes for KALSCOPE. Omitting `j` then **cost two bytes** on both
runtimes. The other 18 workspace images matched the committed baseline.
The change in sign makes `j` a poor basis for a general ordering rule.

## Method and limits

Build `ef8a53c7` in a clean tree. The [image table](images.csv) records
the input path, origin, runtime, size and digest for each optimized build.
For example, the cartridge measurement for MUSIC uses these commands.

```sh
cargo build --release --locked --offline --bin actionc
target/release/actionc --mode mir6502 --runtime cart --origin 0x3000 \
  --listing music.asm -o music.xex samples/toolkit/modern/MUSIC.DEM
```

The audit used a temporary adaptation of the
[placement driver](../../../tools/compare6502/placement_trials.rs) for
the ten inputs, entry-reachable linking and each program's error vector
contract. Only KALSCOPE declares the default vector in this set. For all
20 images the release CLI, traced build and instrumented selector
produced identical bytes. Comparisons used the [earlier five families](../6502-intra-routine-zp-sharing/images.csv)
and the PMG and MUSIC baselines from the [buffer audit](../6502-intra-routine-zp-sharing/pmg-buffer-reads.md).
The workspace comparison includes uncommitted changes at measurement
time. Use the committed columns for reproducible comparisons.

- `before_placement` is the recorded size before the first accepted
  placement stage. The difference to the final XEX includes leaf, ABI
  and cross-call decisions and their effects on temporaries. The sum of
  `named_zp_bytes` across routines can exceed the physical pool.
- The [inventory](inline.csv) joins final memory symbols with source
  home and cross-call decisions. Repeated trials count once per object.
  Entries include all reported call blockers where available. Register
  values, linked runtime internals and temporary spills are outside this
  inventory. The image table reports inline spill bytes separately.
- `distinct_bytes` credits overlaps once in address order. For example,
  `InitGr8.low`, `next` and `high` occupy two bytes between them.
  `absolute_ops` counts unindexed absolute instructions that name the
  byte or word and encode a matching address. It excludes aggregate
  objects, indirect references and address constants.
- A [contender](../../../src/mir6502/parameter_homes/zero_page/contenders.rs)
  lost to pressure only if a start survived reservations and its own
  exclusion mask before other ordinary assignments. Each omission
  removed one local from consideration before allocation. The listing
  confirmed that the local actually moved inline on both runtimes.

The [112 additional builds](trials.csv) use three kinds of trials.
`source` uses the stock compiler on copies of the inputs. `selector`
reverses weighted order under pressure (`flip`) or omits `j` in the
workspace comparison. `conditional` estimates the value of a proof in
an isolated compiler build. None of the experimental overrides are
available as compiler flags.

- `writes-*` treats only unresolved native pointee stores in the named
  routines as ordinary storage, retaining physical writes. For reviewed
  `Bget` and `MovePage` buffers, it assumes an ordinary destination when
  resolving the actual argument fails. `all-native` extends the native
  assumption to all routines and leaves reviewed buffers alone. In SORT
  it produced byte-identical images to the four named assumptions.
- `direct` is the source control that inlines `GetFirst`.
  `direct-plus-writes` adds the four SORT assumptions.
  `display-proof` skips only the failed decode of `DL15`.
  `pm-read` removes only the buffer observation mask for `PMMove`.
- `reuse-one` and `reuse-both` allow the CIRCLE layouts above with
  equal-width words and disjoint logical lifetimes checked on the input
  and selected instructions. These measure the previously proposed
  layouts. General parameter sharing still needs verifier support.

### VM checks

The focused checks used `actionc-vm` at `7ec0cc4` with the Action!
cartridge and Altirra XL OS for cart, and the standalone object profile
for standalone. Each direct call had to return with its stack balanced.

- All **ten** distinct MUSIC display checks passed. They covered the
  baseline, `display-proof`, `display-data` and the latter combined
  separately with `pm-read` and `pointer-declaration` on both runtimes.
  The checks compared display bytes and the self-jump and verified
  that the list stayed within one 1 KiB page. After calling `Graphics15`
  they checked the display and screen pointers, mode settings and
  cleared memory at `$8010–$9FFF`.
  Standalone modeled a successful CIO close at `$E456`.
- All **256** `PMCreate` cases passed. Tests set up both graphics modes
  with a fixed base at `$7000` and checked all eight players and missiles.
  They verified the destination bank including the unchanged bytes,
  both adjacent guards and the position arrays. Coverage included both
  PMG demos and MUSIC with and without the pointer change, plus MUSIC
  with the list declared as data, again with and without that change.
- All **1,200** SORT cases passed. Tests called `SortB` in DM1 and
  `SortS` in DM2 on both runtimes with the baseline, three swaps,
  all four writes, `direct` and `direct-plus-writes`. Six input patterns,
  lengths 2, 3, 7, 17 and 31, and both sort directions gave 60 cases
  per image. Arrays began at `$6FF7` to exercise page crossings. The
  checks compared keys with an independently sorted sequence and
  verified guard bytes on both sides.

These checks cover specific calls. They leave the full interactive
programs, audio, disk I/O and the INT and CARD sort entries untested.
The other trials measure layout and file size only. Successful runs
cannot establish alias or lifetime safety for arbitrary inputs.
