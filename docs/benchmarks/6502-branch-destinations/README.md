# Sharing nearby jump destinations in MIR6502

> **Historical evidence.** See the [follow-up results](release/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

26 December 2026 · `2a4ab863` · Atari 6502 · `-Os`
· [Production results](release/README.md)
· [Reproduction](REPRODUCE.md) · [62 images](images.csv) · [Linked sites](sites.csv)

**Recommend a size-only change to branch relaxation.** Let a conditional
branch reach an existing `JMP` to the same MIR block in the same routine.
Include branches that currently use two jumps. Keep outlined returns
separate. This scope saves **18 bytes in TN, 15 in TNDBG and 12 in
MrRobot** on each runtime. It needs no new helpers, stack traffic,
registers or pointer analysis.

The local experiment removed 58 jumps from 16 images. Ten were in the
32-image release matrix and six in the 30 additional builds. The other
46 images offered no saving. Several builds share sources, including
the benchmark suites. Count savings per program when deciding priority.

## Linked sizes

All columns after the current size show **total bytes saved per XEX**.
The [full results](trials.csv) include both runtimes and hashes.
Each column includes the scope to its left.

| Program | Current cart / standalone | Simple | Local, recommended | With shared endings | With direct shortcuts |
|---|---:|---:|---:|---:|---:|
| TN | 8,882 / 8,896 | 12 | **18** | 24 | 24 |
| TNDBG | 11,521 / 11,535 | 9 | **15** | 21 | 24 |
| MrRobot | 11,602 / 11,896 | 12 | **12** | 21 / 18 | 24 / 21 |
| Benchmark suite, full | 6,801 / 7,512 | 15 | **15** | 15 | 15 |
| Benchmark suite, compatible | 4,994 / 5,705 | 12 | **12** | 12 | 12 |
| Benchmark suite, nongraphics | 4,007 / 4,493 | 3 | **3** | 3 | 3 |
| PRINTF.DM1 | 2,241 / 2,692 | 9 | **9** | 9 | 9 |
| Lander | 7,335 / 8,335 | 3 | **3** | 3 | 3 |
| Boing | 6,133 / 6,853 | 0 | 0 | 0 | 3 |
| SORT.DM1 | 2,873 / 3,533 | 0 | 0 | 0 | 3 |
| SORT.DM2 | 2,065 / 2,486 | 0 | 0 | 0 | 6 |

The recommended TN images are **8,864 and 8,878 bytes**. The copy
arena starts 18 bytes earlier at `$5974` and `$5982`. These results
already include the recent [`ConvertRow` change](../../../samples/tn/modern/TN.ACT#L326).
The [indexed word read audit](../6502-indexed-word-reads/README.md)
found 13 bytes of further potential there with a new memory proof.
The two experiments used independent layouts. Their savings may overlap.

## Simple branches

A conditional branch can reach from −128 to +127 bytes relative to the
end of its two-byte instruction. The [current emitter](../../../src/mir6502/emit.rs#L4657)
already considers direct destinations and [forward branches that fit
after their own shortening](../../../src/mir6502/emit.rs#L608).
A distant target can still have multiple nearby jumps to it.

In TN cart [`Copy`](../../../samples/tn/modern/TN.ACT#L863), both
jumps below go to MIR block 7 at `$472B`. The branch at `$48EF` cannot
reach that block directly.

```asm
; Control
        BEQ continue_copy       ; $48EF
        JMP copy_loop           ; $48F1
continue_copy:
        ; ... find the next entry ...
        BEQ done                ; $48FC
        JMP copy_loop           ; $48FE
```

```asm
; Local trial
        BNE retry               ; $48EF, displacement +10
continue_copy:
        ; ... find the next entry ...
        BEQ done                ; $48F9
retry:
        JMP copy_loop           ; $48FB
```

On equality the first branch now falls through. Otherwise it goes
straight to the retained jump, bypassing the second test. The removed
three-byte jump saves one cycle on the original skip path and costs one
on the loop path in this layout. A taken branch across a page adds
another cycle.

There were **209** five-byte single-condition terminators of this exact
form. **68** could individually reach a matching jump. Only **50**
could be shortened together. For example, each jump in the example
could use the other. Removing both destroys the destination. Pin the
retained instruction as soon as a branch chooses it. Multiple branches
may use the same pinned jump.

## Why include both arms

When neither successor is nearby, the [eight-byte emission](../../../src/mir6502/emit.rs#L4640)
branches over a jump to the first successor and then jumps to the
second. Two TN cart sites interact in [`Handle`](../../../samples/tn/modern/TN.ACT#L1075).

| Original PC | Original action | Local trial |
|---|---|---|
| `$49AC` | `BNE` skips the jump at `$49AE` to block 71 | `BEQ` reaches the jump originally at `$49FC` |
| `$49FA` | `BNE` skips `JMP block71` at `$49FC` and reaches `JMP block41` at `$49FF` | Keep `BNE` and the pinned first jump. Branch to the jump originally at `$4A2C` and remove `$49FF` |
| `$4A4E` | `BCC` skips another jump to block 41 | `BCS` uses that same retained jump originally at `$4A2C` |

Those three deletions coexist. The second row removes a jump while
preserving branch polarity. The same choice works at `$4BFD`. This
explains the difference from the earlier **21-byte** estimate. That
scan considered removing the first jump of each pair. The `$49FC`
jump was already pinned. Allowing removal of the second jump recovers
another three bytes. Separating the two outlined returns in `Fnamecmp`
gives **18 local bytes plus six from a different optimization**.

The local trial saves 15 bytes in `Handle` and three in `Copy`. TNDBG
gets the same `Handle` changes. Its instrumented `Copy` has a different
layout. Across the suite, eight of ten double-jump terminators shrink.
All eight wins remove the **second** jump. The remaining two are in
MrRobot's `MoveEnemy`, where shortening an adjacent simple branch
already spends the opportunity. An exhaustive per-routine check found
no larger saving under the same local rules, allowing at most one
removal per conditional. The production selector need not search subsets.

## Which jumps are suitable targets?

* **34** local selections reuse the unconditional jump at the end of a
  MIR block. **24** reuse one arm of another conditional. Restricting
  targets to unconditional MIR terminators loses all savings in PRINTF
  and Lander. Every eligible jump is inside a block. Entering at the
  block label would execute other instructions. Bind a private label
  at the exact `JMP` opcode.
* Match the original routine, target block ID, empty edge arguments
  and final unbiased `Word16` relocation. A matching printed name or
  coincident address is insufficient. Verify both logical outcomes,
  the polarity of the condition and the new `Relative8` fixup. Keep
  direct branches first. Do not insert intermediate jumps.
* Preserve incoming references. The only internal reference removed
  with a second arm is its own skip branch. Protect retained jumps and
  exclude protected instruction ranges. In MrRobot cart `MAIN.Main`
  at `$5C1D`, the nearest matching jump at `$5C27` lies inside an
  [outlined ending](../../../src/mir6502/outline/sharing.rs#L530).
  The trial uses `$5C32` instead, for the same saving. Its final
  displacement is +16.
* Work from [terminator spans](../../../src/mir6502/emit.rs#L2580).
  Ignore branches generated inside ordinary operations, multi-flag
  conditions, machine code, calls, tail calls and pure-return reductions.
  `Handle` contains [inline assembly](../../../samples/tn/modern/TN.ACT#L1146)
  outside these spans. Excluding whole owners with assembly would remove
  all 15 bytes from `Handle` on each build. Preserve machine block bytes
  and their declared references. Reject unproved entries and exposed
  code addresses.
* Recompute private labels in each physical layout, including an
  outlined or rotated trial. Recheck signed reach from the final
  branch end, original target identity, fixups, entry references and
  placement. [Loop pricing](../../../src/mir6502/loop_layout/cost.rs#L265)
  must account for the actual paths and page crossings or decline a
  conflicting rotation. Keep the existing layout on failed replay.
  Measure additional emission probes before adopting a selector.
  The audit needed no compiler search to price individual sites.

## What to defer

The additional six TN bytes in `shared` come from
[`Fnamecmp`](../../../samples/tn/modern/TN.ACT#L164). At `$3A1D`
and `$3A28`, the conditional itself is already **two bytes**.
The next block consists of a jump to a retained return sequence in
`InputLine`. Two other blocks in `Fnamecmp` jump to the same sequences.
The listing experiment bypasses the redundant blocks. A production
change would have to preserve the outline group and its
[redirect verification](../../../src/mir6502/outline/sharing.rs#L507).
It cannot delete a redirect that the current proof expects to remain.

MrRobot gains nine more bytes on cart and six on standalone from this
extension. In `PlayTick` the proposed displacement is +124 on cart and
+133 on standalone after deleting the jump. Only cart fits. A nearby
match in `Support` is excluded because another edge enters the jump
block. The extra `combined` trial bypasses 12 more three-byte blocks
across the suite by branching directly to their shared endings.
That accounts for Boing and both SORT results. Neither extension is
necessary for the local scope.

## Cycles and verification

Keep this under `-Os`. On the 50 simple changes, the path through the
old jump costs one extra cycle at 46 sites and two at four sites.
The skip path saves one cycle at 49 sites and two at one site.
On the eight second-arm changes, five have identical costs on both
paths. Three add one cycle on the redirected path. In the
[Flames counter](../../../samples/benchmarks/bench/flames_pointer.act#L44)
the common path returns to the loop via the jump. This adds one cycle
on most iterations in the cartridge compatibility suite.

| TN workload | Cart control → local | Standalone control → local |
|---|---:|---:|
| 64-file panel, cycles | 701,520 → 701,544 | 701,544 → 701,580 |
| Swap, cycles | 1,044 → 1,044 | 898 → 898 |
| Copy with 256-byte arena, cycles | 39,607 → 39,608 | 38,809 → 38,810 |
| Copy with 512-byte arena, cycles | 263,964 → 263,962 | 261,456 → 261,454 |
| Peak panel stack, bytes | 10 → 10 | 10 → 10 |

* All 62 diagnostic XEX files matched their release controls and the
  [previous hashes](../6502-indexed-word-reads/images.csv).
* MADS reproduced **58 distinct artifacts** with LF and CRLF, including
  controls for the 22 affected images. All matched an independent
  reconstruction from the original bytes and relocation records at
  the original origin and after a `+$0200` move.
* [9,856 paired CPU runs](check.py) exercised the changed transfers in
  the actual linked images with all 64 N/V/D/I/Z/C combinations. Each
  pair reached the corresponding successor with identical flags, A,
  X, Y and SP. [Site records](sites.csv) include both cycle differences.
* All [18 TN and TNDBG variants](timings.csv) passed the maintained
  directory, panel, copy, menu and command dispatch checks. The VM
  stubs selected I/O and commands. The other programs received transfer
  checks only. These experiments do not establish end-to-end performance
  for those programs, a production compiler speed cost or the outcome of
  rerunning upstream selection after layout changes.
