# MIR6502 audit of caller-aware parameter capture elimination

**The [implemented proofs](../../MIR6502_CALLER_AWARE_CAPTURE_ELIMINATION_DESIGN.md)
remove four repeated `STY $A2` stores and six `STX $A1` stores whose
values die in the caller.** The two changes save the same
time in SORT DM1. The Y case needs a value comparison at the call. The X
case needs a proof through the caller's remaining instructions.

I measured [SORT](../../../samples/toolkit/modern/SORT.ACT) at `$3000`
against `cf55f112`, after the [local result optimization](../6502-capture-observation/README.md).
The experiments change reassembled listings and copies of selected MIR
in a disposable checkout. The initial experiments left compiler behavior
unchanged. See [production verification](#production-verification) for
the results after implementation.

## Measured opportunity

| Trial | Entry stores removed | Bytes saved per image | DM1 cartridge cycles | DM1 standalone cycles |
|---|---|---:|---:|---:|
| `base` | None | 0 | 2,940,117 | 3,003,687 |
| `y4` | Y in BYTE and CARD | 8 | 2,899,680 | 2,963,250 |
| `x6` | X in BYTE, CARD and INT | 12 | 2,899,680 | 2,963,250 |
| `both` | Both sets | **20** | **2,859,243** | **2,922,813** |
| `y6`, rejected | Y in BYTE, CARD and INT | 12 | 2,899,680 | 2,963,250 |

Each set saves three cycles per BYTE comparison. DM1 makes
[7,245 ascending and 6,234 descending comparisons](../6502-sort/profile.csv).
Together they save **80,874 cycles**, 2.75% on cartridge and 2.69%
standalone. DM2 calls the string arms and stays at 198,341 and 200,375
cycles respectively. The combined DM1 images shrink to 3,789 and 4,586
bytes and the DM2 images to 2,139 and 2,560 bytes. See the [image hashes](images.csv)
and [individual VM clocks](cycles.csv).

## Which store can disappear?

All four selected images contain the same relevant sequence. This is
the BYTE ascending path with unrelated instructions omitted.

```asm
Compare:
        STA $E0
        STX $E1
        STY $A2
        ; Type and direction tests preserve X and Y.
        LDA $E0
        JMP BAscend
BAscend:
        STX $A1
        STY $A2
        ; Both indexes use the incoming registers.
```

The [MIR probe](inspect.rs) checked all six numeric targets in every
image. Each has one direct incoming edge, a canonical tail call from
`Compare`. Neither the dispatcher nor the targets have alternate entries
in the current inventory. [RegisterFacts::available](../../../src/mir6502/late_cleanup/entry.rs)
at the actual jump confirms `X = [$E1]` and `Y = [$A2]` on all **24**
edges. The two saves at the bottom of the example therefore need
different reasoning.

### Y is already present in memory

The BYTE and CARD comparisons use Y directly for the second index.
The old and new contents of `$A2` agree at every incoming call. The
first store in the target writes X to a different address, `$A1`.
Omitting the repeated Y store leaves the same memory contents even
for a reader after return. Require ordinary private RAM and exclude
observable writes, including hardware. Keep the dispatcher's store as
the source of this agreement.

**Keep the INT stores.** The first indirect load consumes Y. Both INT
arms then read `$A2` to build the second address. Removing those saves
in `y6` makes `$A2` an input to both targets. The
[residence verifier](../../../src/mir6502/parameter_homes/lifetimes.rs)
rejects `Compare` in all four copies of the edited MIR. The standard
sort tests pass because the dispatcher still supplies the value.
Supporting this case would introduce an extra calling convention
requirement for four bytes of code and no measured DM1 speed gain
over `y4`.

### X changes memory, but the caller discards the value

`Compare` saves X to `$E1`. None of the six targets rereads `$A1`, and
none replaces it with a result. Removing `STX $A1` really changes what
memory contains on return. A byte result alone gives no permission to
do that.

1. The six target returns go directly to [`Partition`](../../../samples/toolkit/modern/SORT.ACT#L238).
   Its five calls to `Compare` are the only native calls to that dispatcher.
   Each tests A. The other five calls in `Partition` go to `Swap`.
2. On the combined candidate, [actual-entry analysis](../../../src/mir6502/analysis/known_callees/entry_inputs/acyclic.rs)
   reports no incoming `$A1` read for either dispatcher or their targets.
   Neither call passes `$A1` as an argument. Crucially, a possible
   write by a callee cannot end the proof. A later call may still
   receive the old byte.
3. I added those call inputs to [`MirHomeLiveness::with_entry_reads`](../../../src/mir6502/analysis/home_liveness.rs)
   on the edited program. `live_after($A1)` was false at all five
   `Compare` sites in each image, including the two loops. `Partition`
   writes its own CARD result to `$A0/$A1` before its single return.
   Its entry summary confirms both result definitions. That bounds
   the proof before `QuickSort` resumes.
4. The string arm matters even in DM1. The [`SCompare` binding](../../../src/mir6502/runtime_contracts/library.rs)
   describes two input buffers and a word result. Both the selected
   cartridge routine and standalone body clear `$A1` before their
   first string read. The [VM probe](boundary.rs) checked that prefix
   in every loaded image. An output declaration alone says nothing
   about an earlier buffer read.

Use liveness as evidence alongside resolved physical accesses. Logical
homes can alias a fixed byte, and [invocation home transfers](../../../src/mir6502/runtime_contracts/invocation.rs)
track ABI inputs and definitions separately from buffers. A production
proof must account for both. In particular, a false liveness bit for
`$A2` at the same sites does not establish a guaranteed overwrite at
`Partition`'s return.

## Negative controls

For each numeric arm, the [boundary probe](boundary.rs) invokes the
routine directly and through `Compare` with `i=$0100`, `j=1`,
`[$A1]=$5A` and `[$A2]=0`. The values at indexes 0 and 256 are equal.
The correct comparison with index 1 returns true in the selected order.

* Through `Compare`, the baseline leaves `$01` at `$A1`. The X trials
  leave `$5A`. An explicit caller read would distinguish the programs.
  `$A2` holds `$01` in either case.
* On direct BYTE and CARD entry, skipping Y leaves `$A2` at zero.
  A second caller without matching Y and memory therefore invalidates
  the equality proof even though the Boolean result still agrees.
* Direct INT calls in `y6` return false in all eight cases across
  directions and images. Every INT call through `Compare` still returns
  true. This is a deliberately failing variant checked by the probe.

## Recommended implementation order

The [current shared proof](../../../src/mir6502/sargs/direct.rs) stops
at `unbound-provider`. The local refusal is `missing-overwrite` on
cartridge and `machine-read` standalone. Extending a provider list
would still leave the shared proof's rejection of reads anywhere in
returning callers, including uses of a freshly written result.

1. **Prove equal incoming values first.** Retain eligible capture sites
   from the canonical prefix before cleanup edits it. After
   [tail forwarding](../../../src/mir6502/late_cleanup/branching.rs),
   check all incoming edges on the actual candidate, including the
   physical address, available register, intervening stores and absence
   of alternate entries. Start with targets that have no remaining
   reads of the saved byte. Decline any new entry input. Recheck
   dispatcher and target together so neither deleted store supplies
   the other's proof. Revalidate at final layout. Target `y4`.
2. **Design a bounded caller proof for X.** Follow only closed native tail
   edges to the immediate returning caller. Require a definite result
   write there and no read along the continuation from any relevant
   call. Reuse the existing CFG solver and current entry facts, with
   physical aliases, call arguments and buffer ordering accounted for.
   Keep the store on any unknown path, unbound call, uncovered entry
   or possible observation. Avoid a new whole-program solver or a
   SORT-specific rule. Target `x6` separately and then `both`.

Both positive trials and their combination passed the private-home and
pre-emission checks on the edited MIR. These checks do not prove a
general optimization. Keep the ABI, SArgs ownership, allocation and
shared provider policy unchanged. No compile-time cost was measured
for a production implementation.

## Reproduction

Use a disposable checkout of `cf55f112` with MADS on `PATH` and set
`audit` to the absolute path of this directory. Run from the checkout
root. The two Rust probes use private test helpers and are appended
only in this disposable tree.

```sh
set -eu
work=$(mktemp -d)
cargo build --locked --release --bin actionc --bin actionc-emit
python3 docs/benchmarks/6502-direct-parameter-bytes/measure.py target/release "$work/stock"
python3 "$audit/measure.py" "$work/stock" "$work/trials"
cmp "$work/trials/images.csv" "$audit/images.csv"
for v in base y4 x6 both y6
do
  ACTIONC_PLACEMENT_IMAGES="$work/trials/$v" cargo test --release --locked \
    --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --test placement_trials --test branching_tail_calls \
    -- --ignored --nocapture --test-threads=1
done
cat "$audit/inspect.rs" >> src/mir6502/late_cleanup/direct_parameters/tests.rs
cargo test --locked --lib audit_caller_captures -- --ignored --nocapture
cat "$audit/boundary.rs" >> tools/vm-runtime-tests/tests/branching_tail_calls.rs
CAPTURE_VARIANTS="$work/trials" cargo test --locked --release \
  --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test branching_tail_calls audit_caller_boundary -- --ignored --nocapture
```

The [driver](measure.py) checks the production hashes and exact edit
sets, then edits and assembles both LF and CRLF listings. The standard
[output and clock checks](../../../tools/vm-runtime-tests/tests/placement_trials.rs)
and [boundary tests](../../../tools/vm-runtime-tests/tests/branching_tail_calls.rs)
passed for all 20 images. These include 1,920 boundary sorts and 80
CARD and INT sorts. The separate boundary probe checks 240 calls,
including the eight wrong results expected from `y6`. The clock rows
use order 0 for ascending and 1 for descending.

In the MIR log `edge` gives the register facts at a jump. `candidate`
lists privacy for `$A1/$A2` and prints `verified=None` when there is no
verification error. `entry` lists incoming fixed and observed bytes
for the same pair. `after` lists liveness for `$A0/$A1/$A2` directly
after each `Partition` call to `Compare` in `both`.

## Production verification

At `074db5bf` the [compiler images](production.csv) matched the predicted
sizes. VM clocks matched every `both` row in [cycles.csv](cycles.csv).
DM1 totals include ascending and descending calls on 500 bytes. DM2
sorts 40 strings.

| Image at `$3000` | Original bytes | Final bytes | Original cycles | Final cycles |
|---|---:|---:|---:|---:|
| DM1 cartridge | 3,809 | 3,789 | 2,940,117 | 2,859,243 |
| DM1 standalone | 4,606 | 4,586 | 3,003,687 | 2,922,813 |
| DM2 cartridge | 2,159 | 2,139 | 198,341 | 198,341 |
| DM2 standalone | 2,580 | 2,560 | 200,375 | 200,375 |

The [28-image comparison](matrix.csv) against the
[previous production hashes](../6502-capture-observation/matrix.csv)
found 24 identical outputs. The two neutral builds also stayed identical.
Each SORT build still needed four materializations, two home trials, one
cross-call trial, 12 emissions and 48 inner probes. These counters do
not measure the added analysis time.

The compiler relocates storage beyond the shortened image. The original
listing edits leave `local_Test_d` in DM1 and `local_SortDirectory_buffer`
and `local_SortDirectory_strings` in DM2 at their old offsets. This
explains the hash differences from [images.csv](images.csv). Subtracting
the exact code shrinkage from those `ACTIONC_ORIGIN` offsets in the audit
listings reproduced every compiler byte, including RUNAD. MADS agreed on
LF and CRLF listings for all three variants.

For the independent checks use `9d8998a5` for `y4`. The `x6` control used
a disposable copy of `074db5bf` with candidate collection restricted to X.
The combined check used the unmodified compiler. For each, run the
[direct parameter measurement driver](../6502-direct-parameter-bytes/measure.py)
and the two measured VM targets from the reproduction above. For the
boundary probe, use those three compiler outputs as `y4`, `x6` and `both`
alongside the original `base` and deliberately invalid `y6`. The probe
checked 240 entries. Only the eight intentional `y6` failures disagreed
with the correct comparison.

The focused checks passed 205 library tests, 217 integration tests across
37 MIR6502 targets and 95 regular tests across 12 Atari VM targets.
The measured VM checks and boundary probe ran separately. The historical
TN comparison requiring the earlier argument-X images was excluded.
Both current TN images matched the pre-change matrix. All five new
caller-capture tests also passed with the existing local compiler edits.
