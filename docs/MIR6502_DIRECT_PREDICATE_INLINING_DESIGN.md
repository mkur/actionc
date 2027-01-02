# MIR6502 direct branching on known return values

Implemented · 29 December 2026 · Modern Atari 6502 · Cartridge and standalone
· [Implementation plan](MIR6502_DIRECT_PREDICATE_INLINING_IMPLEMENTATION_PLAN.md)
· [Scalar leaf inlining](MIR6502_PSEUDO_MACHINE_CONTRACT.md#costed-scalar-leaf-inlining)
· [Boolean lowering](MIR6502_GENERALIZED_BOOLEAN_LOWERING_DESIGN.md#inlining-and-profitability)
· [Direct results](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#typed-direct-result-contract)

**If the result byte is known on each return path, evaluate the caller's
comparison at compile time for each path.** Route the inlined exits to
the selected caller destinations. Preserve the exact returned byte in
every required public result write.

The predicate belongs to the caller. A Boolean expression supplies two
known results, 0 and 1. A byte function or byte-sized enum function can
supply other constants on different returns. In both cases the compiler
can remove the common result join and test. Removing the public write
requires an independent proof.

Make this a choice inside the existing MIR6502 inline trial. Keep the
original function, ordinary call ABI, optimization goals and trial budgets.
There is no new source syntax, NIR operation, calling convention or option.

## Implemented scope

[Measurements and reproduction](benchmarks/6502-direct-returns/README.md)
cover the store-preserving build and the final compiler. The linked
byte and enum probes use 22 bytes for `Main`, including both public
writes. The hand-assembled examples below record the original design
estimates. The linked costs govern selection.

The [group matcher](../src/mir6502/materialize/inlining_direct.rs)
requires the inliner, peepholes and Boolean lowering to be enabled.
Each qualifying group gets one [observation proof](../src/mir6502/materialize/inlining_observation.rs)
on the current caller. The proof shares answers by successor within
that group, visits at most 512 program points and bounds call and
return contexts to eight levels. It checks direct native bodies and
all known continuations on outward returns. It stops at another
eligible byte leaf whose result could be omitted later.

The [cost walk](../src/mir6502/materialize/inlining_cost.rs) accounts
for one folded return when the emitter replaces a jump to an empty
return with an RTS. Require an exact one-instruction return and one
matching terminal path with the same ordered calls. Compare both
at entry to that RTS. Keep all other region and exit checks.

## A byte or enum example

```action
TYPE Color=ENUM [Red=3 Blue=9]
BYTE raw=$0600,result=$0601

Color FUNC Pick(BYTE x)
  IF x=3 THEN RETURN(Color.Red) FI
RETURN(Color.Blue)

PROC Main()
  IF Pick(raw)=Color.Red THEN result=5 FI
RETURN
```

The previous inliner expanded `Pick`. Both exits write their own byte
to `$A0`, then meet at `CMP #3`. We can decide the comparison while
cloning each return.

| Return | Initial write to `$A0` | Caller test | Destination |
|---|---|---|---|
| `Color.Red` | Store 3 | `3 = 3` | Assign 5 to `result` |
| `Color.Blue` | Store 9 | `9 = 3` | Return without the assignment |

The same program with `BYTE FUNC Pick`, `RETURN(3)`, `RETURN(9)`
and `IF Pick(raw)=3` generated identical `Main` instructions. SemIR
checks enum identity and conversions. [NIR](../src/nir/facts.rs#L162-L165)
represents the enum as an unsigned byte. MIR6502 works with
the typed byte operation and [declared result ABI](../src/mir6502/abi.rs).
It needs neither a list of enum members nor an assumption that all
possible input bytes name a member.

| `Main` at `$300E` | Bytes | Cycles for 3 | Cycles for the other 255 inputs |
|---|---:|---:|---:|
| Previous compiler, ordinary inlining | 28 | 32 | 25 |
| Hand-assembled direct branches, both stores retained | 24 | 28 | 20 |

The [retained B compiler](benchmarks/6502-loop-registers/README.md)
at `-O2`, origin `$3000`, gave the same first row on cartridge and
standalone. For the second row, keep the input load, first compare and
`BNE` to the blue arm. The red arm stores 3 at `$A0`, writes 5 to
`result` and jumps to a shared `RTS`. The blue arm stores 9 at `$A0`
and falls through to that return. A py65 check through `RTS` verified
all 256 inputs, the unchanged input byte, result sentinel, `$A0` and
stack balance in both versions. These savings compare two inline forms.
The selector must still compare the proposed form with the ordinary call.

## Why a single site grows

[`PLAY.Ladder`](../samples/mr-robot/play.act#L354-L355) returns whether a
byte equals `$16` or `$17`. Its six calls form three groups, one per caller.
The compiler retains the 18-byte function even if it expands a group.
A single site saves the call and its result handling, with no credit for
deleting the callee.

A complete filtered trace of the [full game](benchmarks/6502-loop-registers/README.md)
using the retained B compiler, standalone `-O2` at `$3000`, gives these
changes against the inliner's own baseline. The traced XEX matched the
image recorded at `71bf4eca`.

| Caller | Sites | Growth charged | Trial image change | Use in lowered MIR |
|---|---:|---:|---:|---|
| [`TryClimb`](../samples/mr-robot/play.act#L357-L360) | 4 | +60 B | +59 B | Pairs of results feed byte OR and AND before the test. |
| [`Jump`](../samples/mr-robot/play.act#L406-L410) | 1 | +9 B | +8 B | One equality test against zero, then a branch. |
| [`Walk`](../samples/mr-robot/play.act#L476-L477) | 1 | +12 B | +12 B | One equality test against zero, then a branch. |

The [selector](../src/mir6502/materialize/inlining.rs) charges the larger
of positive caller growth and positive image growth. All three groups
received `Uncertain` timing and were declined. Zero credited cycles in
this trace means the balanced proof stopped short of its threshold.
It says nothing about the actual speed of an expanded site.

The rejected `Walk` clone compares the tile, produces a byte on each
path, joins, stores A at `$A0` and branches on the resulting zero flag.
The explicit `CMP #0` has already disappeared. Removing another compare
cannot eliminate the value construction. The opportunity is visible
before expansion, while the call, result temp and branch are still together.

## What a direct branch buys

In the selected `Walk`, `floor` is already in A. The seven bytes starting
at `$6ACD` are `JSR Ladder`, `CMP #0` and `BNE done`. Even if both
outcomes must publish their byte, a direct expansion can do this.

```asm
        CMP #$16
        BEQ ladder
        CMP #$17
        BEQ ladder
        LDA #0
        STA $A0
        JMP MoveAcross
ladder:
        LDA #1
        STA $A0
done:
        RTS
```

If neither store is observable, target `done` from both comparisons
and drop both `LDA` / `STA` pairs. With short branches on one page, the
two forms have the following costs.

| Form | Site bytes | Cycles for `$16` | Cycles for `$17` | Other 254 inputs |
|---|---:|---:|---:|---:|
| Selected linked call | 7 | 27 | 30 | 30 |
| Direct, both stores retained | 16 | 10 | 14 | 13 |
| Direct, both stores proved dead | 8 | 5 | 9 | 8 |

These are local py65 measurements for all 256 inputs. Start at `$6ACD`
with A set to the input. Stop before the shared `JMP MoveAcross` or
`RTS`, excluding those instructions from both size and cycles. Use
the linked routine at `$6749` for the first row and hand-assembled
fragments at the same site for the other two. All reached the expected
destination with balanced stacks. The first two wrote the correct byte,
the last left a sentinel unchanged. Only the first row is compiler output.
Even the form preserving both writes saves 16–17 cycles in this example.
The fragment check cannot establish slot deadness or profitability for
the complete caller.

## Scope and ownership

SemIR and verified NIR keep the original eager operations, effects,
types and control flow. MIR6502 owns the expansion, result obligations,
machine liveness and profitability. Emission resolves the selected
branches and supplies actual instruction ranges. Never infer eligibility
from names, source text, block labels or the final instruction sequence.

Start with these requirements in [pre-materialization MIR](../src/mir6502/materialize/inlining.rs).

- Keep the existing [leaf census](../src/mir6502/analysis/leaf_routines.rs),
  caller checks, automatic and requested limits, and optimization switches.
  Require a direct native call with byte arguments under the existing
  scalar ABI and one bound scalar byte result at return offset zero.
  Exclude extra results, helpers, machine code, exposed entries and recursion.
- The call must end the block apart from one unsigned byte comparison
  with an immediate. Its result exclusively feeds that compare. The
  compare exclusively feeds the block's `BoolValue` branch. Require
  unique reaching definitions and distinct plain successors without
  edge arguments. Count uses in edges and terminators as well as operations.
- Preserve the prefix and capture every actual exactly once in order.
  Keep side effects and possible faults even if several exits choose
  the same destination. Require the existing caller and liveness proofs
  at the split and on both successors.
- Decide for the complete caller/callee group on the current accepted
  program. If any site needs a numeric value, has an intervening operation
  or fails the shape proof, use ordinary expansion for the group. In
  particular, keep `TryClimb` on its current path. Combining multiple
  calls across eager bitwise operations is a separate problem.

## Establish the byte at each exit

Support two sources of evidence. Both supply an exact byte and the
original result destination for every normal exit.

1. **Constant returns.** Use the existing acyclic leaf CFG. Each
   `Return` ends in exactly one store of a byte immediate to the declared
   result slot. Read the value from that exit's typed store. Accept
   `ConstU8` or a representable `ConstU16` in a byte operation. Keep
   internal branches, block arguments, parameter captures and computation
   in place. Repeated values and more than two distinct values are
   legal within the current body limits. For example, two successive
   tests and three returns use five blocks. That exceeds the four-block
   automatic limit and fits the eight-block `INLINE` limit.
2. **Boolean expressions.** A complete one-parameter comparison tree can
   have a single physical return containing a computed byte. Use the
   [Boolean proof](../src/mir6502/analysis/boolean_returns.rs) to expose
   its true and false paths with bytes 1 and 0. Keep its input, purity,
   evaluation order, depth and use checks. A single unsigned comparison
   over that same captured parameter and an immediate also supplies
   these two outcomes. Allow an exclusive, width-preserving byte move
   into the result store when all reaching definitions are proved.

Require complete coverage before expanding. A dynamic return on one
path, `RETURN(x & 7)`, an arbitrary byte identity function or a value
that would require general constant propagation stays on the ordinary
path. A singleton enum declaration alone cannot prove a return byte.
The scope covers a comparison and branch. Numeric consumers, a dynamic
comparison operand, wider or signed comparisons and multiway dispatch
remain separate opportunities.

## Route a known byte

Capture the original block, call position, operands in order, comparison
operator and successor IDs by typed identity. Evaluate the original
`MirCompareOp` for each returned byte using unsigned byte semantics.
Support `Eq`, `Ne`, `Lt`, `Le`, `Gt` and `Ge` with the literal on either
side. Check that the immediate fits a byte. Never truncate or infer
source-level legality. A truth test lowered to `Ne 0` uses this same rule.

| Caller comparison | Callee returns | Then edge | Else edge |
|---|---|---|---|
| `value = 0` | 0, 1 | 0 | 1 |
| `value # 0` | 0, 1 | 1 | 0 |
| `value = 3` | 3, 9 | 3 | 9 |
| `5 > value` | 3, 9 | 3 | 9 |
| `value < 10` | 3, 9, 255 | 3, 9 | 255 |

The comparison determines **where to go**. The returned byte determines
**what to write**. In the last row, both 3 and 9 reach the then edge.
If `$A0` is observable, those paths must still write different bytes.
Share a store block only for identical bytes, slot, destination
and live state at the same site. If every exit takes the same edge,
retain ordinary expansion. The current cost walk requires
matching exits and folding away an edge would need a separate proof.

## Building the candidate

For constant returns, reuse [`expand_planned`](../src/mir6502/materialize/inlining.rs)
to clone the body with fresh IDs. Replace each cloned return with a
jump to its mapped caller successor. Preserve its exact store in that
block unless the observation proof permits omission. Do not construct
the generic return-value continuation for this site.

For Boolean expressions, reuse the [tree traversal](../src/mir6502/materialize/boolean_returns.rs)
with the captured argument substituted for parameter reads. Preserve
leaf order and bypass only pure operations covered by the proof. Route
each computed outcome through a private store block when needed, or
directly to the mapped successor when its store is dead.

In both cases remove the caller's consumed comparison and branch.
Keep unrelated incoming edges out of store blocks. Never duplicate
the caller suffix or add a numeric join.

Keep the prefix and original entry ID. Emit ordinary typed comparisons
and branches at the current MIR phase. Leave flag selection and branch
relaxation to their existing owners. Allocate fresh IDs with checked
arithmetic. Preserve unrelated temps, live-ins and fixed reservations.
Record every new block against the original caller block in `origins`
and count the original call once in `sites_by_block`. Rebuild analyses
after mutation, validate temp flow, CFG and fused producer references,
and verify the candidate at `PreMaterialization`. A failed optional
rewrite leaves the input intact. Preserve mandatory diagnostics.

## When may a result write disappear?

The [inline contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#costed-scalar-leaf-inlining)
retains every ordinary public result store. **The exception applies only
to a proved unobservable byte store at a specialized inline exit.** Ordinary
calls and the emitted leaf keep their complete ABI. The [pointer scratch
policy](MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md) gives no exemption
for `$A0`. A single use of the logical result proves nothing about later
physical reads.

First retain the original result byte on every exit. For the shorter
form, start at the caller successor selected by that exit. Exits with
the same successor may share the read-before-definition check for the
same slot and context. Keep their distinct values until omission is
proved. Use the same
[read-before-definition rule](MIR6502_SARGS_DIRECT_STORES_DESIGN.md#reuse-physical-evidence)
as other omitted ABI-area stores. The existing SArgs decision itself
does not authorize this transformation.

1. Begin with the byte potentially different on that edge. Follow every
   reachable path until an independent definition covers it. Check reads
   before writes, including read-modify-write, implicit inputs, arguments,
   results, ordinary and volatile aliases and indexed ranges. An unknown
   pointer read that could overlap, an opaque effect or an uncovered
   transfer keeps the write. A possible write or clobber cannot end a path.
2. At a direct call, check incoming observations before crediting a
   [guaranteed result definition](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#guaranteed-definitions-on-return).
   A transparent call can pass the obligation through to its continuation.
   Include alternate exits and handlers. A declared result alone supplies
   no read or definition proof.
3. At a return, protect every promised output. If the byte can still
   differ, continue through every known caller continuation, including
   forwarding and tail calls. Require closed entries and complete coverage.
   An observable exit, escape, unknown caller or unresolved cycle keeps
   the store. Bound the walk and retain the write on exhaustion.
4. Check omissions together. No removed store, including one in another
   expansion, may serve as a killing definition. Start with evidence
   independent of placement and stable under subsequent inlining. Never
   borrow physical facts from another trial. If the proof would require
   later home placement, private alias evidence or a callee summary
   unavailable at this phase, keep the store. Do not start a new
   whole-program solve or speculate on a later cleanup.

This distinction matters even in the motivating example. `Walk` can
return immediately and [`MoveAcross`](../samples/mr-robot/play.act#L311-L315)
can return before calling `Horizontal`. A proof may therefore have to
reach [`PlayTick`](../samples/mr-robot/play.act#L532-L545) and account
for `Resolve`. `Jump` can also reach the pointer reads in
[`FlexSpring`](../samples/mr-robot/play.act#L385-L400). Do not promise
the eight-byte form for either caller. Record the first blocker per
outcome. If the needed evidence is expensive, measure the form with
stores before extending the proof.

## Profitability and compile time

Choose one form per group before the existing trial. Specialize known
returns when eligible, retaining every write the proof cannot remove.
Otherwise keep the current value expansion. A losing measured proposal
keeps the call. Do not try another expansion, enumerate subsets, add a
placement trial or alter the original function's retention.

- Share the shape check with the [growth estimator](../src/mir6502/materialize/inlining_cost.rs).
  Account for the capture, comparisons, branches, retained stores and
  transfers. Count the cloned body once per site and each distinct
  store block once. Preserve the cost of internal control flow.
  Credit only replaced instructions. Exclude the generic
  result transport credit when pricing a branch directly. Keep unknown
  estimates on the existing path. An estimate can only admit or decline
  a trial. Keep `INLINE` priority and the existing search limits.
- Compare linked bytes, occupied extent and cycles at the actual origin.
  Preserve region and exit correspondence, ordered calls and helper
  effects, surrounding-routine checks and branch reach. Use the
  [inline timing contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#costed-scalar-leaf-inlining).
  Include the original JSR, executed leaf and RTS. Count two cycles for
  untaken relative branches and three for taken branches. Report actual
  page crossings separately in [linked measurements](benchmarks/6502-inline-profitability/README.md).
  Pair unchanged regions and proved common mask tests. After a local miss,
  require a complete acyclic path proof, including every bypass.
- Apply the [common policy](MIR6502_OPTIMIZATION_GOALS_DESIGN.md#scalar-leaf-inlining)
  on both runtimes. `-Os` rejects image or occupied growth. `-O2` requires
  the balanced saving of four cycles per executed site on each path.
  `-O3` can accept growth for a proved speed gain within budget. The
  eight-byte example alone cannot establish a size win.
- Keep proofs local to the current program and generation. Recompute
  after an accepted change. Reuse the existing winner, replay and
  rollback mechanisms. Preserve the controls with inlining or Boolean
  lowering disabled. Add no public switch or global cache.

## Evidence required for adoption

- Exhaust all 256 byte inputs for the paired `Pick` examples, a single
  comparison and nested Boolean trees. Test all six unsigned relations,
  both operand orders, 0, 127, 128 and 255. Include repeated constants,
  three distinct returns, two different bytes reaching the same observed
  successor, a single unknown exit and a group with mixed consumers.
  Compare calls, ordinary expansion and the proposed form on cartridge and
  standalone. Check taken successors, ordered effects, argument read
  counts, live state, stack balance and all observable result bytes.
  Include shared destinations and multiple sites with different tests.
- Test explicit `$A0` reads on just one edge, after a caller returns,
  through a wrapper, before an independent overwrite and on a loop
  backedge. Include a call that reads before defining its own result,
  conditional writes, aliases, opaque code and two proposed omissions
  that would otherwise justify each other. Verify fallback and the
  original callable body. Cover distant branches and page crossings.
- Trace `Jump`, `Walk` and `TryClimb` separately. Report shape matches,
  retained stores and reasons, candidate charge, signed image change,
  linked cycles by exit and final decision. Compare with the
  [current results](benchmarks/6502-loop-registers/README.md) at all three
  goals for practice, the full game and both TN runtimes. Include a
  positive generic example and a previously accepted value expansion.
  Require no lost wins or unexplained extra materializations, emissions
  or compile-time regressions. Check frame budgets and font clearance.
- Keep the broader matrix and both PAL progressions in
  [consolidated release qualification](MIR6502_GENERALIZED_BOOLEAN_LOWERING_IMPLEMENTATION_PLAN.md#consolidated-release-qualification).
  If timing still blocks the direct form, use the measured reason to
  decide whether to improve the timing proof or skip futile trials.
