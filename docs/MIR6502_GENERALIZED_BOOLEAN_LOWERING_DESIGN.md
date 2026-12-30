# Generalized Boolean expression lowering in MIR6502

Implemented · 29 December 2026 · Modern Atari 6502 · Cartridge and standalone
· [Focused results](benchmarks/6502-boolean-lowering/README.md)
· [Implementation plan](MIR6502_GENERALIZED_BOOLEAN_LOWERING_IMPLEMENTATION_PLAN.md)
· [Condition model](MIR6502_PSEUDO_MACHINE_CONTRACT.md#condition-model)
· [Existing Boolean returns](benchmarks/6502-boolean-returns/README.md)
· [Optimization goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#common-optimizations)

**Compute one Boolean byte for a whole expression.** When a tree of
comparisons is safe to evaluate with branches, route each test to the next
required test or to a shared true or false outcome. Produce exactly one
`0` or `1` on the path taken. Keep a direct branch when control flow is
the only consumer.

Extend the existing return optimization to byte assignments, `LET` bindings
and values passed to an inline continuation. Preserve Action! evaluation
order, bitwise results, observable reads and writes, and the result ABI.
This is a local MIR6502 choice. It requires no language change, NIR
operation, calling convention, public option or additional linked trial.

## Why generalize

The [return optimization](MIR6502_PSEUDO_MACHINE_CONTRACT.md#shared-boolean-returns)
reduced `PLAY.Ladder` from 47 to 18 bytes and `ROOM.Known` from 293 to 54.
It originally recognized a comparison tree followed by a byte result store
and `Return`. Assignments to locals and inline copies lost that opportunity.

Two adjacent bindings in [AUDIO.Movement](../samples/mr-robot/audio.act#L64-L72)
illustrate the problem.

```action
LET direction=PLAY.robot.moveDir & PLAY.HorizontalMask
LET ladder=PLAY.floor=ROOM.Cell.LadderL OR PLAY.floor=ROOM.Cell.LadderR
LET walking=direction=PLAY.StickLeft OR direction=PLAY.StickRight
```

In the [direct-variant release build](benchmarks/6502-direct-variants/README.md)
the full standalone `-O3` listing at `$3000` spends 49 bytes on each of
`ladder` and `walking`. The ranges are `[$8ADD,$8B0E)` and
`[$8B0E,$8B3F)`. Each comparison stores a separate byte into a spill.
The code reloads the first byte, combines it with the second using `ORA`
and stores the result. Both bindings are in the same MIR block. The first
reads an ordinary global and the second reads a local. Later code reads
`walking` in more than one place, including a call to `AUDIO.Teleport`.

The listing census below counts a conditional branch choosing two
immediate loads of zero and one, each stored to the same spill, with
a jump over the second arm. Counts agree at `-Os`, `-O2` and `-O3`.

| Image | Individual comparison results with this shape |
|---|---:|
| Mr. Robot practice, standalone | 13 |
| Mr. Robot full, standalone | 16 |
| TN, cartridge or standalone | 0 |

Five occurrences are in `AUDIO.Movement`. Four belong to the two bindings
above. This count measures a particular instruction sequence. Eligibility
and savings require a separate check of the typed expression and consumers.

## Semantic boundary

[SemIR](SEMANTIC_INVARIANTS.md#typed-nodes) owns the distinction between
a condition and a value expression. NIR records the typed operations,
effects and control flow. MIR6502 may use branches to compute an eager
value only when every operation skipped is unobservable and cannot fault.
Emission writes the selected instructions and resolves their layout.

Two independent proofs are essential.

1. **The bits agree.** Modern comparisons produce exactly byte zero or
   one. Byte `AND` and `OR` preserve that property when both operands
   have it. A nonzero byte can have any bit pattern. For example, with
   `fire = 2` and `held = 0`, `fire AND (held=0)` yields zero even
   though both operands are nonzero. Keep the bitwise operation in
   [PLAY.Walk](../samples/mr-robot/play.act#L456) unless the input range
   is independently proved. A mask such as `stick & StickDown` needs
   its explicit comparison with zero.
2. **The observations agree.** Even two canonical comparisons can read
   hardware, make calls or fault. A true left operand of a value `OR`
   cannot suppress a required right-hand read. Keep calls, machine
   blocks, volatile accesses and barriers, indirect or indexed reads,
   checked projections, runtime helpers and possible faults outside
   every bypassed region. An already evaluated byte may be used if its
   producer stays in the original prefix and runs exactly as before.

Keep a failed proof on the existing eager path. Do not recover intent
from source spelling, listing labels, block names or a callee's name.

## What qualifies

Start with a contiguous tree in one original block. The input is one
stable byte, as in the two bindings and `Ladder`. This restriction makes
it possible to check every input value and bound code growth. It still
admits mixed trees such as `(x>=lo AND x<=hi) OR x=extra` when the bounds
are byte constants.

- Require at least two unsigned byte comparisons against byte immediates.
  Internal operations are byte `And` or `Or` with no carry input and
  ignored carry output. Keep the matcher's depth limit of 64. Leave signed,
  word, REAL, arbitrary masks, arithmetic combinations and multiple
  independent inputs on their current paths.
- Walk definitions backward in evaluation order as in the
  [return matcher](../src/mir6502/analysis/boolean_returns.rs).
  Every removed intermediate has one reaching definition and exactly
  its expected use, including terminators and edge arguments. Require
  adjacent operations. A shared subtree, escaping intermediate or
  intervening operation ends the proof.
- Distinguish the **input** and the **root result** from those private
  intermediates. Repeated reads of one already captured byte are legal.
  The root may feed more than one use if one replacement definition
  reaches exactly the same uses. No path may bypass its definition.
  Preserve unrelated live temps and all incoming block arguments.

| Input form | Evidence required at the rewrite |
|---|---|
| Parameter or local | Exact routine, storage ID and offset, one in-bounds scalar byte and compiler-controlled backing. Use the existing [source object checks](../src/mir6502/analysis/storage_ownership/source_objects.rs). A local binding's spelling or immutability alone is insufficient. |
| Ordinary global | Same global ID and offset on every read. Require ordinary backing, a known scalar byte extent, ordinary nonvolatile loads and no possible intervening write. Reject absolute or alias backing, descriptors and uncertain access facts. |
| Previously captured byte | Same virtual temp and lane with a unique available definition dominating every test. Retain the producer and its effects. Permit exclusive width-preserving moves from this capture, as introduced by [inlining](../src/mir6502/materialize/inlining.rs). |

Accept an adjacent typed load or the equivalent direct byte read folded
into a compare. A direct `MirValue::PointerCell` reads the named byte.
An address that dereferences a pointer has different effects. Verify
the exact storage identity in either representation. The current
`ObjectAddressControl` only certifies locals and parameters. Check
global backing separately from typed program facts. Keep the existing
return proof valid for its current inputs.

## How to deliver the result

Reuse [the comparison tree](../src/mir6502/materialize/boolean_returns.rs)
and [byte comparison branches](../src/mir6502/materialize/compare_branch.rs).
For `a AND b`, true from `a` enters `b` and false reaches the false
outcome. For `a OR b`, false enters `b` and true reaches the true
outcome. Preserve leaf order. There is one test per leaf, two outcomes
and at most one new continuation per expression.

| Consumer | Selected form |
|---|---|
| Existing direct byte return | Retain the proven constant stores to the declared ABI result slot and the two returns. |
| Assignment, binding or inline result | Pass a constant byte from each outcome to a common continuation using the existing MIR block argument mechanism. Bind the original root temp there. Keep the original store, remaining operations and terminator in that continuation. |
| Branch with no other use | Preserve existing compare/branch fusion. When the complete tree exclusively feeds a proven zero test, wire its outcomes to the original successors with the correct polarity. Decline if edge arguments or flag obligations cannot be retained. |

For `walking`, the intended control flow is shown below. The continuation
uses the same byte type and destination as the original binding.

```text
entry     test direction = 4       true → yes       false → second
second    test direction = 8       true → yes       false → no
yes       jump join(1)
no        jump join(0)
join(v)   store walking = v
          continue with the original motion dispatch
```

Use the same [merge lowering](../src/mir6502/materialize/block_args.rs)
as a single comparison value. A store after the join evaluates its
address and writes once in the original order, including when source
and destination are the same byte. Avoid sinking the expression into
later uses of `walking`. They must see the value captured at the binding.

With one absolute input load, two immediate comparisons and branches,
two immediate result loads, a short branch to a shared absolute store
and that store, `walking` could take 20 bytes. This estimate assumes
register reuse and short branches. The actual merge may still spill.
Measure the linked result before assigning any savings to the rewrite.

## Where to perform the rewrite

Keep the existing [pre-home ordering](../src/mir6502/materialize.rs).
Ordinary branch consumers and dedicated call predicate handling run
first. Select whole trees before generic comparison value expansion
creates a separate merge for each leaf. Lower new block arguments with
the existing pass. Preserve the current return path and the disabled
peephole path.

Separate the cheap test for a possible tree from the test for an ABI
return. Today the latter also gates the collection of private inputs
and informs the inline estimator. A routine containing only assignments
must get its input facts, while the estimator must still distinguish an
actual return. Keep both paths behind the existing Boolean optimization
switch so a disabled run provides the generic control.

Discover candidates once per routine from an immutable, verified
[pre-home analysis](../src/mir6502/rewrite/context.rs). Build this snapshot
only when the cheap test succeeds. Select maximal disjoint regions.
Rebuild each original block in source order so the continuation
of one tree can contain the next tree. Preserve the original entry ID,
parameters and prefix. Emit each intervening operation and the final
suffix exactly once. Reserve fresh IDs with checked arithmetic.

At each split prove that changed A, X, Y and flag values are dead or
preserved through the continuation. A check at the old terminator alone
cannot justify a split before a live register use. Rebase any surviving
`FusedCompare` producer reference to its new block and operation index.
Keep flag producers and consumers together or decline. Validate the
candidate CFG, temp flow, edge widths and machine state before committing
the batch. A failed candidate leaves the original routine intact.

The [prefix reuse key](../src/mir6502/materialize/prefix.rs) already
includes the private parameter inventory. Extend its exact comparison
to every new program-level input fact used by selection, including local
exposure and global backing. A changed fact must prevent reuse even
when the routine text is identical. Keep site proofs local to their
routine generation. Recompute them for changed inline clones.

## Inlining and profitability

An inline copy of [PLAY.Ladder](../samples/mr-robot/play.act#L354-L355)
loses the terminal `Return`. The clone may still write the public
`$A0` slot and pass the same result to the caller. The initial CFG pass
can already have lowered that edge argument to a move. Match the current
def-use graph. The shared result must satisfy both uses, including a
remapped caller temp in a straight-line splice. Keep the result store
unless an independent ABI proof authorizes its removal. Never duplicate
the caller suffix or reevaluate the actual argument.

The [direct branch expansion](MIR6502_DIRECT_PREDICATE_INLINING_DESIGN.md)
treats 0 and 1 as two known exits. It also covers literal byte and enum
returns. Routing each exit to the caller's destination and removing its
public result store require separate proofs. With exclusive comparisons,
`Jump` and `Walk` now use this form in the linked trial. The four results
in `TryClimb` still feed eager byte operations. The
[linked measurements](benchmarks/6502-direct-returns/README.md)
show why all three groups keep the calls.

In the [practice measurements](benchmarks/6502-direct-variants/README.md#where-the-time-went),
the `-O3` proposals for `TryClimb`, `Jump` and `Walk` grew by 192,
55 and 48 bytes and were rejected. At `-O2` the former
[inline estimator](../src/mir6502/materialize/inlining_cost.rs)
priced the loss of the shared returns and rejected these groups early.
The [revised estimate](benchmarks/6502-boolean-lowering/README.md#inlining)
admits all three groups for measurement at every goal.

Retain the conservative estimate unless the estimator proves the template
and every dynamic byte capture and result use in the group. Recheck the
expanded tree before lowering. Price the continuation, ABI store,
argument capture, moves and branches. A cheap standalone return does
not predict the size of its inline copy. Preserve the existing group
budgets, final linked size and cycle checks, and explicit `INLINE` policy.
Record newly attempted groups even when they lose.

**Use the common pipeline for proven size and speed wins.** Apply the
same legality rules to `-Os`, `-O2` and `-O3` on both runtimes. Qualify
the bounded shapes against generic expansion, including the longest
path, branch reach, page crossings and spill costs. If a form trades size
for cycles, use the [existing goal policy](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#choosing-between-legal-candidates)
or keep the current lowering. Add no per-expression whole-program
measurement, nested search or extra inlining pass.

## Evidence required for adoption

- Compare the original eager result with the selected path for all 256
  input bytes. Cover all unsigned relations, constants at 0 and 255,
  nested AND/OR, repeated tests, same-byte replacement, adjacent trees,
  multiple root uses and a live suffix. Verify the existing return
  controls for `Known` and `Ladder`.
- Exercise calls with visible effects, volatile reads, masks with values
  2 and 255, invalid addresses or backing, shared intermediates, live
  registers and flags, fused compares, joins, loops and exhausted IDs.
  Verify fallback, read counts, store order and both result channels
  of an inline clone. Check exact reuse against a fresh run after changing
  an input's exposure or backing.
- Separate the effects of value lowering and inlining. Compare the current
  compiler, generalized lowering with unchanged inline decisions, and
  generalized lowering with updated estimation. Record candidates, selected
  trees by consumer, leaves, rejection reasons, spills, routine and image bytes, path
  cycles, placement, materializations, emissions and median compile time.
  Count an inlining win only when the existing selector accepts it.
- During implementation, measure practice and full Mr. Robot and both
  TN runtimes across all three goals. Inspect both `Movement` bindings
  and all three `Ladder` callers. Check [VM execution](../tools/vm-runtime-tests/tests/mr_robot.rs),
  sound, transport behavior and the work-font boundary. Report the gap to
  250 lines/s separately from generated-code gains.
- At [consolidated release qualification](MIR6502_GENERALIZED_BOOLEAN_LOWERING_IMPLEMENTATION_PLAN.md#consolidated-release-qualification),
  run the [release corpus](benchmarks/6502-release-quality/cases.csv)
  across all three goals and both [22-room PAL progressions](../samples/mr-robot/README.md#build-and-test).
