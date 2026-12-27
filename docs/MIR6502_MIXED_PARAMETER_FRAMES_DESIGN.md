# MIR6502 mixed parameter frames

Optimized MIR6502 selects a working home for each formal. A parameter whose
uses can be served by its incoming register keeps that register when another
parameter in the same routine moves to zero page. MIR6502 records this
decision in the existing parameter binding table.
[Parameter home selection](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#parameter-identity-and-location-roles) ·
[Implementation plan](archive/implementation-plans/mir6502/MIR6502_MIXED_PARAMETER_FRAMES_IMPLEMENTATION_PLAN.md)

## Plot7

`Plot7(BYTE x, y)` receives `x` in A and `y` in X. The selected baseline
saves `x` and reads it twice to compute the bitmap byte offset and mask. It
uses `y` directly from X to index `yLoc` and elides the capture store and
frame byte for `y`. The old selector offered ZP to both parameters. The
relocation check rejected that trial because `y` had no previous address.
[Plot7 source](../samples/logo.act#L99) ·
[Cross-call selection](../src/mir6502/parameter_homes/cross_call.rs#L273) ·
[Relocation check](../src/mir6502/parameter_homes/physical.rs#L176)

The mixed frame gives `x` a ZP byte and keeps the `yLoc` index in X until
its first use. The selected image now has 36 named ZP homes in both Atari
runtimes.
[Qualification results](archive/implementation-plans/mir6502/MIR6502_MIXED_PARAMETER_FRAMES_IMPLEMENTATION_PLAN.md#qualification-results)

## Binding and entry capture

The first slice covers ordinary internal Action ABI entries with direct
capture and proven register-only byte parameters. A mixed frame uses one
complete binding table keyed by `ParamId` within a `RoutineId`.

| Formal in `Plot7` | Incoming ABI lane | Working home | Entry capture |
| --- | --- | --- | --- |
| `x` | A | `MirParamHome::ZeroPage` | Store A to the selected byte |
| `y` | X | `MirParamHome::Registers([X])` | Consume X directly |

The caller supplies both arguments in their canonical ABI lanes. Capture
stores incoming bytes whose working homes require a copy. The binding table
is authoritative for a bound routine. A legacy `ParamAbiOnly` slot in the
selected executable is evidence of an elided cell. The trial represents the
same formal with a normal `Param` declaration and an explicit register
binding. A register binding has no address or storage symbol.
[Parameter binding contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#frame-and-storage-layout) ·
[Direct parameter capture](../src/mir6502/abi/param_capture.rs)

An SArgs descriptor captures the whole argument stream into a contiguous
frame. The per-formal choice in this proposal applies to direct capture.
The existing lane model also describes split words. This slice uses the
whole-byte register binding shown above.
[SArgs capture](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#decision)

## Selection and verification

1. In both the leaf and cross-call selectors, match each formal in the
   retained pre-capture input to its allocation in the selected executable.
   Offer memory promotion only to eligible formals with a selected memory
   home. Carry a proven register-only formal into a mixed candidate in its
   canonical incoming register. A missing address alone supplies no register
   proof. Use the direct-entry lane and the existing parameter availability
   proof to qualify the uses. If discovery cannot form a complete parameter
   binding table, keep the routine's selected parameter frame and continue
   considering eligible locals and other routines.
2. Reserve the selected ZP bytes before resuming materialization. Rebuild
   capture from the binding table and replay register forwarding. Each use
   of a register-bound value must have the correct value available on every
   incoming path, including across any intervening scratch use or call.
   The expanded body must contain no memory references to that formal.
3. Check physical relocation against both layouts for every memory-backed
   formal that moves. An explicit numeric observation of an old or proposed
   address still rules out the placement. A register-only formal contributes
   no relocation record. Accept the trial only if it passes verification
   and improves the emitted image under the existing cost check.

[Leaf selection](../src/mir6502/parameter_homes.rs#L111) ·
[Register availability](../src/mir6502/analysis/param_availability.rs) ·
[Trial acceptance](../src/mir6502/parameter_homes.rs#L317)

## Qualification

- Compile a focused fixture with a byte argument forwarded from X, a sibling
  argument with multiple uses, and an indirect store. Check both standalone
  and cartridge output for the mixed binding, the original call ABI, no
  capture or storage symbol for the X argument, and identical VM memory
  writes. Include an eligible home in a second routine to exercise acceptance
  of the rest of the batch.
- Exercise a clobber before the last register use, an address-taken
  parameter, and a numeric access that overlaps a real memory home. The
  register and relocation proofs must reject the unsafe placement.
- Compile `logo.act` through the normal selectors in both runtimes. Check
  that the relocation trial completes, inspect `Plot7` and its callers in
  the final layout, and record the accepted home count and image sizes.
