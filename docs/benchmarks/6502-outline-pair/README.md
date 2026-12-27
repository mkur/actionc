# MIR6502 size audit of repeated global pointer copies

> **Historical evidence.** See the [address sharing results](../6502-address-outlining/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

25 December 2026 · Compiler `3e469415` · Atari 6502 · `-Os`
· [Design for multiple helpers](../../MIR6502_ADDRESS_OUTLINING_DESIGN.md)
· [Previous qualification](../6502-outline-stack/QUALIFICATION.md)
· [32 images](images.csv) · [Site inventory](sites.csv) · [Linked trials](timings.csv)

**Select several independent groups in one linked trial, then add a
four-operation pointer copy.** The new pointer helpers alone save 61 bytes
in TN and 75 in TNDBG. Including additional groups of the existing indexed
helper brings the savings to **68 and 155 bytes**. Every saved byte becomes
copy space. The cost in TN is about 4.25% more CPU cycles to open two
64-file panels. The other 28 images kept identical XEX files and listings.
All measurements use a disposable compiler. Production code is unchanged.

## Linked results

All comparisons start with current `-Os`, including the existing `v` helper.
The [full trials](timings.csv) include call counts, hashes, panel swaps and
both file copy workloads. All four programs use origin `$2C00`.

| Image | Current XEX | More indexed groups only | New pointer groups only | Both changes | Copy buffer start |
|---|---:|---:|---:|---:|---|
| TN cartridge | 9,286 | 9,279 | 9,225 | **9,218** | `$5B1A` → `$5AD6` |
| TN standalone | 9,300 | 9,293 | 9,239 | **9,232** | `$5B28` → `$5AE4` |
| TNDBG cartridge | 12,219 | 12,139 | 12,144 | **12,064** | `$668F` → `$65F4` |
| TNDBG standalone | 12,233 | 12,153 | 12,158 | **12,078** | `$669D` → `$6602` |

The [selector](../../../src/mir6502/outline.rs#L138) currently takes one
winner. Adding a second instruction pattern under that policy would save
**zero** on this corpus. The 19-site `v` group in TN already offers 194
bytes. In TNDBG the 22-site group offers 227. Both outrank every pointer
copy. Even a limit of two groups would select different runners-up. TN
would take `s` and TNDBG would take the indexed `dirnames` group.

| TN cartridge trial | Added groups | XEX saving | InitPanels cycles | SwapWin | Copy 256 | Copy 512 |
|---|---|---:|---:|---:|---:|---:|
| `base` | None | 0 | 692,364 | 1,020 | 38,708 | 257,002 |
| `scale` | `dirnames` | 7 | 692,352 | 1,020 | 38,708 | 257,030 |
| `second` | `s` | 58 | 722,016 | 1,020 | 39,617 | 261,792 |
| `small` | `currentDir` | 3 | 692,452 | 1,044 | 39,068 | 258,082 |
| `pairs` | `s`, `currentDir` | 61 | 722,052 | 1,044 | 39,977 | 262,875 |
| `all` | All three | 68 | 721,760 | 1,044 | 39,977 | 262,895 |

TNDBG has eight eligible indexed `dirnames` sites and two `dirsectors`
sites. These save 73 and seven bytes respectively. TN gets only the
two-site `dirnames` group. Opening two panels called the new `s` helper
2,470 times and `currentDir` six times in each image. The extra 12 cycles
per `s` call explain 29,640 of the 29,652 additional cycles in the isolated
TN cartridge trial. Layout also affects page crossings. The directory
fixture stubs `Path`, `DrawWinFrame` and several services. It executed
zero calls to the additional indexed helpers. These measurements establish
neither their full UI cost nor real disk throughput.

## What the compiler can prove

The ten-byte sequence below is four consecutive typed MIR operations
in the selected program. Looking for a single `MaterializeAddress`
missed the repeated copies in TN. Both source lanes must name the same
ordinary relocatable global at offsets zero and one. The two stores must
consume A and write the corresponding private fixed zero-page pair.

```asm
LDA global_s
STA $AC
LDA global_s+1
STA $AD
```

A three-byte `JSR` replaces each occurrence. One shared leaf costs 11
bytes including `RTS`, giving `7 × sites − 11` before layout effects.
A returns the high byte, N and Z follow it, X and Y survive, and the
other flags retain their values. Keep the two reads and stores in order
and leave all indirect accesses in their callers. The probe allows
`$AC/$AD` and `$AE/$AF`. Every eligible repeated group here used `$AC/$AD`.

| Global | Copies | Eligible | Estimate | Linked saving | Explanation |
|---|---:|---:|---:|---:|---|
| TN `s` | 12 | 10 | 59 | 58 | Eight in `FormatDirectoryRow`, two in `SetWin` |
| TN `currentDir` | 4 | 2 | 3 | 3 | Both in `SetWin` |
| TNDBG `s` | 13 | 11 | 66 | 65 | One extra in `Dbg` |
| TNDBG `currentDir` | 5 | 3 | 10 | 10 | One extra in `Dbg` |
| ALLOCATE `FreeList` | 4 | 0 | 0 | 0 | No qualifying call at any setup |
| MrRobot `MACHINE.baseGlyph` | 2 | 1 | 0 | 0 | The other setup leads to a tail `JMP DrawRow` |

The [site inventory](sites.csv) records the first operation of each
window and the PC before any outlining. All 80 repeated occurrences
across runtimes matched the bytes and relocations. The
[stack checks](../../../src/mir6502/outline/stack.rs) explain the misses.

* The first `s` copy in `FormatDirectoryRow` precedes a conditional.
  There is no dominating call and the first `Internal` call is in a
  different block. A second setup can use that later call. Seven more
  have a prior call.
* The first `currentDir` copy in `SetWin` precedes a join. `Path` is in
  the successor block. The two eligible copies share a block with
  `MovePage`, one before and one after it.
* `Handle` contains machine code, excluding one copy of each global.
  The two extra `Dbg` sites have an earlier call to `Window`.

**The missing byte** comes from `FormatDirectoryRow`. After a helper
call the [tracked emitter](../../../src/codegen/tracked_emitter.rs#L191)
forgets that Y holds one. Loading zero then costs a two-byte `LDY #0`
instead of [one-byte DEY](../../../src/codegen/tracked_emitter.rs#L289).
Keep the conservative call behavior initially. Recovering a byte would
require modeling this leaf's register and flag effects in the emitter.

## Recommended scope

1. Generalize the existing plan to a deterministic list of bodies and
   a site-to-body mapping. Begin with the existing scale-two pattern.
   Collect disjoint, individually profitable groups, ordered by estimated
   saving with stable recipe keys for ties. Append separate leaves and
   finalize once. The combined trials used four helpers in TN and five
   in TNDBG. No search over combinations is warranted by these results.
2. Add the exact four-operation window after placement. Require one
   block, no interior entries or overlapping windows, two unbiased word
   relocations and the existing ordinary storage and page-one checks.
   Recheck the whole window and its retained original call, including
   fallthrough from the end of the fourth operation. In trial and rotated
   layouts verify each helper body, expected destination and unique call
   fixup. Only an original call can prove stack capacity.
3. Keep the current strict size and occupied-end comparison for the
   entire proposal. Retain the original image on failure. A group that
   fails late could forfeit an otherwise valid group. Track that risk
   with a mixed valid/invalid regression before enabling the change.
   No such loss occurred here. Keep this policy confined to optimized
   `-Os`. Leave arbitrary instruction sequences, locals, spills,
   cross-block stack proofs and indirect reads inside helpers for later.

The two cartridge [traces](traces.py) for `base`, `pairs` and `all` had
identical work counters within each program. Each used three materializations,
24 emissions, 144 inner probes, one outlining trial and one accepted
rotation trial. Extra candidate analysis can still take time. These
counters establish no extra compiler trials and give no wall-time estimate.

## Reproduction and limits

The [diagnostic patch](probe.patch) applies only to a disposable archive.
It changes the selector and emission there and adds call counts to the
VM fixture. It assumes the measured shapes and uses diagnostic assertions.
It does not provide production handling of arbitrary overlap, label
collisions, partial evidence or multi-operation trace ranges.

The [matrix](run.py) checked all 32 controls against the previous
qualification's hashes. The [VM workload](workload.rs) ran 24 linked TN
cases with both LF and CRLF listings, checking directories, tags, panels,
menus, copied contents and stack balance. Peak stack use during the
64-file workload stayed at ten bytes. [Independent leaf checks](leaves.py)
made 6,144 calls with caller SP `$01`, all high bytes, both word lanes,
registers, status and live stack sentinels. [MADS](verify.py) reproduced
the 20 changed images at `$2C00` and `$2E00` with both line endings, 80
comparisons including fresh compiles at the second origin.

Run from the repository root with Rust, Python 3 with py65, MADS and
`patch`. The recorded release build used rustc 1.99.0 on Apple silicon.

```sh
set -eu
audit="$PWD/docs/benchmarks/6502-outline-pair"
mkdir -p build
work=$(mktemp -d "$PWD/build/outline-pair.XXXXXXXX")
mkdir "$work/src"
git archive 3e469415 | tar -xf - -C "$work/src"
cd "$work/src"
patch -p1 < "$audit/probe.patch"
mkdir -p docs/benchmarks/6502-outline-pair
cp "$audit/workload.rs" docs/benchmarks/6502-outline-pair/
export CARGO_TARGET_DIR="$work/target" CARGO_INCREMENTAL=0 PYTHONDONTWRITEBYTECODE=1
cargo build --release --locked --bin actionc --bin actionc-emit
cargo build --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --target-dir "$work/vm" -p actionc-vm
rustc --edition 2024 -O -L "dependency=$work/vm/release/deps" \
    --extern "actionc_vm=$work/vm/release/libactionc_vm.rlib" \
    docs/benchmarks/6502-outline-pair/workload.rs -o "$work/measure"
python3 "$audit/run.py"
python3 "$audit/results.py"
python3 "$audit/verify.py"
python3 "$audit/leaves.py"
python3 "$audit/traces.py"
for table in images sites timings
do
    cmp "$audit/$table.csv" "$work/$table.csv"
done
```
