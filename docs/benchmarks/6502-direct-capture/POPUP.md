# Why TN's PopUp costs four extra bytes

31 December 2026 · [Direct capture results](README.md) · [Branch storage design](../../MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md)
· [Implemented fix and measurements](../6502-scheduled-spills/README.md)

**The scheduled allocator can recover all four bytes using facts it
already computes.** It needs to follow the pointer passed to `Range`
and count only the spills that might still need storage. Fixing either
one alone leaves TN at 9,197 bytes. An isolated experiment with both
changes produced 9,193 bytes, the release size.

## What survives the call

[`PopUp`](../../../samples/tn/modern/LIB.ACT#L923-L964) saves the old
selection in `d` and passes **`@c`** to
[`Range`](../../../samples/tn/modern/LIB.ACT#L779-L796). The old value
must survive `Range`, `FindItem` and, on a hotkey, `Ord`. If the selection
changes, `PopUp` uses `d` to remove the old highlight. Its last use loads
the argument for the first `MoveMenuBar` in that branch.

| Use of `d` | Scheduled | Release |
|---|---|---|
| Save the old selection | `$380D  STA $2F41` | `$380C  STA $EF` |
| Compare with the new selection | `$385B  CMP $2F41` | `$3859  CMP $EF` |
| Pass the old selection in Y | `$3866  LDY $2F41` | `$3863  LDY $EF` |

Each absolute operand costs one extra byte. [PopUp grows from 245 to
248 bytes](ranges.csv) and the separate cell at `$2F41` costs one more.
Every other TN procedure matches release length.

## Why the allocator rejects `d`

1. **It loses the destination of two stores.** The generic SArgs helper
   copies the five incoming bytes into `$EA–$EE`. The pointer arrives in
   `$A3/$A4` and lives in `$ED/$EE`. The [scheduler](../../../src/mir6502/parameter_homes/cross_call.rs#L514-L529)
   has already checked that capture. The [forward analysis](../../../src/mir6502/analysis/known_callees/native_writes/formal_origins.rs#L190-L225)
   asks for a resolved helper while resolution is still pending. Even
   with the capture available, it treats comparisons in the loop as
   possible unknown writes. The [routine summary](../../../src/mir6502/analysis/known_callees.rs#L1156-L1176)
   already knows those comparisons use only flags. Sharing both facts
   traces the decrement and increment (blocks 5 and 10, operation 12)
   to the third argument. At this call the destination is `PopUp.c` at
   `$2F40`. The [other caller](../../../samples/tn/modern/TN.ACT#L1091)
   passes `@active.selected`, so the destination must be resolved per call.
2. **It reserves the last available byte.** With the writes bounded,
   `FindItem` and `Ord` still rule out `$E2–$E5`, and the SArgs frame
   rules out `$EA–$EE`. Only `$EF` can hold `d`. The [spill reservation](../../../src/mir6502/materialize/zp.rs#L444-L448)
   counts ten provisional slots in `Range` and takes all five available
   scratch bytes, `$E2–$E5` and `$EF`. Six slots (10, 20, 26, 44, 52, 70)
   belong to comparisons used only by their branches. Excluding those
   leaves four possible spills, which fit in `$E2–$E5`. Later cleanup
   removes even those four. The allocator can release `$EF` without
   anticipating that later cleanup.

## Controlled standalone runs

TN, MIR6502, `-O2`, origin `$2C00`. The release and scheduled controls
reproduced the [recorded images](images.csv) for `a33860a2` and
`357e95d8`. All probes used a separate copy of the scheduled compiler.

| Change to the scheduled compiler | Decision for `d` | XEX bytes |
|---|---|---:|
| None | Unbounded indirect write | 9,197 |
| Recognize the pending capture alone | Unbounded indirect write | 9,197 |
| Select eligible branches and prune spills early, alone | Unbounded indirect write | 9,197 |
| Share capture and flag facts with pointer tracking only | No free byte | 9,197 |
| Also exclude the proven comparison slots from the reservation | `$EF` | 9,193 |
| Recognize the capture and select eligible branches early | `$EF` | 9,193 |

The last two probes produced identical images. Each lowered 97 routines
with zero fallbacks. Their bytes differ from release at 152 positions.
As a negative control, dropping **all** spill reservations caused a
physical write conflict at `$EA`. Recovery lowered 194 routines and also
produced 9,193 bytes. Size alone would have hidden that failure.

The [menu VM harness](../../../tools/vm-runtime-tests/tests/support/tn_menus.rs)
normally simulates `Range`. A temporary copy supplied keys at `Getchar`
instead and ran the real `Range`. Its nine cases plus three more for
both limits and reversing direction passed on the controls and both
successful probes. Checks covered the returned key, lookups, highlight
sequence, arena and position restoration. Across the 12 cases the
scheduled control took 60,153 cycles. Early branch selection took
60,101, matching release in each case and saving 2–8 cycles per call.
These counts exclude the VM entry stub and use simulated input and drawing.

## Recommendation

Reuse [`Pending::capture`](../../../src/mir6502/runtime_contracts/invocation.rs#L65-L76)
in forward pointer tracking, as the [backward walk](../../../src/mir6502/analysis/known_callees/native_writes.rs#L427-L432)
already does. Compute [eligible branch sites](../../../src/mir6502/materialize/branch_storage.rs#L30-L72)
once for the current body and share them with the write summary, pointer
tracking and spill count. Keep the existing late rewrite, physical checks
and conservative handling of ambiguous slots or unmatched helpers.
This keeps the change local to MIR6502 and requires no new allocation trial.
