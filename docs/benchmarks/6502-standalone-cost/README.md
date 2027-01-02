# Where standalone MIR6502 compilation spends its time

30 December 2026 · Apple M4 Pro · Modern Action! · Standalone · `-O2`

**TN takes 0.263 s with local optimizations and 1.387 s with Estimated.**
That leaves 0.537 s for selection within the 0.8 s target. Estimated
currently adds 1.124 s. Reaching the target requires cutting that
difference by about 52% while retaining the useful decisions.

**Keep cross-call parameter placement.** Its one proposal saved 557 bytes
on TN and 949 on the full game. Investigate how to avoid doing late
optimization twice for that decision. At the normal origin both
faster game controls place part of the image in memory the game overwrites.
Neither is a viable compiler setting. The default policy B is unchanged and outside this study.

## Four cumulative measurements

[Median wall time](times.csv) in seconds with the range of
[six separate launches](samples.csv) in parentheses. All four settings
consume the same source and produce the same printed optimized linked NIR
for each program.

| Last stage enabled | TN at `$2C00` | Full Mr. Robot at `$3000` |
|---|---:|---:|
| Frontend through linked NIR | 0.062 (0.061–0.063) | 0.294 (0.293–0.297) |
| Basic MIR6502 and XEX | 0.242 (0.241–0.250) | 0.565 (0.563–0.570) |
| Local optimizations and XEX | 0.263 (0.262–0.265) | 0.586 (0.584–0.599) |
| Estimated and XEX | 1.387 (1.379–1.391) | 2.637 (2.632–2.649) |

The basic backend adds 180 ms on TN and 271 ms on Mr. Robot. Enabling
local optimizations adds about 21 ms on each. Moving from Local to
Estimated adds 1.124 s and 2.051 s, or **81% and 78%** of their respective
Estimated times. These differences include changes in the generated
program and the work needed to verify it. They cannot isolate the time
spent on rejected proposals. The full game met the 3.0 s target in this
session.

### What changes between runs

- **Frontend** stops just after linked NIR preparation. A private sentinel
  returns through the compiler and CLI, dropping the program normally.
  This includes startup, input, diagnostics and teardown. No XEX is written.
- **Basic** takes one checked MIR6502 path with the optional switches off
  and conservative callee facts from the outset. It retains standalone
  helper resolution, the [branch conversion](../../../src/mir6502/materialize/temps.rs#L1365)
  needed to eliminate virtual Boolean tests, unconditional local rewrites,
  verification, layout, branch shortening and encoding. Disabling the
  whole branch conversion failed verification. Taking the conservative
  path immediately reproduced both XEX files from an initial run that
  tried and abandoned stronger callee facts.
- **Local** uses the optimized routine passes and verified callee facts.
  Both single-pass settings bypass family comparisons, alternative
  products, inlining trials, placement, costed late edits, outlining and
  loop rotation. Both omit the checkpoints used to revisit a decision.
- **Estimated** uses the full Estimated policy from [the measured
  revision](build.csv). Its XEX, diagnostics and listing match the
  [previous Estimated build with frozen facts](../6502-persistent-procedure-analysis/qualification.csv)
  on each input.

## What repeats

[Work counters and allocation requests](work.csv) come from independent
runs. The allocator includes successful resizes. Each backend run has
**one** full materialization, form selection, layout solve and byte
encoding, with no sizing walk or fallback. Regional work can still be
substantial.

| Input | Stage | Allocation requests | Regional expansions | Regional relinks | Callee visits | Late validation checks / replays |
|---|---|---:|---:|---:|---:|---:|
| TN | Frontend | 944,420 | — | — | — | — |
| TN | Basic | 3,991,154 | 0 | 0 | 0 | 0 / 0 |
| TN | Local | 4,344,832 | 0 | 0 | 182 | 0 / 0 |
| TN | Estimated | 18,634,600 | 56 | 18 | 8,643 | 36 / 30 |
| Full game | Frontend | 4,671,918 | — | — | — | — |
| Full game | Basic | 9,395,703 | 0 | 0 | 0 | 0 / 0 |
| Full game | Local | 9,758,785 | 0 | 0 | 209 | 0 / 0 |
| Full game | Estimated | 34,753,439 | 75 | 15 | 7,668 | 25 / 25 |

The [worker profiles](profiles.csv) assign each sample to one enclosing
scope. Local spends 75% of TN samples in core materialization. On the
game, linked NIR preparation and core materialization each account for
about 46% of Local. The expensive new work under Estimated includes
[comparing a placement](../../../src/mir6502/parameter_homes.rs#L57)
after the compiler has already finished a reference image.

| Estimated worker samples | TN | Full game |
|---|---:|---:|
| Rebind procedures for placement | 13.7% | 9.8% |
| Run the later passes again after rebinding | 34.0% | 22.2% |
| Other work inside placement selection | 4.9% | 3.8% |
| **Total inside placement selection** | **52.6%** | **35.8%** |

The single accepted cross-call placement changed the linked comparison
from 9,750 to 9,193 bytes on TN and 26,149 to 25,200 on Mr. Robot.
[Resuming after placement](../../../src/mir6502/preparation.rs#L341)
includes late optimization, cleanup, proofs and image finalization.
The total includes useful work that must still happen at least once.

**Next experiment.** Measure a placement decision made before the first
late pass. Use the existing two-image comparison as an independent
check of the proposed winner, final bytes and relocation proofs. Count
how often the early decision needs the existing fallback. The
[placement requirements](../../MIR6502_WHOLE_PROGRAM_PLANNING_DESIGN.md#make-one-placement-proposal)
explain why the reference map matters. Even a hypothetical 34% reduction
in TN wall time leaves about 0.92 s, so also measure which earlier trials
change the winning program. Use 0.8 s and the original VM checks as
acceptance criteria.

## What the smaller images buy

The [standalone VM results](vm.csv) check the recompiled bytes against
each captured image. All three TN images passed the [directory, panel,
copy and menu checks](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L966).
Estimated saves 742 bytes and 28% of the 64-file initialization cycles
relative to Local.

| Stage | TN XEX bytes | InitPanels cycles | Full game XEX bytes | Last address at `$3000` | First frame |
|---|---:|---:|---:|---|---|
| Basic | 10,156 | 1,048,319 | 27,886 | `$9CE1` | Failed at `$9B49` |
| Local | 9,935 | 892,458 | 27,127 | `$99EA` | Failed to reach `$9084` |
| Estimated | 9,193 | 639,458 | 25,200 | `$9263` | Passed |

The end address is inclusive for the first XEX segment. Basic and Local
overlap [WorkFont at `$9800`](../../../samples/mr-robot/machine.act#L23).
Basic also overlaps WorkScreen at `$9C00`. The game [writes a full
kilobyte](../../../samples/mr-robot/machine.act#L582) to WorkFont.

In a separate untimed diagnostic, recompiling at `$2800` put all three
segments below WorkFont. The same [first-frame check](../../../tools/vm-runtime-tests/tests/mr_robot.rs#L860)
passed with state `[4, 109, 10, 4]` in each case. Play and draw took
4,581 / 10,045 cycles for Basic, 4,463 / 9,874 for Local and
3,669 / 9,206 for Estimated. This supports the overlap diagnosis. The
two failures at the normal origin remain in the results.

## Method and reproduction

[The builder](cost_build.py) patches only a temporary detached worktree.
[The controls](cost.rs) share one release executable. [The driver](study.py)
runs two serial batches per input. Each starts with one warm-up per
setting and alternates the order over three measured rounds. The second
batch reverses the order. Wall time includes process startup through
exit and the XEX write where applicable. Every run checks diagnostics
and output against its own capture outside the timed interval.

A separate [four-pair comparison](reference.csv) checked the study
executable against the archived EFacts release in alternating order.
Study and archive medians were 1.323 / 1.325 s on TN and 2.570 / 2.543 s
on the game. Both executables ran faster than the [previous session](../6502-persistent-procedure-analysis/README.md#development-controls).
Do not count that difference as a compiler improvement.

The allocation observer, trace, VM and macOS `sample` runs are untimed.
Each program and setting has a separate profile with repeated compilations
in a single worker for roughly four seconds or longer. The 1 ms sampler
attaches after launch and can miss early work. Scope percentages describe
sampled stacks, with nested work counted once. They are approximate.

Run on macOS from the repository root with Python 3.12, Rust 1.99,
the [generated game modules](../../../samples/mr-robot/README.md#build-and-test)
and the [recorded inputs](../6502-incremental-callee-analysis/inputs.csv).
Use a fresh work directory. The report commands replace CSV files here.

```sh
set -eu
d=docs/benchmarks/6502-standalone-cost
w=build/standalone-cost
python3 -m unittest discover -s "$d"
python3 "$d/cost_build.py" "$w"
cargo build --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --lib
for step in capture audit vm relocated timed sample report
do
  python3 "$d/study.py" "$step" "$w"
done
```

The optional archive comparison requires the exact [EFacts executable](../6502-persistent-procedure-analysis/builds.csv)
under `$PREVIOUS/EFacts`. Run it separately while the machine is idle.

```sh
python3 "$d/study.py" reference "$w" "$PREVIOUS/EFacts"
```
