# MIR6502 whole-program planning

30 December 2026 · Apple M4 Pro · Standalone · [Design](../../MIR6502_WHOLE_PROGRAM_PLANNING_DESIGN.md) · [Plan](../../MIR6502_WHOLE_PROGRAM_PLANNING_IMPLEMENTATION_PLAN.md)

**Placement first passed all nine standalone VM workloads.** It reduced the
number of complete layout solves from 44 to two for full Mr. Robot and from
24 to two for TN at `-O2`. Full Mr. Robot reached the three-second target
by 11 ms. TN missed its target by 781 ms. Both programs grew and took more
6502 cycles at `-O2`. Keep the established search as the default.

## Release comparison

B is the [qualified default](../6502-selection-and-layout/README.md#default-build-check).
Priority gives feasible placement first choice of the optional build.
Goal ranks the same inventory without that preference. Each table entry
below is in B / Priority / Goal order. Seconds are medians, in the pairs
against B. Each compiler produced its own executable at the original origin.

| Standalone `-O2` | Host seconds | Allocation requests, millions | XEX bytes | Exclusive end |
|---|---:|---:|---:|---:|
| Full Mr. Robot | 6.628 / 2.989 / 2.817 | 73.73 / 31.41 / 29.48 | 25,170 / 25,218 / 26,062 | $93AE / $93DE / $972A |
| Practice Mr. Robot | 5.874 / 2.612 / 2.490 | 63.81 / 26.88 / 25.40 | 15,738 / 15,706 / 16,616 | $701A / $6FFA / $7388 |
| TN | 1.901 / 1.581 / 1.226 | 21.75 / 17.48 / 13.84 | 9,182 / 9,308 / 9,831 | $5AB2 / $5B30 / $5D3B |

The [full results](qualification.csv) give exact XEX hashes, VM status,
cycles, allocation requests and bytes, peak live bytes, maximum RSS in KiB,
work counters and time. The [timing samples](paired.csv) identify each
pair. The same serial sample can belong to two pairs. Compare medians
within a pair. Changes in host load across studies make historical times
unsuitable as controls for these ratios.

For full Mr. Robot, Priority reduced requested bytes from 13.77 to 5.91 GB
but increased peak live storage from 115.34 to 121.42 MB. For TN these
values went from 4.66 to 3.73 GB and from 64.09 to 64.39 MB. Retaining
forms, the exact entering choice and proof history has a measurable cost.

## Where the savings came from

[Stage results](stages.csv) include requested routine IDs, conflict choices,
work, VM results and image hashes. The game starts at `$3000` and TN at `$2C00`.
The game's work font starts at $9800. That boundary is a qualification
check only. All sizes below are packaged bytes at `-O2`.

| Policy | Full game | End | First frame | TN | TN directory cycles |
|---|---:|---:|---|---:|---:|
| C, first eligible trial | 27,186 | $9B8E | missed | 9,917 | 892,431 |
| Reserve, existing allocator | 27,023 | $9AEB | missed | 9,467 | 700,558 |
| Joint, combined requests | 26,513 | $98ED | failed | 9,467 | 700,558 |
| Records, local X forwarding and record bases | 25,712 | $95CC | reached | 9,462 | 700,438 |
| Local, other late families and cleanup | 25,218 | $93DE | reached | 9,308 | 668,640 |
| Early, regional pre-home and inline groups | 25,218 | $93DE | reached | 9,308 | 668,640 |
| Priority, placement first | 25,218 | $93DE | reached | 9,308 | 668,640 |

* C spends the full-game comparison on the first inline group and TN's
  on captured comparisons. Reserve defers both. Its game leaf placement
  reduces its own 27,127-byte reference by 104 bytes. Its TN cross-call
  placement saves 468 bytes against 9,935. The reference itself changed.
* Joint starts from the same 27,127 bytes, resolves six game conflicts
  and saves 614 bytes. Its extent still crosses the work font by 237
  bytes. The VM encounters an unsupported opcode before the first sample.
  The TN image is identical to Reserve.
* The first record-base decision accepts seven game routines, including
  interior routines. The Records image clears the boundary by 564 bytes.
  Other independent late decisions reduce it a further 494 bytes.
* Priority reduces the game reference from 26,158 to 25,218 and TN from
  9,849 to 9,308. Replaying under each proposed placement matters.
  The two images can admit different local changes.

## What blocked the default

[First differing records](differences.json) and [candidate estimates](estimates.csv)
show where the runs separate. An absent estimate means the compiler could
not compare those costs. In particular these workloads supplied no common
execution-path cycle estimates across families. The stable producer order
therefore decides many balanced and speed comparisons.

* **Full game.** B accepts three inline groups. The first is caller 30,
  callee 29, with four sites. The regional evaluator could not close the
  dependency set at that choice. Priority instead spends its comparison
  on placement. At `-O2` and `-O3` it adds 48 bytes and takes 3,669 / 9,206
  play / draw cycles against B's 3,652 / 9,192. Goal chooses the product
  group, loses the placement opportunity and takes 3,872 / 9,403 cycles.
  Each reached the first sample, restored the stack and produced the same
  observed game state. At `-Os` both experimental policies choose placement
  and grow by 219 bytes relative to B.
* **Practice.** Priority saves 32 bytes at `-O2` and `-O3`. With four actors
  it takes 220,745 / 482,875 cycles against 219,113 / 480,881. Goal's product
  choice violates both the 16,200-byte size limit and the 540,000-cycle draw
  limit at these goals. It reaches 16,616 bytes and 550,315 draw cycles.
  At `-Os` both choose placement and grow by 129 bytes. The
  [practice check](../../../tools/vm-runtime-tests/tests/mr_robot.rs) covers
  empty and four-actor frames, peak frame time, stack, state and pixels.
* **TN.** B accepts captures in routines 15, 51 and 52 and keeps 57
  unchanged. Priority defers that group. The resulting directory load
  takes 668,640 cycles against 638,758, a 4.7% regression. Panel swap
  stays at 874. Copy workloads rise from 35,789 / 234,365 to
  36,752 / 239,260. Goal spends the comparison on the capture group and
  gives up placement, taking 858,783 directory cycles. At `-Os` Priority
  improves on B's 702,616 cycles but adds 462 bytes. Goal adds 985 bytes.
  All three restore the stack and use ten bytes of peak InitPanels stack.

These are first differences and net results. A change to one binding can
alter several later choices. The observed net difference cannot be assigned
entirely to the first changed site. [Failed VM logs](failures.md) preserve
the distinction between missing the first sample and exceeding a limit
after a successful run. No cycle estimate replaces an unreached sample.

## Work and coverage

[Work by caller](solves.csv) attributes each solve and encoding.
[Regional work](visits.csv) records actual routine expansions, selected
blocks and operations, relinks, failures, replays and admissions. Both
ranked policies used two cores, two full selections, two solves and a single
encoding for every workload. They used no sizing walks. All 18 ranked
requests spent the optional comparison. The one-build objective remains
open for substantial inputs.

A regional answer requires a verified program, retained forms, unchanged
external placements and successful fixups. Relinking still copies selected
forms and rebuilds ranges and physical observations across the program.
For the full game Priority reselected 2,176 blocks containing 25,355
operations in 11 relinks. TN reselected 545 blocks containing 4,917
operations in 12 relinks. The regional pre-home attempts expanded another
44 routines for the game without winning a local change. The work did
not disappear with the complete solves.

A focused test demonstrates a single core, solve and encoding with local
X forwarding and one live register parameter in a leaf. It checks the
full output against independent selection at $3000 and $41C7. Open
dependencies, changed external storage or timing witnesses can prevent
this shortcut. Row address, SArgs and checked-range rewrites remain
outside the local set. Spill compaction needs separate evidence.

[Parity checks](parity.csv) show Observe reproduced B. Shadow also checked 22 game and 12 TN regional
predictions against complete measurements. Its [untraced medians](observer.csv)
were 6.691 versus 6.561 seconds for the game and 1.928 versus 1.895 for TN.
The unset build at the ranked revision matched B's two `-O2` controls,
including the ordered decisions, proofs, XEX, listing, diagnostics,
relocations and map.

Copies adds counters to the Priority implementation. For the two `-O2`
controls it matched Priority's outputs and ordered decisions. The game
made 31 explicit whole-program MIR copies totaling **at least 44,158,280
bytes**. TN made 12 totaling **at least 10,723,344 bytes**. These counts
cover regional expansion, leaf placement and relinking. They include
the top-level arrays, blocks, temporaries and operations. They exclude
strings, nested operands, copied forms and unrelated cloning. Three game
attempts stopped at the frame change check for entry or deferred data.
Two TN attempts needed to reselect a block containing machine code.

## Focused checks outside the workload matrix

Nine additional checks from mixed-runtime tests ran with their runtime
loops restricted to standalone in temporary copies. All passed with
selection unset (Plain). Five passed on Copies. Four expectations for
generated code failed there. The repository tests retain those assertions.

| Test | What happened under placement priority |
|---|---|
| [Address captures](../../../tools/vm-runtime-tests/tests/scalar_captures.rs) | With raw NIR the final inventory was empty. Both configurations emitted 217 bytes. |
| [Argument order](../../../tools/vm-runtime-tests/tests/scalar_captures.rs) | With raw NIR both emitted 362 bytes. With placement disabled both optimized versions emitted 361 bytes. With placement enabled the optimized scalar group saved 16 bytes. |
| [Inline arguments across distant edges](../../../tools/vm-runtime-tests/tests/inline_scalar.rs) | Placement won the comparison. The call remained. Both versions took 127,872 cycles over all 256 inputs at each of two origins. |
| [Loop layout](../../../tests/mir6502_loop_layout.rs) | Cleanup took the comparison before rotation. Both versions produced the same 32-byte loop. |

Separate VM checks recorded the sizes and cycles and continued through
the value, address, evaluation order and stack checks. The unrotated
loop matched one pass over ascending, descending and permuted arrays.
Tracing reproduced the untraced artifacts in each case. Those checks
establish behavior on these inputs. The missed optimizations remain
quality regressions.

## Reproduction

Use Python 3.12 and the locked Rust dependencies. The release runs used
rustc 1.99.0 on `aarch64-apple-darwin`. Follow the
[input preparation](../6502-compiler-performance/README.md#reproduction)
and [release build procedure](../6502-selection-and-layout/README.md#reproduce-from-the-repository-root)
with a fresh work directory. Use the revisions and build-time settings
in [builds.csv](builds.csv). Unset `ACTIONC_MIR6502_SELECTION` for B and
Plain. For the others set it to the value in the selection column before
building. Keep `ACTIONC_EXPERIMENTAL_X_PLAN` unset. Keep the measurement
scripts from this revision available throughout.

Use the same generated input directory in every checkout. Run
`run.py WORK prepare` once and `run.py WORK identify LABEL` from each
build's clean revision after copying the release binaries and library.
The B control reused the previously checked default release and its
matching captures. Its VM checks and paired timings ran again here.

```sh
v=build/whole-program
q=docs/benchmarks/6502-selection-and-layout
p=docs/benchmarks/6502-whole-program-planning

python3 "$q/compare.py" "$v" capture B Priority Goal --final
for label in B Priority Goal
do
  python3 "$q/work.py" "$v" "$label" --final
done
```

For each captured case run the [exact standalone VM test](../6502-selection-and-layout/README.md#reproduction)
linked against that label's library. Set `ACTIONC_SELECTION_IMAGE` to the
absolute case directory and `ACTIONC_TN_HOME_CYCLES=1`. Record stdout
and stderr together in `vm.log` there. Preserve failures. Measure
allocations separately, then time serially with tracing disabled. Each
case has one warmup and three alternating measured rounds per build.
Repeat a pair in reverse order when either spread exceeds 5% or the
second median is over 2% slower. Every timed XEX must match its capture.

```sh
python3 "$q/allocations.py" "$v" B Priority Goal
python3 "$p/timing.py" "$v"
python3 "$p/report.py" "$v" B Priority --final
python3 "$p/report.py" "$v" B Goal --final
python3 "$p/report.py" "$v" Priority Goal --final
python3 "$p/evidence.py" "$v" "$p"
```

The two reports involving Goal write their results and exit unsuccessfully
on the practice cases. Inspect these failures before publishing. The
publisher checks matching candidate inventories and reconciles each
choice with the reservation and actual work.

To reproduce the intermediate tables, capture the other labels, audit
their work and run the matching VM cases without `--final` on capture or
work. This limits them to the two `-O2` controls. Compare B with Observe,
Shadow and Plain, then Priority with Copies, using
`compare.py WORK measurement FIRST SECOND`. Run
`compare.py WORK time B Shadow --rounds 3` separately. Use
`history.py WORK DESTINATION` for the stage, parity, build, observer and
failure records. [Initial controls](controls.csv) are the earlier B/C
audit before the final timing and allocation runs.
