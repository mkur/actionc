# Mr. Robot direct parameter store audit

24 December 2026 · MIR6502 · [Scratch audit](../6502-sargs-observations/README.md) · [Baseline](../6502-break/README.md) · [Images](images.csv) · [VM measurements](ticks.csv)

**The current check is too conservative for these two entries.** In an
isolated experiment, writing A, X and Y directly into both frames saved
**11,724 cycles over 64 ticks** with four enemies and **eight bytes** on
each runtime. That is 1.65% of the total time, 2.42% of drawing time and
311 cycles off the busiest tick. The zero-enemy run made no captures and
took the same time.

I recommend a small additional proof confined to direct parameter stores.
The compiler already has useful evidence for every routine that reads these
three bytes in the candidate. Keep the staged fallback whenever the proof
cannot account for an observer.

## Why the two entries belong together

[`Compose`](../../../samples/mr-robot/machine.act#L143) takes three pointers.
[`DrawRow`](../../../samples/mr-robot/machine.act#L158) takes three bytes and
a word. Both receive the first three bytes in A, X and Y and the rest at
`$A3` onward. Both continuations allow the final accumulator to change.
`Compose` needs `CLV`. The [existing emitter](../../../src/mir6502/emit/sargs.rs)
handles both entries, including the remaining memory arguments and final Y.

| Direct stores allowed for | Compose | DrawRow | Cart bytes | Standalone bytes | Four-enemy cycles | Peak |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| Neither, current compiler | Staged unroll | Loop | 12,276 | 12,544 | 710,152 | 12,472 |
| Compose | Direct | Staged unroll | 12,280 | 12,548 | 700,776 | 12,228 |
| DrawRow | Staged unroll | Direct | 12,280 | 12,548 | 703,080 | 12,264 |
| Both | Direct | Direct | 12,268 | 12,536 | 698,428 | 12,161 |

The [selector](../../../src/mir6502/sargs/cost.rs) has a strict 57-byte
limit from the 45-byte generic helper and two six-byte calls with descriptors.
The current pair uses 33 + 17 bytes. Either single change lets the selector
spend 21 + 33 bytes. This explains why making only `Compose` direct also
speeds up `DrawRow`. Both direct copies fit in 42 bytes.

| Entry | Visits | Cycles per visit today | Direct | Cycles saved in entry |
| --- | ---: | ---: | ---: | ---: |
| Compose, ZP frame at `$E0–$E5` | 264 | 49 | 31 | 4,752 |
| DrawRow, absolute frame | 136 | 80 | 28 | 7,072 |

The entries saved exactly the predicted 11,824 cycles. Shrinking the
standalone image moved `shapes` from `$6170` to `$6168`. On 20 of 272
[shape increments](../../../samples/mr-robot/machine.act#L170), the low byte
now carried. Each extra absolute `INC` cost six cycles and the untaken
`BCC` saved one. That accounts for all 100 cycles outside the entries.

## What the compiler refuses

[`proof::direct`](../../../src/mir6502/sargs/proof.rs#L92) asks once for
the whole image whether `$A0–$A2` can change. [`RowReads`](../../../src/mir6502/late_cleanup/row_reads.rs)
checks physical storage and routine boundaries before asking which definition
a particular read consumes. The four selector inputs agreed across runtimes.

| Placement input | Objects covering A0 / A1 / A2 | First refusal |
| --- | --- | --- |
| 1 | 0 / 0 / 0 | `entry-or-return` on A0 and A1. A2 passes alone. |
| 2 | 6 / 6 / 4 | `physical-alias` |
| 3 and 4 | 9 / 7 / 14 | `physical-alias` |

The final counts include 26 distinct parameter or local storage records.
Some span two bytes. The general [invocation-home check](../../../src/mir6502/parameter_homes/observations.rs)
certifies nine and rejects 17 at an ABI boundary. Simply applying that
check to the current storage list would still refuse both entries.

## Can any read see a removed store?

### Recorded execution

I watched `$A0–$A2` after the complete copy at each entry. The first
subsequent access to **each byte was a write** in all four variants.
The [watchpoint counts](first-writes.csv) are per starting capture. One
overwrite can be the first write for several preceding captures.

| Starting point | First writer with staging | First writer with both direct |
| --- | --- | --- |
| After Compose | MoveBlock 138, Compose 63, DrawRow 63 | MoveBlock 264 |
| After DrawRow | Compose 136 | MoveBlock 136 |

This explains why the proof must examine the combined change. A later
staged capture often destroys the previous value. Those three writes
disappear too when the later capture goes direct.

### Other paths

I walked the [linked code](paths.csv) from the end of each direct copy,
following both branch outcomes, calls, tail jumps and matching returns
until the first access to each byte. There are four return contexts per
entry. `Paint` runs from `Show` or the main loop, and `DrawEnemy` makes
one ordinary call and one tail call to `DrawRow`. `Compose` has a single
caller. Early returns and frames without a status update matter because
the old byte can survive past `Paint`.

On both runtimes the possible first direct accesses were independent stores.

| Byte | Possible first writers |
| --- | --- |
| `$A0` | MoveBlock, SetBlock, Number, WaitBlank |
| `$A1` | MoveBlock, SetBlock, Number |
| `$A2` | MoveBlock, SetBlock, Number, PlayTick |

The linked block routines and the mapped cartridge entries at `$A7B3`
and `$A790` all begin by storing A, X and Y to the three bytes before
reading the caller's buffer. This order matters. A possible write in a
[call summary](../../../src/mir6502/runtime_contracts/library.rs) alone
cannot establish that it happens before a read.

I checked the remaining indirect sites against the sample. They address
the screen row table, pixels, glyphs, shape data, enemy tables and the
copy of `MACHINE.keys` passed to `PlayTick`. None targets a staging byte
under the sample's normal bounds. The walk checks direct operands, indexed
ranges and pointer cells. It does not derive arbitrary pointer targets,
model interrupts or prove behavior for other programs.

## A smaller compiler proof

The compiler need not repeat the instruction walk. In the joint candidate,
six application routines can execute a changed capture directly or through
other routines. They are `Compose`, `DrawRow`, `DrawEnemy`, `Paint`,
`Show` and `Main`. **None directly accesses the three bytes in that
candidate.** The [application inventory](native.csv) found 68 direct read
sites in 16 other routines, counting a read-modify-write as a read.
None of those routines calls a changed entry, even transitively.

The existing [physical entry analysis](../../../src/mir6502/analysis/known_callees/entry_inputs.rs)
reports no incoming observation of these lanes in any of the 16 readers.
I checked `MirAcyclicEntryAnalysis::new` and `observed_zp` in the proposed
image. Requiring a complete summary for every application routine would
still fail. Fourteen of 57 lack one, including `Paint` and `Main`.

A second check on the emitted instructions separated the cases. If facts
are discarded at every call, 27 reads lack a local definition even after
crediting verified results. Preserving independence across calls that cannot
reach either changed entry leaves three reads to explain by function results.
`MoveAcross` reads `$A0` after `Horizontal`. `Climb` reads it twice, each
time after `Ladder`. Both callees have a proved `$A0` result on every
normal return. Crediting those definitions accounts for all 68 reads.

### Recommended first implementation

1. Keep the existing frame, input, register, flag, stack and `$82–$85`
   checks. Try the existing direct proof first. On refusal, examine the
   proposed direct copies together, with their staging writes absent.
2. Find the affected routines by following callers backwards from the
   changed entries, including tail calls. For a first version, keep the
   staged fallback if an affected routine has a potentially observing read.
   Check call arguments and actual result uses as well as instruction
   operands. Retain the existing restrictions on unknown callers, indirect
   entries, unreviewed code and callbacks.
3. For an independent reader outside that set, require a current physical
   entry fact excluding the relevant incoming bytes. Check actual physical
   homes, explicit aliases, buffers and ABI outputs separately. Verify any
   provider exemption against the selected implementation and call site.
   An absent summary cannot clear a possible observation. A routine with
   no relevant observation needs no blanket certificate.
4. Use this evidence only for deleting the three staging stores. Revalidate
   the combined candidate with the final map and all prior placement
   decisions in [selection and replay](../../../src/mir6502/sargs/selector.rs).
   Keep the shared row-address proof unchanged. A failure should leave the
   current staged choices available.

Test a caller that reads a staging byte after a callee returns, a tail
call, one branch missing a definition, a real ABI result, an overlapping
numeric buffer, an escaped entry and a pair of simultaneously removed
captures. Validate the general proof on both runtimes before relying on
the sample result.

## Measurement scope

I used a detached tree at `ea2eaa93` with the pending compiler changes,
including the FPP scratch fix. I built release MIR6502 images at `$3000`
from [the practice program](../../../samples/mr-robot/main.act) with module
path `samples/mr-robot/practice`. Both stock XEX hashes matched the
[recorded selection baseline](../6502-break/matrix.csv).

The three experimental variants assumed only the `$A0–$A2` deletion
condition during selection and replay for the indicated entries. The
ordinary cost model chose the forms. All four placement attempts per
variant and runtime passed the remaining checks. These experimental images
are measurement controls. The repository compiler has no bypass.

The [practice driver](../6502-codegen-refresh/practice.py) ran the
[64-tick test](../../../tools/vm-runtime-tests/tests/mr_robot.rs) with zero
and four enemies. I added VM watchpoints and recorded instruction addresses
for the first-access check. Each run checked stack balance and compared
320,576 bytes of player, enemy, room and display state tick by tick with
the corresponding stock run. Runtime measurements are standalone only.
The screen at `$A000` overlaps cartridge ROM. Cartridge evidence covers
linked code, sizes and the two mapped block entry sequences.
