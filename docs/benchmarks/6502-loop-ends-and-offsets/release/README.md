# Byte loop endings and displaced indices on Atari 6502

26 December 2026 · `-Os` · [Design](../../../MIR6502_BYTE_LOOP_ENDINGS_AND_INDICES_DESIGN.md)
· [Plan](../../../archive/implementation-plans/mir6502/MIR6502_BYTE_LOOP_ENDINGS_AND_INDICES_IMPLEMENTATION_PLAN.md)
· [Audit](../README.md) · [Reproduction](REPRODUCE.md)

**27 of 62 XEXs shrank by 319 bytes in total.** The other 35 remained
byte-identical. No image grew. [Production results](production.csv)
give individual sizes, selected edits and SHA-256 hashes against
`c8144470`. Measurements include the XEX headers and RUNAD.

| Program | Cartridge before → after | Standalone before → after | Saving per image |
|---|---:|---:|---:|
| TN | 8,864 → 8,846 | 8,878 → 8,860 | 18 |
| TNDBG | 11,506 → 11,488 | 11,520 → 11,502 | 18 |
| MrRobot | 11,590 → 11,579 | 11,884 → 11,873 | 11 |
| Full suite | 6,786 → 6,746 | 7,497 → 7,457 | 40 |
| MUSIC | 3,136 → 3,135 | 3,759 → 3,758 | 1 |

## Where the savings came from

| Rule | Audit sites | Selected sites | Bytes saved |
|---|---:|---:|---:|
| Unsigned byte compared with one | 88 | 88 | 176 |
| Displaced index in Y | 38 | 34 | 82 |
| Backward branch using carry | 61 | 61 | 61 |

The [general projection](../images.csv) was 327 bytes. In each TN and
TNDBG image, `Init` keeps a two-byte opportunity. The original addition
defines V before a call. Replacing it with `TAY / INY` makes incoming V
reach the call. Local liveness permits the substitution, but the
published entry contract treats every nested call as observing flags.
The compiler now checks that contract per routine before accepting the
joint cleanup. This keeps both other Y adjustments in `Range` and
`InputLine` and all twelve short back branches in each image.

All 22 descending guards that could use either shortcut take the
two-byte zero test. Their updates keep the absolute jump. The Sieve
update with another entry stays protected. Plasma's independent
register update qualifies. The deferred filename copy in `Handle`
contributes nothing to these totals.

## Linked code and execution

The [checker](verify.py) reconstructs bytes and relocations from the
archived controls, checks routine and machine addresses, runtime
bindings and deferred data, then assembles the actual listings.
57 images match the independent projection in full. Five have a
different size-neutral inner loop layout after page costs change.
Differences are confined to Sieve1028 on cartridge and Sieve1899 on
standalone in the compatibility and full suites, and BSORT in standalone
nongraphics. The BSORT zero test lies just beyond the changed loop.
Fresh builds at the shifted origin check all five layouts.

All **248 assemblies** matched for LF and CRLF, at the original origin
and `+$0200`. The unmodified MUSIC listings also matched fresh
compiler builds at `$3200` on both runtimes. The listing writer
preserves raw relative displacements and emits data where a guessed
instruction would hide a relocation. No display-list patching or
changes to the sample were required.

[py65](cpu.csv) compared 46,906 executions with their controls.
Every site ran over all 256 byte values. The 58 ascending guards also
ran with an intervening write of `$FF` before the increment. All wrapped
to zero and returned to the header. Four back branches crossed a page
and cost one extra cycle on the taken path. The other carry trials
had unchanged cycle counts. The zero and comparison tests saved one
to three cycles. Index adjustments saved zero, two or four cycles.

## TN workloads

The directory, menu, dispatch, panel and copy checks passed for all
four [native](workloads.csv) and [shifted](shifted.csv) images.
The table compares native results with the [control runs](../timings.csv).
Addresses are hexadecimal. Each arena begins 18 bytes earlier.

| Image | Arena | 64-file panel cycles | Change | Peak stack | SwapWin | Copy 256 | Copy 512 |
|---|---:|---:|---:|---:|---:|---:|---:|
| TN cartridge | $5962 | 701,530 | −14 | 10 | 1,044 | 39,608 | 263,962 |
| TN standalone | $5970 | 702,616 | +1,036 | 10 | 898 | 38,810 | 261,454 |
| TNDBG cartridge | $63B4 | 701,648 | +82 | 10 | 1,050 | 44,187 | 283,469 |
| TNDBG standalone | $63C2 | 701,664 | +146 | 10 | 904 | 43,389 | 280,961 |

Peak stack, swap and copy counts were unchanged. Moving the origin by
two pages preserved the cycle counts and shifted each arena by two pages.

## Compiler work

[Trace manifests](work.csv) distinguish the grouped branch trial from
other finalizations and their internal emission probes.

| Across 62 compiles | Control | Production |
|---|---:|---:|
| Shared rewrite analysis builds | 437,793 | 437,995 |
| Additional byte rewrite liveness builds | 0 | 984 |
| Materializations | 163 | 163 |
| Parameter home trials | 77 | 77 |
| Cross-call home trials | 54 | 54 |
| Outline trials | 27 | 27 |
| Loop layout trials | 16 | 16 |
| Grouped branch trials | 16 | 25 |
| Emission invocations | 833 | 850 |
| Internal probes | 4,130 | 4,202 |

Nine images gained a single grouped trial. The two roll fixtures each
added four emissions for cleanup measurements. Each TN and TNDBG
image still uses 25 emissions, 150 probes and one grouped branch trial.
The liveness counter covers the local rewrite, including discovery
and replay. Entry-contract analysis is separate. The trace's
`byte_trial_*` counters accumulate successful cleanup transactions
across alternative placements. The site totals above come from the
final linked XEXs.

## Compile time

Median wall time in seconds for three alternating untraced release
builds of each compiler. Every build matched its reference XEX.
[Individual timings](compile.csv) show the run-to-run variation.

| Image | Control | Production | Difference |
|---|---:|---:|---:|
| Lander cartridge | 5.474 | 5.544 | +1.3% |
| Lander standalone | 5.628 | 5.708 | +1.4% |
| MrRobot cartridge | 9.836 | 9.960 | +1.3% |
| MrRobot standalone | 10.039 | 10.192 | +1.5% |
| TN cartridge | 3.294 | 3.359 | +2.0% |
| TN standalone | 3.243 | 3.316 | +2.3% |

## Controls and regression checks

The default, `-O2` and `-O3` XEXs for TN and Lander were byte-identical
to their respective controls on both runtimes. With peepholes disabled,
the [API comparison](gates.rs) matched the original outputs for the
index and loop cases and the original pre-emission diagnostic for the
conditional case. MUSIC also reassembled against fresh `-O2` and `-O3`
builds at both origins with both line endings.

The release checks covered 2,872 MIR6502, code generation and listing
library tests, 229 standard integration tests and 20 opt-in MADS tests.
The full VM run passed 678 standard tests. It started before the
entry-flag refinement. The final compiler passed the six affected VM
targets again, including branch sharing, rotation, outlining, register
reuse, pointer retention and TN dispatch. The separate opt-in TN
optimization-goal matrix also passed. The index regression exercises
absolute and zero-page loads and incoming A, both signs and wraparound.

## Unsigned byte comparisons under all goals

The [size-only audit](../../6502-size-only/README.md) provides the
controls for promoting the zero test to `-O2` and `-O3`. Under each
goal, ten of 62 images saved **176 bytes** across 88 sites. The other
52 matched their controls. All 62 `-Os` images stayed byte-identical.
The [trial hashes](../../6502-size-only/trials.csv) for `compare` match
the production XEXs. MADS reproduced each changed image from LF and
CRLF listings at the original origin and `+$0200`.

All [75 bounded paths per goal](../../6502-size-only/timings.csv) reproduced
the audit's cycle counts. Under `-O2`, 24 improved, 45 tied and six slowed
down. Under `-O3`, 25 improved, 45 tied and five slowed down. The largest
losses came from three loops that lost rotation at `$2000`.
The [cost model](../../../MIR6502_LOOP_LAYOUT_DESIGN.md#profitability-at-the-linked-address)
still prices the actual layout.

| Loop | Goals losing rotation | Extra cycles | Reason |
|---|---|---:|---|
| Full cartridge SIEVE1028 | `-O2`, `-O3` | 438,090 | The bypass acquires a page penalty. At speed, two trips no longer pay for entry and a bypass. |
| Nongraphics standalone BSORT | `-O2`, `-O3` | 128,270 | The continuation and the branch that skips a swap would both cross a page. The worst path saves zero cycles per trip. |
| Full standalone SIEVE1899 | `-O2` | 180,140 | Balanced rejects a new bypass penalty. Speed retains the rotation and saves 150,020 cycles relative to its own control. |

[Restoring each procedure's previous address](../../6502-size-only/origins.csv)
recovered all three rotations. These remain layout concerns. A removed
`CMP #1` saves cycles on both paths at every measured site.

## Same-page carry branches across goals

Relative to `d105548c` with the zero test enabled, `-O2` and `-O3` each
saved **55 bytes across 13 of 62 images**. The other 49 images per goal
and all 62 `-Os` images matched their controls byte for byte. The changed
XEXs matched the [same-page trial hashes](../../6502-size-only/trials.csv).
MADS reproduced each one from LF and CRLF listings at the original
origin and at `+$0200`.

| Images | Count per goal | Bytes saved per image |
|---|---:|---:|
| TN and TNDBG, both runtimes | 4 | 11 |
| MrRobot, both runtimes | 2 | 2 |
| PMG.DM1 and PMG.DM2, both runtimes | 4 | 1 |
| MUSIC and Plasma cartridge, SORT.DM2 standalone | 3 | 1 |

With carry set to the value proved by the guard, py65 executed each
[replacement branch](../../6502-size-only/branches.csv) in three cycles
and reached the original logical target. This guarantee applies to the
replacement itself. In each goal the shorter code introduced 18 and
removed 19 page crossings on [other branches](../../6502-size-only/pages.csv).
All [75 measured paths per goal](../../6502-size-only/timings.csv) tied
their `compare` controls. Those paths cover only part of the code.

Compiling the [guarded increment loop](../../../../tools/vm-runtime-tests/tests/branch_sharing.rs)
at every origin from `$3000` through `$30FF` exercised both page boundaries
of its 31-byte back edge. On each runtime the default, `-O2` and `-O3`
selected `BCC` at 225 origins and retained `JMP` at the 31 crossings.
`-Os` selected `BCC` at all 256 origins.

TN illustrates why moving a listing and recompiling can differ. At
`$41C7`, `Draw` and `FindNext` keep `JMP` while `TagAll` gains a `BCC`,
adding one byte overall compared with `$3000`. Moving the original
listing to `$41C7` preserved its layout. MADS matched the original image
with its relocation records applied at the new origin for both runtimes
and line endings. The [listing test](../../../../tests/mir6502_parameter_argument_handoff.rs)
reconstructs both TN layouts and moves each by whole pages so a fresh
compile uses the same branch costs.
