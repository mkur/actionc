# Reproducing the outlining eligibility audit

Run from the repository root with Rust, Python 3, Git and MADS on PATH.
The [instrumentation](instrument.py) edits a disposable archive and
adds the [measurement code](probe.rs) to its MIR6502 outliner.
The environment variables below apply only to that copy. Allow space
for two release build caches. The scripts use Python assertions.

## Build and measure

```sh
set -eu
B="$PWD/docs/benchmarks/6502-outlining-eligibility"
W="$(mktemp -d)"
mkdir "$W/tree"
git archive 10ed5125 | tar -xf - -C "$W/tree"
cd "$W/tree"
export CARGO_TARGET_DIR="$W/target"
unset CHECK_VARIANT OUTLINE_FORCE OUTLINE_STUDY OUTLINE_DUMP
cargo build --release --locked --bin actionc
cp "$W/target/release/actionc" "$W/base"
python3 "$B/run.py" "$W/base" "$W/control"

python3 "$B/instrument.py"
cargo build --release --locked --bin actionc
cp "$W/target/release/actionc" "$W/probe"
python3 "$B/run.py" "$W/probe" "$W/final"
python3 "$B/summarize.py" "$W/final"
```

[run.py](run.py) uses the [source inventory](../6502-constant-scaling/images.csv)
plus TNDBG at `$2C00` and checks each control against the
[released images](../6502-generalized-outlining/images.csv).
It runs four processes at a time. Optional final arguments select
individual cases, such as `tn-cart tn-standalone`. The summary requires
all 32. [summarize.py](summarize.py) also checks the
[released window counts](../6502-generalized-outlining/selection.csv),
validates sizes and identities, and writes the four CSV files beside
the script. The generated listings, per-configuration XEX files and
raw `study.json` stay under `$W`.

## Check listings and VM execution

Continue in the same shell in the disposable archive.

```sh
CHECK_VARIANT=shortlist python3 "$B/run.py" "$W/probe" "$W/final"
python3 "$B/verify.py" "$W/final" "$W/probe" "$W/base"

for variant in shortlist direct_callee
do
    mkdir -p "$W/vm-$variant"
    CARGO_TARGET_DIR="$W/vm" CARGO_INCREMENTAL=0 \
    OUTLINE_DUMP="$W/vm-$variant" OUTLINE_FORCE="$variant" \
    ACTIONC_TN_HOME_CYCLES=1 cargo test --release --locked \
        --manifest-path tools/vm-runtime-tests/Cargo.toml \
        --test tn_dispatch optimization_goal_directory -- --ignored --nocapture
done
python3 "$B/summarize.py" "$W/final" "$W/vm-shortlist" "$W/vm-direct_callee"
```

[verify.py](verify.py) compares independent shortlist compiles to the
batched outputs, then reassembles every changed listing with LF and
CRLF at both origins. It separately changes just the origin of the old
listing. Any failure of that last test must reproduce on the unmodified
compiler. The observed exceptions are the two MUSIC listings described
in the [audit](README.md#execution-and-listing-checks). The last command
also compares each VM size image against its batched XEX.

## Reading the evidence

* [matrix.csv](matrix.csv) has one row per image. All variant columns
  are release bytes minus experiment bytes. Negative values mean growth.
* [summary.csv](summary.csv) aggregates each configuration. The 32
  images include repeated sources across runtimes and debug builds.
  `excluding_tndbg` removes both debug images.
* [decisions.csv](decisions.csv) contains each final XEX size, digest,
  exclusive occupied end and relocation count. `decision` records the
  grouped outlining trial. `none` means no trial. A rejected trial
  retains its proposed group counts and diagnostic. Its linked numbers
  describe the fallback. `estimate_delta` compares the nominal sum of
  selected scalar, ending and final-call groups against the release
  selection before final layout.
* [groups.csv](groups.csv) combines newly selected groups from accepted
  trials, keyed by case, form, operation count, target and sites. Site
  coordinates are routine, block and zero-based operation index in the
  common placed input. `first` is the representative routine. Tail
  counts include the retained site. `width` includes the ending or final
  call where applicable. `estimate` is the gross group saving. A group
  can displace an existing selection.
* `tested_sites` counts distinct original calls reached after a matching
  prefix and the initial physical and call-effect checks.
  `eligible_sites` counts matches to the callee mask. It is blank when
  the narrower byte-operation test is also required. `call_windows`
  counts each eligible prefix length separately. `unprofitable_calls`
  counts occurrences in groups that fail the first cost test.
  `call_sites` counts the sites chosen after conflicts.

## Probe boundaries

The [selector](../../../src/mir6502/outline.rs) runs on a fresh copy of the
same verified, placed input per variant. Ranges are retained for the
union of potential operations. The two gates are independent. Changing
the caller matcher leaves the original definition of a scalar callee
operation intact. The implementation uses typed MIR equality and
physical checks. Diagnostic names and printed operations play no role
in selection. Only exact extra encodings survive replay. An absolute
word fixup must still target the expected address without bias. A
relocatable operand whose bytes slide during the trial can be missed.
The sequence search remains limited to 16 operations per start. The
original address recipes, stack witnesses, conflict order, trial
acceptance, relocation checks and loop-layout selection remain active.

The following bit values describe the experiment, including the
`features` and `callee_mask` columns in the group table.

| Bit | Additional caller operation or operand |
|---:|---|
| 1 | Byte add, subtract, negate and register updates |
| 2 | Byte AND, OR, XOR or complement |
| 4 | Byte shifts, including accumulator rotations in the expansion |
| 8 | Extra zero-page parameter, local, spill or compiler slot |
| 16 | Extra direct global or absolute RAM in `$0400–$7FFF` |
| 32 | Extra zero-page global or absolute operand |
| 64 | Extra fixed zero-page slot |
| 128 | Indirect Y load, excluding scaled Y |

For new operands the probe keeps routine ownership except for global
and static identities. Indirect reads are always owner-scoped. The
decoded opcode and addressing-mode list excludes stack instructions,
control transfers, indirect stores and memory read-modify-write.
The RAM and source ZP tests explore numerically resolved operands.
The address range alone gives no authority to treat them as ordinary
memory in production.

| Bit | Additional final-callee characteristic |
|---:|---|
| 256 | Arithmetic, comparisons, updates or conversions |
| 512 | Multiple blocks with jumps, branches or returns |
| 1,024 | Other residual operations after explicit exclusions |
| 2,048 | Pointer, address preparation or indexed operations |
| 4,096 | Nested direct routine calls passing local call-effect checks |
| 8,192 | Observable Action entry |

The broad callee experiment still excludes source assembly, missing
direct ABI information, bodies without a return, indirect calls,
library and opaque calls, explicit runtime helpers, SARGS capture,
barriers, machine blocks and volatile byte operations. It only
classifies the immediate body. It does not recursively certify nested
targets. `callee_leaf` combines the first three bits. `callee_indirect`
adds pointer operations, `callee_generated` adds nested calls, and
`callee` adds observable entries. Each bit is also tested alone.

Additional controls are defined in the `CASES` table in [probe.rs](probe.rs).
Bit 16,384 continues prefix exploration past a failed intermediate leaf
witness in the broadest diagnostic. It still requires a separate
final-call check. Bit 32,768 admits only byte add/sub beyond the
original scalar callee operations. Bit 65,536 restricts additional
fixed slots to `$A4–$AF`, with 262,144 and 524,288 splitting them at
`$AC`. Bit 131,072 restricts indirect loads to plain
`MirAddressConsumer::IndirectIndexedY`. The full broad run with the
extra search gains six bytes and retains all three failed trials.
