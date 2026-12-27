# Stack space for shared MIR6502 address calculations

> **Historical evidence.** See the [follow-up results](QUALIFICATION.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

25 December 2026 · Compiler `9cb35f0b` · Atari 6502 · `-Os` · Origin `$2C00`
· [Production qualification](QUALIFICATION.md)
· [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_OUTLINE_STACK_IMPLEMENTATION_PLAN.md)

**Six of TN's eight missed sites can reuse stack space already needed on
the same execution path.** A trial with those sites saved another **66
bytes** in TN and TNDBG on both runtimes. In TN that gives 194 more bytes
of copy space than `-O2`. Initializing two 64-file panels took 3.1% more
CPU cycles than the current `-Os`. Keep the two tail-only sites inline.
This audit describes the selector at `9cb35f0b`. The
[production results](QUALIFICATION.md) cover the subsequent implementation.

## Why the compiler stops at 13 of 21

The [qualified implementation](../6502-optimization-goals/README.md)
shares a 14-byte suffix that computes the address for `v(i)`. It installs
one 15-byte leaf helper. Each further replacement costs a three-byte
`JSR`, so each saves 11 bytes before any branch or layout changes. The
index producer and indirect access stay in the caller.

There are two independent questions. Can the call use the next two stack
bytes at this point? Can writing them change visible data? The selector
checks the [stack page](../../../src/mir6502/parameter_homes.rs#L34)
before discovery and again after layout. TN passed both checks. The eight
misses all pass the physical instruction and relocation match as well.

The current `no_stack_witness` counter merges several reasons. The owner
must have an ordinary, unexposed Action or program entry. It must also
have a direct non-tail call that dominates the site. Even a guaranteed
call later in the **same block** does not count. All eight misses have
the same explanation across TN, TNDBG and both runtimes.

| Routine | Sites | Why rejected | Existing stack use on this path | Recoverable |
|---|---:|---|---|---:|
| [Delete](../../../samples/tn/modern/TN.ACT#L638), [Rename](../../../samples/tn/modern/TN.ACT#L839) | 2 | Observable `=*` entry | `Print` already returned before the setup. `Convert` also follows. | 22 bytes |
| [Sort](../../../samples/tn/modern/TN.ACT#L181) | 2 | First comparison has no prior call | Both argument setups lead straight to the same `JSR Fnamecmp`. | 22 bytes |
| [TagAll](../../../samples/tn/modern/TN.ACT#L378), [View](../../../samples/tn/modern/TN.ACT#L803) | 2 | Observable entry and no prior call | `Store` and `Convert` respectively follow unconditionally in the same block. | 22 bytes |
| [IsTagged and RowMarker](../../../samples/tn/modern/TN.ACT#L342) | 2 | Only a tail transfer | `JMP Value` pushes nothing. `Value` loads a byte and returns directly. | 0 bytes |

[Site inventory](sites.csv) records the MIR block and operation numbers,
addresses before outlining, and callees as `name@block.op`. For example,
in TN cartridge the two `Sort` suffixes start at `$3AFD` and `$3B1A`.
The original call at `$3B37` stays a `JSR` at `$3B21` after the two
replacements. The helper calls return before the next call begins.
All three calls use the same two bytes. When the loop skips comparison,
it skips both new calls too.

The original 27 TN candidates include two unsupported recipes and four
other stack rejections outside the `v` group. `Path` and `DrawWinFrame`
would become eligible for a separate `dirnames` group. Two setups in
`Handle` still fail. The selector only prices one group, so the 66 bytes
include no credit for a second helper.

## Linked results

The [image matrix](images.csv) compares 32 pairs from a clean archive.
Only the four TN and TNDBG builds changed under the combined rule.
The previous qualification used local edits for KALSCOPE, Plasma and
Bobs, so those four controls differ from its published hashes. Each
pair here uses identical sources. All four TN controls match the prior
published hashes.

| Image | Current `-Os` | Combined trial | Calls to the shared helper | Copy buffer start |
|---|---:|---:|---:|---|
| TN cartridge | 9,352 | 9,286 | 13 → 19 | `$5B5C` → `$5B1A` |
| TN standalone | 9,366 | 9,300 | 13 → 19 | `$5B6A` → `$5B28` |
| TNDBG cartridge | 12,285 | 12,219 | 16 → 22 | `$66D1` → `$668F` |
| TNDBG standalone | 12,299 | 12,233 | 16 → 22 | `$66DF` → `$669D` |

The isolated experiments overlap. Two sites need both changes. The last
row below disables the per-site stack check for measurement only.

| TN cartridge trial | Sites | XEX bytes | InitPanels cycles | Change from current size build |
|---|---:|---:|---:|---:|
| Current (`base`) | 13 | 9,352 | 671,544 | — |
| Observable entries with a prior call (`observable`) | 15 | 9,330 | 671,513 | −31 |
| Later call with original entry filter (`later`) | 15 | 9,330 | 690,809 | +19,265 |
| Combined (`both`) | 19 | 9,286 | 692,364 | +20,820 |
| Unrestricted upper bound (`ceiling`) | 21 | 9,264 | 692,386 | +20,842 |

**Most of the cost is in Sort.** An isolated 64-row sort made 402 comparisons.
The two extra calls per comparison add 804 executions of the helper. At
12 cycles each that accounts for all 9,648 extra cycles in the isolated
test, from 206,066 to 215,714. `InitPanels` runs the sort twice. Two
64-row `TagAll` calls add another 1,536 cycles. Together these predict
20,832 extra cycles, within 12 cycles of the measured cartridge delta.
Code and buffer movement can also change page penalties. `SwapWin`
was unchanged and the two TN cartridge copy tests grew by 89 and 1,705
cycles, both under 0.7%. The [VM results](timings.csv) use emulated
services and fixed copy arenas. Directory timings include the taken
branch page-cross correction. Copy and swap use raw VM counts.

## Recommended change

Keep the existing `-Os` group selection and one linked trial. Two small
changes to the evidence for an individual site suffice.

1. **Separate entry visibility from stack space.** Start with parameterless
   `ActionObservable` routines with ordinary generated bodies. The four
   TN commands use [`=*`](../../../samples/tn/modern/TN.ACT#L1033) so
   their addresses can go in the dispatcher table. The
   [ABI classification](../../../src/mir6502/ir.rs#L369) protects the
   entry and physical parameter layout. Those can stay intact while an
   interior address calculation is shared. Require the existing dominating
   call for this first change. It buys 22 bytes with negligible impact on
   the measured directory workload. Keep fixed-address interfaces,
   observable program entries and unknown interior entries excluded.
2. **Also accept an unavoidable later call in the same reachable block.**
   Restrict the search to the first call boundary. Require an original
   [direct routine JSR](../../../src/mir6502/emit.rs#L4277) at the same
   ABI depth, with no possible side exit, stack change, opaque operation
   or intervening helper. Keep the existing owner exclusions. For a first
   implementation, allow only operations whose expansions have a verified
   fallthrough and no stack effects. Check the original and selected
   layouts for the call and its target. A newly proposed helper cannot
   justify itself. This adds 44 more bytes of savings after step 1.
   No whole-program call graph or general postdominance analysis is needed.

Both steps still require the [stack convention](../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#optimization-goals-and-final-address-sharing).
The caller and interrupt handlers must honor that convention. Free stack
slots are ABI scratch. Preserve the explicit page-one exclusions, including
numeric observations. Keep both indirect loads and stores in the caller.
The helper only computes an address. Retain all relocation, entry, range,
placement, branch and layout checks. Reject a missing witness on replay.

The [probe](probe.patch) deliberately explores a wider ABI set than step 1
and uses the MIR call boundary as a proxy for emitted fallthrough. The
six additional sites were checked in the linked code. The experiment
does not establish that every MIR expansion or observable entry is safe.
Regression tests should include a conditional bypass of a later call,
a tail-only block, an explicit stack observer, an unknown stack effect,
a machine block, an indirect call, and a relocated callable table.

### Why stop at 19?

`IsTagged` and `RowMarker` end in a tail [jump to Value](../../../samples/tn/modern/TN.ACT#L145).
The original code needs only the caller's two return bytes. Forcing a
helper doubles that requirement on these paths. In a synthetic boundary
test the caller started with `SP=$01`, with `$0101` and `$0100` free.
After its call, the extra `JSR` wrapped into occupied `$01FF/$01FE`
and destroyed the sentinel there. The final SP and function result
still matched. Current and combined builds preserved the sentinel.

This deliberately full stack demonstrates the missing guarantee. It
does not imply TN normally runs out of stack. Recovering those last 22
bytes would require separate evidence of spare stack space or a stronger
ABI guarantee. A possible call on a different path cannot provide it.

## Verification and reproduction

The [path checks](paths.py) made 36,960 focused executions across current,
combined and unrestricted images. They exercise the linked `MakeJmp`
table, all byte indices for the selected-row and tail paths, zero,
one and 64 rows for `TagAll`, and the first comparison in `Sort`.
They stub `Window`, `Print` and `UpdDis`, stopping at the entry of
`Convert` or `Fnamecmp` for their argument checks. The separate complete
sort uses the [VM fixture's input order](../../../tools/vm-runtime-tests/tests/support/tn_directory.rs#L16)
at fixed table and row addresses. The VM matrix exercises complete
directory, panel, tagging and copy behavior. All five configurations
passed under both runtimes. MADS reproduced each combined TN and TNDBG
image from LF and CRLF listings at `$2C00` and `$2E00`, including a fresh
compiler comparison at the second origin.

Run from the repository root with Rust, Python 3, py65, MADS and `patch`.
Apply the diagnostic patch only to the disposable archive. Its
`ceiling` mode intentionally bypasses the per-site stack check.

```sh
set -eu
audit="$PWD/docs/benchmarks/6502-outline-stack"
mkdir -p build
work=$(mktemp -d "$PWD/build/outline-stack.XXXXXXXX")
mkdir "$work/src"
git archive 9cb35f0b | tar -xf - -C "$work/src"
cd "$work/src"
patch -p1 < "$audit/probe.patch"
export CARGO_TARGET_DIR="$work/target" CARGO_INCREMENTAL=0
cargo build --release --locked --bin actionc
python3 "$audit/measure.py"
for mode in base observable later both ceiling
do
    STACK_AUDIT="$mode" ACTIONC_TN_HOME_CYCLES=1 cargo test --release --locked \
        --manifest-path tools/vm-runtime-tests/Cargo.toml --test tn_dispatch \
        optimization_goal_directory -- --ignored --nocapture > "$work/$mode.vm.log" 2>&1
done
cd "$work"
python3 "$audit/paths.py"
python3 "$audit/results.py"
for file in images.csv sites.csv timings.csv
do
    cmp "$file" "$audit/$file"
done
```

[measure.py](measure.py) builds the matrix and reassembles the combined
listings. [results.py](results.py) checks the paired image hashes,
counts, copy-space deltas and VM logs before writing the site and cycle tables.
