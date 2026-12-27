# MIR6502 implementation plan for Boolean expression lowering

23 December 2026 · Implemented · Baseline `234bd31d` · [Generated results](../../../benchmarks/6502-boolean-returns/README.md#generated-results)

**Compute the Boolean result once, at the return.** For a tree of
comparisons on one stable byte parameter, branch from each comparison
to the next required test or to one of two shared exits. The exits
return exactly 1 and 0. Keep the original Action! expressions readable.

Start with direct BYTE returns. Both measured opportunities fit this
case, and the return already provides a destination for the result.
Assignments, arguments and arithmetic consumers would need a merge and
separate profitability evidence. Commit each of the five slices below
with its tests. Keep the change in MIR6502.

## Implementation outcome

The optimized backend now selects both functions. The proof accepts a
private parameter load either as a separate instruction or folded into
the comparison. A long expression exposed two additional problems.
We corrected unknown N/Z handling after a register store and preserved
parameter availability across an identical reload. Automatic inlining
also accounts for the cost of recreating a numeric result when a copied
return jumps to a continuation. See the [machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#condition-model)
for eligibility and the [measurements](../../../benchmarks/6502-boolean-returns/README.md#generated-results)
for the effect on callers.

## Evidence from Mr. Robot

[Known](../../../../samples/mr-robot/room.act#L40) tests membership in a set of
values and ranges. [Ladder](../../../../samples/mr-robot/play.act#L291) tests two
enum values. The first builds eleven comparison values and ten bitwise
results. The second builds two comparison values and one bitwise result.
The [current expansion](../../../../src/mir6502/materialize/compare_branch.rs)
gives each numeric comparison its own true, false and merge blocks.
The listing stores the intermediate bytes, reloads them and combines
them with AND or ORA.

I measured three source variants in an isolated checkout. The first
control repeats the [earlier audit](../../../benchmarks/6502-codegen-refresh/README.md#image-size)
with a separate early return for each accepted range or singleton in
Known and for Ladder's first equality. The second uses the entire
original expression as one IF condition with a true return of 1 and a
final return of 0. Only those two functions changed in the copies.

| Source | Known bytes | Ladder bytes | Cart XEX | Standalone XEX | Ladder cycles in 64 ticks |
|---|---:|---:|---:|---:|---:|
| Original expressions | 293 | 47 | 12,591 | 12,937 | 5,760 |
| Separate early returns | 89 | 23 | 12,358 | 12,704 | 2,688 |
| Shared returns | 54 | 18 | 12,332 | 12,678 | 2,560 |

The shared exits save **259 bytes per image**. The two procedures shrink
by 268 bytes together. In the trial, `PLAY.Jump` grows by 14 bytes when
it inlines Ladder, and five bytes disappear outside the procedure spans.
Measure the whole linked file as well as each routine.

Reproduce with release `actionc-emit`, modern profile, MIR6502, origin
$3000, `samples/mr-robot/main.act` and the matching `practice` module
path. Assemble each listing with MADS. In py65, call each procedure
with every byte in A, poison $A0 before entry and check A, $A0 and SP
after RTS. All three variants passed on both runtimes. Known accepts
0–6, 8, 11–15, 17–26, 32–39, 43, 44 and $90. Ladder accepts $16 and $17.

The [standalone practice driver](../../../benchmarks/6502-codegen-refresh/practice.py)
passed both 64-tick runs. With shared exits, play fell from 294,768 to
291,568 cycles without actors and from 355,463 to 352,263 with actors.
Drawing was unchanged. All **3,200 cycles** saved in each run came from
Ladder. Known runs outside this interval. These are source experiments
and CPU measurements. Measure compiler output independently before
enabling the optimization.

## Semantic boundary

The [language contract](../../../bugs/COMPARISON_VALUE_MATERIALIZATION_GAPS.md#language-boundary)
makes comparison values canonical bytes. On 0 and 1, bitwise AND and OR
produce the same result as conjunction and disjunction. This proves the
result value. **Skipping work also requires a proof that the skipped
operations are unobservable.**

Value-context AND and OR evaluate both operands eagerly. A call in the
right operand must still run even if the left comparison decides the
result. A mask such as `(x<y) OR 2` must still produce 2 or 3. Preserve
the existing handling of conditional AND and OR, single comparisons,
call arguments and compatibility diagnostics. Leave SemIR, NIR, the ABI,
emission and both sample sources unchanged.

## 1. Capture the baseline and lock down evaluation

* Add small modern Action! cases for a pair of equalities, an inclusive
  range, disjoint ranges and both nestings of AND and OR. Include a
  byte-backed enum and a case where changing the grouping changes the
  answer. Use independent expected sets over all 256 inputs.
* Extend the [comparison VM tests](../../../../tools/vm-runtime-tests/tests/comparison_values.rs)
  with ordered call counters, a call that changes a later input, two
  observable reads, a noncanonical mask and a conditional counterpart.
  Check result bytes, access order and counts on cart and standalone.
* Save the typed MIR at entry to comparison value expansion, selected
  listing and image sizes for the original practice build. Follow the
  winning trace through inlining. Record homes, spills, procedure spans
  and compiler work. Keep the two source controls reproducible in
  temporary copies.

Exit when the unmodified compiler passes the semantic tests and the
trace accounts for the thirteen intermediate comparison results.

## 2. Prove a complete return tree

* Add a cheap check for a final byte store followed by `Return`. Match
  the routine's declared scalar byte result and the exact ABI result
  destination. An unrelated store to $A0 cannot establish a return.
* Walk backward from the stored temp through a contiguous suffix of one
  block. Require at least two unsigned byte `MirOp::Compare` leaves.
  Each compares its own direct byte load of the same `MirMem::Param`
  and offset with a byte immediate. Accept all six comparison operators.
  Internal nodes are byte `MirOp::Binary` AND or OR with no carry input
  and ignored carry output. Prove canonical values from these definitions.
* Use the [pre-home snapshot](../../../../src/mir6502/analysis/prehome.rs) to
  check unique definitions, exact uses including edges and terminators,
  order and liveness. The parameter may be read repeatedly. Each load
  temp and Boolean temp must be private to its one consumer. Require
  source-order leaves and account for every operation in the suffix.
  Preserve the prefix and reject live machine state that the new
  branches would clobber.
* Require ordinary stable parameter storage with no observable reads
  or changes between tests. Reject unknown bindings, address escapes,
  calls, machine blocks, writes, volatile or absolute reads, pointer
  accesses, other memory, traps and intervening operations. Reject
  shared subtrees, casts, signed or wider operands, XOR, arbitrary byte
  leaves and partial matches. Use typed identities throughout.

Test discovery without mutation, including rejected near misses and
stale proof sites. Use a bounded or iterative walk and avoid building
routine analyses when the cheap check fails.

## 3. Lower proven trees to two shared exits

Build a complete replacement before editing the routine. Give every
node a true target T and a false target F. Wire the tree from its root
while laying out leaf blocks in their original order.

| Node | Left targets on true / false | Right targets on true / false |
|---|---|---|
| `left AND right` | entry of right / F | T / F |
| `left OR right` | T / entry of right | T / F |

* Keep the original block ID, incoming edges, parameters and prefix
  for the first test. Use fresh typed block IDs for subsequent tests
  and both exits. Give each leaf its original parameter load and use
  [`materialize_byte_compare_branch`](../../../../src/mir6502/materialize/compare_branch.rs)
  for the flag producer and branch. Preserve grouping. Avoid duplicating
  tests or flattening mixed operators.
* Each exit performs the original result store with a constant byte
  and returns. Exactly one result store executes per path. The incoming
  parameter and the result can share $A0. Finish all needed comparisons
  before writing the result. Leave register forwarding to the existing
  parameter and home passes.
* Follow the [atomic predicate rewrite](../../../../src/mir6502/rewrite/predicate_abi.rs)
  for validation and application. Reject stale or incomplete plans
  without changing the original block. Verify the resulting CFG and
  discard invalidated analysis facts.

Test the graph and its truth table, including an AND nested inside OR,
the converse, multiple return sites and thresholds 0, 127, 128 and 255.
Exercise the existing flag fallback for `<=255` and `>255` without
wrapping the immediate. Check that the selected tree has no intermediate
Boolean stores or merge parameters.

## 4. Integrate before comparison value expansion

* In [`run_prehome_canonicalization_group`](../../../../src/mir6502/materialize.rs),
  run after branch consumers and `carry_predicate_into_abi`, immediately
  before `expand_compare_value_consumers`. Keep that expansion and
  normal block argument lowering as the fallback. Gate the rewrite on
  `enable_peepholes` and an initially disabled internal switch in
  [`Mir6502Config`](../../../../src/mir6502/passes.rs).
* Record candidates, selections, leaves replaced and rejection reasons
  in the existing statistics. Count the winning transformation once.
  Keep work linear in the matched tree. Add no per-tree program clones,
  placement retries, materializations or trial emissions.
* Inspect the final listing. In the shared-return control A still holds
  the parameter across the CMP instructions. Each exit loads one
  constant, stores it to $A0 and returns. If the generated form reloads
  the parameter, trace the first lost availability fact before changing
  any register policy. Preserve the normal home when A is unavailable.
* Test both switches independently, both runtimes, an inlined caller,
  an input sharing the return slot, long branches and multiple eligible
  sites. Run the [direct comparison](../../../../tests/mir6502_direct_comparisons.rs)
  and [materialization](../../../../tests/mir6502_materialization_gap.rs) targets.
  Document the proof and fallback in the
  [machine contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#condition-model).

Exit when the disabled build and rejected cases retain their baseline
output, both original functions select with the switch on, and each
has two terminal result paths with no intermediate Boolean spills.

## 5. Qualify and enable

1. Compare generated code with the switch off and on for the original
   sources. Repeat the exhaustive byte, ABI and ordered-effect checks
   on cart and standalone. Run the [Mr. Robot VM tests](../../../../tools/vm-runtime-tests/tests/mr_robot.rs)
   including both practice scenarios. Preserve state, pixels, stack,
   cycle totals and peak checks. Report play, draw and peak separately.
2. Aim for 54 and 18 procedure bytes, 259 fewer XEX bytes on each
   runtime and 3,200 fewer standalone play cycles at $3000. Require
   smaller images and faster Ladder execution with no practice peak
   regression. Explain gaps against the control, especially changes in
   inlining, spill storage, branch reach and page crossings. Keep sample
   names, sizes and constants out of the compiler.
3. Repeat the [image, kernel and compiler work checks](../../../benchmarks/6502-loop-counters/README.md#regression-checks).
   Inspect every changed image. Verify unchanged programs incur no
   extra emissions or placement trials. Narrow eligibility if an
   unexplained regression remains. Keep the switch off until resolved.
4. Enable the optimized default and run the full affected MIR6502
   library, integration, 6502 VM and ABI checks. Reassemble plain and
   annotated listings at $3000 and $41C7 with the
   [MADS oracle](../../../../tools/check-mads-listings.sh) and compare with
   direct output. Exercise LF and CRLF through any new text parsing
   or instrumentation path, rebuilding embedded fixtures as needed.
   Preserve binary and ATASCII bytes.
5. Publish the exact inputs, commands, results and remaining rejected
   cases beside the [code quality audit](../../../benchmarks/6502-codegen-refresh/README.md).
   Use the measured rejection counts and linked costs to decide whether
   to extend the same proof to other value consumers.
