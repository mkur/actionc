# Persistent procedure analysis and incremental rebinding

30 December 2026 · Modern Atari 6502 · Standalone · Apple M4 Pro
· [Design](../../MIR6502_PERSISTENT_PROCEDURE_ANALYSIS_AND_REBINDING_DESIGN.md)
· [Implementation plan](../../MIR6502_PERSISTENT_PROCEDURE_ANALYSIS_AND_REBINDING_IMPLEMENTATION_PLAN.md)
· [Previous results](../6502-incremental-rewrite-validation/README.md)

## Decision

**Retain frozen rewrite summaries under Strict and Estimated. Keep
the established search (B) as the compiler default.** Each policy
keeps its existing trial sequence. No saved work is spent on extra
candidates.

### Development controls

Median seconds at `-O2` include startup, compilation and the XEX
write. Each row uses one executable and changes the settings of
the output request. Each of the four individual options is paired
with Off. All combines the four.

| Policy | Input | Off | Facts | Homes | Lower | Blocks | All | Facts vs Off |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| Strict | TN | 1.758 | 1.679 | 1.746 | 1.747 | 1.755 | 1.668 | −4.50% |
| Estimated | TN | 1.773 | 1.707 | 1.772 | 1.779 | 1.789 | 1.700 | −3.74% |
| Strict | Full game | 2.897 | 2.855 | 2.886 | 2.916 | 2.935 | 2.876 | −1.44% |
| Estimated | Full game | 3.332 | 3.283 | 3.345 | 3.340 | 3.352 | 3.269 | −1.46% |

Facts was faster in **11 of the 12 paired observations**. The other
individual options each slowed at least one control. Combining them
with Facts improved the TN medians by another 7–11 ms but lost 20 ms
on the Strict full game. Keep them available for experiments only.

The [raw samples](samples.csv) and [paired medians](times.csv)
use the [repeat rule](../6502-whole-program-planning/timing.py). A
single alternating stream supplies several pairs after warm-up.
Reverse rounds count only for pairs that required them. Every timed
run had to reproduce its reference XEX. The goals of 0.8 seconds on
TN and 3.0 seconds on the full game still apply.

### Standalone timing matrix

Times are paired medians in seconds. The matrix rechecks a slowdown
when Facts takes longer in all three initial rounds, even if the
difference is below 2%. The Estimated practice cases at `-O2` and
`-O3` triggered repeats because the times varied by more than 5%.
Both run orders favored Facts.

| Program | Goal | Strict Off | Strict Facts | Change | Estimated Off | Estimated Facts | Change |
|---|---|---:|---:|---:|---:|---:|---:|
| TN | `-O2` | 1.758 | 1.679 | −4.50% | 1.773 | 1.707 | −3.74% |
| TN | `-O3` | 1.806 | 1.726 | −4.42% | 1.862 | 1.783 | −4.26% |
| TN | `-Os` | 1.815 | 1.743 | −3.99% | 1.865 | 1.786 | −4.22% |
| Full game | `-O2` | 2.897 | 2.855 | −1.44% | 3.332 | 3.283 | −1.46% |
| Full game | `-O3` | 3.015 | 2.980 | −1.17% | 3.513 | 3.463 | −1.40% |
| Full game | `-Os` | 3.767 | 3.702 | −1.73% | 3.306 | 3.252 | −1.64% |
| Practice | `-O2` | 2.600 | 2.555 | −1.74% | 3.003 | 2.942 | −2.02% |
| Practice | `-O3` | 2.596 | 2.552 | −1.67% | 2.998 | 2.952 | −1.53% |
| Practice | `-Os` | 3.225 | 3.164 | −1.88% | 2.895 | 2.832 | −2.19% |

## What the compiler avoided

The two TN runs had identical work counts. Each rechecked two pointer
retention decisions five times. Each decision needed **one summary
build for five physical checks**. The checks still read the current
counter homes and memory map, applied the transformation and compared
the complete selected program. The six previous pointer-byte proof
hits were unchanged. They belong to a different validator.

| Standalone `-O2` | TN, either policy | Full game, Strict | Full game, Estimated |
|---|---:|---:|---:|
| All ordered preservation checks | 36 | 15 | 25 |
| Physical replays in the families studied | 24 | 8 | 13 |
| Retention replays | 10 | 3 | 5 |
| Retention summary hits | 8 | 2 | 3 |
| All rewrite summary hits in those families | 17 | 5 | 8 |
| Callee evaluations with Off | 11,040 | 5,607 | 8,972 |
| Callee evaluations with Facts | 8,643 | 4,792 | 7,668 |

[Work by capture](work.csv) separates actual operations from reservations.
The physical replay duration includes summary lookup, construction and
application. Proof lookup covers the previous validation mechanism.
The diagnostic durations came from traced runs with other work active.
Use the serial release measurements for elapsed time comparisons.

### Source homes

An [untimed census](../../../src/mir6502/analysis/known_callees/census/homes.rs)
compared the entire MIR, origin and entry stage inside each request.
Identical contents put an upper bound on the number of reusable inputs.
Separate owners still need separate proofs of identity.

| `-O2` input | Observations | Cross-call | Verifier | Distinct inputs | Builds saved by borrowing |
|---|---:|---:|---:|---:|---:|
| TN, either policy | 5 | 1 | 12 | 11 of 18 | 1 |
| Full game, Strict | 0 | 1 | 3 | 2 of 4 | 1 |
| Full game, Estimated | 1 | 1 | 10 | 7 of 12 | 1 |

The two verification phases can borrow the same helper-resolved
program through [BoundHomes](../../../src/mir6502/parameter_homes/calls/bound.rs).
One borrowed solve saves 219 routine evaluations on TN. The other
matches cross different scopes. Retaining full program copies to find
them would add work on every trial.

### Lowering and block selection

| Standalone `-O2` | TN, either policy | Full game, Strict | Full game, Estimated |
|---|---:|---:|---:|
| Layout mismatches | 53 | 70 | 70 |
| Same typed input after allocation | 22 | 36 | 36 |
| Same fresh MIR, helper requests and home bookkeeping | 22 | 36 | 36 |
| Lowerings covered by exact frame reads | 2 | 2 | 2 |
| Reserved regional block selections | 589 | 2,109 | 1,689 |
| Unchanged selected blocks shared | 62 | 256 | 157 |
| Blocks with patched typed operands | 17 | 174 | 89 |
| Actual block selections with Blocks | 510 | 1,679 | 1,443 |

The shadow run repeated every lowering. It found considerably more
equal results than the guard could prove. The guard checks every
observed address, even for an alternative that lost. A changed answer
forces fresh lowering. Each input needed only one binding replay and
one refresh of its call contracts. Keep the existing fresh bound tail
until a checked update across scopes can justify its cost.

Only blocks with identical typed operations, temps and entry state
were considered. The [binder](../../../src/mir6502/emit/plan/linked/regional/operands.rs)
handles direct byte loads and stores through A and X and immediate
byte loads. It rejects omitted operations, changed forms and moved
addresses without a matching output-relative word relocation. The
linker still solves branches, deferred data, machine references and
execution ranges. Even in the largest case the work removed saved
only 313 allocation requests.

## Memory

The [retention probe](retention.py) ran the same four controls in
a temporary worktree with one test thread. It tracked each bundle
from creation to the last owner and counted the heap bytes released
by dropping its summaries. This excludes the branch's list of handles.
[Per-family results](retention.csv) repeat the request peak on each
row. The counts include rejected proposals and read-only checks.

| Standalone `-O2` | Retention hits | Register-copy hits | Pointer-load hits | Word-load hits | Peak live bundles | Peak summary bytes |
|---|---:|---:|---:|---:|---:|---:|
| TN, either policy | 8 | 5 | 4 | 0 | 6 | 284,712 |
| Full game, Strict | 2 | 3 | 0 | 0 | 3 | 154,384 |
| Full game, Estimated | 3 | 5 | 0 | 0 | 4 | 206,464 |

[Allocation measurements](allocations.csv) used a separate process.
Peak is live allocator bytes across the process. RSS is in the
[timing records](times.csv). The peak difference includes changes to
the lifetime of other data. It cannot isolate the size of one cache.

| Standalone `-O2` | Off requests | Facts requests | Fewer requested MB | Off peak MB | Facts peak MB |
|---|---:|---:|---:|---:|---:|
| TN, either policy | 19,298,307 | 18,634,600 | 190.77 | 58.32 | 58.56 |
| Full game, Strict | 32,567,426 | 32,264,646 | 83.98 | 101.19 | 101.19 |
| Full game, Estimated | 35,235,019 | 34,753,439 | 133.68 | 108.42 | 108.63 |

## Standalone qualification

The [audit](persistence_report.py) compared all 56 captures with the
previous policy's `Both` configuration. It checks the ordered history,
decisions, selected MIR, physical verdicts, diagnostics, XEX, occupied
end, listing, output metadata including maps and relocations, and VM
observations. Every case must retain one complete materialization,
form selection, layout solve and encoding with no sizing walk, extra
admission or selection fallback. A cache hit still pays the original
coverage charge. The [qualification records](qualification.csv) include
the output hashes and cycles.

The [Fixed test](../../../src/mir6502/selection/fixed/workload.rs)
compared typed proposals, individual checks, first failure and final
outputs from independent standalone requests. It used disabled, full
and zero-budget journals. An additional fresh replay reconstructed
the expansions, bindings and regional links.

Estimated passed all nine VM cases. Strict passed seven. Its four-actor
practice draw still used 550,187 cycles against a 540,000 limit at
`-O2` and `-O3`. Both private policies passed five X-forwarding VM
cases and one cross-call case each. Both reproduced the three known
integration failures. Cleanup declined with `ObservableAlias`,
`parameter_home_trials` was absent, and `CheckRoom` used 75 bytes
against an expected 73. The five default-policy cases passed.

## Reproduction

Use the [procedure build instructions](../6502-procedure-compilation/README.md#procedure-builds)
with the [same inputs](../6502-incremental-callee-analysis/inputs.csv).
The [release identities](builds.csv) use revision `97c5cdbb`. Set
`ACTIONC_MIR6502_ANALYSIS=incremental`, `ACTIONC_MIR6502_PERSISTENCE=study`
and `ACTIONC_MIR6502_SELECTION=strict` or `estimated`. Identify one
build per policy as SOff or EOff. Leave other procedure overrides
unset. Only a study build reads `ACTIONC_PERSISTENCE_RUN` at runtime.

The [driver](study.py) sets that variable to the lower-case label
suffix. Off uses the previous pointer proofs and shared histories.
Facts, Homes, Lower and Blocks each add one mechanism. All combines
them. Shadow compares proposed hits with fresh computations and uses
the fresh result. Use the same setting to collect VM logs with the
standalone full-frame, practice-frame and TN directory-panel tests.

Set `WORK` to a new study directory, `PREVIOUS` to the previous
validation captures containing SBoth and EBoth, and `OLD` to the
original procedure captures containing Strict and Forecast. Run the
driver from the repository root. Keep other builds and profilers idle
during the controls and matrix runs.

```sh
d=docs/benchmarks/6502-persistent-procedure-analysis
python3 -m unittest discover -s "$d"
for p in S E
do
  for mode in Off Facts Homes Lower Blocks All Shadow
  do
    python3 "$d/study.py" "$WORK" capture "${p}${mode}"
    python3 "$d/study.py" "$WORK" alloc "${p}${mode}"
  done
  python3 "$d/study.py" "$WORK" full "${p}Off" "${p}Facts"
done
# Collect VM logs before running the audit.
python3 "$d/retention.py" "$WORK" "$OLD"
python3 "$d/persistence_report.py" audit "$WORK" "$PREVIOUS"
for p in E S
do
  python3 "$d/study.py" "$WORK" controls "${p}Off" "${p}Facts" \
    "${p}Homes" "${p}Lower" "${p}Blocks" "${p}All"
  python3 "$d/study.py" "$WORK" matrix "${p}Off" "${p}Facts"
done
python3 "$d/persistence_report.py" timings "$WORK"
ACTIONC_PROCEDURE_CAPTURES="$OLD" cargo test --release --locked --lib -- \
  standalone_persistent_workloads standalone_fixed_workloads \
  standalone_persistent_home_census --ignored --nocapture --test-threads=1
```

The study build recorded two elapsed durations in the manifest.
Revision `86f4ffae` moved them into `binding-duration` events to keep
aggregate work identical across trace settings. The report accepts
both formats. The focused trace test passed after that correction.
