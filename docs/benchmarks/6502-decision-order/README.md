# MIR6502 decision order

[Implementation plan](../../MIR6502_DECISION_ORDER_IMPLEMENTATION_PLAN.md) · modern standalone

## Isolate timing during placement

The [eight runs](placement.csv) vary admission past the first estimate
and the treatment of timing when applying homes. All four controls
match the [original experiment](../6502-leaf-eligibility/outcomes.csv)
byte for byte. The independent policy retains ABI, growth, binding,
exit, helper and physical checks. Both policies still do the initial
linked pricing in this experiment.

| Admitted groups | XEX with timing veto | XEX with independent placement | Independent play / draw |
|---|---:|---:|---:|
| Normal policy | 25,200 | 25,200 | 3,669 / 9,206 |
| Jump | 25,206 | 25,206 | 3,669 / 9,206 |
| Walk | 26,158 | 25,209 | 3,652 / 9,206 |
| Both | 26,159 | 25,215 | 3,652 / 9,206 |

The Walk-only image ends at $926C inclusive. Keeping placement recovers
949 bytes compared with the failed placement. The normal policy still
declines both groups. With both admitted, the new policy spends 15 bytes
over normal and saves 17 cycles on the sampled play phase.

The [path test](../../../tools/vm-runtime-tests/tests/mr_robot.rs#L860)
measures the routines directly from real tick entries. The six columns
in `path_cycles` are Walk on a ladder, fire bypass, climb, Jump on a
ladder, landing and early jump. Normal gives 250/256/427/147/132/79
cycles. Admitting both with independent placement gives
233/256/427/128/110/74. All runs check the returned motion and stack.
The frame test also checks stack and tick and reports the same four
state values across all runs. These are selected paths within one game.

Run `python3 docs/benchmarks/6502-decision-order/placement.py` from the
repository root with the original game inputs prepared. It builds the
pinned compiler in a temporary worktree. Only that tree has the study
overrides for caller IDs and timing. The traced and ordinary CLI images
must match, and the VM loader recompiles each captured executable.

## Standalone qualification

30 December 2026 · Apple M4 Pro · macOS 15.8.5 · rustc 1.99.0

The private `order` build eliminates early linked comparisons and the
second lowering for placement. It compiled the full game about half a
second faster. **The generated code regressed when we moved allocation
ahead of instruction selection.** The intermediate build isolates that
change from earlier call and structural decisions.

### Host cost

All 18 [serial pairs](pairs.csv) favored the new path. Both releases
were warm. Each sample ran a new CLI process at `-O2` with the project
allocator, `MallocNanoZone` unset and tracing off. Order alternated over
six pairs per application. The last two columns are the median difference
and median percentage saving within pairs. Noise is the median absolute
deviation of the control times.

| Application | Control median | Noise | Order median | Paired saving | Saving |
|---|---:|---:|---:|---:|---:|
| TN | 660.8 ms | 1.4 ms | 479.3 ms | 181.6 ms | 27.4% |
| Mr. Robot, full | 1,508.4 ms | 5.9 ms | 992.0 ms | 514.1 ms | 34.1% |
| Mr. Robot, practice | 1,341.7 ms | 0.9 ms | 895.6 ms | 446.7 ms | 33.3% |

The paired ranges were 172–187, 497–524 and 419–452 ms respectively.
The new times also beat the [previous audit](../6502-standalone-profile/README.md)
and the 800 ms TN and 3,000 ms game targets.

[Allocation counts and memory](allocations.csv) came from separate runs.
Requests include resizes. Peak RSS is from the uninstrumented CLI.

| Application | Requests, control → order | Reduction | Peak RSS, control → order |
|---|---:|---:|---:|
| TN | 10.38 M → 7.23 M | 30.3% | 77.8 → 70.7 MiB |
| Full | 24.98 M → 15.19 M | 39.2% | 135.1 → 134.5 MiB |
| Practice | 21.68 M → 13.31 M | 38.6% | 115.0 → 114.8 MiB |

The [instrumented stage medians](phases.csv) explain most of the saving.
In the full game, early trials cost 357 ms and rebinding cost 219 ms.
Call and structural planning together cost 4.7 ms in the new build.
Late selection increased from 251 to 308 ms. In TN, trials and rebinding
cost 48 and 109 ms, and the new planners took 1.6 ms. These are separate
measurements and individual stage medians do not sum to a CLI time.

[Work counters](work.csv) show one source inventory, one allocation, one
complete lowering, one late completion, one layout solve and one encoding
on all three programs. Branch relaxation iterates within the solve.
All three finished without recovery or a binding replay. Regional routine
expansions fell from 56, 75 and 71 to zero. Later optimizations still
relink affected regions 7, 6 and 6 times. They also recheck preservation
against the current instructions and physical map.

### Generated code

[Images and occupied ends](images.csv) and [VM measurements](vm.csv)
cover three applications at three optimization levels. Every test passed.
The six `-O3` and `-Os` pairs had identical XEX bytes. The table shows
`-O2` with the [intermediate structural build](structural.csv) between
the two endpoints. TN uses origin `$2C00`, both games `$3000`.

| Application | Control bytes | Structural bytes | Order bytes | Order end, inclusive |
|---|---:|---:|---:|---|
| TN | 9,193 | 9,193 | 9,590 | `$5169` |
| Full | 25,200 | 25,203 | 25,489 | `$9384` |
| Practice | 15,690 | 15,693 | 16,014 | `$6E81` |

All sampled cycle counts in the intermediate build matched the control.
The following changes appear with early allocation.

| VM workload | Control cycles | Order cycles |
|---|---:|---:|
| TN InitPanels, 64 files | 639,458 | 638,357 |
| TN SwapWin, each direction | 874 | 882 |
| TN copy, two workloads | 35,791 / 234,339 | 36,172 / 235,837 |
| Full game play / draw | 3,669 / 9,206 | 3,849 / 9,228 |
| Practice play / draw, 64 frames with four actors | 220,937 / 482,875 | 231,786 / 483,537 |
| Practice peak frame, zero / four actors | 6,493 / 12,203 | 6,645 / 12,390 |

The practice tests check size, frame limits, stack, state and pixels.
The full game tests check one tick and six specific paths. The TN tests
exercise directory loading, panels, copies and menus. These results cover
the tested workloads and do not establish equivalence for all source
programs.

### What changed

**Calls, slices 4–5.** The [estimator](../../../src/mir6502/materialize/inlining_estimate.rs)
declines all three groups in the game. The two direct predicate groups
each predict 8 bytes of growth and a 10-cycle saving. Their reservations
are 94 bytes for Jump and 100 for Walk against 32 allowed per site.
The four-site TryClimb group reserves 351 bytes against 128 and predicts
only two cycles saved. TN has no eligible group.

[Controlled admissions on the new route](admission.csv) keep the same
allocator and override only the estimate gate for Jump and Walk.
Jump costs one byte and saves 25 and 27 cycles on the two ladder paths.
Walk costs nine bytes and saves 20 cycles on the sampled play path.
Its bypass takes 256 cycles in both images. Together they cost ten bytes.
Both are missed wins. There were no normally admitted game groups on
which to measure false wins. These results leave the estimates too
conservative for those sites. They also do not certify every growth
bound across alternative storage layouts. Forms with unpriced helpers
stay out of the planner.

**Structural choices, slices 6–7.** Omitting motion saves three bytes
in the full game without changing the sampled cycles. This is the first
observed size loss. Keeping the same operations did not guarantee the
same cost after live ranges changed. Omitting captured comparisons costs
18 bytes in the full game and [18 bytes in TN](tn-compares.csv). TN
retains three comparison rewrites, but their final marginal saving is
16 bytes smaller than in the [release study](../6502-standalone-profile/families.csv).
The intermediate TN XEX still matches the release exactly. Store and
home refinements that require comparing images, fused comparison loops,
and optional aggregate and product competitors use ordinary forms.

**Allocation, slices 8–9.** Most of the size loss and the sampled cycle
regressions start here. The [allocator](../../../src/mir6502/parameter_homes/initial/ordered.rs)
uses the selected typed operations for both request discovery and
call-site analysis. Some queries still require expanded entry and
write facts. In particular, [temporary definitions](../../../src/mir6502/analysis/known_callees.rs#L1174-L1186)
have no physical write footprint yet. Publishing a precise effect on
that basis would be unsafe. TN reports 48 unbounded normal-return
dependencies, up from one, and 17 extra entry-register rejections, up
from zero. The game reports 27 and six, up from three and zero.

The owners of proposed homes change from 31 to 23 in TN and from 34
to 29 in the full game. By routine ID, TN loses 18 proposals and gains
ten. The game loses ten and gains five. These are candidate counts.
The measurements do not establish the value of every missing proposal. Across
the independent per-routine `$E0–$EF` spill windows, TN has 893 unused
lanes and the full game has 1,372. Those totals count the same physical
bytes in different routines. Newly created spills can use that local
capacity or ordinary memory. Cross-call spill promotion remains off.

The next useful experiment is to derive the missing argument and
temporary requirements for a small set of typed operations and compare
them with the actual entry and write facts after lowering. Keep the
physical checks and the control images fixed. Loosening inline budgets
alone cannot recover the placement losses.

### Reproduction

Use the repository root with the original game inputs prepared. The
[driver](qualify.py) pins the control at `755e5e0c` and candidate at
`956e755e`. The control used for the paired measurements was built from
`3fb0d755`, which has identical compiler sources. The intermediate
revision is `1bb03f31`. Use a fresh build directory. The scripts replace
the corresponding result CSV files in this directory.

```sh
export ORDER_WORK="$PWD/build/order-reproduction"
q=docs/benchmarks/6502-decision-order
python3 "$q/qualify.py" build images replay intermediate work allocations timed
python3 "$q/phases.py" build base
python3 "$q/phases.py" build order
python3 "$q/phases.py" run
python3 "$q/admission.py"
ACTIONC_MIR6502_SELECTION=order cargo test --lib -- standalone_ordered --include-ignored
```

[Phase probes](phases.py) and [admission overrides](admission.py) use
disposable source trees. The [fixed-input tests](../../../src/mir6502/selection/fixed/workload.rs)
compare the typed assignment and fresh lowering, late observations,
relinked output, maps, relocations and listings. They include tracing
disabled, enabled and truncated. The [recovery tests](../../../src/mir6502/selection/early.rs)
inject failures at reservation, symbolic resolution and final placement.
Only the work counters survive a retry.
