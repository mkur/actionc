# MIR6502 capture observation audit

**Drop a private entry store when every path replaces the byte before
any read, call or return.** A resolved read in another routine cannot
observe the saved value during that interval. Start with direct parameter
captures that overlap a one-byte result. The isolated trial removes six
entry stores from each standalone SORT demo, saves
**40,437 cycles (1.33%)** in DM1 and leaves the other 26 images in the
sample matrix byte-identical. No compiler setting or ABI change is needed.

## Production verification

The [implementation](../../archive/implementation-plans/mir6502/MIR6502_CAPTURE_OBSERVATION_IMPLEMENTATION_PLAN.md)
at `270dd7b6` reproduces the `probe` rows in [images.csv](images.csv)
exactly, including XEX hashes, VM clocks and compiler work. The
[28-image comparison](matrix.csv) records byte deltas against `776861b4`
with [direct consumption](../6502-direct-parameter-bytes/README.md)
already enabled. Only standalone DM1 and DM2 changed.

The [inventory](../../../src/mir6502/late_cleanup/mod.rs) now records
decoded machine operands explicitly. In `direct-parameter-capture` trace
events, `global_refusal` gives the whole-program failure and `local_refusal`
gives the fallback failure, if any. The six successful comparisons report
`unbound-provider`, a null local refusal and `outcome = overwritten`.
An owner read, an unscoped observer and a path without a definite write
can now be distinguished even when the global refusal is identical.

## Measurements

| Image at `$3000` | XEX bytes, baseline → trial | Sort cycles, baseline → trial | Cycles saved |
|---|---:|---:|---:|
| DM1 cartridge | 3,809 → 3,809 | 2,940,117 → 2,940,117 | 0 |
| DM1 standalone | 4,618 → 4,606 | 3,044,124 → 3,003,687 | 40,437 |
| DM2 cartridge | 2,159 → 2,159 | 198,341 → 198,341 | 0 |
| DM2 standalone | 2,592 → 2,580 | 200,375 → 200,375 | 0 |

[Image hashes, per-order clocks and compiler work](images.csv) cover the
two 500-byte sorts in DM1 and the 40-string sort in DM2. The VM clocks
run from Sort entry to return. The [visit counts](../6502-sort/profile.csv)
explain both DM1 differences exactly. Removing one two-byte `STA $A0`
saves three cycles on each of 7,245 ascending and 6,234 descending
comparisons. DM2 links the same six routines but runs the string arms.
Both neutral controls stayed at 418 bytes. Every SORT build still needed
four materializations, two parameter-home trials, one cross-call trial,
12 emissions and 48 inner probes.

## Why the same comparison differs by runtime

A capture saves an incoming register in memory. In `BAscend`, for example,
the first index already consumes A and X directly. The saved low byte at
`$A0` has no further use before either result store.

```text
entry     STA $A0                 candidate for deletion
          STX $A1
          STY $A2
          compute both addresses and compare
true      LDA #1    STA $A0    RTS
false     LDA #0    STA $A0    RTS
```

The same argument holds in both directions for BYTE, CARD and INT.
All twelve result stores survive. In the final MIR of the eleven
comparison and swap bodies, the only other changes are four adjusted
fused-compare instruction indices.

1. The [whole-program check](../../../src/mir6502/sargs/direct.rs)
   fails in **both** runtimes. The first rejected binding is `SCompare`
   in `SDescend`. [`arithmetic_bodies`](../../../src/mir6502/runtime_contracts/observations.rs)
   accepts only `SetBlock`, `MoveBlock` and `Zero` among library calls.
   `unbound-provider` here means the proof lacks coverage for a recognized
   call. Adding `SCompare` alone would still leave other library calls
   and the returning callers' reads to prove.
2. The [local fallback](../../../src/mir6502/late_cleanup/direct_parameters.rs)
   checks the physical home and follows every path to an independent byte
   store. All six `$A0` candidates pass privacy and exposure checks. Before
   walking the paths, it rejects any read by the owner **or any read with
   no MIR site**, regardless of owner.
3. [Machine observations](../../../src/mir6502/late_cleanup/mod.rs) have
   an owner but no MIR site. Standalone DM1 contributes `PrintCD`
   (`LDA $A0`) and `PF2` (`LDY $A0`). DM2 contributes `InS` (`LDY $A0`).
   Each is a resolved one-byte read. Cartridge has no corresponding linked
   bodies in this inventory. None can run between entry and either write.
   This explains the runtime difference without assuming anything about
   what a library routine does with `$A0` when it runs.

## What should stay

| Saved byte | Evidence from the selected placement | Decision |
|---|---|---|
| `$A1` in all six comparisons, `$A2` in BYTE and CARD | No remaining local read, but the incoming value can reach the caller. Only `$A0` is replaced. | Keep these ten stores. Deletion needs a proof through callers. |
| `$A2` in INT | The first indirect load uses Y. The second index reads the saved byte. | Keep both stores. |
| Swap indexes | Later address calculations reload the indexes. Standalone `CSwap` and `ISwap` still read `$E3` after redirecting its first use to `$A3`. | Keep the copies. A first-use substitution cannot cover the remaining reads. |
| `$E0`, `$E1` and `$E3` in string comparisons | The fourth-byte copy clobbers A. Its tentative removal fails the shared check. `SCompare` also precedes the result writes. | Restore the pair and dependent A use. Keep X forwarding. |
| Dispatcher saves | `Compare` has targets with different homes. Cartridge `Swap` already drops `$A2`. Standalone `Swap` uses `$E2` and fails privacy. | Leave the [tail-call proof](../6502-branching-tail-calls/README.md) unchanged. |

Two independent issues explain the failed `$E0`–`$E3` privacy checks.

* **Overlapping five-byte frames.** `SortB` and `SortS` have a canonical
  SArgs descriptor pointing to `$E0`–`$E4`. The
  [address analysis](../../../src/mir6502/analysis/storage_ownership/source_objects.rs)
  allows that descriptor to follow the frame during placement. The
  [private-home check](../../../src/mir6502/sargs/direct/reads.rs)
  uses ordinary address analysis, which treats the owner as exposed.
  Rechecking storage with placement facts cleared the diagnostic in both
  demos. This only establishes why the checks differ. Placement permission
  alone does not establish that the saved byte is dead.
* **Reads introduced by the trial itself.** In standalone, tentatively
  removing several captures together makes `BSwap` depend on incoming
  `$E1`. When checking the redirected copies, `ISwap` depends on incoming
  `$E3`. [Residence verification](../../../src/mir6502/parameter_homes/lifetimes.rs)
  rejects `Swap` when any resident byte overlaps a callee input. That can
  also block a sibling such as `$E0`. The failed candidates are rolled
  back. No such dependency is required of the unmodified program.

## Implementation boundary

Keep this change inside the [direct local proof](../../MIR6502_LATE_CLEANUP_DESIGN.md#direct-parameter-bytes-in-index-calculations).

* Distinguish resolved machine operands in a different owner from
  unresolved addresses, undecodable blocks and numeric buffers. The probe
  uses the current `lane_sites` representation (`site` absent, operand and
  offset present). Make that distinction explicit at the inventory boundary
  for production. Retain all same-owner vetoes and exposure checks.
* Require an actual independent write on **every** path. Preserve the
  existing checks for temporary aliases, alternate entries, physical
  layout, calls, helpers, machine code, unknown edges and cycles before
  the write. A result declaration by itself proves nothing. This relies
  on the existing [synchronous execution model](../../MIR6502_STORAGE_OBSERVATION_DESIGN.md).
* Keep joint candidate validation, subset rechecks and final-map replay.
  Keep the shared provider rules, SArgs ownership, tail forwarding and ZP
  allocation unchanged. Report the local refusal separately from
  `unbound-provider` so that a live byte and an opaque observer are
  distinguishable in future traces.

## Reproduction

For the production result, run the [measurement driver](../6502-direct-parameter-bytes/measure.py)
and VM commands below once on `270dd7b6` without applying a patch.
Compare the output with the `probe` rows. The [experimental patch](probe.patch)
belongs to the historical comparison only.

Use a clean detached checkout at `776861b4`, MADS on `PATH` and
`ACTIONC_MIR6502_PEEPHOLES` unset. Set `audit` to the absolute path of
this directory outside that checkout. Run from the detached root.

```sh
work=$(mktemp -d)
for build in baseline probe
do
  if [ "$build" = probe ]
  then git apply --unidiff-zero "$audit/probe.patch"
  fi
  cargo build --locked --release --bin actionc --bin actionc-emit
  python3 docs/benchmarks/6502-direct-parameter-bytes/measure.py target/release "$work/$build"
  ACTIONC_PLACEMENT_IMAGES="$work/$build" cargo test --release --locked \
    --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --test placement_trials --test branching_tail_calls \
    -- --ignored --nocapture --test-threads=1
done
cargo test --locked --lib audit_local_observation_boundary
CAPTURE_AUDIT=1 cargo test --locked --lib direct_parameters::tests::sort_index_inventory \
  -- --ignored --nocapture
```

The [driver](../6502-direct-parameter-bytes/measure.py) checks traced and
untraced images and reassembles LF and CRLF listings. Compare `sites.csv`
and `trials.csv`. Inspect `direct-parameter-audit` events in the last
attempt of each probe JSONL file. It includes tentative edits and replay,
so count distinct owners and confirm deletions in the final MIR. The
probe updates the ignored SORT inventory test to expect six removals in
both runtimes. Its separate local test covers eleven cases, including
same-owner reads, unresolved and buffer observations, missing writes,
calls, cycles and protected execution ranges.

For the wider comparison use the 28 cases and `command` function from
the [matrix driver](../6502-sargs-joint/measure.py). Both runs used
untraced `actionc-emit`. The baseline SHA-256 values matched every `after`
row in the [previous matrix](../6502-direct-parameter-bytes/matrix.csv).
Only the two standalone SORT hashes changed. Both builds passed
the [full DM1 output and timed calls](../../../tools/vm-runtime-tests/tests/placement_trials.rs).
Together they passed [768 boundary cases and 32 word sorts](../../../tools/vm-runtime-tests/tests/branching_tail_calls.rs).
