# MIR6502 fused-compare reference repair

24 December 2026 · [Branch contract](MIR6502_PSEUDO_MACHINE_CONTRACT.md)
· [Register reuse qualification](benchmarks/6502-register-value-reuse/README.md#limits)

**Keep the fused branch tied to its actual flags producer through every
edit.** The reload fold can delete an operation before a compare without
moving the branch's operation index. The earlier standalone
`BENCH.LIPSUM.WriteGraphics8` trace showed a 32-operation block still
referring to slot 32. Emission tests flags directly, so an unchanged
binary can conceal the broken reference. Late cleanup needs that
reference to validate the proposed deletions.

## 1. Repair deletions at their source

* Reproduce a stale slot in a small routine using the real
  [reload fold](../src/mir6502/materialize/machine_value_census.rs).
  Include multiple removals, a retained load and a flags-producing
  compare. Check the precise producer, branch test, targets and counts.
* Apply the existing [splice adjustment](../src/mir6502/rewrite/driver.rs)
  for each deletion in reverse order. Keep read, register, flag and
  profitability decisions unchanged. Never guess a replacement producer
  by searching for the last compare.

## 2. Enforce the producer contract

* Check the branch's owning block, operation bounds and flags destination
  in the [MIR verifier](../src/mir6502/verify.rs). Cover direct, indexed,
  indirect byte and indirect word compares. Reject a missing, foreign,
  out-of-range or wrong-kind producer. Check whether a later operation
  can replace the tested flags. Keep ordinary flag tests independent.
* Exercise the stronger check across the backend. Repair any additional
  stale references at the responsible transform. If a transform replaces
  a compare with another flag source, describe that source truthfully.
  Preserve branch direction and control flow. Document the invariant.
* Keep this within MIR6502. No new optimization switch, selection trial,
  SemIR or NIR changes.

## 3. Remove the workaround and qualify

* Remove the [grouped deletion filter](../src/mir6502/late_cleanup/mod.rs)
  and the [site skip](../src/mir6502/late_cleanup/register_reuse/values.rs)
  once the invariant holds. Retain the volatile alias guards, exact
  deletion replay and whole-image cost checks. Exercise an independent
  deletion and indexed reuse in the same transaction.
* Check the benchmark suite with reuse on and off on both runtimes.
  Look at the actual reference in `WriteGraphics8`, late cleanup outcomes
  and linked output. Compare the [30 qualified images](benchmarks/6502-register-value-reuse/images.csv)
  with the same inputs. Investigate every difference, including newly
  admitted cleanup, before accepting it.
* Run affected MIR6502 library and integration tests and targeted VM
  checks. If code generation changes, broaden to the backend release
  suite and recheck execution, listing relocation and cycle effects for
  changed images. Preserve historical qualification data.
