# MIR6502 loop registers and callee summaries

Implemented · 29 December 2026 · Modern Atari 6502 · Cartridge and standalone
· [Implementation plan](MIR6502_LOOP_REGISTERS_AND_CALLEE_SUMMARIES_IMPLEMENTATION_PLAN.md)
· [Release measurements](benchmarks/6502-loop-registers/README.md)

**Choose X or Y for an eligible leaf loop before telling callers which
registers the routine preserves.** Compute the first callee summaries from
the resulting program. Keep the existing checks on every subsequent change
to a published guarantee.

This changes scheduling inside [core materialization](../src/mir6502/materialize.rs)
in the common pipeline at `-O2`, `-O3` and `-Os`. It preserves the Action!
ABI and current criteria for keeping a counter in a register. No source
annotation, NIR change or additional image trial is needed.

The [linked checks](benchmarks/6502-loop-registers/README.md#frame-and-path-checks)
found a timing qualification. The X loop retains the same instructions in
all six game images. Relocating it across a page adds eight cycles per
dirty slot in three of them. All tested frames remain within budget.
Procedure ordering remains a separate decision for linked layout.

## Why the previous schedule repeated work

In [Mr. Robot](../samples/mr-robot/machine.act#L421-L448),
`MACHINE.Present` calls `MACHINE.PublishSlot` once for each dirty slot.
The callee copies six glyph bytes on each of eight scanlines. Y indexes
the glyphs. X is available for the scanline counter `line`.

| Point in the previous pipeline | Counter | What a caller could infer |
|---|---|---|
| First analysis after zero-page remapping | Memory byte, incremented in place | The routine preserves X |
| Local loop selection | X, initialized to zero and compared with eight | The old guarantee is still visible to caller rewrites |
| Final check at `core-output` | X holds eight on return | The old guarantee fails |
| Conservative retry | The selector chooses X again | Caller rewrites have lost the native callee summaries for the entire program |

The final listing already contained `LDX #0`, `INX` and `CPX #8` in both game
builds at all three goals. The retry protected correctness. The
[compatibility check](../src/mir6502/analysis/known_callees/contracts.rs)
protects every published preservation guarantee, even if no caller used it.
The trace shows that the guarantee changed. Whether `Present` actually
relied on X surviving this call is immaterial to that check.

### Cost of the retry

The table gives the mean of two instrumented release compilations per
standalone image at `-O2` using [Boolean lowering build C](benchmarks/6502-boolean-lowering/README.md).
All outputs matched the [reference digests](benchmarks/6502-boolean-lowering/images.csv).
Total time covers the compiler invocation inside the process. Retry time
covers the conservative tail including verification and is part of the total.

| Program | Core runs | Conservative retries | Total | In retry | Share |
|---|---:|---:|---:|---:|---:|
| Mr. Robot practice | 10 | 10 | 11.95 s | 1.43 s | 11.9% |
| Mr. Robot with 22 rooms | 10 | 10 | 13.51 s | 1.66 s | 12.3% |
| TN | 3 | 0 | 3.42 s | 0 | 0% |

All ten retries in each game build followed loss of X preservation in `PublishSlot`.
Each retry reruns the tail of the same core evaluation. It consumes no
additional inlining, placement or product trial. Count this cost once when
estimating savings from fewer trials. Earlier selection and keeping more
caller optimizations have costs of their own. Even removing the whole
retry time leaves practice above the
7.63 s budget for 250 lines/s.

## Where to make the decision

The [delayed analysis policy](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#delayed-callee-analysis)
already keeps native callee facts unavailable while structural rewrites
and local spill allocation run. The first direct increment selection
also runs in that interval. In all ten checked practice runs of the control the
[trace](MIR6502_PHASE_TRACING.md) shows a direct byte increment of `line`
at `after-zp-remapping`. It is still present at
`after-call-result-zp-reuse`. The first publication lies between them.

Use the last point before that publication, after physical ZP slots have
been assigned. Moving the selector only to the start of the later
per-routine loop would leave the first guarantee in force. Moving all
register rewrites ahead of analysis would deprive word-result placement,
value reuse and dead-write removal of the callee facts they consume.

### Feasibility check

An isolated release compiler copied the remapped MIR just before first
publication and ran `select_counted_loop_register_carriers` on eligible
leaves in the copy. It computed fresh summaries for that copy and compared
them with the normal checked attempt at `core-output` using
`contracts_preserved_by`.

- In **all 20 game evaluations** at `-O2`, the selector chose X for
  `PublishSlot`. It was the only routine changed by the probe. Its exit
  summary matched the later one exactly, the whole-program compatibility
  check passed and the early and post-reuse layouts were equal.
- In TN's three standalone evaluations the selector found no early win.

The compiler discarded the copies. All three XEX files matched build C.
This establishes that the selector already has enough information at that
point. The [paired measurements](benchmarks/6502-loop-registers/README.md)
cover the cost and effects of running caller rewrites with the new facts.

### Checked order

| Order in the checked attempt | Responsibility |
|---|---|
| 1. Prepare homes and spills | Keep existing structural and cleanup passes, block-local spill remapping and physical ZP assignment. Native callee facts remain unavailable. |
| 2. Select local loop registers | Apply the existing counted-loop selector to eligible routines using the current layout. Finish the whole batch before analyzing any caller. |
| 3. Publish at `post-zp-remapping` | Run `analyze_for_rewriting` once over the resulting program. Use that bundle for call-result ZP reuse. |
| 4. Check at `post-call-result-zp-reuse` | Validate layout assumptions and refresh the bundle under the existing compatibility rules. Supply the checked facts to word-result placement and subsequent caller rewrites. |
| 5. Finish local and caller rewrites | Keep the late opportunity for loops exposed by SSA, exact flag folding or direct updates. Keep latch selection, register reload folding, dead writes and address resolution in their current order. |
| 6. Check at `core-output` | Validate the complete candidate and all published guarantees. Commit the checked attempt or use the existing bounded rollback. |

### Eligibility and proof

Use native, call-free routines. Inspect the complete typed MIR body.
Exclude calls of every kind, runtime helpers, machine blocks, SARGS captures,
volatile accesses, barriers and operations with unknown effects relevant
to the proof. A loop inside a routine that calls elsewhere stays on the
ordinary late path. This keeps changes to call-result spill
placement out of the selected routine. Eligibility depends on typed
operations and existing loop proofs, independent of source names.

Use [the existing selector](../src/mir6502/materialize/cfg.rs) and its
[counted-loop rules](MIR6502_PSEUDO_MACHINE_CONTRACT.md#counted-loop-facts-and-latch-selection).
Require the existing proof of entry, update, exits, live registers and
flags, address escape, physical disjointness, observable final writeback
and profitability. Keep the existing X/Y preference. Apply the same
block ordering and producer-index repairs, invalidate local analyses and
check the rewritten CFG. Do not infer safety from a routine being a leaf.

Use a cheap scan for potential byte updates before building extra analysis.
Run at most one early invocation per eligible routine, using the selector's
existing convergence rule. A miss leaves the routine unchanged. Keep one
ordinary late invocation for remaining memory counters. An already converted
counter has no eligible memory update. Report each accepted conversion once.
The [later pointer and loop optimizations](MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md)
retain their own checks.

### Physical layout must still agree

The selector uses [planning addresses](../src/mir6502/materialize/layout.rs)
for alias checks, including the full indexed range of a load or store.
[Call-result reuse](../src/mir6502/materialize/spills.rs) can remove spills
in a different routine and shift the selected leaf's ordinary storage.
A call-free body alone gives no protection against that movement.

Build the early layout from the remapped program at the actual origin.
Keep frames, homes, allocation and storage order fixed during local selection.
If any conversion succeeds, require equality of the early and post-reuse
`MaterializeLayout` and unchanged physical ZP bindings for the affected
routines. Reuse an unchanged layout where its inputs are known identical.
On a mismatch discard the checked attempt. A narrower comparison would
need evidence covering every address the selector used. Keep all existing
placement and final linked-layout checks.

## Updating callee information

Before first publication there is no prior native register promise in this
scope. The existing [whole-program analysis](../src/mir6502/analysis/known_callees.rs)
sees the chosen instructions. It derives the register effects of the leaf
and its callers transitively, in either routine order. A wrapper that saves
and restores X can still preserve it. A wrapper that simply forwards the
call must account for the clobber. Keep the existing handling of recursion,
opaque targets, runtime contracts and mutable native exit flags. Never patch
a single preservation bit or borrow facts from another trial.

After publication, a caller may already have removed a reload. For example,
it could reuse X across a call to index an array. If the callee subsequently
returns with X equal to eight, updating its summary leaves the old caller
index missing. Keep the [frozen batch contract](MIR6502_CALL_FACT_CONTRACT_DESIGN.md#frozen-summaries-during-a-rewrite-batch)
for **all** published facts, including entry requirements, memory effects,
fixed bytes, results, flags and register preservation. A stronger summary
can become visible after validation. A weaker guarantee forces rollback.

Use the existing [core checkpoint](../src/mir6502/materialize/callee_scope.rs)
before any early conversion. Restore the complete program, home tracking
and selected statistics on failure. Retry once with conservative native
facts and the original late selector. This also handles a loop that first
qualifies late and breaks a published guarantee. Keep the current early
analysis control unchanged. Neither path may restart selection or spend a
new placement trial. Earlier ABI and placement obligations still apply.

Selective caller replay would require evidence of which guarantees each
rewrite consumed, including transitive dependencies. Defer that machinery
until there are measured failures left after scheduling local decisions.

## Acceptance

- **Caller correctness.** Exercise X and Y leaves with a value live across
  the call, direct and through a wrapper, in both routine orders. Verify
  the caller uses its original index and the callee writes the expected
  bytes. Include an independent preserving callee whose caller still
  eliminates a reload. Check the first published summaries as well as VM
  results.
- **Boundaries.** Cover memory aliases, observable counters, live flags,
  unsafe loops, a late-only selection and movement of an earlier routine's
  spills. Extend the [rollback tests](../src/mir6502/materialize/callee_scope/tests.rs)
  with a genuine post-publication loss. Verify exact restoration, one
  retry and the existing diagnostic on mandatory failure.
- **Work.** Record early and late selections, first publication, summary
  builds, contract failures by cause, layout mismatches and retries per
  core run. Require zero `PublishSlot` retries in both game builds with
  X retained. Keep TN at zero retries. No extra whole-program summary
  solve, materialization or emission is required for early selection.
- **Code quality and time.** Compare release builds with the previous
  schedule at all three goals for both standalone game images, TN
  cartridge and TN standalone. Interleave serial CLI runs with tracing disabled.
  Check linked bytes, occupied extent, changed caller code, stack balance,
  glyph output and [frame cycle limits](../tools/vm-runtime-tests/tests/mr_robot.rs).
  Retaining checked caller rewrites can change output. Explain each
  difference and reject regressions in the X loop, game timing or TN
  quality. Require a repeatable net compile-time improvement on the game
  without a material penalty on TN.
