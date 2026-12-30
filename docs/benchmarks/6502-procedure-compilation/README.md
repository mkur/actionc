# MIR6502 procedure compilation measurements

[Design](../../MIR6502_PROCEDURE_COMPILATION_DESIGN.md) · [Plan](../../MIR6502_PROCEDURE_COMPILATION_IMPLEMENTATION_PLAN.md)
· Modern standalone Atari 6502 on Apple M4 Pro

## What the two policies achieved

**Keep the established search as the default.** Estimated passes all
nine standalone workload checks. Strict fails the practice frame budget
twice. Both policies finish the two main programs in one complete build.
Both still pay for overlapping procedure visits, full callee analysis
and repeated relinking. Neither meets the speed and code quality gates
in the [plan](../../MIR6502_PROCEDURE_COMPILATION_IMPLEMENTATION_PLAN.md#24-decide-the-default-in-a-separate-commit).

The [build identities](builds.csv) use `Control` for B and `Forecast`
for the final Estimated policy. Strict and B use `bd85a8f6`. The only
compiler change between that revision and `9fcd0ad9` affects Estimated.
The [input audit](audit.py) matched B to all nine previous captures,
including the decision sequence, diagnostic stream, XEX, listing,
occupied end, complete compiler output and VM observations.

### Release time and allocations

[Paired medians and RSS](times.csv) use [alternating untraced runs](samples.csv).
These are the `-O2` pairs against B, in seconds. Use each direct pair
for comparisons. A reverse pass can give another pair a different median.

| Program | B | Strict | Estimated | Target |
|---|---:|---:|---:|---:|
| Full Mr. Robot | 6.681 | 3.109 | 3.523 | 3.000 |
| Practice | 5.897 | 2.674 | 3.038 | |
| TN | 1.920 | 1.951 | 1.957 | 0.800 |

Estimated cuts the full-game median by 47% and increases TN's by about
2%. Allocation requests fell from 73.73 million to 36.64 million for
the game and from 21.75 million to 20.90 million for TN. Peak live
allocation rose from 115.3 to 125.0 MB and 64.1 to 69.6 MB, respectively.
The [candidate worker samples](candidate-profile.csv) attribute 632
of 1,374 TN samples to callee work and 304 to expansion. The game spends
1,255 of 2,842 samples in expansion. The next performance experiment
should retain the verified callee tail across identical facts, then
measure the cost of reselection after frame movement. Counting complete
builds alone misses both costs.

### Standalone results

[All images and VM observations](qualification.csv) include XEX and
occupied end, cycle counts, artifact hashes, allocations and peak
live bytes. The table gives XEX bytes in B / Strict / Estimated order.
The goals `-O2` and `-O3` produced the same sizes and observed cycles.

| Program | `-O2` and `-O3` | `-Os` |
|---|---:|---:|
| Full Mr. Robot | 25,170 / 26,159 / 25,200 | 24,999 / 25,206 / 25,200 |
| Practice | 15,738 / **16,633** / 15,688 | 15,577 / 15,694 / 15,688 |
| TN | 9,182 / 9,193 / 9,193 | 8,846 / 9,193 / 9,193 |

* **Full game.** All three reached the first frame and matched the
  sampled state. At `-O2`, B took 3,652 play and 9,192 draw cycles.
  Strict took 3,855 and 9,403. Estimated took 3,669 and 9,206.
  B can price the four-call group in caller 30, then groups 34 and 37.
  Strict did not establish the first group's cost. It accepted the
  latter two, then lost placement on timing replay. The existing
  call-path comparison proved a 15-cycle gain for caller 34 and returned
  uncertain for 37. The compiler discarded the proposed placement.
  Estimated skipped both growing groups with unbound parameters in
  caller and callee. That kept the 949-byte placement saving. The
  remaining gap includes different call shapes and global cleanups.
* **Practice.** With four actors, Strict reached 550,187 draw cycles
  at `-O2` and `-O3`, above the 540,000 limit. The recorded samples
  end at the failed assertion. No later checks are credited. Estimated
  saves 50 bytes against B at both goals, adding 1,632 play and 1,994
  draw cycles. Both the empty and four-actor runs checked state,
  composite pixels and stack. At `-Os`, Estimated adds 111 bytes over B,
  saves 880 play cycles with four actors and adds 2,154 draw cycles.
* **TN.** B and both candidates selected captures in 15, 51 and 52.
  The dual-indirect case in 57 stayed unchanged. Each selected routine
  saves six bytes before placement. This preserved the calls into
  `Putchar` without expanding it for the comparison. The cross-call
  proposal takes all three from 9,750 to 9,193 bytes. B can still price
  branch sharing and loop layout. At `-O2` the candidates add 700
  directory cycles, tie the 874-cycle swap, add two cycles to the short
  copy and save 26 on the long copy. Peak stack remains ten bytes.
* **Size.** B also accepts address outlining for `-Os`. This saves
  317 bytes on TN and 84 on the full game before later comparisons.
  The candidates decline these global requests. TN gains 63,158
  directory cycles but gives up 347 bytes against B. Full Mr. Robot
  gains ten play cycles and adds ten draw cycles. The Estimated image
  is 201 bytes larger. Strict retains one inline group and gives up a
  further six bytes on both game images.

### What counts as one build

[Independent checks on both controls](fixed.csv) reconcile the logged
core, complete form selection, complete solve and encoding with the
[work ledger](work.csv). Each policy records one of each on all nine
inputs. No second builds, sizing walks or fallback requests occurred.
The [untimed checks](../../../src/mir6502/emit/plan/linked.rs) repeat
each successful regional link from its edited MIR and compare ranges,
extent, bytes and relocations. They also repeat procedure expansion and
assignment from fresh inputs. The paired complete invocations agree in
decisions and final artifacts, including maps and proof records.

An additional [test-only replay](../../../src/mir6502/selection/fixed/workload.rs)
runs with the journal disabled. A request records the typed inputs to
successful expansion, assignment and link steps. A second request checks
each input in order, repeats admission and carries the freshly rebuilt
result forward. Both complete outputs must match, and each XEX must
match its release capture. On TN both policies checked three expansions,
one assignment and 18 links. On the full game Strict checked seven
expansions, one assignment and 12 links. Estimated checked five, one
and 15 respectively. This checks choices the prototype can make.
Forcing an arbitrary B decision stream remains open.

The [Fixed harness](../../../src/mir6502/selection/fixed.rs) compares
fresh standalone preparation with Strict and Estimated at `$3000` and
`$41C7`. It checks the unchanged case, X forwarding, a captured comparison
across a call and requested inlining. It also supplies a typed assignment
of the middle argument to X, alone and with a requested inline group.
Each run constructs its own continuation. A swapped parameter order
is rejected before placement. Run `cargo test --lib selection::fixed::standalone`
for these comparisons.

For the full game at `-O2`, Estimated reused 531 lowered routines across
six visits to the interprocedural tail. It expanded 75 routines again,
covering 71 distinct routines out of 101. Of those, 70 had binding
invalidations. It selected 1,689 blocks over 15 relinks, covering 890
distinct block IDs. On TN it reused 332 routine results and expanded 56,
covering 53 of 97 routines. It selected 589 blocks over 18 relinks,
covering 398 distinct IDs. Counts include discarded candidates.
The initial complete solver has its own relaxation iterations and
deferred-address reselections. A single solver invocation still does
substantial repeated work.

The [late pass measurements](productivity.csv) come from the diagnostic
runs. Time covers an entire family invocation including its validation.
At `-O2`, Estimated returned the entering game program in seven of
16 late visits, taking 79,845 microseconds. TN did so in five visits,
taking 70,323 microseconds. The game retained 50 exact block revisions
and superseded 109. TN retained 31 and superseded 34. A subsequent
rewrite of the same block can preserve some benefit while replacing
its exact revision. The counters cannot assign a fraction of that
benefit or the full cost of a discarded proposal to an earlier edit.
Core and private-store rows record revision outcomes only.

### Composition and pricing

The [eight independent requests](composition.csv) used `8268e148`
before the revised inline replay. Each was recompiled with the same
axis settings for VM verification. All eight passed. The two axes
enable a family and the opportunity for placement. A failed proof
keeps the previous image.

| Enabled choices | Game XEX | Play / draw | TN XEX | Directory |
|---|---:|---:|---:|---:|
| Neither | 26,149 | 3,872 / 9,403 | 9,768 | 829,521 |
| Inline or captures alone | 26,159 | 3,855 / 9,403 | 9,750 | 829,298 |
| Homes alone | 25,200 | 3,669 / 9,206 | 9,227 | 638,658 |
| Both | 26,159 | 3,855 / 9,403 | 9,193 | 639,458 |

At this revision the game declined the assignment at the first timed
frame. The final Strict policy checks both paths as described above.
For TN the two choices compose, saving another 34 bytes over homes alone
while adding 800 directory cycles. These deltas include the effects of
later cleanups.

[Calibration](calibration.csv) pairs each forecast with the same routine
and assignment at the same revision. A positive delta means a saving.
The legacy column is a ranking score. Static cycles sum access costs
without execution frequencies. The measured byte delta includes all
changes in the routine. Branch growth, displaced scratch, prologues and
shared helpers can change that total. Of 582 pairs, 464 have incomplete
costs or no measured alternative, six agree exactly and 112 have a
nonzero error. None of the 118 comparable estimates reverses the sign
of the saving. This sample cannot justify a bound or a path-cycle claim.
The complete call graph contains open edges, so a whole-program pressure
estimate remains unknown. Neither an estimate nor a tie authorizes a
physical home. Both policies still require a verified, smaller linked
assignment. Estimated can forgo an inline trial on projected growth.
Its lane ranking changed no winning binding on these inputs.

### Independent checks and remaining coverage

The [scalar VM cases](../../../tools/vm-runtime-tests/tests/scalar_captures.rs)
recover the two earlier address and argument-order size checks.
The [distant inline case](../../../tools/vm-runtime-tests/tests/inline_scalar.rs)
and [loop rotation](../../../tests/mir6502_loop_layout.rs) still miss
their quality assertions under both policies. The separate VM checks
for arguments, results, access order and [loop state and stack](../../../tools/vm-runtime-tests/tests/loop_layout.rs)
passed. B passed the original quality assertions. Every test used the
standalone runtime.

[Constant Y observation](../../../tools/vm-runtime-tests/tests/support/window.rs)
starts from the B `-O2` TN image. The call before `$344D` leaves no
known incoming constant. Keep that load. All incoming paths agree on
zero at `$346B`, `$3482`, `$349E`, `$34B0`, `$34CC`, `$34E3` and
`$34FA`. The store preserves N and Z and a following load or increment
overwrites them. The VM hook skipped those seven sites during
`Window(2,3,12,6)`. There were 35 dynamic omissions, 127 identical
screen writes, identical pointer reads, RAM through `$BFFF` and CPU
registers. Cycles fell from 5,991 to 5,921 with addresses held fixed.
The image is unchanged. Fourteen potential instruction bytes remain
unmeasured after relocation. The compiler's Y-load guard and indirect
store verifier are unchanged.

The experimental path still starts with ordinary bindings. It reserves
fixed storage before lowering and prices optional homes on the retained
lowering. Mandatory scratch, interference, address escape, allocation
and relocation continue to use their existing checks. Symbolic bodies
share unchanged blocks, but the driver still copies whole MIR values,
reruns the callee tail and walks the image to relink it. The interface
and reverse-dependency records measure changes. They do not yet replace
the whole-program tail. The implementation has no complete independent
instruction-effect certificate or dependency-based scan scheduler.

The seven pre-home families use the common regional entry when their
existing selector can form a candidate. The copy and scalar conflict
still protects pending named reads. Record bases, register copies,
pointer and word loads, argument staging, constants and final private
stores use the regional plan and the prior decision checks. Changed
helpers, row addresses, SArgs and checked ranges can require global
evidence. The new policies decline unresolved requests. Optional
aggregate, product, outlining, branch sharing and rotation comparisons
cannot take the unreserved second solve. The global control remains
available through the established compiler.

## Controls

Both [fresh builds](controls.csv) at `6a6e739a` reproduced the
[previous qualification](../6502-whole-program-planning/README.md).
The two standalone `-O2` workloads match their respective controls in
inputs, ordered decisions, diagnostics, XEX, listing, map, relocations
and VM observations. B uses the unset build setting. Priority uses
`ACTIONC_MIR6502_SELECTION=priority`. Both use planned measurement.
The directory check still takes 638,758 cycles under B and 668,640 under
Priority. Reducing the number of solves alone leaves that loss.

[Worker samples and separate allocation probes](profile.csv) show where
to investigate. Callee analysis accounts for 410 of 1,123 samples on
TN under Priority. Expansion accounts for 893 of 2,299 samples on the
game. The innermost matching stack frame owns each sample. Inlined
functions are charged to the surviving symbol, so zero samples in a
category cannot establish zero work. Clone samples include all visible
clone frames. These are diagnostic samples, separate from release timing.

## Reproduction

Follow the [standalone capture procedure](../6502-whole-program-planning/README.md#reproduction)
at the control revision with fresh labels B and Priority in a new work
directory. Omit `--final` to capture the two controls. Preserve the
previous captures in OLD. Use the same input paths for both. Run the
exact standalone VM tests for the four captured images. On macOS, run
the following from the repository root with the new scripts available.

```sh
t=docs/benchmarks/6502-procedure-compilation
python3 "$t/controls.py" WORK audit OLD
python3 "$t/controls.py" WORK profile B
python3 "$t/controls.py" WORK profile Priority
```

The audit writes `WORK/controls.csv`. Combine the two per-build
`profile.csv` files in B, Priority order with one header.

### Procedure builds

Use a new label for each locked release. Follow the
[whole-program instructions](../6502-whole-program-planning/README.md#reproduction)
for preparation, library copying, identification, capture and ledger
generation. Run the scripts in this directory from the current revision.
Keep `ACTIONC_EXPERIMENTAL_X_PLAN` unset. Empty cells mean unset.
The build-time setting names in the table omit the `ACTIONC_` prefix.

| Folder | MIR6502_SELECTION | VERIFY_PROCEDURES | PROCEDURE_MATRIX | Capture |
|---|---|---|---|---|
| Control | | | | `--final` |
| Strict | strict | | | `--final` |
| Forecast | estimated | | | `--final` |
| Checked | strict | 1 | | `-O2` controls |
| VerifyEstimate | estimated | 1 | | `-O2` controls |
| Study | strict | 1 | 1 | `-O2` controls |

Use [the recorded revisions](builds.csv). The verification builds are
untimed. Their fresh shadow work is outside the measured transaction.
For the additional standalone Fixed replay, use the repository root,
the same module paths and the two `-O2` captures. Leave private build
settings unset. This check is outside the timing and work measurements.

```sh
ACTIONC_PROCEDURE_CAPTURES=WORK cargo test --locked --release --lib \
  selection::fixed::workload::standalone_fixed_workloads -- --ignored --nocapture
```

For `Study`, leave `ACTIONC_PROCEDURE_DISABLE` unset during capture.
[The pairing script](pairs.py) sets this variable for each axis.
With the two [matching VM test executables](../6502-selection-and-layout/README.md#reproduction)
linked to each build's own library, run `replay.py MR_TEST TN_TEST WORK/LABEL`.
For Study use its executables with `WORK/Neither WORK/Homes WORK/Source WORK/Both`
as the remaining arguments after running `pairs.py`. The runner reads
each image's recorded switches. A VM quality failure gives a nonzero
exit and leaves the observation log in place. Keep the two Strict failures.

```sh
t=docs/benchmarks/6502-procedure-compilation
p=docs/benchmarks/6502-whole-program-planning
q=docs/benchmarks/6502-selection-and-layout
python3 "$t/pairs.py" WORK Study
# Run the matching VM executables on each capture before auditing.
python3 "$t/audit.py" WORK OLD
python3 "$q/allocations.py" WORK Control Strict Forecast
python3 "$t/controls.py" WORK profile Strict
python3 "$t/controls.py" WORK profile Forecast
python3 "$t/calibrate.py" WORK Strict Forecast
python3 "$p/timing.py" WORK Control Strict Forecast
python3 "$t/publish.py" WORK WORK
(cd "$t" && python3 -m unittest test_audit test_calibrate)
```

`OLD` holds the published whole-program B images. For the Y experiment
point `ACTIONC_SELECTION_IMAGE` to the B `O2/tn-standalone` folder
and run the standalone TN test executable with
`--include-ignored standalone_window_ --nocapture`. The regular quality
and semantics checks use the `standalone` filter in `scalar_captures`,
`inline_scalar`, `loop_layout` and `mir6502_loop_layout`.
