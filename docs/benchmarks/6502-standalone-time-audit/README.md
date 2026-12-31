# Where standalone actionc spends its time

30 December 2026 · Compiler `9f0adc33` · Apple M4 Pro · macOS 15.8.5 · rustc 1.99.0

**TN takes 1.460 s and full Mr. Robot takes 2.735 s** with the default
modern MIR6502 standalone `-O2` compiler. Backend work occupies 94% and
85% of the compiler worker respectively. Each build makes **one** zero-page
decision, runs late optimization once and encodes one final image.

**Small edits still trigger whole-program work.** Across three TN trials
and five game trials, local lowering took just **4 ms and 28 ms**. The next
step visited every routine on each trial and took **147 ms and 543 ms**.
Start by testing whether captured byte comparisons can share one pass.

| Ordinary release CLI | TN | Full Mr. Robot |
|---|---:|---:|
| Wall time, median of six | 1.460 s | 2.735 s |
| Wall time, range | 1.448–1.488 s | 2.722–2.752 s |
| Process CPU time, median | 1.458 s | 2.732 s |
| XEX bytes | 9,193 | 25,200 |
| [Existing time target](../6502-standalone-cost/README.md) | 0.800 s | 3.000 s |

TN needs to save **660 ms**. Even eliminating the entire 235 ms of core
trials and 171 ms of late rechecks would leave about 1.05 s. Those figures
include necessary work, so a solution for TN also needs cheaper analysis
or less rebuilding during placement. The game meets its current target.

## Time and allocation requests by stage

Each row owns a separate portion of the compiler worker. Times are medians
in milliseconds. Requests include reallocations and are in millions.
The [phase data](phases.csv) include ranges and exact counts.

| Stage | TN ms | TN % | TN M | Game ms | Game % | Game M |
|---|---:|---:|---:|---:|---:|---:|
| Source loading, semantics, SemIR, linking and CLI remainder | 15 | 1.1 | 0.15 | 31 | 1.1 | 0.47 |
| Prepare and optimize linked NIR | 67 | 4.5 | 0.79 | 382 | 13.9 | 4.21 |
| Set up the MIR core | 8 | 0.5 | 0.12 | 25 | 0.9 | 0.37 |
| Build the initial core | 233 | 15.9 | 3.33 | 346 | 12.6 | 4.70 |
| Freeze the initial emission plan | 5 | 0.4 | 0.06 | 11 | 0.4 | 0.12 |
| **Try core optimizations** | **235** | **16.0** | **2.62** | **772** | **28.1** | **8.66** |
| Choose parameter and local homes | 23 | 1.6 | 0.26 | 33 | 1.2 | 0.42 |
| **Apply placement, rebuild and resolve spills** | **280** | **19.1** | **3.71** | **420** | **15.3** | **5.29** |
| **Late optimizations** | **375** | **25.5** | **3.42** | **419** | **15.3** | **3.43** |
| Late cleanup | 185 | 12.6 | 1.69 | 241 | 8.7 | 2.06 |
| Finalize the image | 23 | 1.6 | 0.22 | 33 | 1.2 | 0.32 |
| Check chosen homes against the final image | 9 | 0.6 | 0.12 | 11 | 0.4 | 0.13 |
| Other backend work | 9 | 0.6 | 0.06 | 18 | 0.7 | 0.15 |
| **Worker total** | **1,467** | **100** | **16.56** | **2,749** | **100** | **30.33** |

The worker starts inside `run_compiler`. Its timers add some overhead.
Independent medians and rounding can make columns differ slightly from
their totals. All subsequent timings describe work **inside** this table.
The [function totals](scopes.csv) and [breakdown by stage](breakdown.csv)
include nested calls and can overlap.

## Why a small change makes the compiler revisit every routine

[Core selection](../../../src/mir6502/selection.rs) starts with one
ordinary program. It tries alternatives, then installs the chosen storage
layout. [Procedure lowering](../../../src/mir6502/materialize/procedure.rs)
can reuse local results. The following
[pass over the program](../../../src/mir6502/materialize.rs#L1796)
assigns physical bytes, refreshes callee facts, rewrites routines and
checks the result. It still runs on all routines.

| Part of procedure expansion | TN calls | TN ms | Game calls | Game ms |
|---|---:|---:|---:|---:|
| Initial local lowering | 1 | 177 | 1 | 226 |
| Initial pass over the program | 1 | 49 | 1 | 108 |
| Local lowering during trials | 3 | 4 | 5 | 28 |
| Passes over the program during trials | 3 | 147 | 5 | 543 |
| Local lowering after placement | 1 | 167 | 1 | 210 |
| Pass over the program after placement | 1 | 49 | 1 | 109 |
| **All of `expand_routines`, including other work** | **5** | **616** | **7** | **1,274** |

The [trace](work.csv) reports three and five changed procedure bodies
across the trials. The structural rewrites in the local step ran three
and five times. The same group in the following pass ran **291 times
(3 × 97)** and **505 times (5 × 101)**. This explains how the compiler
can record 332 and 531 local cache hits and still spend so much time
expanding procedures. The repeated whole-program passes alone requested
1.54 million and 5.86 million allocations.

- On TN, captured byte comparison trials account for 213 of 235 ms.
- On the game, captured byte comparisons take 292 ms, scalar captures
  169 ms, inlining 158 ms and loop motion 139 ms.
- Revising the linked emission plan took 41 ms over 11 calls on TN and
  70 ms over nine on the game, including checks. Each build needed one
  full layout solve and one byte encoding.

### What zero-page placement costs

The [selector](../../../src/mir6502/parameter_homes/initial.rs) takes
885 ms and 1,147 ms from entry to return because it calls
[the rest of the backend](../../../src/mir6502/preparation/leaf.rs#L122).
The actual choice takes 23 ms and 33 ms. Building the
[shared reservation pool](../../../src/mir6502/parameter_homes/zero_page.rs)
during earlier expansion takes 12 ms and 14 ms across four and six scans.

The expensive part of applying the choice is `rebind_procedures` at
223 ms and 332 ms. Layout changes invalidate local lowering for 53 TN
routines and 70 game routines. Discovering spill placements takes a
further 23 ms and 38 ms. Both programs finish without falling back to
the older search. The [previous comparison](../6502-zero-page-allocation/README.md)
covers the effect of this policy on image size and execution.

### What remains after one late pass

A later edit can invalidate a previous choice.
[Preservation checks](../../../src/mir6502/late_cleanup/preservation.rs)
replay earlier decisions during late optimization and cleanup.

| Selected decisions checked again | TN calls | TN ms | Game calls | Game ms |
|---|---:|---:|---:|---:|
| Pointer retention | 5 | 126 | 2 | 93 |
| Register copies | 6 | 20 | 3 | 40 |
| All families, including the above | 18 | 171 | 10 | 149 |

TN spends 134 ms on these checks during late optimization and 37 ms
during cleanup. The game's split is 84 ms and 64 ms. This work remains
even though neither program needs a second late pass.

## What the backend computes repeatedly

Four MIR analyses and the MIR verifier together occupy **619 ms on TN
(42.2%) and 915 ms on the game (33.3%)**. These totals count each
interval once, including nested work. They account for 6.70 million
and 10.20 million allocation requests. This is a second view of the
same stages, especially core trials, rebinding and late optimization.

| Inclusive measurement | TN calls | TN ms | Game calls | Game ms |
|---|---:|---:|---:|---:|
| Verify MIR with its binding phase | 42 | 253 | 55 | 401 |
| Analyze callee exit facts | 36 | 253 | 30 | 289 |
| Of those, called inside verification | 12 | 120 | 10 | 130 |
| Compute available machine values | 13,651 | 187 | 13,568 | 235 |
| Analyze definitions of storage locations | 2,908 | 91 | 4,658 | 270 |
| Collect numeric memory observations with a layout | 31 | 123 | 22 | 68 |

For example, adding verification and callee analysis would count
120 ms and 130 ms twice. A call counts one invocation at the measured
boundary. Individual invocations can operate on very different inputs.

### Allocation pressure in an ordinary release build

The [six stack profiles](profile.csv) cover 3,583 TN and 6,948 game
samples in the compiler worker. These are sample shares, with one vote
per sampled stack in each matching row. The rows overlap.

| Where the sample landed | TN | Game |
|---|---:|---:|
| Innermost frame in the system allocator | 38.6% | 36.8% |
| System allocator anywhere on the stack | 43.4% | 41.7% |
| Inside the shared dataflow solver | 30.1% | 20.6% |
| Inside both dataflow and the allocator | 12.5% | 8.2% |
| Inside MIR operation effect classification | 11.4% | 11.0% |

The allocator includes freeing and resizing. Its sample share gives
no direct estimate of the speedup from removing requests. Among solver
samples, the main callers on TN were reaching definitions (395 of 1,077)
and machine values (326). On the game they were storage definitions
(457 of 1,430) and machine values (439). Reducing repeated solves would
address computation and allocation together.

## Why Mr. Robot spends more time in NIR

The difference in linked NIR preparation is **315 ms**. The
[NIR optimizer](../../../src/nir.rs#L94) takes the scalar path on TN.
The game contains aggregate captures, so the compiler repeats storage
and value optimization until stable, once before scalar promotion and
once after. The two calls consume **323 ms** over four iterations in
total. Promotion itself takes 10 ms.

Inside linked NIR preparation, the NIR verifier ran 14 times on TN
(21 ms) and 55 times on the game (140 ms). Of the latter, 50 calls
(127 ms) came from the two storage optimization loops. These times
are already included in the optimizer. Counting verifier calls across
the entire CLI would also include smaller backend requests.

## Recommended experiments

1. **Reduce complete passes during core trials.** Start with captured
   byte comparisons, the largest core family on both inputs. In a private
   build, collect compatible local edits and try them together. Compare
   the number of whole-program passes, elapsed time, decisions and bytes
   with today's compiler. Check disagreements before changing the search.
   The 147 ms and 543 ms above cover *all* trial families and include
   the cost of useful decisions.
2. **For TN, measure why the same facts are rebuilt.** Count identical
   routine, layout and callee inputs across binding and late validation.
   Start with the five pointer retention replays and the verifier's
   requests for callee exit facts. Compare the cost of identifying equal
   inputs with the cost of solving again. Earlier experiments with
   [proof reuse](../6502-incremental-rewrite-validation/README.md) and
   [local lowering reuse](../6502-persistent-procedure-analysis/README.md)
   produced mixed results. Keep full verification as the reference.
3. **Keep the NIR work on the backlog.** If the game becomes the
   priority, count how many routines and blocks change on each of the
   four storage iterations. Preserve verifier guarantees when evaluating
   a narrower schedule.

For each experiment use paired ordinary CLI times and compare both XEX
files, diagnostics and the [existing standalone VM checks](../6502-zero-page-allocation/README.md).
The audit measures opportunity. It does not establish how much work can
safely be removed.

## Method and reproduction

- **[Wall and CPU times](samples.csv).** Warm up each build, then alternate
  order in six serial pairs of fresh processes per input. The stock CLI
  includes startup, compilation, diagnostics, writing the XEX and exit.
  The paired median difference between the timed build and stock was
  +11.0 ms on TN and +17.7 ms on the game, under 1% in both cases.
  These differences include code generation changes and writing timer
  data. Individual scopes can have different measurement errors.
- **[Timers](meter.rs).** A [disposable checkout](build.py) records
  nested intervals in a preallocated buffer on the compiler thread.
  Each interval contributes its duration less its direct children to
  the enclosing stage. The [driver](audit.py) checks that the stages
  sum to the worker in every run. The same calculation gives request
  counts from a separate run with the [counting allocator](../6502-compiler-performance/alloc.rs).
  All event trees matched. The count excludes process startup and the
  timer report. Timings from the counting build are discarded.
- **Independent checks.** Three ordinary runs per input used macOS
  `sample` at a requested 1 ms interval. Attachment misses early work,
  so the phase table uses timers. A separate `actionc-emit` trace
  checked work counts. Every CLI image and the traced image matched the
  [previously qualified output](../6502-zero-page-allocation/work.csv).
  CLI diagnostics matched each input's warm-up. The [summary](summary.csv)
  includes SHA-256 digests. These measurements cover the two standalone
  programs only. No VM execution was timed.

Use a macOS checkout at `9f0adc33` with this audit directory present.
Prepare the [original room pack and Atari graphics](../../../samples/mr-robot/README.md#build-and-test)
under `build/mr-robot`. From the repository root run

```sh
audit=docs/benchmarks/6502-standalone-time-audit
python3 "$audit/build.py"
python3 "$audit/audit.py" sample measure trace report
```

The driver uses the previous study's [CLI arguments](../6502-zero-page-allocation/study.py)
for modern TN at `$2C00` and the full game at `$3000`. It removes
`ACTIONC_*` environment overrides. The instrumented build is pinned
to the audited revision. The stock build uses the current checkout.
Results go to `build/zp/audit`, leaving the published CSVs untouched.
