# Reproducing the word-result audit

The [audit](README.md) uses the modern MIR6502 compiler and sample
sources at `b01475ac` with the same pending compiler and runtime-contract
work as the [fused-compare qualification](../../archive/implementation-plans/mir6502/MIR6502_FUSED_COMPARE_REPAIR_IMPLEMENTATION_PLAN.md#qualification).
[images.py](images.py) checks all 30 XEX hashes against
[that baseline](../6502-register-value-reuse/fused-compare-repair.csv).
The two independently built probe compilers reproduced the same site
and size tables.

Use a POSIX host, Rust, Python 3 with assertions enabled and py65, MADS
on PATH, the repository ROMs and the VM revision in the
[VM lockfile](../../../tools/vm-runtime-tests/Cargo.lock). Run from the
repository root with a fresh work directory.

```sh
set -eu
audit=docs/benchmarks/6502-word-results
work=$(mktemp -d)
cargo build --locked --release --bin actionc
cargo build --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --lib --target-dir "$work/vm"
python3 "$audit/probe.py" "$work"
python3 "$audit/images.py" "$work"
python3 "$audit/survey.py" "$work"
python3 "$audit/windows.py" "$work"
python3 "$audit/replay.py" "$work"
python3 "$audit/demos.py" "$work"
for file in sites sizes vm demos
do
    cmp "$audit/$file.csv" "$work/$file.csv"
done
```

## From MIR to a listing experiment

[probe.py](probe.py) copies the compiler into the work directory.
Its [read-only hook](probe.rs) asks the existing plan builder whether
the disappearing stores have readers outside the eight operations.
It discards the plan. It also checks for the same routine, block,
high-byte operator and destination during staged forwarding. Every
trial has a passing match there. This earlier check can see repeated
selection attempts. Only the final materialized program contributes
to the counts.

[survey.py](survey.py) matches the ordered sites in the materialized
dump with the selected assembly. It checks contiguous direct destination
bytes, two separate private temporary bytes, disjoint physical addresses,
and the actual high inputs. The screen requires an ordinary destination,
a direct or immediate high load, a byte operation in A and two consecutive
copies out of the private bytes. No admitted window includes an indirect
read, a barrier or a volatile operation.

In [sites.csv](sites.csv), `mir` identifies the routine, block and zero-based
index of the low temporary store. `first_store` is the hexadecimal PC in
the control. `old_shape` records the existing narrow matcher independently
of liveness. The reader columns give the first outside use reported by
the compiler for each definition, with block and operation index.
`bytes` and `cycles` describe the four instructions even for rejected
sites. Only `trial` rows contribute to [sizes.csv](sizes.csv).

MADS rebuilds each control byte-for-byte before the edits. The arithmetic
trial changes add and subtract sites. The full trial also changes the
qualifying bitwise and doubling sites. Each edit keeps the destination
stores and removes the two temporary stores and reloads. Procedure ranges
come from new MADS labels. Deferred RAM stays at control addresses to
avoid changing data placement. Instruction address comments are historical.
The experiments leave the original block order and instruction forms
intact. They do not predict changes to spill allocation, branch relaxation,
later optimization decisions or compilation time.

## Execution evidence

To exercise just the CIRCLE harness with fresh control images, follow
the [release freeze check](../6502-release-quality/REPRODUCE.md#clean-replay).
It invokes `replay.py WORK --circle-only` and leaves the historical
arithmetic and full trials out of that check.

* [windows.py](windows.py) decodes both assembled windows, checks the
  precise retained instruction bytes and tests all 256 entering A values
  with all four C/V combinations in binary mode. It varies operand data
  and incoming N/Z, checks registers and flags, compares ordered
  destination writes, and verifies the cycle difference. This gives
  90,112 paired executions. The operand combinations are sampled.
* [replay.py](replay.py) feeds external images to the existing
  [ReAction](../../../tools/vm-runtime-tests/tests/reaction.rs),
  [KALSCOPE](../../../tools/vm-runtime-tests/tests/kalscope.rs),
  [CIRCLE](../6502-codegen-after-dispatch/circles.py) and
  [practice](../6502-codegen-refresh/practice.py) checks. All three builds
  passed the 120-frame bitmap hashes on each runtime, KALSCOPE's first
  plot, erase and joystick checks, and 16 circles per demo and runtime.
  Practice reproduced all 320,576 sampled bytes per 64-tick scenario.
* In [vm.csv](vm.csv), add each `page_*` column to the corresponding raw
  count. For each executed conditional branch in the XEX, the pinned VM
  charges two cycles plus one when taken. Subtract twice its visits from
  its cycle count to get the taken count. Charge one more per taken branch
  when the target and the PC after the branch are on different pages.
  Visits and removed cycles refer to all admitted sites in the unedited
  program. CIRCLE.DM2's one edit is outside the timed Circle routine.
* [demos.py](demos.py) checks the ordered 384 writes of a Bobs frame,
  Plasma's 320 display-list bytes for four input pointers and both
  updaters, and PMAdr for every byte argument in modes 1 and 2 of three
  programs on both runtimes. [demos.csv](demos.csv) reports the first
  Plasma case, totals for 512 PMAdr calls per image, and individual
  [blitter timings](../6502-codegen-refresh/calls.py) with aligned and
  page-crossing buffers. The blitters also passed overlap checks.

LF and CRLF copies of the input listings, probe output, MIR and VM test
sources produced identical CSVs. The replays use native binaries and
unchanged ROMs in both runs.
