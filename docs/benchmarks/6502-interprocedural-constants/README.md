# Interprocedural constants and routine reachability on Atari 6502

**Pursue a small proof for scalar globals set before a call, together with a
second reachability check.** The two [Toolkit SORT](../../../samples/toolkit/modern/SORT.ACT)
demos are the only programs in this 14-source screen where a constant
removes dispatch. They save **648–847 bytes** and **2.60–2.99% of sort
cycles** in the experiment. Removing unused routines accounts for 91–93%
of those bytes. I would defer general interprocedural constant propagation
until another workload needs it.

These are measurements of modified copies of verified NIR at `168b3498`.
The compiler still needs a proof that the substitutions are valid. The
[previous source experiment](../6502-sort/README.md#image-size) used an
older compiler and removed references before linking. Its 751–926 byte
estimate does not describe the current pipeline.

## What pays for itself

Modern MIR6502 at `$3000`, complete XEX bytes. DM1 sorts 500 bytes in
both directions. DM2 sorts 40 counted strings ascending. Timing covers
the entry calls, excluding setup, disk access and display.

| Demo and runtime | Current | Fold only | Fold and prune | Bytes saved | Current cycles | Folded cycles | Cycles saved |
|---|---:|---:|---:|---:|---:|---:|---:|
| DM1 cartridge | 3,789 | 3,732 | 3,022 | 767 | 2,859,243 | 2,784,795 | 2.60% |
| DM1 standalone | 4,586 | 4,517 | 3,739 | 847 | 2,922,813 | 2,841,939 | 2.77% |
| DM2 cartridge | 2,139 | 2,088 | 1,491 | 648 | 198,341 | 192,544 | 2.92% |
| DM2 standalone | 2,560 | 2,499 | 1,890 | 670 | 200,375 | 194,374 | 2.99% |

1. **Fold only.** [DM1](../../../samples/toolkit/modern/SORT.DM1)
   calls `SortB`, which stores 0. [DM2](../../../samples/toolkit/modern/SORT.DM2)
   calls `SortS`, which stores 3. SemIR selection has removed the other
   writers in each demo. Substitute that value at three `SortKind` loads
   in `Compare` and two in `Swap`. Leave the store, `SortDescending`,
   signatures and arguments untouched. Existing NIR cleanup removes five
   type tests, three direction tests inside dead arms and eight call sites.
   All eight unused bodies still appear in the emitted map.
2. **Fold and prune.** Remove the six unused comparators and two unused
   swap routines from the NIR copy. DM1 keeps `BAscend`, `BDescend` and
   `BSwap`. DM2 keeps `SAscend`, `SDescend` and `CSwap`. Standalone DM1
   also stops pulling in the resident `SCompare` implementation. This adds
   597–778 bytes of savings. All six individual clocks match fold-only
   exactly.

### A separate opportunity after folding

`Swap` becomes a wrapper that passes both CARDs unchanged. On cartridge it
still saves and reloads A, X and Y before jumping to its only target.
Standalone also copies the fourth argument byte out of `$A3` and back.
In the `direct` control I redirected the five call sites in `Partition` to
the remaining swap routine and removed the wrapper.

| Demo and runtime | XEX bytes | Additional cycles saved | Total cycle reduction from current |
|---|---:|---:|---:|
| DM1 cartridge | 3,006 | 44,982 | 4.18% |
| DM1 standalone | 3,715 | 70,686 | 5.19% |
| DM2 cartridge | 1,475 | 1,428 | 3.64% |
| DM2 standalone | 1,866 | 2,244 | 4.11% |

The differences equal 21 and 33 cycles per wrapper call at the
[measured visit counts](../6502-sort/profile.csv) of 2,142 and 68.
Treat forwarding as a separate optimization requiring identical calling
conventions, argument order, types, return behavior and unobservable
wrapper storage. [Image hashes, routine counts and individual clocks](images.csv)
keep the four controls separate.

## Is this common?

The [census](census.csv) covers the 14 sources behind the
[28-image matrix](../6502-caller-aware-captures/matrix.csv) once each,
before runtime selection. The linked, optimized NIR contains 395 routine
records including declarations, 885 conditional branches and 1,014 call
sites. No non-entry, non-external routine lost its last direct caller
between lowering and ordinary optimization. A second reachability pass
on its own has little evidence of a payoff here. That count cannot detect
an unreachable cycle whose members still call each other.

The [probe](probe.rs) screens for two patterns separately. It substitutes
the candidates of one class together, runs the existing scalar optimizer
and compares branch and call counts. An extra cleanup with no substitutions
preserved both counts and the set of direct targets in every sample.

| Pattern | [Candidates](candidates.csv) | Loads | Branches removed | Call sites removed |
|---|---:|---:|---:|---:|
| Same typed integer at every direct call to a scalar parameter | 10 | 13 | 0 | 0 |
| Same typed literal at every direct store to an ordinary integer global read across routines | 2 | 10 | 16 | 16 |

The two global rows are the same SORT variable in two builds. The ten
parameters are four benchmark inputs, `PMCreate.len/x/y` in PMG DM1,
`Position.x` in TN, `SortB.len` and `SortS.order`. No candidates survived
the screen in ALLOCATE, Boing, either CIRCLE, KALSCOPE, Lander, MUSIC,
PMG DM2 or MrRobot. This is a one-round screen. It misses values requiring
a chain of substitutions and does not measure arithmetic or register
benefits from parameter constants. Only the SORT global trials were
emitted and timed.

The screen excludes exposed or physically constrained parameter cases
using existing checks. It rejects direct parameter writes, mismatched
accesses, volatile global accesses and recorded address exposure.
It does **not** prove the reaching value. For example, `SortB.len=500`
and `SortS.order=0` hold at the demo call sites. Direct callers in the
VM exercise other lengths and both directions. All image trials preserve
both inputs.

## What the compiler would need to prove

**The value belongs in verified NIR.** The
[linked optimizer](../../../src/nir/optimizer.rs#L30) already has an
[all-callers check](../../../src/nir/static_arguments.rs) for static
object addresses, including routine exposure and physical writers.
[Storage analysis](../../../src/nir/analysis/storage.rs) supplies object
identity, access type, aliases, address use and machine visibility.
Reuse those facts and the existing branch cleanup. Their current scope
does not establish the value of a global on entry to another routine.
The [storage optimizer](../../../src/nir/storage_optimizer.rs#L351) even
discards global values on direct calls marked as writing nothing because
the summaries are incomplete.

A bounded first proof can track one typed scalar at a time through the
direct calls under a defining store. It needs three checks.

1. **Every path to a replaced load establishes the same value.** Start
   entries with an unknown value. A full-width store establishes it.
   Join only agreeing executable paths, including back edges and returns.
   A path bypassing the store, conflicting callers, another entry into
   the region or unresolved recursion must block the replacement.
   As a negative control the probe moves the sole store after `QuickSort`
   in each copy. Both still verify and produce the same candidate list,
   although the store no longer reaches the first call.
2. **Intervening operations preserve that object.** Check actual native
   bodies by ID, including writes that reach the next loop iteration.
   `AddList` indexes `List`, `GetFirst` writes through pointers to the
   bounds, and the swaps write through mutable array bases. An ordinary
   computed address alone need not expose an unrelated object under the
   [6502 storage contract](../../MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#storage-access-contract).
   A shared NIR pass needs an applicable target guarantee before relying
   on that rule. Preserve explicit aliases, fixed or numeric accesses,
   volatile effects, machine references, callbacks and unknown writers.
   A pointer parameter safety check alone cannot certify a global.
3. **Account for every executable call.** DM1 can avoid the string
   routines if the proof follows feasible edges from the defining store
   and rechecks the loop until stable. Scanning every syntactic callee
   encounters opaque `SYS.SCompare` even in DM1. Deleting those arms
   first and using their absence to justify the assumption is circular.
   DM2 genuinely calls `SYS.SCompare`. Its
   [NIR effects](../../../src/nir/lowerer.rs#L3701) are opaque with
   unknown writes. The [MIR6502 provider contract](../../../src/mir6502/runtime_contracts/library.rs#L70)
   records scratch writes and read-only string inputs
   for a checked binding. NIR needs trustworthy, provider-specific
   preservation evidence for both runtimes before carrying the value
   across that call. A name match is insufficient.

**Reachability belongs with the linker.** The [compiler](../../../src/compiler/mod.rs#L316)
selects SemIR before [optimizing NIR](../../../src/compiler/mod.rs#L599).
The [linker](../../../src/linker.rs#L315) knows the selection policy,
roots and [dependency reasons](../../../src/linker.rs#L12).
[NIR](../../../src/nir/ir.rs#L10) does not retain that full selection
plan. Carry the root and retention facts across lowering with stable IDs.
After folding, refresh only direct call edges and recompute closure
before target selection. Keep top-level and program roots, address and
initializer relocations, machine references, entry aliases, fallthrough,
required layout and opaque dependencies. Preserve runtime bindings,
indirect targets and external entry obligations. Respect `RetainAll`
and leave the program unchanged when evidence is missing. A count of
remaining direct calls is insufficient for deletion.

**Recommendation.** The [design note](../../NIR_INTERPROCEDURAL_CONSTANTS_DESIGN.md)
covers the reaching-value proof and the handoff to the linker.
Use DM1 as the first acceptance case,
with mixed sort types and a bypassed store as rejection cases. Keep DM2
conservative until its provider effects can be justified at the decision
point. Revisit wrapper forwarding separately. The measured scope gives
little reason to introduce cloning or a general context-sensitive solver.

## Verification and reproduction

All four baseline XEX hashes and six clocks match the
[caller-aware qualification](../6502-caller-aware-captures/README.md).
MADS reconstructed all 16 images byte for byte with LF and CRLF listings.
The VM ran the full DM1 random-data demo, the timed entry checks with
guards and stack checks, and 96 boundary cases per image, 1,536 in total.
DM2 used its entry routine with synthetic strings. Disk I/O and direct
calls to removed internal arms were outside these trials. The census and
candidate tables were identical with LF and CRLF input manifests.

Run from the repository root with MADS on `PATH`. The two test hooks
are confined to a disposable checkout. The probe uses fixture names only
to select the measured controls. Its substitution and deletion assumptions
are unsuitable for production.

```sh
set -e
audit="$PWD/docs/benchmarks/6502-interprocedural-constants"
work=$(mktemp -d)
git worktree add --detach "$work/repo" 168b3498
(
    cd "$work/repo"
    unset ACTIONC_VARIANT
    export CARGO_TARGET_DIR="$work/target" CARGO_PROFILE_TEST_DEBUG=0
    export ACTIONC_AUDIT_PROBE="$audit/probe.rs" ACTIONC_AUDIT_DIR="$work"
    printf '\n#[cfg(test)]\nmod ip_audit { include!(env!("ACTIONC_AUDIT_PROBE")); }\n' >> src/nir/static_arguments.rs
    cat "$audit/boundary.rs" >> tools/vm-runtime-tests/tests/branching_tail_calls.rs
    cargo test --locked --lib audit_interprocedural_constants -- --ignored --nocapture
    for trial in base fold prune direct
    do
        export ACTIONC_PLACEMENT_IMAGES="$work/$trial"
        cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
            --test placement_trials -- --ignored --nocapture --test-threads=1 > "$work/$trial/timing.log"
        cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
            --test branching_tail_calls -- audit_sort_entries --ignored
    done
    python3 "$audit/report.py" "$work"
    for table in census candidates images
    do
        diff -u "$audit/$table.csv" "$work/$table.csv"
    done
)
git worktree remove --force "$work/repo"
```

The [boundary hook](boundary.rs) reuses the existing
[VM cases](../../../tools/vm-runtime-tests/tests/branching_tail_calls.rs#L171).
The [report](report.py) checks the original hashes and clocks, assembles
each listing both ways and writes the image table. The images, logs and
Cargo artifacts remain under `$work` for inspection.
