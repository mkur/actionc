# MIR6502 release quality assessment

27 December 2026 · Atari 6502 · `23dd30d5` · Cartridge and standalone
· [Reproduce](REPRODUCE.md) · [Measurements](MEASUREMENTS.md) · [Linked code](INSPECTION.md)
· [Consolidation and replay](CONSOLIDATION.md)

**Freeze MIR6502 optimization work for the preview.** The audit found no
release blocker in the measured workloads. All 186 images matched their
size and hash controls. The 225 bounded execution tests completed. Repeated
address setup and register copies cost cycles. We found no evidence that
either cost prevented a program from fitting in memory or meeting a deadline.
Keep MIR6502 experimental. The [release plan](../../RELEASE_PLAN.md) still
requires its own validation and manual smoke checks for the preview.
Legacy/classic remains the supported default.

**One display result needs qualification.** In Unlimited Bobs at `-Os` on
PAL, the first effect published 1,001 times including the final black
screen. The next three published 1,000 times each. The corrected
[display check](INSPECTION.md#plasma-and-unlimited-bobs) found no missed
active refresh. The extra publication is unexplained. Reopen this if it
changes visible behavior or violates a required duration.

**Coverage limits.** The [62 cases](cases.csv) include related suites
and runtime variants. The VM scripts cover selected inputs. Mr. Robot
used practice mode, leaving the full 22-room replay untested here.
The display checks used Atari800 and the shipped mix of Action! and
assembly. CPU probes alone cannot predict display timing or disk latency.
The comparison covers the [pinned sources](REPRODUCE.md#clean-replay).
Pending workspace changes and subsequent compiler builds need separate
qualification.

## Choosing an optimization goal

| MIR6502 goal | Total XEX bytes | Smaller / identical / changed at equal size vs `-O2` | Faster / equal / slower vs `-O2` |
|---|---:|---:|---:|
| `-O2` balanced | 190,036 | reference | reference |
| `-Os` size | 186,505 | 34 / 28 / 0 | 7 / 46 / 22 |
| `-O3` speed | 190,036 | 0 / 61 / 1 | 1 / 74 / 0 |

Omitting the goal matched `-O2` bytes and listings in all 62 cases.
Size mode saves 3,531 bytes across the collection, about 1.9%.
Only full standalone differs from balanced at `-O3`. The
[image totals](images.csv) count each case once per goal. The
[CPU counts](cycles.csv) include 54 suite paths and 21 application
paths per goal. Seven size-mode wins all came from the suites.

* **Prefer `-Os` for TN.** At `$2C00` it produces 8,832 bytes on
  cartridge and 8,846 standalone, saving 336 bytes per TN image and
  711 per TNDBG image. At a fixed usable `MEMTOP` above both buffer
  addresses, each byte becomes additional copy space. The six panel
  buffers still reserve 2,696 bytes outside the XEX. [TN operations](MEASUREMENTS.md#tn-operations)
  cost about 10% more CPU time for directory initialization and 8–12%
  more for the two fixed-arena copies. No disk speedup is assumed.
* **Start frame-sensitive work at `-O2`.** Plasma kept one clock tick
  per measured interval on PAL and NTSC. Bobs took 16,553 cycles for
  the first eight-sprite draw at both sizes. Its `-Os` penalty of 7,335
  cycles for building shifted sprites occurs at startup. Check the linked
  frame path on both video standards before trading cycles for space.
* **Use `-O3` where the workload demonstrates a gain.** Only full
  standalone `SIEVE1899` improved, from 13,479,746 to 13,149,586 cycles.
  On the [measurement host](MEASUREMENTS.md#compiler-work-and-time),
  standalone Mr. Robot took a median 12.284 seconds to compile at `-O3`
  versus 9.870 at `-O2` and produced identical bytes.

## What the linked code shows

**TN cartridge, `-Os`.** [FormatDirectoryRow](INSPECTION.md#tn-and-tndbg)
shrinks from 240 to 185 bytes. Ten sites across two routines share the
11-byte helper below. It runs 19 times in the 18-byte row probe. The
extra calls cost 228 cycles before page effects. The measured difference
is 226 cycles. Keeping the pointer across calls would require proving
that both `s` and the scratch pair survive.

```asm
; FormatDirectoryRow at $3ED1
JSR $4E4F
LDY $E3
LDA ($AC),Y
JSR Internal

; Shared pointer setup at $4E4F
LDA s
STA $AC
LDA s+1
STA $AD
RTS
```

**Lander cartridge, `-O2`.** [BlitXor](INSPECTION.md#boing-and-lander)
already uses one Y index for all three accesses. The first store costs
two bytes and 144 cycles over 48 iterations of a 1,834-cycle aligned
call. That is a local estimate. Removing the store requires proof that
no indirect access can observe it. The loop branch also crosses a page.

```asm
; BlitXor at $33FD
STY $E2
LDA ($A2),Y
EOR ($A0),Y
STA ($A0),Y
INY
CPY #$04
BCC $33FD
```

[All 57 instruction ranges](routines.csv) include linked addresses and
bytes. The [SORT and ALLOCATE examples](INSPECTION.md#toolkit-sort-and-allocate)
show why an apparent copy can require a separate lifetime or flag proof.

## Native comparisons

Compatibility suite at `$2000`. Each cell gives procedure bytes and local
NMOS cycles. The [peer checks](INSPECTION.md#controlled-native-comparisons)
verify ordered writes and results, count taken branch page costs once
and charge the fill calls while measuring helper bodies separately.

| Kernel | MIR6502 cartridge `-O2` | Mad Pascal | Oscar64 |
|---|---:|---:|---:|
| BSORT | 67 / 1,789,339 | 68 / 1,917,872 | 50 / 1,718,212 |
| SIEVE1028 | 156 / 7,003,856 | 159 / 6,672,770 | 111 / 5,724,081 |
| SIEVE1899 | 174 / 13,086,656 | 152 / 10,893,669 | 123 / 10,339,621 |

BSORT runs between the two peers. Both sieves lag, with SIEVE1899 using
about 27% more local cycles than Oscar64. MIR6502 rebuilds the low pointer
byte on every mark. The gap also includes scanning and counting. These
[three kernels](peers.csv) give no whole-application ranking.

## Release triage

| Evidence | Decision |
|---|---|
| Wrong code, corruption, broken ABI or an advertised sample failure | Escalate immediately. Record a minimal reproducer and affected modes, isolate the fix and requalify it. |
| New size or speed regression | Identify the last good revision with the same inputs and origin. Bring lost fit, missed timing or a substantial repeatable application regression to the release decision. |
| Known placement cost, missed optimization or isolated peer gap | Defer tuning. Keep the affected workload as a control. |
| Missing result, stale check or broken reference | Retain the evidence, repair the check or qualify the conclusion. |

All [three known rotation losses](INSPECTION.md#the-three-rotation-losses)
against `91e48e4b` reproduced. Shifting the origin recovered 438,090
cycles in full cartridge SIEVE1028, 128,778 in nongraphics standalone
BSORT and 180,140 in full standalone SIEVE1899 at `-O2`. These are
within-candidate differences. The same shift *cost* 150,020 cycles in
the last case at `-O3`. Keep the original origins for release checks.
If the candidate changes, rerun affected checks and reconcile the
matrix before using it as a new baseline.

## Post-release priorities

Ranked by application impact, reach, confidence in the evidence and risk
of the change. The estimates overlap and cannot be summed. Track work in
the [backlog](../../BACKLOG.md#mir6502-post-release-work).

| Rank | Investigation | Evidence and reach | Confidence and risk |
|---|---|---|---|
| 1 | Eliminate redundant register saves and reloads | Lander above, [KALSCOPE](INSPECTION.md#circle-and-kalscope) and SORT. The six instructions in DM1 `Swap` cost an estimated 38,556 of 2,784,795 cycles across two cartridge sorts, about 1.4%. | High confidence in the instruction counts. Start locally with dead flags and unobservable stores. Crossing a tail call raises ABI risk. |
| 2 | Reuse pointer and table address setup | TN row calls, ALLOCATE, both sieves and [Mr. Robot](INSPECTION.md#mr-robot-practice), where a 24-byte lookup ran 136 times with four actors. | High confidence in repetition, uncertain net savings. Aliasing, calls and index width raise risk. Require a smaller linked TN and check frame timing separately. |
| 3 | Test page-aware procedure ordering | Three repeatable suite losses. The [earlier layout study](../6502-loop-alignment/README.md) found useful adjacent swaps. | Strong evidence of placement sensitivity, limited application evidence. A move can slow another loop. Check the whole image at multiple origins. |

Further jump sharing can wait for a demonstrated size constraint.
Keep changes that improve both size and speed in the
[common pipeline](../../MIR6502_OPTIMIZATION_GOALS_DESIGN.md#common-optimizations).
The [unsigned byte tests](../6502-loop-ends-and-offsets/release/README.md#unsigned-byte-comparisons-under-all-goals)
and [same-page carry branches](../6502-loop-ends-and-offsets/release/README.md#same-page-carry-branches-across-goals)
already apply across goals. Keep outlining and local jump sharing under
`-Os` where a smaller image can cost execution time.

## Earlier recommendations

The [December rankings](../../archive/snapshots/MIR6502_CODEGEN_PRIORITIES_2026-12-23.md)
explain the original targets. The following decisions supersede them.
Historical trials use their own revisions and source inputs.

| Earlier priority | Disposition at this freeze |
|---|---|
| Address generation 1–3, then row indexing | [Bounded record scaling and pointer access](../6502-address-generation/README.md), [row tables](../6502-row-products/compiler.md) and [direct ZP homes](../6502-direct-zp-qualification/README.md) landed. The old TN `Range` target is resolved. Repeated setup remains in rank 2. |
| Shared byte indexing and private loop counters | [Shared Y](../6502-shared-index/README.md), [register counters](../6502-loop-counters/README.md) and [scratch proofs](../6502-pointer-scratch/README.md) landed. Both blitters now use 58 bytes without an overlap guard. Preserve traversal order. |
| Byte products, MultB and the second captured byte | [Widened byte products](../6502-byte-products/README.md) and [both multiplier changes](../6502-multiplication-specializations/README.md) landed. The later [constant scaling and widened shifts](../6502-constant-scaling/README.md) address the post-dispatch audit. |
| Copies, comparisons and loop tests | [Direct stores and compares](../6502-copies-and-comparisons/README.md), [loop layout](../6502-loop-layout/qualification.md) and [register reuse](../6502-register-value-reuse/README.md) landed. BSORT still stages a swap byte. Further copies and placement are ranks 1 and 3. |
| Pure Boolean returns and wide calls | [Boolean lowering](../6502-boolean-returns/README.md) landed. [Provider consistency](../6502-provider-consistency/README.md), [explicit BREAK polling](../6502-break/README.md) and [joint SArgs stores](../6502-sargs-joint/README.md) supersede the standalone-only proposal and its default-vector premise. |
| SORT writes, dispatch and parameter capture | [Tail forwarding](../6502-branching-tail-calls/README.md), [caller-aware captures](../6502-caller-aware-captures/README.md) and [DM1 specialization](../6502-interprocedural-constants/README.md) landed. Defer broader [swap and AddList write proofs](../6502-zp-placement-after-policy/README.md#sort). DM2 still needs proven `SCompare` effects before removing dispatch. |
| PMG linking and parameter sharing under pressure | The [assembly reachability experiment](../6502-codegen-refresh/README.md#image-size) still needs proof of every dependency. [PMG buffer reads](../6502-intra-routine-zp-sharing/pmg-buffer-reads.md) answer a separate question. The [CIRCLE trial](../6502-intra-routine-zp-sharing/README.md#recommended-scope) had narrow reach. Revisit sharing only under actual pressure. |
| General ZP tuning, compile time and TN entry stores | [Earlier placement evidence](../6502-zp-placement-after-policy/README.md#what-keeps-storage-inline) gives little reason to retune globally. Keep [serial times](compiler-time.csv) as controls. [Position and Relpos](procedures.csv) remain five and twelve bytes on both runtimes. |

**TN size studies.** The surveys at `e20d3de8` and `6d8fd0dc` predate
different parts of the current code. [Address sharing](../6502-address-outlining/README.md)
and [outlining](../6502-generalized-outlining/README.md) shipped.
Both TN variants now contain the 24-byte `ConvertRow` routine introduced
in `c74959cd`. The [subsequent word-read trial](../6502-indexed-word-reads/README.md)
found only seven bytes for the exact pattern in TN. Keep it deferred
pending a stack and pointer proof. [Local jumps](../6502-branch-destinations/release/README.md),
[loop endings](../6502-loop-ends-and-offsets/release/README.md) and
[displaced stores](../6502-displaced-stores/release/README.md) have
production results. Use the current TN budget above for further work.

The parallel scan study at `1439b743` found a single application family.
[TN](../../../samples/tn/modern/TN.ACT#L164) and [TNDBG](../../../samples/tn/modern/TNDBG.ACT#L174)
still use the same `Fnamecmp` body as that study. It occupies 101 bytes
at `-Os` and 109 at `-O2` on both runtimes. Preserve the varied-name
control and reject the shortcut that drops requested reads. Revisit
when another application shows the same need.

**Retained evidence.** The [inventory](inventory.csv) distinguishes the
local addressing and dispatch studies (`b15d0a7e` and `a22b3e1d`) from
their implemented successors above. The [archive guide](CONSOLIDATION.md)
locates the [CIRCLE helper](REPRODUCE.md#circle-dependency), other drivers
and negative results. The local PMG trial saved no space or cycles by
sharing homes. The
[provenance notes](REPRODUCE.md#historical-inputs-and-local-changes) separate
the PMG supplement at `c8d6da5c`, TN homes at `6f7510b1` and the local
KALSCOPE input with an unknown compiler overlay from the release data.
