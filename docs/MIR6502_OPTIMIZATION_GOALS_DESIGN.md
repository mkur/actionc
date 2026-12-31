# Optimization goals for MIR6502

Implemented · 25 December 2026 · Atari 6502 · Cartridge and standalone
· [Qualification](benchmarks/6502-optimization-goals/README.md)

**Let the programmer choose what the compiler should optimize for.**
Use one program-wide goal, `size`, `balanced` or `speed`. The default is
`balanced`. The goals share optimization passes. Eligible standalone
`-O2` requests use [callee-first scheduling](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#current-boundary-and-default).
The goal guides choices where the costs differ.

## Why the choice matters

The [TN](../samples/tn/modern/TN.ACT) size audit measured these cartridge
images at `$2C00` using compiler `e20d3de8`. The assembled experiments
used the same program and the same 64-file directory workload.

| TN configuration | XEX bytes | Copy buffer starts at | Directory cycles |
|---|---:|---:|---:|
| Current compiler | 9,480 | `$5BDC` | 661,404 |
| Local improvements including the filename scan | 9,372 | `$5B70` | 529,942 |
| Same improvements plus shared address and word-load helpers | 9,042 | `$5A26` | 592,346 |

The last decision buys **330 more bytes of copy space for 62,404 more
cycles** during directory initialization. Both experiments improve on
stock. Comparing only to stock hides the choice. Compare each proposal
to the currently selected program. The separate 28-byte length-table
improvement in `Copy` is independent of this comparison.

TN can put the saved space to work on every large transfer. In a display
kernel the extra calls may instead consume a significant part of a frame.
There is no useful universal exchange rate between bytes and cycles.

## Public interface

| Canonical spelling | Alias | Meaning |
|---|---|---|
| `--optimize-for size` | `-Os` | Prefer a smaller linked image, accepting slower code where allowed. |
| `--optimize-for balanced` | `-O2` | Use the default growth limits and timing thresholds. Default when omitted. |
| `--optimize-for speed` | `-O3` | Allow bounded growth for a demonstrated cycle saving. |

Accept `--optimize-for=value` as well. Short options are case-sensitive,
including the distinction between `-O` and the existing output option
`-o`. Normalize both spellings immediately. Repeating the same goal is
harmless. Diagnose conflicting goals in either order, missing or unknown
values and unsupported short spellings. Reserve `-O0`, `-O1` and `-Oz`
until there is a separate, tested behavior for each.

Example invocations

```sh
actionc --mode mir6502 -Os samples/tn/modern/TN.ACT
actionc --mode mir6502 --optimize-for speed samples/demoscene/plasma.act
actionc --profile modern --backend mir6502 -O2 samples/tn/modern/TN.ACT
```

Resolve [mode, profile and backend](CODEGEN_PROFILES.md), target, source
defaults and runtime exactly as today. Then validate an explicit goal.

* Support modern Atari MIR6502 on both runtimes. An explicit goal on an
  unsupported path is a configuration error, including explicit `-O2`.
  An omitted goal preserves every existing path. In particular, `-Os`
  alone cannot switch a compatibility build to MIR6502, and `-O2` never
  selects the classic `--mode optimized` shorthand.
* Use the same parser and resolution rules in `actionc`, `actionc-run`
  and `actionc-emit`. Forward the goal for runner builds, including
  `--no-run`, and for materialized MIR6502 and final output inspection.
  Keep the existing inspection-tool syntax for selecting a backend.
  Reject an explicit goal on frontend-only or unmaterialized IR dumps
  where there is no target selection to influence.
* Leave the native `--no-opt` and `--no-codegen-opt` controls and the
  separate 65816 driver unchanged. A goal does not enable a disabled pass.

## Ownership

Expose `OptimizationGoal::{Size, Balanced, Speed}` in the compiler API
and `CompileOptions::with_optimization_goal`. Preserve omission as
`Option<OptimizationGoal>` through [request resolution](../src/compiler/mod.rs)
so unsupported backends can distinguish an explicit request. Resolve to a
concrete goal for [Mir6502Config](../src/mir6502/passes.rs). Both
constructors default to `Balanced`. Only the optimized configuration
enables outlining, gated on size and peepholes. Use the same configuration
builder for the library and
[CLI generation and inspection paths](../src/cli.rs).

SemIR and verified NIR keep the same language meaning, types, effects,
control flow and inline preferences for all goals. MIR6502 owns target
costs and selection. Emission supplies final sizes, placements and branch
addresses. It emits the selected program without making a second policy
decision. A shared goal type leaves other targets free to define their own
costs when they adopt it.

## Common optimizations

**Optimizations which improve both size and execution speed belong in
the common optimization pipeline.** Offer them under `-Os`, `-O2` and
`-O3` on both runtimes. Reserve goal-specific choices for tradeoffs or
incomplete cost evidence. Introducing a rewrite under one goal during
qualification does not make that goal a permanent prerequisite.

Judge the improvement against the code being replaced. For example,
[indirect byte stores](MIR6502_INDIRECT_BYTE_STORES_DESIGN.md) save
instructions and cycles by retaining the destination index in Y. Each
goal can use that addressing mode whenever the required operands are
available. An earlier optimization that produces those operands has its
own cost decision.

Check the final layout too. Shorter code can move another loop across a
page boundary or change a later layout decision. Report such effects
separately from the local saving. A local cycle improvement gives no
guarantee about total program time.

## Choosing between legal candidates

First prove the transformation legal. Preserve ABI and runtime bindings,
stack behavior, storage identity and lifetimes, memory ordering, flags,
interrupt and callback assumptions, fixed addresses and machine-block
boundaries. Apply the same verification, relocation, replay and rollback
rules to every goal. An unknown alias or unverified control transfer
disqualifies the proposal even when its size is known.

Keep the cost calculation with the selector that understands the change.
Share the rules for comparing its evidence and applying growth bounds.
For each decision record the selected baseline, candidate and evidence
available for that comparison.

* **Bytes.** Compare complete linked images at the same origin, runtime
  and settings. Include code, data, helpers, padding, branch expansion
  and packaging. A finalized payload delta suffices where packaging is
  invariant. Count an eliminated body only when it actually disappears.
  A local estimate can screen proposals. It cannot certify a linked saving.
* **Memory.** Check address-space and reserved-region constraints first.
  Track the end of allocated storage separately, including deferred
  buffers. For new size decisions require that the occupied extent does
  not grow. Moving data out of the XEX can leave RAM use unchanged.
  Use the general layout facts, without recognizing TN's `buffer` symbol.
* **Cycles.** Compare equivalent paths or the selector's established
  lower bound. Include call/return overhead, entry and exit costs and
  affected page crossings where relevant. Keep unknown, equal and improved
  costs distinct. A benchmark frequency is evidence for prioritizing work,
  never an assumed trip count in the compiler.

For selectors that explicitly offer a size/speed tradeoff, use these rules.

| Candidate relative to the selected baseline | Size | Balanced | Speed |
|---|---|---|---|
| Smaller, with a demonstrated cycle saving | Accept | Accept | Accept |
| Smaller, with equal cycles | Accept | Existing selector rule | Accept |
| Smaller, with a cycle penalty or unknown timing | Accept if the selector permits trading time for bytes | Existing selector rule | Decline |
| Same size, faster | Accept | Existing selector rule | Accept |
| Larger, faster | Decline | Existing selector rule | Accept within the growth allowance |
| Other cases, including exact ties | Keep baseline | Existing selector rule | Keep baseline |

The table applies after safety, resource and selector-specific checks.
Missing timing alone may be tolerable for a size win. Missing proof of
equivalence never is. Preserve deterministic candidate order and retain
the selected artifact on a decline. The policy makes local decisions
against the current program. It gives no global optimality guarantee.

## First consumers

### Scalar leaf inlining

The [standalone callee-first path](MIR6502_PROCEDURE_COMPILATION_DESIGN.md#profitability-policies)
applies balanced timing thresholds to estimates before allocation.
It retains eligibility, safety checks and growth limits. Final execution
costs inform benchmark qualification without reopening placement.

Keep [eligibility and caller checks](MIR6502_PSEUDO_MACHINE_CONTRACT.md#costed-scalar-leaf-inlining),
including typed `Auto` and `Prefer` facts. `INLINE` remains a preference
under all goals. Requested sites retain priority and their eligibility
rules. The user's image goal still applies.

For requests that price linked alternatives, the
[cost walk](../src/mir6502/materialize/inlining_cost.rs) checks
matching exits, ordered helper calls and kernel identity as well as
timing. A failed walk always declines. A successful walk can establish
a positive saving, non-regression or inconclusive timing. All goals finish
correspondence before using timing evidence. Local savings suffice
when every site region wins and other regions cannot lose. On a
miss, a single-entry acyclic caller can pool savings along each path.
Check the minimum balance on site paths and bypasses separately.
Each executed site costs four cycles against the balanced threshold.
Speed evidence always requires positive minimum savings on site paths.

* **Balanced** uses the [measured inliner](../src/mir6502/materialize/inlining.rs)
  outside the callee-first path,
  including its positive cycle-saving requirement, early rejections,
  and cumulative growth accounting. All goals charge two cycles for an
  untaken relative branch and three for a taken branch, at any placement.
* **Size** allows a growing caller when the complete image shrinks.
  Keep the existing structural and expansion limits. Compare signed image
  deltas before reducing growth to a nonnegative budget charge. A zero
  charge alone cannot distinguish a saving from a tie. Accept an equal
  image only for a proved cycle win. Never assume last-call deletion.
* **Speed** keeps the positive cycle-saving requirement for growing
  expansions. Automatic groups use
  the existing requested expansion byte limits while retaining automatic
  eligibility. Keep requested groups first and the existing combined cap.

| Growth limit in bytes | Per site | Per caller | Per program |
|---|---:|---:|---:|
| Balanced and size automatic | 32 | 128 | 256 |
| Requested and speed automatic | 192 | 512 | 1,024 |

Keep the 1,280-byte combined inlining ceiling, existing charge calculation
and separate automatic and requested ledgers. Check each group against
the remaining allowance. The early growth estimate and the single
linked trial consult the same selected limits. Preserve routine order.
Charge only a committed expansion. A later
shrink does not replenish the budget. These are inliner limits. Further
growth-producing selectors need explicit limits and aggregate review
before joining the speed policy.

### Repeated address calculations

The [extended selector](MIR6502_GENERALIZED_OUTLINING_DESIGN.md)
reserves address recipes first. A shared exit of L bytes including its
transfer saves (N − 1) × (L − 3) bytes over N sites. Keep one copy and
jump to it. Price all groups together once after placement. An invalid
binding or failed replay discards the entire proposal.

Under **size**, the [address selector](MIR6502_ADDRESS_OUTLINING_DESIGN.md)
groups two exact patterns by kind, global ID and fixed scratch pair.
A scale-two indexed suffix is 14 bytes and a global pointer copy is ten.
For a sequence of `L` bytes repeated at `N` proved sites, the estimate
is `N × (L − 3) − (L + 1)` bytes saved. Each site pays for a three-byte
`JSR` and each group pays once for the body and its `RTS`.

Select all disjoint groups with positive estimates after placement and
product selection. Compare the combined linked image once. Actual savings
can differ due to branch relaxation, register tracking and layout.
Require a strict reduction and a known, nonincreasing occupied end.
A failed trial retains the entire input image without a subset retry.
Generated leaves are outside inlining.

The [local branch selector](MIR6502_BRANCH_DESTINATION_SHARING_DESIGN.md)
then gets at most one grouped trial, with or without an accepted outline.
All optimized goals can replace a backward `JMP` with a
[carry branch](MIR6502_BYTE_LOOP_ENDINGS_AND_INDICES_DESIGN.md#shorten-a-backward-jump-using-carry)
that saves one byte at the same three-cycle cost. Only size allows
a fourth cycle for crossing a page or a three-byte deletion by sharing
a jump destination. Price loop rotation against the winning image and
recheck the bindings and page costs at their new addresses.

Keep indirect accesses in callers. Retain the [machine contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md#optimization-goals-and-final-address-sharing)
for registers, flags, stack and observable entries. Only an original
qualifying call can establish stack capacity. The [linked measurements](benchmarks/6502-address-outlining/README.md)
record both the extra copy space and the cycle cost.

### Whole-image decisions

Keep the [whole-image placement and cleanup comparisons](archive/implementation-plans/mir6502/MIR6502_WHOLE_IMAGE_COST_IMPLEMENTATION_PLAN.md)
and [size-neutral loop layout](MIR6502_LOOP_LAYOUT_DESIGN.md) on their
own acceptance and replay rules. Only the speed goal may trade one
cycle on a [guard that bypasses a loop](MIR6502_LOOP_LAYOUT_DESIGN.md#guarded-loops-under-the-speed-goal)
for a saving on the indexed loop path. Branch reach and all other
outside page penalties remain hard limits.
Adopt the shared preference only where a selector has meaningful
alternatives and adequate evidence. No general unrolling, page padding,
new multiplication strategy or ZP reservation follows from a flag.

## Compile time and observability

Compile one goal per invocation. Keep the existing candidate and trial
limits. A wider byte allowance can change which candidates reach a trial.
It grants no extra trial slots. Reuse [selector measurements](MIR6502_EMISSION_MEASUREMENT_DESIGN.md)
and [verification and layout evidence](MIR6502_CROSS_SELECTOR_REUSE_DESIGN.md)
for the exact immutable input. The comparison itself must cause no
additional emission. A new outlining trial pays for its own candidate
measurement and reuses the selected baseline.

Include the resolved goal in compilation and selection cache identities
where cached decisions depend on it. Keep raw layout evidence scoped to
its input. Report the goal, selector, signed byte delta, available cycle
evidence, budget charge and reason for accepting or declining in opt-in
traces. Preserve ordinary output and keep speculative decisions private.

## Acceptance criteria

1. Omission, `-O2` and explicit `balanced` produce identical MIR6502
   images, maps, relocations and selection counts for the same inputs.
   Exercise common optimizations under all three goals. Check library, CLI,
   inspection and runner routes. Test conflicting flags, aliases, source
   defaults, unsupported targets and `-o` alongside `-Os`.
2. Exercise every decision in the table, each growth boundary and
   cumulative exhaustion. Include an explicit inline request, a growing
   caller with a shrinking image, a retained callee, unknown timing and
   an invalid candidate with apparent savings. Check a missed timing
   threshold followed by a mismatched helper call in a later region.
   Require exact rollback.
3. Demonstrate distinct choices on generic fixtures. Include a repeated
   address sequence and a growing inline group with proved savings.
   Verify identical observable results and stack balance for every goal
   on cartridge and standalone.
4. Compare TN and TNDBG XEX sizes and reserved memory, including real copy
   and panel behavior. Check speed on counted loops and display kernels,
   with linked page penalties at more than one origin. Track trials,
   materializations and emissions on TN and Mr. Robot. Treat experimental
   savings as reference points, never required program-specific outcomes.

## Deferred choices

Keep the initial setting program-wide. A later per-routine preference
would need typed metadata, a rule for an inlined callee with a different
goal, and one owner for the cost of shared helpers. Defer source syntax,
user-configurable growth budgets, compilation-effort levels and additional
backends until the program-wide choices have measured results.
