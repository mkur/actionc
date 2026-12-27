# MIR6502 fused-compare reference repair

24 December 2026 · [Branch contract](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md)
· [Register reuse qualification](../../../benchmarks/6502-register-value-reuse/README.md#limits)

**Keep the fused branch tied to its actual flags producer through every
edit.** The reload fold can delete an operation before a compare without
moving the branch's operation index. The earlier standalone
`BENCH.LIPSUM.WriteGraphics8` trace showed a 32-operation block still
referring to slot 32. Emission tests flags directly, so an unchanged
binary can conceal the broken reference. Late cleanup needs that
reference to validate the proposed deletions.

## 1. Repair deletions at their source

* Reproduce a stale slot in a small routine using the real
  [reload fold](../../../../src/mir6502/materialize/machine_value_census.rs).
  Include multiple removals, a retained load and a flags-producing
  compare. Check the precise producer, branch test, targets and counts.
* Apply the existing [splice adjustment](../../../../src/mir6502/rewrite/driver.rs)
  for each deletion in reverse order. Keep read, register, flag and
  profitability decisions unchanged. Never guess a replacement producer
  by searching for the last compare.

## 2. Enforce the producer contract

* Check the branch's owning block, operation bounds and flags destination
  in the [MIR verifier](../../../../src/mir6502/verify.rs). Cover direct, indexed,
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

* Remove the [grouped deletion filter](../../../../src/mir6502/late_cleanup/mod.rs)
  and the [site skip](../../../../src/mir6502/late_cleanup/register_reuse/values.rs)
  once the invariant holds. Retain the volatile alias guards, exact
  deletion replay and whole-image cost checks. Exercise an independent
  deletion and indexed reuse in the same transaction.
* Check the benchmark suite with reuse on and off on both runtimes.
  Look at the actual reference in `WriteGraphics8`, late cleanup outcomes
  and linked output. Compare the [30 qualified images](../../../benchmarks/6502-register-value-reuse/images.csv)
  with the same inputs. Investigate every difference, including newly
  admitted cleanup, before accepting it.
* Run affected MIR6502 library and integration tests and targeted VM
  checks. If code generation changes, broaden to the backend release
  suite and recheck execution, listing relocation and cycle effects for
  changed images. Preserve historical qualification data.

## Qualification

The [30 paired builds](../../../benchmarks/6502-register-value-reuse/fused-compare-repair.csv)
had **36 stale references in 11 images** before the repair and **none**
after it. In block 4 of `WriteGraphics8`, the branch now points to slot
31 of 32 after reload folding. The count of fused branches fell from
929 to 927 because one compare against zero in each Lander build
became a flag test on the preceding load.

| XEX | Cartridge bytes | Standalone bytes | Cleanup now accepted |
|---|---:|---:|---|
| Benchmark suite | 4,994 unchanged | 5,708 → 5,705 | One spill store in `WriteGraphics8` |
| Lander | 7,771 → 7,742 | 8,493 → 8,464 | Unused loads in `Play` |
| Mr. Robot | 11,777 → 11,748 | 12,045 → 12,014 | Redundant loads and stores, including 21 bytes in `MoveEnemy` |

The other 25 images matched the [previous optimized hashes](../../../benchmarks/6502-register-value-reuse/images.csv).
All five changed listings assembled with MADS to the exact compiler
output at their original origins and again at offsets of `+$0200`.

* The standalone [graphics check](../../../benchmarks/6502-codegen-refresh/graphics.py)
  covered all 24 rows. Output and guards matched. Row 0 saved 1,280
  cycles and each other row saved 1,287.
* Lander passed the flight replay on both runtimes. After the first
  frame, the next 119 updates saved 524 cycles on cartridge and 532
  standalone.
* Standalone Mr. Robot reproduced both 64-tick practice state traces
  byte-for-byte. The four-enemy run fell from 664,656 to 663,040 cycles.
  The empty room stayed at 293,753.

Each runtime now prices four cleanup proposals that previously failed
validation in Lander and Mr. Robot. Emissions rose from 23 to 27 for
Lander and 39 to 43 for Mr. Robot. The suite retained five register
reuse edits and the same emission counts, 21 on cartridge and 25
standalone.

Across [six reuse configurations](../../../../src/mir6502/late_cleanup/register_reuse/values/qualification.rs)
at `$2000` and `$20F2`, all 12 cartridge images stayed byte-identical.
All 12 standalone images lost the same three-byte store, including
the controls with reuse off. The VM and py65 agreed on all 72 linked
kernel cycle counts. No kernel timing changed at `$2000`. At `$20F2`
the three-byte shift added nine branch page crossings to standalone
SIEVE1028 in every configuration (7,004,756 → 7,004,765 cycles with
all rules enabled). SIEVE1899 lost 150,020 page crossings in four
configurations, including the control. Its optimized total stayed
at 13,479,746.

The comparison uses the [same release inputs](../../../benchmarks/6502-register-value-reuse/README.md#reproduction)
as the optimized baseline at `fa7a521b`, including the same pending
workspace changes. The counts come from `--emit-materialized-mir6502`.
For each fused branch, check the owning block, slot and flags compare
against the printed operations. The MIR verifier separately checks
which flag reaches the branch.

The MIR6502 and code generation library filters passed in debug
(2,783 tests) and release (2,773). Release integration checks passed
224 tests, plus 14 MADS checks and the LF/CRLF relocation case. All
663 active VM tests and the optional TN panel check passed. An isolated
build without pending changes passed its 2,780 selected debug tests
and reproduced both optimized suite images at `$2000` byte-for-byte.
