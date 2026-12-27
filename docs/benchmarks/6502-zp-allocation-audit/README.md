# MIR6502 zero-page allocation audit

> **Historical evidence.** See the [follow-up results](../6502-placement-and-callee-analysis/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

20 December 2026 · Working tree based on `62cbf55c` · [Measurements](measurements.json)

**Keep the placement rules and simplify when the backend runs them.** Across
eight programs, MIR6502 accepted all ten proposed placement batches. Yet it
restarted the final part of core lowering 22 times in 27 runs. The compiler
uses information about what callees read and write before it has finished
moving spills into zero page. Those moves can invalidate the information.

On TN, delaying the first use of callee summaries removed five retries and
saved 70 bytes. Skipping the first placement batch as well took compilation
from 20.33 to 14.45 seconds. Both changes have counterexamples elsewhere
in the sample set. The production compiler is unchanged.

## Where the time goes on TN

The release compiler built [TN](../../../samples/tn/modern/TN.ACT) for the
cartridge runtime at its source origin of `$2C00`. Times below come from
one instrumented invocation. Rows divide the work by purpose.

| Work | Seconds | Result |
|---|---:|---|
| Time outside placement, mostly producing the first executable | 8.91 | 10,023 bytes |
| Construct the two placement proposals | 0.073 | Two nonempty batches |
| Run the backend on those proposals | 11.316 | 9,935 then 9,544 bytes |
| Check relocation against earlier images and coordinate selection | 0.029 | Both accepted |

The [comparison selector](../../../src/mir6502/materialize/captured_comparisons.rs#L80)
accounts for three core runs before placement. It establishes a baseline,
tests four routines and rechecks the three that survived. Then the
[placement selector](../../../src/mir6502/parameter_homes.rs#L74) tests a
leaf parameter batch and a batch spanning calls. Each
[resumes from a checkpoint](../../../src/mir6502/preparation.rs#L111),
reruns core lowering, verifies the program, resolves helpers and repeats
late optimization and layout. The selected executable becomes the baseline
for the next proposal.

The 119 emission requests, 1,190 internal layout probes and 16
[late optimization rechecks](../../../src/mir6502/late_cleanup/preservation.rs#L104)
are nested work. Counting each as an allocation attempt would exaggerate
the amount of search. The optional fixed-local sharing comparison is
[disabled in the optimized preset](../../../src/mir6502/passes.rs#L198).

## Which work actually gets retried

1. The [core tail](../../../src/mir6502/materialize.rs#L1707) assigns existing
   scratch slots and publishes callee summaries. Caller optimizations can
   use those summaries.
2. [Block-local spill placement](../../../src/mir6502/materialize/spills.rs#L1661)
   moves eligible temporary storage into `$E0–$EF`. The compiler recomputes
   callee summaries after assigning the new physical addresses.
3. The [compatibility check](../../../src/mir6502/analysis/known_callees/contracts.rs#L14)
   checks every published guarantee. A single expanded write set can invalidate
   the entire group, even when only some callers could have used the old fact.
4. The [fallback](../../../src/mir6502/materialize/callee_scope.rs#L161)
   restores the program, statistics and storage tracking, then repeats the
   tail once using conservative facts. This can happen on every core run.

In all five TN runs, [Pull](../../../samples/tn/modern/LIB.ACT#L152) acquired
writes to `$E4/$E5`. A separate scan compared every previously exact read
and write set at each failed boundary. Only Pull's write set expanded.
The check does not record which rewrites depended on the old guarantee.
It would be unsafe to ignore the change or simply refresh the summaries
after caller instructions have already been removed.

| Input | Accepted / tried batches | Core runs | Tail retries | First incompatible fact |
|---|---:|---:|---:|---|
| [TN](../../../samples/tn/modern/TN.ACT) | 2 / 2 | 5 | 5 | Pull writes |
| [TNDBG](../../../samples/tn/modern/TNDBG.ACT) | 2 / 2 | 5 | 5 | Pull writes |
| [Toolkit SORT](../../../samples/toolkit/modern/SORT.DM1) | 2 / 2 | 4 | 4 | SDescend writes |
| [KALSCOPE](../../../samples/toolkit/modern/KALSCOPE.DEM) | 2 / 2 | 3 | 0 | — |
| [Mandelbrot](../../../samples/graphics/mandelbrot/mbfixed.act) | 0 / 0 | 4 | 4 | MulFloor reads |
| [Huffman](../../../fixtures/runtime/tacle/huff_dec/huff_dec.act) | 1 / 1 | 2 | 2 | WriteByte reads |
| [Dijkstra](../../../fixtures/runtime/tacle/dijkstra/dijkstra.act) | 0 / 0 | 2 | 0 | — |
| [Non-graphics suite](../../../samples/benchmarks/suite-nongraphics.act) | 1 / 1 | 2 | 2 | StopTimer reads |
| **Total** | **10 / 10** | **27** | **22** | |

All 22 failures occurred at `post-zp-remapping`. Mandelbrot isolates the
issue particularly well. Its four retries occurred without any placement
batch. TN and TNDBG share much of their source, so these frequencies
describe this sample set only.

## Is placement too conservative?

**There is little evidence of excessive searching for free bytes.** The
[scratch allocator](../../../src/mir6502/materialize/zp.rs#L419) takes the
first available byte. The [named object allocator](../../../src/mir6502/parameter_homes/zero_page/contenders.rs#L169)
tries the original order, reranks once under pressure and permits disjoint
locals to share. It does this before the expensive executable trial.

In TN's cross-call batch, 53 of the 55 direct candidates in 28 routines
fit on the first attempt. This count excludes separately captured SArgs
frames and objects already excluded by analysis. Only
[PopUp](../../../samples/tn/modern/LIB.ACT#L923) triggered reranking.
Its pointer `mp` needs two adjacent bytes and `limit` needs one. Their
conflict sets leave only `$EF`, which is occupied by `d`. Neither found
a legal slot. Adding more searches over the same masks has little promise.

**The larger opportunity is in proofs about calls.** The trace reports
15 individual exclusions for unknown callee writes, including eight in
[Copy](../../../samples/tn/modern/TN.ACT#L859) and two in Strcat. These decisions
skip individual objects. They do not restart lowering. The
[call analysis](../../../src/mir6502/parameter_homes/calls.rs#L533)
uses one reason for several situations, including missing summaries and
unresolved destination arguments. Those 15 exclusions are an upper bound
on opportunities in that category. No evidence establishes that all are safe.

Other exclusions are justified. PopUp reads `menu` before assigning it,
and [SetWin](../../../samples/tn/modern/TN.ACT#L451) copies the previous
`panelData` into `panelDataOld`. Both values must survive entry. The trace
also reports 14 objects whose addresses are source-controlled.
Keep address exposure, persistent storage, contiguous SArgs capture,
unresolved calls and [old and new layout checks](../../../src/mir6502/parameter_homes/physical.rs#L151).

## Simplification experiments

These temporary release builds retained verification, relocation checks
and final size acceptance. Time covers an already-built compiler writing
one XEX. Each timing is one local observation on an Apple M1 Pro.

| TN compiler variant | Seconds | XEX bytes | Core runs | Tail retries | Emission requests | Rewrite analyses |
|---|---:|---:|---:|---:|---:|---:|
| Default | 20.33 | 9,544 | 5 | 5 | 119 | 52,900 |
| Disable placement through acyclic call chains | 20.06 | 9,806 | 5 | 5 | 119 | 52,924 |
| Skip separate leaf placement | 15.75 | 9,544 | 4 | 4 | 81 | 42,148 |
| Delay first callee facts | 17.75 | 9,474 | 5 | 0 | 119 | 40,147 |
| Skip leaf placement and delay facts | 14.45 | 9,474 | 4 | 0 | 81 | 31,949 |

- **Placement through calls is valuable.** Disabling the acyclic policy
  cost 262 bytes on TN, 31 on SORT and 19 on KALSCOPE. All three kept
  the same number of core runs and retries.
- **Two stages can select the same homes.** Without the early leaf batch,
  the [cross-call planner](../../../src/mir6502/parameter_homes/cross_call.rs#L98)
  still considers leaves. TN and TNDBG matched their default XEX files
  byte for byte. SORT grew 44 bytes. The first stage also knows about
  register alternatives and evaluates a different intermediate layout.
- **Timing of analysis affects code quality.** The delayed variant used
  conservative facts for the initial post-home rewrites, then computed
  fresh summaries after block-local spills moved. The later check after
  call-result reuse remained active. Total retries fell from 22 to 2.
  TNDBG shrank 82 bytes, Huffman 8 and Mandelbrot 4. Dijkstra grew 6.
  SORT had different bytes at the same size. KALSCOPE and the non-graphics
  suite were byte-identical. The suite still retried twice at the later
  check. TN's combined variant matched its delayed-only image exactly.

## Recommended order

1. **Separate leaf planning from the decision to build an executable.**
   Start with the case where the later planner covers every early binding.
   Compare actual binding identities, capture choices and reservations.
   Preserve the separate path for distinct register decisions, handoffs or
   layout-dependent proofs. On a failed combined trial retain the current
   verified fallback. Use TN and SORT together as the first regression pair.
2. **Move the first publication of callee facts closer to stable addresses.**
   Qualify delayed publication against Dijkstra and the suite before changing
   the default. Identify which early optimizations really require callee
   facts and whether those can run after spill placement. Prefer that
   simpler sequence before adding per-rewrite dependency tracking.
3. **Reduce repeated analysis on unchanged MIR.** TN ran whole-program
   callee analysis 205 times and verification 162 times. Callee analysis
   took 6.25 s, including work inside verification and placement.
   Reuse results only for an identical program and the same
   [analysis policy and origin](../../../src/mir6502/analysis/known_callees.rs#L355).
   Keep checks after any mutation affecting calls, scratch or helper bindings.
4. **Investigate specific unknown writes only after improving diagnostics.**
   Split missing summaries, unbounded buffer destinations and unresolved
   call arguments. Start with Copy. Require a demonstrated safe placement
   and an independent negative control for each precision improvement.

The [admission follow-up](../6502-zp-admission/README.md) found that
independent conflicts cover the entire pool for every rejected scalar
in Copy. It recommends investigating SORT's Partition first.

## Scope and reproducibility

The working tree included local compiler and KALSCOPE changes. The
[measurement file](measurements.json) records the base commit, Rust source
fingerprint, input paths, trace filters, result sizes and counters.
The compiler fingerprint hashes the concatenation of each sorted Rust
source path under `src`, a space, its lowercase SHA-256 digest and LF.

For a baseline trace, substitute each program's source and filter. Filters
limit detailed snapshots. The work counters cover the whole compilation.

```sh
cargo build --locked --release --bin actionc --bin actionc-emit
out=$(mktemp -d)
src=samples/tn/modern/TN.ACT
target/release/actionc --mode mir6502 --runtime cart -o "$out/plain.xex" "$src"
target/release/actionc-emit --profile modern --backend mir6502 --runtime cart \
  --emit-load --trace-mir6502 "$out/trace" --trace-routine Fnamecmp \
  --trace-max-bytes 120000000 "$src" > "$out/traced.xex"
cmp "$out/plain.xex" "$out/traced.xex"
```

All eight baseline traces completed. Outputs and work counters matched
separate untraced runs with temporary timers. The experiment names in the
measurement file are internal to this audit. `stock` retains default policy,
`simple` disables `enable_acyclic_call_homes`, `no_leaf` skips the first
`propose_with_layout`, `conservative` enters the existing fallback directly,
`defer` delays fact publication, and `deferFirst` combines `defer` and
`no_leaf`. Inclusive stage times overlap. A VM test binary was building
during part of the combined timing.

To reproduce the delayed variant in an isolated build, use
`MirKnownCalleeSummaries::default()` for the first `known_callees` value
in `finish_core_callee_tail`. Leave the scope empty until
`facts.refresh(program, trace, "post-zp-remapping")`. Keep both subsequent
refresh points and their rejection paths. For the combined variant also
omit only the `try_proposal` block for `"parameter-homes"` in
`select_placements`. Disabling the entire parameter placement feature
would suppress the cross-call trial and measure a different experiment.

Four focused VM tests passed with delayed publication. The
[TN dispatch test](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L357)
checked the exact measured TN and TNDBG cartridge images and exercised
dispatch, panels, directories, file copying and menus. The
[Dijkstra](../../../tools/vm-runtime-tests/tests/dijkstra.rs#L272) and
[Huffman](../../../tools/vm-runtime-tests/tests/huff_dec.rs#L276) cartridge
tests compared complete state using their test drivers. The
[Mandelbrot test](../../../tools/vm-runtime-tests/tests/oscar64_mandelbrot.rs#L447)
checked sampled rows. The VM tests were linked directly against the temporary
compiler and the pinned VM library. This audit leaves standalone TN, the
other changed outputs and full backend qualification open.
