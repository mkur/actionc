# MIR6502 block-local spill reservation

Implemented in `67cacbc2` and `5b1c8005` · [Standalone results](benchmarks/6502-scheduled-spills/TN_FOR_LIMIT.md#standalone-results) · [Remaining bytes](benchmarks/6502-scheduled-spills/TN_FOR_GROWTH.md#remaining-101-bytes)

The callee-first scheduler must protect every scratch byte that a callee
can allocate while a caller's value is live. A spill that survives branch
fusion may need frame storage across blocks. Counting it as local scratch
as well can deny a caller its last available zero-page byte.

The [TN investigation](benchmarks/6502-scheduled-spills/TN_FOR_LIMIT.md)
found this in `Range`. At `4ba45ebe` the standalone `-O2` image at
`$2C00` is 9,298 bytes. Recovering `PopUp.d` should save four bytes.
Keep the captured limit, the single evaluation of `FOR` bounds, and the
late clobber checks intact. No source changes or new compiler options.

## 1. Bound late block-local allocation

* Record which free scratch bytes each scheduled routine reserves for
  additional local spills. Preserve source exclusions, existing allocations,
  resident bytes and the union of descendants' reservations.
* Pass these per-routine limits through cleanup and the callee-scope retry.
  If a rewrite makes more spills eligible, leave excess spills in RAM.
  A recorded empty set allows no additional local scratch. Unscheduled
  lowering retains its existing allocation rules.
* Exercise an empty budget, a partial budget and changed availability.
  Keep cross-block placement subject to its own caller-lifetime checks.

## 2. Separate frame and scratch counts

* Reuse the scheduled MIR inspection to identify physical spill cells
  accessed across blocks. Keep their frame entries. Exclude only proven
  nonlocal cells from the additional block-local budget.
* Preserve flag fusion and its separate-reader and writer checks. Count
  each distinct cell once. Keep conservative reservations for ambiguous
  frames, opaque code, open dependencies and disabled analysis.
* Show both counts in the scheduling trace. Check a two-block example,
  same-block and ambiguous cases, and the existing standalone placement
  and injected-clobber regression. Expect ten provisional cells, five
  after fusion and four possible scratch users in `Range`.

## 3. Qualify and reassess

* Compare the 32 standalone images at `-Os`, `-O2` and `-O3` against
  the baseline. Inspect every changed image, including TN and TNDBG.
  Check both Mr. Robot builds and run affected standalone VM tests.
* Replay TN at `$2C00` and `$2C04` to distinguish instruction savings
  from branch page crossings. Report image size and cycle changes.
* Reconcile the remaining gap to the 9,193-byte pre-change TN image
  using [the FOR growth audit](benchmarks/6502-scheduled-spills/TN_FOR_GROWTH.md).
  Identify which remaining costs come from captured storage or counter
  reloads before recommending further compiler work.
