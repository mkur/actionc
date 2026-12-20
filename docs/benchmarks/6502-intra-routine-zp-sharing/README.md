# MIR6502 intra-routine zero-page sharing audit

20 December 2026 · Compiler and samples at `07af1c53` · [Image measurements](images.csv) · [Routine inventory](frames.csv) · [Candidate addresses](candidates.csv)

**Try reusing expired parameter slots when a routine runs out of ZP.**
In both Toolkit CIRCLE demos, two locals can take over the words that
held the radius and color. The experiment saved **32 bytes per XEX**
and **1.7% of the cycles inside Circle** on both runtimes. Only 8 of the
32 bytes came from moving the missing local. Reassigning an already
resident local released space for temporaries and saved the other 24.

Two routines exhausted the slots available to competing named objects.
`Circle` could reuse expired values. In TN's `PopUp`, the two values
competing for the last legal byte were live together.
The measurements give little reason to add general graph coloring, a
larger pool or another whole-program placement trial.

| Program | Baseline XEX bytes, cart / standalone | Result of the sharing probes |
| --- | ---: | --- |
| [CIRCLE.DM1](../../../corpora/toolkit/original/extracted/CIRCLE.DM1) | 517 / 969 | 485 / 937 with both parameter words reused |
| [CIRCLE.DM2](../../../corpora/toolkit/original/extracted/CIRCLE.DM2) | 786 / 1,467 | 754 / 1,435 with the same placement |
| [TN](../../../samples/tn/modern/TN.ACT) | 9,427 / 9,566 | `Window` gave up one named ZP byte. `PopUp.limit` still had no legal home. |
| [SORT.DM1](../../../samples/toolkit/modern/SORT.DM1) | 3,855 / 4,722 | `Partition` still rejected six words across calls. |
| [SORT.DM2](../../../samples/toolkit/modern/SORT.DM2) | 2,205 / 2,696 | Same `Partition` result. |
| [ALLOCATE client](../../../fixtures/runtime/allocate_word_load_sharing.act) | 827 / 1,313 | `Alloc` used six named ZP bytes instead of eight. Image size was unchanged. |
| [KALSCOPE](../../../samples/toolkit/modern/KALSCOPE.DEM) | 3,101 / 4,022 | `Kal3` used three named ZP bytes instead of five. Image size was unchanged. |

## What shares today

The [ordinary selector](../../../src/mir6502/parameter_homes/zero_page/contenders.rs#L167-L239)
first assigns distinct slots. If an object could fit on its own but
fails after earlier assignments, the selector orders contenders by
weighted use, places them again and tries to fit **unplaced locals**
over disjoint locals. It leaves successful assignments in place.
[Logical liveness](../../../src/mir6502/parameter_homes/logical.rs#L78-L101)
checks both sides of each instruction and includes reads and dead
stores. The [binding verifier](../../../src/mir6502/parameter_homes/locals.rs#L32-L80)
accepts disjoint locals but rejects a local on any parameter byte.
The [layout check](../../../src/mir6502/parameter_homes/physical.rs#L341-L357)
also distinguishes these cases. The older
[design wording](../../MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#L530-L538)
overstates the restriction on local pairs.

The compiler separately [colors spills](../../../src/mir6502/materialize/spills.rs#L2162)
and can [share a promoted spill byte](../../../src/mir6502/parameter_homes/spills/contexts.rs#L157-L179)
with a named lane or another spill. None of the 14 baseline images had
two separately allocated named or virtual homes on the same byte **in
one frame**. Disabling local sharing and disabling same-frame sharing
in the cross-call spill selector, independently, both reproduced every
baseline XEX byte for byte. Earlier temporary reuse, register forwarding,
ABI handoffs and reuse by different routines remain enabled.

## CIRCLE has two useful lifetimes at entry

[Circle](../../../corpora/toolkit/original/extracted/CIRCLE.ACT#L25-L53)
captures four words contiguously at `$E0–$E7`. The center coordinates
survive the loop. The radius feeds `x1`, and the color feeds COLOR before
the first iteration. Each of the other four locals overlaps `Phixy`
at some point. The nine words total 18 bytes. In retained MIR and in the
selected executable MIR, at most 14 bytes are occupied at once.

| Placement | Named ZP footprint | Inline bytes in Circle | Circle code | XEX saving |
| --- | ---: | ---: | ---: | ---: |
| Baseline | 16 | 2 for `Phixy` and 4 for spills | 405 | 0 |
| Put `Phixy` over `r` at `$E4–$E5` | 16 | 4 for spills | 399 | 8 |
| Also move `Phiy` from `$EE–$EF` to `c` at `$E6–$E7` | 14 | 0 | 379 | 32 |

The last layout lets the existing temporary allocator use `$EE–$EF`
for arithmetic and subsequently for the comparison. Two virtual bytes
replace four inline spill bytes. The entire routine still uses 16 physical
ZP bytes. Its callers cannot assume that the frame now clobbers fewer bytes.

| VM sample | Baseline cycles | One word reused | Both words reused |
| --- | ---: | ---: | ---: |
| DM1 cartridge | 651,760 | 649,642 | 640,922 |
| DM1 standalone | 627,344 | 625,226 | 616,506 |
| DM2 cartridge | 289,146 | 288,204 | 284,364 |
| DM2 standalone | 278,394 | 277,452 | 273,612 |

The [VM oracle](../../../tools/vm-runtime-tests/tests/circle.rs) checked
all arguments, stack balance, ordered plot coordinates and the final
screen. Each run covered 16 calls, with 3,488 plots for DM1 and 1,536
for seeded DM2. The single-word alternative using `c` instead of `r`
also passed with the same size and cycle counts.

**A counterexample to checking only the input** is `r` and `x1`.
Their occupied sites are disjoint in retained MIR but intersect at two
sites after expansion. Both recommended pairs remain disjoint in both
views. KALSCOPE also exposes a conflict at an intermediate stage.

## Where the other programs spend ZP

### TN

In [PopUp](../../../samples/tn/modern/LIB.ACT#L923-L948), `spc` dies
before `limit` is assigned. But both `limit` and `d` have exactly one
eligible byte, `$EF`. They overlap at 25 retained sites and 38 selected
sites. Moving `spc` from `$EA` cannot make both fit. The pointer `mp`
has no eligible adjacent pair even in an empty frame. The old value of
`menu` survives between invocations, and the program takes `@c`.

In [Window](../../../samples/tn/modern/LIB.ACT#L706-L758), `h` can use
the low byte of `buf` at `$E4`, or the former `x` byte at `$EA`.
Both layouts reduced the named footprint from seven bytes to six.
Neither reduced the image. Both passed the
[arena and window checks](../../../tools/vm-runtime-tests/tests/tn_checked_arena.rs#L241)
for TN on both runtimes, including 150 success and fault calls per layout.
The 15 separate rejections for calls include all eight private scalars
in [Copy](../../../samples/tn/modern/TN.ACT#L859).
Review `Window`, `SwapWin`, `Bget` and `Bput` for more precise write
footprints before revisiting placement there.
TN's own `Sort` has just one resident named word, `h`.

### Toolkit SORT

[Partition](../../../samples/toolkit/modern/SORT.ACT#L238-L277) has a
peak of eight ordinary bytes over twelve declared bytes. In both demos,
`low`, `high`, `i`, `j`, `pivot` and `mid` are rejected before competing
for slots. Each crosses at least one `Swap` with an unresolved indexed
pointer base. The first nested diagnostic identifies `BSwap`. Two planning
passes report the same six objects. Reuse cannot establish which bytes
the swap writes. The [previous pointer audit](../6502-private-home-writes/README.md)
describes the missing base and extent evidence.

The integer comparators already have all eight named bytes in ZP.
Their arguments expire while the two comparison words are being built.
Their final parameter slots occupy `$A0–$A3`, which also have ABI roles.
No trial reduced either SORT image.

### Toolkit ALLOCATE

The [client](../../../fixtures/runtime/allocate_word_load_sharing.act)
keeps all four library routines linked. In
[Alloc](../../../samples/toolkit/modern/ALLOCATE.ACT#L40-L75), `target`
starts after the final uses of `last` and `current`. Sharing with `last`
at `$A2–$A3` on cartridge or `$E2–$E3` standalone worked. All four words
in `Free` are simultaneously occupied. Neither routine has inline spills.
The [heap checks](../../../tools/vm-runtime-tests/tests/word_load_sharing.rs#L621)
gave identical results and cycles on the baseline and shared images.
`AllocInit.p` depends on the startup destination proof, while
`PrintFreeList.p` crosses `PrintF` with an unresolved error path.

### KALSCOPE

[Kal3](../../../samples/toolkit/modern/KALSCOPE.DEM#L322) can pair
`init` with `c` at `$E0` and `s` with the low byte of `i` at `$E4`.
The frame has no inline spills to absorb the two released bytes.
[GetParam](../../../samples/toolkit/modern/KALSCOPE.DEM#L268) needs a
contiguous six-byte capture. The default `PrintC` and `PrintCE`
footprints exclude the entire capture pool.

[InitGr8](../../../samples/toolkit/modern/KALSCOPE.DEM#L97) illustrates
why checking only the two endpoints is insufficient. Neither endpoint
shows a logical access to `j`. An eager first-fit trial put `j` over
`i` and part of `dl`. The intermediate post-home verifier found both
overlaps and rejected the cross-call batch. Losing the other placements
cost 110 bytes per image relative to today's compiler. The fallback was
correct for that trial.

Leaving `j` inline instead freed two bytes for temporaries, reduced inline
spills from four to two and saved four XEX bytes at this revision.
**This result reverses with the pending workspace changes.** A separate
build with the local compiler and sample edits gave 3,046 / 3,823 bytes
and zero inline spills in `InitGr8`. Leaving `j` inline then added two bytes.
Both baseline sets and their selective variants passed the
[row-table and screen checks](../../../tools/vm-runtime-tests/tests/kalscope.rs#L17).
The other 12 workspace images matched the committed baseline exactly.

## Recommended scope

1. **Start with a captured frame under pressure.** Keep every parameter
   at its original offset and preserve the full [SArgs write](../../../src/mir6502/runtime_contracts.rs#L166).
   Try a private, fully defined local of the same width on a parameter
   word in `$E0–$EF` whose value has expired. Consider unplaced locals
   first, then already resident locals if that frees a contiguous pair.
   Keep the assignment stable for the whole routine. No copying, new
   capture sequence or save/restore is needed.
2. **Prove each borrower independently.** Use logical IDs and lanes before
   projecting physical aliases. Reject overlap at any instruction, live-in
   or persistent locals, address exposure, incompatible call exclusions,
   scratch conflicts and uncertain observations. Recheck at post-home
   and after expansion and final placement. Preserve ABI and handler
   checks, including capture failure. Keep the existing verifier rejection
   for all other parameter overlaps.
3. **Protect the existing winner.** Limit the change to a bounded alternative
   in the [placement selector](../../../src/mir6502/parameter_homes.rs#L383-L428).
   Compare the complete image with the ordinary placement, including spills
   and effects on callers. A failed or neutral alternative must preserve
   the ordinary result. The KALSCOPE experiment shows why falling back
   to the pre-placement image can lose unrelated wins. Use the existing
   two demo tests plus focused live-overlap, entry, callback and rollback
   controls before enabling it.

The change would cross the parameter, local and physical verification
boundaries. Write down that contract before implementing it. Defer broader
packing until a program demonstrates a benefit beyond a smaller address
footprint.

## Measurement method

The audit used isolated release builds, optimized MIR6502, entry-reachable
linking and the source's normal error-vector settings. The seven sources
are linked in the first table. Set the origin to `$3000` for the Toolkit
demos and allocator client, `$2C00` for TN and `$5000` for KALSCOPE.
For example, from a checkout of `07af1c53` run

```sh
cargo build --locked --release --bin actionc
out=$(mktemp -d)
for rt in cart standalone
do
  target/release/actionc --mode mir6502 --runtime "$rt" --origin 0x3000 \
    --listing "$out/$rt.asm" -o "$out/$rt.xex" corpora/toolkit/original/extracted/CIRCLE.DM1
done
```

All 14 instrumented baseline XEX files and independent builds using the
[placement trace driver](../../../tools/compare6502/placement_trials.rs)
with the audit inputs matched the plain compiler byte for byte. Experimental
compiler changes and VM image loaders were confined to temporary copies.
The stock command reproduces the baseline. The alternatives below required
temporary compiler changes.

- [Images](images.csv) records byte counts and SHA-256 digests. The three
  cycle columns are for the CIRCLE calls only. Parameter, local and
  virtual bytes are summed over routines, so they can exceed the physical
  size of the pool. `pressure` records the ordinary selector's retry condition.
- [Frames](frames.csv) groups matching runtime rows. It includes frames
  with declarations or storage in the selected MIR and omits linked
  runtime routines with no allocation. `p:` and `l:` identify parameter
  and local bindings. Peaks count the full width of each occupied private
  scalar of one or two bytes, including inline candidates, excluding
  initialized, OWN and entry-dependent locals. A site counts if any lane
  is live on either side or accessed there. These peaks exclude physical
  call and scratch constraints. The last column lists pairs of resident
  ordinary locals accessed and disjoint in **both** views.
- [Candidates](candidates.csv) lists every ordinary contender in a
  pressure routine plus failures elsewhere that reached the picker.
  Starts respect reservations, installed frames and per-object exclusions
  before placing competing candidates. An empty set explains why a free
  byte alone cannot help. Call-rejected objects never reach this table.

| Experiment in the image table | Change to the ordinary proposal |
| --- | --- |
| `merge_locals` | Prefer an earlier, at least equally wide resident local with disjoint accesses in both planning views. |
| `eager_locals` | Repack all local assignments in order with the existing local interference predicate even without pressure. |
| `keep_idle_inline` | Keep a local with zero weighted direct accesses inline and repack the rest. |
| `fill_only` | Under pressure, try an unplaced local on an equal-width, disjoint upper-ZP parameter. |
| `reuse_both` | Perform the preceding search for unplaced locals first, then for placed locals. Keep the first legal parameter in declaration order. |

The parameter experiments extended the binding and physical overlap
checks in the scratch compiler for an exact parameter/local match. They
kept the ordinary call, scratch, relocation and final-image checks.
The VM runs validate the measured paths. They cannot establish this
exception for arbitrary programs.
