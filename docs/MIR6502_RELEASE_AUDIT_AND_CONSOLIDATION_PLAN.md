# MIR6502 release code quality audit and documentation consolidation

All five slices complete · 27 December 2026 · Atari 6502 · Cartridge and standalone
· [Release assessment](benchmarks/6502-release-quality/README.md)
· [Final inventory and replay](benchmarks/6502-release-quality/CONSOLIDATION.md)
· [Frozen inputs and inventory](benchmarks/6502-release-quality/REPRODUCE.md)
· [Release measurements](benchmarks/6502-release-quality/MEASUREMENTS.md)
· [Generated code inspection](benchmarks/6502-release-quality/INSPECTION.md)
· [Release plan](RELEASE_PLAN.md) · [Optimization goals](MIR6502_OPTIMIZATION_GOALS_DESIGN.md)
· [Documentation archive](archive/README.md)

**What code does the release candidate generate, where does it still
fall short, and which older findings can we retire?** Publish one current
assessment before pruning older reports. Keep the compiler frozen during
the audit. A release decision can proceed independently of archive cleanup.

The [release plan](RELEASE_PLAN.md) treats MIR6502 as experimental.
Keep the supported classic path, release checks and backend status
unchanged. Exclude MIR65816, MIR68K and the TN C port from consolidation.
Use peer compilers only for controlled comparisons.

## Deliverables and order

Put the evidence in `docs/benchmarks/6502-release-quality/`. Use one
reviewable commit per slice. Keep any compiler fix in its own change.

| Slice | Result | Ready when |
|---|---|---|
| 1. Inventory and freeze | `inventory.csv`, `cases.csv`, `REPRODUCE.md` | Each audit has a proposed disposition and dependency list. A clean checkout supplies the audit inputs. |
| 2. Measure the release | `images.csv`, `cycles.csv`, `compiler-time.csv` | All cases are accounted for. Differences and missing measurements are explained. |
| 3. Assess generated code | `routines.csv`, `peers.csv`, selected annotated assembly | Each conclusion identifies a build, routine, workload and evidence. |
| 4. Publish and triage | One release report in `README.md`, updated priorities and index | A reader can distinguish release risks from post-release work. |
| 5. Consolidate | Final inventory, repaired references and smaller active documentation set | A clean checkout reproduces the evidence without removed or local files. |

## 1. Inventory and freeze

Record the exact compiler revision, input tree, tool versions, build flags,
host and measurement environment. Start with `23dd30d5` as the comparison
point. If the release candidate changes, identify both revisions. Separate
sample changes from compiler changes by holding the inputs fixed for the
compiler comparison. Use disposable trees and release binaries built with
the locked dependencies. Keep listings, objects, caches and temporary
experiments outside the working tree.

At planning time Git tracks **121** top-level `docs/benchmarks/6502-*`
directories. Five additional directories are untracked. Count the nested
release reports separately in the inventory. Include top-level MIR6502
audits, plans, priorities and related design notes. Compare the committed
and working trees before classifying local work.

Record path, Git status, purpose, measured revision, related inputs,
incoming links and script dependencies, unique findings, proposed action,
successor and reason. Split a directory into multiple rows when its report,
scripts and data have different lifetimes. Search for relative imports,
constructed paths, CSV inputs, shell invocations and Markdown anchors.
Check consumers outside `docs/` too.

Resolve these cases before publishing the assessment.

| Material | Initial treatment |
|---|---|
| Local `6502-codegen-after-addressing` and `6502-codegen-after-dispatch` | Compare their recommendations with the [shared-index results](benchmarks/6502-shared-index/README.md) and [constant scaling results](benchmarks/6502-constant-scaling/README.md). Recover any live helpers first. |
| Local `6502-tn-code-quality`, `6502-tn-size-refresh` and `6502-parallel-pointer-scan` | Recheck remaining claims on the candidate. Keep unique controls, rejected approaches and workloads. |
| Local PMG supplement and edits to TN and KALSCOPE home inventories | Identify the compiler and sample revisions they describe. Keep measurements tied to pending code separate. |
| [Earlier code quality audit](benchmarks/6502-codegen-refresh/README.md) and [TN profiling](benchmarks/6502-tn-reprofile/README.md) | Retain shared measurement code and inputs used by later studies even if the recommendations are superseded. |
| Uncommitted plans, proposals and backlog entries | Classify separately as implemented, still proposed or dependent on local changes. Preserve their original status. |

The [word-result replay](benchmarks/6502-word-results/replay.py) relied
on a local [CIRCLE helper](benchmarks/6502-codegen-after-dispatch/circles.py).
Slice 1 retains that helper at its existing path and checks it against
fresh controls on both runtimes. Keep the rest of the dispatch study
separate until its disposition is settled.

## 2. Measure the release

### Build matrix and controls

Freeze the case IDs from the [62-image matrix](benchmarks/6502-size-only/images.csv).
Use the [source and option definitions](benchmarks/6502-address-across-calls/collect.py)
and [focused cases](benchmarks/6502-address-across-calls/focused.py).
Record the source or generation recipe, input hash, runtime, origin,
module paths and exact arguments. There are 30 paired cases plus Plasma
cartridge and Unlimited Bobs standalone. Use the Mr. Robot practice module.
Keep additional diagnostics outside the matrix totals.

Build each case with `--mode mir6502` under `-Os`, `-O2` and `-O3` for
**186 primary images**. Verify the omitted goal agrees with `-O2`.
Use an unmodified compiler for measurements. The [older trial driver](benchmarks/6502-size-only/compile_images.py)
pins pre-promotion hashes and includes experimental builds. Reuse its
case definitions without applying those experiments.

For `23dd30d5`, start with the published image hashes and overlay the
[trial rows](benchmarks/6502-size-only/trials.csv) by case and goal,
first `compare`, then `same-page`. Require each row's input size to
match the previous result. Exclude the independent `second` experiment.
Cross-check `-Os` against the [production images](benchmarks/6502-displaced-stores/release/production.csv).

| Goal | Images | Expected total XEX bytes at `23dd30d5` |
|---|---:|---:|
| `-Os` | 62 | 186,505 |
| `-O2` | 62 | 190,036 |
| `-O3` | 62 | 190,036 |

These are reconstructed controls. Confirm each XEX hash in a fresh build.
Balanced and speed differ in `full-standalone` despite equal lengths.
Report per-image deltas and group related suites so repeated kernels
cannot dominate the conclusions.

### Measurements

* **Size and storage.** Record packaged XEX bytes, loaded segments,
  procedure sizes, data, helpers, occupied end and deferred storage.
  Explain gaps or overlaps. For TN distinguish initialized data, panel
  buffers and usable copy space. Count distinct compiler-assigned ZP
  addresses, distinguish parameter and local homes from temporary slots,
  and list fixed addresses and aliases separately. Do not sum overlapping
  homes or infer peak live usage from the address span.
* **Execution.** Run the [75 bounded paths](benchmarks/6502-loop-alignment/measure.py)
  under each goal, targeting 225 measurements. Compare balanced and speed
  with the [same-page timings](benchmarks/6502-size-only/timings.csv).
  Establish fresh size timings. Validate outputs, ordered writes and
  bounds with the applicable VM tests. Record helper exclusions, inputs,
  iterations and page penalties. Count branch penalties once, using the
  page of `PC + 2`. Keep CPU cycles separate from display timing.
* **Compiler cost.** Record elapsed time for every build. Repeat serial
  XEX-only builds of TN and Mr. Robot on both runtimes for all goals
  using the [existing method](benchmarks/6502-optimization-goals/compiler_time.py).
  Warm up once, rotate goal order and report the median and range of
  three measured runs. Verify the XEX hashes. Collect materialization
  and emission counts separately from the timed runs.

Record a failed build, unsupported workload or stale harness explicitly.
Never count it as a tie. Confirm any changed harness against its original
control before using it for a comparison.

The 75 paths cover only part of the applications. Report separate
checks for [TN directory, panel and copy operations](../tools/vm-runtime-tests/tests/tn_dispatch.rs),
[Mr. Robot practice frames](../tools/vm-runtime-tests/tests/mr_robot.rs),
[Boing and Lander](../tools/vm-runtime-tests/tests/reaction.rs) and
[CIRCLE](../tools/vm-runtime-tests/tests/circle.rs). Record which runtime
and goal each test actually exercises. Verify that the tested binary
matches the measured image or explain why it is a separate build.

## 3. Inspect the generated code

Use the final linked listings. Pick short examples of good code and
remaining waste. Record procedure bytes, bytes or cycles attributable to
the sequence, how often it executes where known, and the constraint that
prevents a better result. Separate measured costs from hand estimates.

| Programs | Inspect | Primary question |
|---|---|---|
| TN and TNDBG | Directory, panel and copy paths, repeated pointer setup, shared tails | How much space does `-Os` leave for data, and what does it cost during real operations? |
| Mr. Robot | Practice movement, collision and rendering | Which costs recur during play and which occur only at startup? |
| Toolkit SORT and ALLOCATE | Partition, swaps and pointer walks | Where do homes, calls and repeated loads add work? |
| Boing and Lander | Blitters, shared indices and alias checks | How close are the inner loops to direct indexed operations? |
| Plasma and Unlimited Bobs | Frame updates versus table construction | Which high-level loops meet the measured timing budget? |
| CIRCLE.DM1, CIRCLE.DM2 and KALSCOPE | Drawing, runtime calls and framebuffer access | What comes from generated code, runtime services or explicit hardware access? |

For controlled peer comparisons, reuse the [equivalent BSORT and sieve sources](benchmarks/6502-loop-layout/run.sh)
and [execution checks](benchmarks/6502-loop-layout/qualification.md).
Compare Mad Pascal and Oscar64 with MIR6502 on BSORT, SIEVE1028 and
SIEVE1899. Match inputs, computation widths, outputs and timing boundaries.
Record tool versions, flags, addresses, helper treatment and branch costs.
Show procedure bytes separately from runtime overhead. If a tool is
unavailable, label previous results with their revision and leave the
fresh comparison open.

Recheck the [three lost rotations](benchmarks/6502-size-only/README.md#whole-routines-can-still-lose)
at `$2000` and use the [adjusted origins](benchmarks/6502-size-only/origins.csv)
to isolate placement effects. Distinguish an existing cost from a new
release regression. Keep procedure reordering and further jump sharing
on the post-release list.

## 4. Publish the release assessment

Lead with the freeze recommendation, evidence gaps and any issue that
could change the decision. Include the goal comparison, representative
listings, peer results and a short ranked post-release roadmap. Rank by
measured impact, breadth, confidence and implementation risk. Give TN
space priority and frame-sensitive workloads execution priority.

| Finding | Disposition |
|---|---|
| Reproducible wrong code, corrupt output, broken ABI or advertised sample failure | Escalate immediately with a minimal reproducer and affected modes. Isolate the fix and requalify it. |
| New size or speed regression | Establish the last good revision and user impact. Escalate a lost memory fit, missed timing requirement or substantial repeatable application regression for a release decision. |
| Missed optimization, known layout sensitivity or isolated peer gap | Record the evidence and defer tuning. |
| Missing data, stale tool or broken reference | Repair the audit or qualify the claim. Keep the affected evidence until resolved. |

Replace the dated rankings in [code generation priorities](MIR6502_CODEGEN_PRIORITIES.md)
with a short pointer to the release report and the live [backlog](BACKLOG.md).
For each old recommendation, identify the implementing change, cite
current evidence for keeping it open, or explain why it no longer applies.
Retarget historical links such as `#current-order` to the original evidence
or an archived snapshot. Update the [documentation index](README.md).
If a fix changes the candidate, rerun affected checks and reconcile the
published matrix against the final revision before calling it the baseline.

## 5. Consolidate and verify

Apply the inventory decisions in small groups after the replacement
report is available. Preserve original revisions and measurement dates.

| Action | Use when |
|---|---|
| Keep active | A document defines a current contract, a supported workflow or the release assessment. |
| Retain evidence | A dataset, fixture, proof or driver supports a live claim or regression check. Leave it in place where moving it adds risk. |
| Supersede or archive | A report has unique historical value but outdated recommendations. Link to its successor and use the existing archive categories for moved material. |
| Remove | The content is duplicated or obsolete, its replacement is named, and no unique evidence or live dependency remains. |

Migrate shared helpers and update consumers before deleting original
paths. Record the last usable revision for historical reproductions.
Keep untracked work outside deletion batches until its disposition is
agreed and a recoverable copy exists. Exclude caches and generated build
products from evidence commits.

For each group, check relative links, headings, script imports and
generated paths in the staged tree. Exercise affected reproduction
commands from a clean checkout, including LF and CRLF through changed
text readers. Check listing reconstruction with MADS. When relocation
changes page offsets, compare against the original layout with its
relocations applied. A fresh compile may legitimately choose different
[carry branches](benchmarks/6502-loop-ends-and-offsets/release/README.md#same-page-carry-branches-across-goals).

Finish with a clean replay of the retained release workflow. Compare
image hashes, deterministic cycle results and storage counts before and
after cleanup. Publish outstanding exceptions, retained historical
dependencies and a summary of kept, archived and removed material.
Leave ambiguous items in place. The normal release validation remains
in the [release plan](RELEASE_PLAN.md).
