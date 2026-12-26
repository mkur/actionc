# Sharing indexed word reads with MIR6502 address preparation

26 December 2026 · `c74959cd` · Atari 6502 · `-Os`
· [Reproduce the audit](REPRODUCE.md) · [Linked trials](trials.csv) · [Site inventory](sites.csv)

**Defer this optimization.** Since [`ConvertRow`](../../../samples/tn/modern/TN.ACT#L326)
landed, sharing the exact high-byte-first read saves **7 bytes in TN**
on either runtime. Both callers use `dirnames`. The two remaining
eligible high-first reads of `v` would cost eight bytes to share.
A second pattern that preserves the order of the memory accesses raises
the TN saving to **13 bytes**. Both patterns require a decision about
indirect reads while a return address is on the stack.

Across [62 current images](images.csv), the full high-first pattern
helps only TN and its debug build. The second pattern also helps both
PMG demos on cartridge, by three bytes each in the same library routine.
I would investigate sharing nearby jump destinations next. Revisit
word reads if a more general proof of pointer ranges becomes available.

## What changed with the source refactor

The [before](before.csv) and [after](groups.csv) counts use the same
compiler at origin `$2C00`. The previous estimate concerned one global
pointer, `v`. Each caller already spends three bytes on `JSR Scale2`.
Its following seven bytes read the high byte into X and the low byte into A.

```asm
        JSR Scale2
        INY
        LDA ($AC),Y
        TAX
        DEY
        LDA ($AC),Y
```

A new returning helper needs 14 bytes of address preparation, seven
for the read and one for `RTS`. Other `v` users still need their original
15-byte helper. The incremental saving is therefore `7 × reads − 22`.
Four sites pay for it. The index producer stays at the caller.

| Image, either runtime | All `v` calls before → now | Matching reads before → now | Previous saving | Today's saving if forced |
|---|---:|---:|---:|---:|
| TN | 19 → 12 | 8 → 2 | 34 B | −8 B |
| TNDBG | 22 → 17 | 9 → 4 | 41 B | 6 B |

In TN, [`Draw`](../../../samples/tn/modern/TN.ACT#L239) and
[`Xloop`](../../../samples/tn/modern/TN.ACT#L628) still have this read.
The other six now call `ConvertRow`. One more `v` site disappeared from
the low-first group. The new `ConvertRow` body uses a tail jump to
`Convert`, so it has no original non-tail call to prove spare stack
capacity. The same restriction applies to `IsTagged` and `RowMarker`.
Keep the source savings of **77 and 51 bytes** separate from the
incremental results below.

## Which groups actually pay

Each row is a competing edit to the current linked listing. Numbers
are **total bytes saved per XEX**. A zero leaves the current image
alone. The high-first and low-first groups can share the cost of
retiring the old address helper.

| Trial | TN cart or standalone | TNDBG cart or standalone | PMG DM1 or DM2 cart | Other 56 builds |
|---|---:|---:|---:|---:|
| `high` · full high-first read | 7 | 19 | 0 | 0 |
| `low` · also absorb just the first low read | 7 | 30 | 2 | 0 |
| `advance` · also advance Y before the low stores | **13** | **43** | **3** | 0 |
| `delay` · move the low stores after both reads, unsafe in general | 26 | 67 | 4 | 0 |
| `suffix` · separate call for just the high-first read | 8 | 32 | 0 | 0 |

The 56 unaffected images have no linked `Scale2` call to extend. The
[trial sizes and hashes](trials.csv) cover the six affected images.
The table measures potential under the displayed transformations.
The [machine contract](../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#L488)
currently keeps all indirect accesses in the caller.

| Group per image | High first | Low first | Writes | Best `advance` split | Saving |
|---|---:|---:|---:|---|---:|
| TN `v` | 2 | 8 | 2 | Keep original for four callers, add low-first helper | 6 |
| TN `dirnames` | 2 | 0 | 0 | Replace original with high-first helper | 7 |
| TNDBG `v` | 4 | 11 | 2 | Keep original for writes, add both helpers | 21 |
| TNDBG `dirnames` | 4 | 4 | 0 | Replace original with both helpers | 15 |
| TNDBG `dirsectors` | 2 | 0 | 0 | Replace original with high-first helper | 7 |
| PMG cart `PM_BSize` | 0 | 2 | 0 | Replace original with low-first helper | 3 |

For example, [`Path`](../../../samples/tn/modern/TN.ACT#L211) and
[`DrawWinFrame`](../../../samples/tn/modern/TN.ACT#L276) are the only
callers of TN's outlined `dirnames` setup. Extending it adds seven bytes
once and removes seven twice. The two calls to `Print` stay in place.
A final jump to [`Print`](../../../samples/tn/modern/LIB.ACT#L296)
would save another four bytes on paper. Its loop, indirect reads and
call to `Putchar` fail the [returning-callee test](../../../src/mir6502/outline/sharing.rs#L554).

For TNDBG `dirnames`, pricing each pattern independently keeps the
old helper and credits only six bytes for the high reads. Taking both
removes all eight old users. Saving `4 × 7 + 4 × 3` caller bytes, spending
`22 + 18` on new helpers and reclaiming 15 gives **15 bytes**.
Any future selection should price the alternatives per global and
scratch pair before committing a group. If only one original user
remains, compare inlining its setup with retaining a body.

The separate `suffix` trial leaves each address call intact and calls
one eight-byte read helper across different globals. It saves
`4 × reads − 8`, costs 12 cycles on each affected execution and writes
the stack again. No measured helper nests a second call.

## The low-first cases

All 50 low-first reads at selected sites contain one or two direct
stores between the two loads. The [linked code](sites.csv) in
`SetWin` includes the following example.

```asm
        JSR Scale2
        LDA ($AC),Y
        STA global_s
        INY
        LDA ($AC),Y
        STA global_s+1
```

Moving only the first load into the helper removes two bytes per site
and costs 17 bytes for a separate helper. TN's eight reads fall one
byte short. Move `INY` as well and the cost becomes 18 bytes for three
bytes saved at each site. This gives `8 × 3 − 18 = 6`. The caller
still executes both stores and the second load in order.

```asm
        JSR Scale2ReadLowNext
        STA global_s
        LDA ($AC),Y
        STA global_s+1
```

The early increment works here because every crossed store is a
direct `STA` independent of Y and flags. No label, branch, access
through Y or flag consumer may intervene. The high load replaces N/Z
before any use. Preserve X, the pair and carry/overflow, including
the carry produced when the index is doubled and consumed by the base
calculation. [Emission](../../../src/mir6502/emit.rs#L6147) must know
that the scaled Y offset is already one. The high-first form instead
returns with offset zero, N/Z from the low byte and the high byte in X.
Both must retain the order of the base reads and each data read.

**Delaying the store changes a real data dependency.** The `delay`
experiment loads the low byte into X, reads the high byte into A,
then uses `STX` for the low stores. It passed the TN workload. In a
[directed test](check.py) of both `SetWin` windows with index zero
and `v = address(s) − 1`, the low byte was `$35` and the old high
byte was `$72`. The original store put `$35` into `s` before the high
read. The trial returned `$72`. This synthetic alias demonstrates why
a general rewrite needs disjointness and X liveness. It makes no claim
that TN normally sets up overlapping tables.

## How general is it?

The [typed inventory](mir.csv) found **224** scale-two materializations
using `ScaledIndirectIndexedY` in 27 images. This counts occurrences
across builds, including shared sources, before outlining. It excludes
other address strategies. The [diagnostic](probe.rs) recorded one
reason per site in the order below. All 62 instrumented outputs matched
the production XEX files byte for byte.

| First applicable check | Sites | Interpretation |
|---|---:|---|
| Different base | 80 | Outside the [global pointer recipe](../../../src/mir6502/outline.rs#L111), including fixed tables and locals |
| End of program | 21 | [Closed-end check](../../../src/mir6502/outline.rs#L276) failed, including both standalone PMG builds |
| Page one | 6 | MUSIC cartridge failed the program-wide stack observation check |
| Owner | 10 | Includes `Handle` with machine blocks and PMG's `PMMove` |
| Missing original call | 21 | Includes the two global-pointer reads in MrRobot's cart `Unpack` and TN's tail-only routines |
| Dominating call | 70 | Existing address helper eligible |
| Later call | 16 | Existing address helper eligible after linked fallthrough checks |

All **86** qualifying setups correspond to final helper calls by image,
routine, access kind and intervening store count. They comprise 28 exact
high-first reads, 50 low-first reads and eight writes. Every selected
pair is `$AC/$AD`. Both [PMG reads](../../../samples/toolkit/modern/PMG.ACT#L139)
are in `PMClear`. No new stack proof is assumed for other PMG routines.
The standalone difference arises at the final MIR block check, before
any word-read pricing. The two runtimes use the same tests.

## What blocks a production change

The [current stack proof](../../../src/mir6502/outline/stack.rs#L32)
covers capacity. Retain the original direct call and its exact
relocation as the witness. The proposed returning helpers reuse the
same call depth as the selected address helpers. That fact alone
cannot prove the new indirect accesses are safe.

The [page-one check](../../../src/mir6502/parameter_homes.rs#L34)
covers explicit storage and numeric observations. The
[recipe check](../../../src/mir6502/outline.rs#L178) covers the global
pointer **cell**. Neither bounds the word that this cell will point to.
With SP at `$01`, a synthetic `dirnames = $0100` and index zero, the
TN cart `Path` window read the address pushed by `JSR`. The original
and `high` layouts both gave `$3B5A`. Moving that site in `advance`
gave `$3B51`. Even after `RTS` the bytes remain in RAM. The experiment
uses ABI-owned stack slots to illustrate the limit of a capacity proof.
It does not demonstrate a fault in normal TN execution.

Under the [existing design](../../MIR6502_GENERALIZED_OUTLINING_DESIGN.md#L265)
require a proof covering the actual effective addresses, including both
lanes, carry from indices 128–255, page crossing and 16-bit wrap. A
sufficient conservative check would keep the complete accessed range
in known ordinary RAM outside page one in both layouts. TN selects
[panel tables](../../../samples/tn/modern/TN.ACT#L438) at runtime.
A declaration or one observed table address cannot exclude a later
reassignment, intervening call or aliased write. No such proof was
established in this audit.

If revisited, extend the typed address recipe and its measured span
in one block. Protect incoming edges, exact reads, scratch ownership,
original call witnesses and the current relocation and replay checks.
Keep the [single linked comparison](../../../src/mir6502/outline.rs#L660).
The measured reductions are too small to justify a new pointer analysis
or loosening the stack contract for this case alone.

## Verification

* MADS reproduced all six production controls and assembled every trial
  with LF and CRLF. All 32 images matched the byte model, including
  helper costs. Deferred storage moved with the end of the load segment.
* All 24 TN and TNDBG images passed the existing directory, panel, menu
  and copy workloads. Peak panel stack stayed at ten bytes. The
  [64-file panel timings](timings.csv) for `advance` changed from
  701,520 to 701,710 cycles on TN cart and 701,544 to 701,758 on
  standalone. Placement affects page crossings. The focused `advance`
  windows had identical cycle counts to their controls.
* [353,280 linked window runs](check.py) covered every selected read
  across the six images and their trial variants, all 256 byte indices,
  aligned and crossing tables and a word spanning `$FFFF/$0000`.
  Checks covered registers, flags, pointer bytes, logical access order,
  cycles, SP and stack guards. PMG coverage was limited to these
  windows. The CPU model does not check hardware bus dummy reads.
* These are MADS listing experiments with a read-only compiler probe.
  They do not exercise a production selector for extended recipes,
  relocation replay for that selector, interrupts or a full Atari system.
