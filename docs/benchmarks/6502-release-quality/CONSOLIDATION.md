# MIR6502 audit inventory and archive

27 December 2026 · [Release assessment](README.md) · [Reproduction](REPRODUCE.md)
· [Original inventory](inventory.csv) · [Final decisions](dispositions.csv)

Use the [release assessment](README.md) for current priorities. The archive
preserves the original questions, measurements and negative results.
**119 documents moved out of the active documentation root.** The active
index dropped 64 historical entries. No study, dataset or driver was
discarded. The consolidation removes duplicate navigation while keeping
original measurements and rejected trials available for regression checks.

## Finding an older document

Search [dispositions.csv](dispositions.csv) for the original filename.
`moved_to` is a repository-relative path. A blank keeps the original
location. `follow_up` points to later evidence or a related contract.
Combine the two CSVs on `path`, `git` and `role` for the original revision
references, file groups, consumers and decision. The [inventory key](REPRODUCE.md#reading-the-inventory)
explains the abbreviations. The counts cover the frozen inventory.
The release report and its new tools are the successors to that collection.

| Decision on the original tracked files | Inventory rows | Files |
|---|---:|---:|
| Keep active contracts, workflows and the priorities pointer | 53 | 53 |
| Retain evidence, drivers and unresolved plans in place | 307 | 835 |
| Mark earlier recommendations as historical and link to follow-up results | 20 | 20 |
| Move historical documents and repair references | 119 | 119 |
| Remove without retaining a copy | 0 | 0 |
| **Total** | **499** | **1,027** |

The 119 moves comprise 108 [MIR6502 implementation plans](../../archive/implementation-plans/mir6502/),
three [general and sample plans](../../archive/implementation-plans/general/),
seven [reviews](../../archive/reviews/) and one [TN NIR note](../../archive/notes/NIR_TN_OPTIMIZATION_NOTE.md).
Use **`11adb7fa`** for the last tracked tree with the pre-consolidation
paths. Replaying a historical experiment still requires its recorded
compiler, inputs and any listed overlays. The release comparison stays
at **`23dd30d5`**.

* [Early code generation work](../../archive/implementation-plans/mir6502/MIR6502_GENERAL_CODEGEN_OPTIMIZATION_PLAN.md)
  and the [December ranking](../../archive/snapshots/MIR6502_CODEGEN_PRIORITIES_2026-12-23.md)
  describe earlier baselines. See [the reconciliation](README.md#earlier-recommendations).
* The [fact audit](../../archive/reviews/MIR6502_FACT_CONTRACT_AUDIT_2026-11-16.md)
  and [eight repair decisions](../../archive/reviews/MIR6502_FACT_REPAIR_PRIORITIES.md)
  stay together. The sixth repair covered fixed globals. It gives no
  blanket permission to assume disjoint storage.
* The [July rewrite workflow](../../archive/implementation-plans/mir6502/MIR6502_REWRITE_WORKFLOW_PLAN.md)
  split out [parameter home selection](../../MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md).
  The [old pipeline audit](../../archive/reviews/MIR6502_OPTIMIZATION_PIPELINE_AUDIT.md)
  predates the [late cleanup contract](../../MIR6502_LATE_CLEANUP_DESIGN.md).
* The [10 November](../../archive/reviews/TN_6502_CODEGEN_REVIEW_2026-11-10.md)
  and [13 November](../../archive/reviews/TN_6502_CODEGEN_REVIEW_2026-11-13.md)
  TN reviews retain their original listing assumptions. Use the
  [current TN budget](MEASUREMENTS.md#tn-at-2c00) for copy capacity.

## Evidence still used

The 20 superseded reports point to their successors in place. Eight other
reports proposed for archiving stay beside their inputs. Moving a report
away from its data would make the following checks harder to reproduce.

| Workload or workflow | Reason for retaining the paths |
|---|---|
| [Phase tracing](../6502-phase-tracing/README.md), [core layout](../6502-core-layout-census/README.md), [late cleanup](../6502-late-cleanup/README.md) and [parameter homes](../6502-parameter-homes/README.md) | [Comparison tools](../../../tools/compare6502/) read the frozen controls. For example, [late cleanup](../../../tools/compare6502/late_cleanup.py) reads both tracing JSON files. |
| [TN size](../6502-tn-size/README.md) and [TN compile time](../6502-tn-post-lazy/README.md) | Keep the scorecard, instrumentation and verification experiment with their original instructions. |
| [Corescape](../6502-corescape-feasibility/README.md) and [Mr. Robot](../6502-mr-robot-feasibility/README.md) | Keep sample-specific feasibility evidence separate from general compiler priorities. |

The [CIRCLE harness](../6502-codegen-after-dispatch/circles.py) was
recovered in slice 1. Its [word-result consumer](../6502-word-results/replay.py)
still uses the same path. Keep [graphics and practice drivers](../6502-codegen-refresh/README.md)
and [TN profiling inputs](../6502-tn-reprofile/README.md) in place.
No benchmark import or generated output path changed.

Additional measurements previously indexed under individual plans remain
available by topic.

* **Arguments and calls** — [staging](../6502-argument-staging/README.md),
  [X forwarding](../6502-argument-x-forwarding/README.md),
  [bitwise operations](../6502-argument-x-bitwise/README.md),
  [entry flags](../6502-callee-entry-flags/README.md),
  [tail calls](../6502-branching-tail-calls/README.md),
  [incoming bytes](../6502-direct-parameter-bytes/README.md) and
  [BREAK](../6502-break/README.md).
* **Addressing** — [bounded calls](../6502-bounded-call-retention/README.md),
  [pointer increments](../6502-pointer-byte-plus-one/README.md),
  [shared loads](../6502-pointer-load-sharing/README.md) and
  [row products](../6502-row-products/compiler.md).
* **Instruction selection** — [widened shifts](../6502-constant-scaling/README.md),
  [comparisons](../6502-copies-and-comparisons/README.md) and
  [register reuse](../6502-register-value-reuse/README.md).

## Exceptions

Of the original 65 untracked files, the audit plan and CIRCLE helper
were published in slice 1. The other 63 remain local. Two of the 12
local edits were reconciled by redirecting address-generation references
in slice 4. The other ten remain outside the release evidence, including
the earlier shared-index draft on the December snapshot. Preserve the
[local provenance notes](REPRODUCE.md#historical-inputs-and-local-changes),
especially the unknown KALSCOPE overlay, TN at `$3000` and the separate
PMG trials.

The [comparison tool](../../CODEGEN_COMPARISON_TOOL.md) is a working
guide. The [pointer retention plan](../../MIR6502_POINTER_RETENTION_PLAN.md)
also serves as a design. Shared provider work, the fixed-local framebuffer
follow-up and the NIR call-preservation proposal still have open or local
dependencies. Their documents stay at their existing paths.

The [Mandelbrot comparison](../../archive/reviews/OSCAR64_MANDELBROT_CODEGEN_COMPARISON.md)
requires original ignored C64 artifacts for its historical binary replay.
The release [native comparison](INSPECTION.md#controlled-native-comparisons)
uses different, tracked kernels. Its external tool requirements are listed
in the [inspection recipe](REPRODUCE.md#reproduce-the-inspection).

## Verification at consolidation

The [replay](REPRODUCE.md) used clean tracked inputs from `23dd30d5`.
The controls came from the published pre-move results in `11adb7fa`.
The comparison covers both runtimes where present, at each case's own
origin. The archive changes affect documentation and audit tooling only.

| Check | Result |
|---|---|
| Inputs, compiler arguments and default goal | All 6,651 input files and 62 cases verified. Omitting the goal matched the `-O2` XEX and listing in all 62 cases. |
| [Images and storage](images.csv) | All 186 hashes and sizes matched. All 29 deterministic fields per row agreed, including deferred bytes, ZP assignments and compiler work. The [1,893 procedure rows](procedures.csv) matched exactly. |
| [Execution](cycles.csv) and [ordered writes](ordered-writes.csv) | All 225 CPU paths and 54 write checks reproduced. Selected VM tests passed for TN, practice, Boing, Lander, CIRCLE, KALSCOPE, Plasma and Bobs startup. |
| [Serial builds](MEASUREMENTS.md#compiler-work-and-time) | All 48 builds of TN and Mr. Robot matched the reference hashes. Across 12 case and goal combinations, median wall times ranged from 2.5% below to 1.1% above the original medians. |
| [Inspection](INSPECTION.md) | The 24 peer results, 12 rotation controls, 48 direct probes and 57 instruction ranges matched the published CSVs byte for byte. |
| [MADS](REPRODUCE.md#checking-listing-relocation) | All 1,116 assemblies matched. Each of 186 listings used LF and CRLF at its original origin, `+$0020` and `+$0200`. Shifted controls used the selected image's actual relocations. |
| [Display](INSPECTION.md#plasma-and-unlimited-bobs) | The PAL and NTSC checks reproduced the original cadence, including the unexplained extra publication during the first PAL effect in Bobs at `-Os`. |

The archive check accounted for each original tracked path once,
verified local links and anchors in the changed documents and compared
script imports and file references before and after the moves.
The [release plan](../../RELEASE_PLAN.md) retains its own test matrix
and manual checks.
