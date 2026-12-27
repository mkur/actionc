# MIR6502 optimization goal qualification

25 December 2026 · [Design](../../MIR6502_OPTIMIZATION_GOALS_DESIGN.md)
· [Plan](../../archive/implementation-plans/mir6502/MIR6502_OPTIMIZATION_GOALS_IMPLEMENTATION_PLAN.md)
· [Images and work](images.csv) · [Linked timings](timings.csv)
· [Compiler time](compiler_time.csv)
· [Follow-up audit of size-only optimizations](../6502-size-only/README.md)

**Use `-Os` for TN.** It frees 128 bytes for copying and adds about 1.5%
to a directory initialization with 64 files. `-O2` remains the default.
`-O3` helps a tested scalar leaf, with no executable changes in the 32
sample builds. Its wider growth budget can make compilation more expensive.

## Images and runtime

Omission, `-O2` and `--optimize-for=balanced` reproduced every control
XEX, source listing, map, relocation count and trace work dictionary.
Size with only the inliner also reproduced the 32 images. Enabling one
shared address calculation saved 598 bytes across six builds. The other
26 were byte-identical. Each changed build needed one extra emission
and no extra materialization. MADS reproduced each changed image from
LF and CRLF listings at its original origin and `$0200` higher. Fresh
compiles at the higher origins matched the relocated images exactly.

### TN at $2C00

`SET BUFFER=*` binds the start of the copy buffer to the exclusive end
of occupied memory. At a fixed MEMTOP the decrease in that address is
the increase in usable copy space. All pairs below are balanced → size.

| Program | Runtime | XEX bytes | Buffer start | Copy space gained | InitPanels cycles |
|---|---|---:|---|---:|---:|
| TN | Cart | 9,480 → 9,352 | `$5BDC` → `$5B5C` | 128 | 661,404 → 671,544 |
| TN | Standalone | 9,494 → 9,366 | `$5BEA` → `$5B6A` | 128 | 661,424 → 671,566 |
| TNDBG | Cart | 12,449 → 12,285 | `$6775` → `$66D1` | 164 | 661,662 → 671,534 |
| TNDBG | Standalone | 12,463 → 12,299 | `$6783` → `$66DF` | 164 | 661,722 → 671,580 |

The [VM qualification](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs)
executes both programs with emulated directory and file services. It checks
sorted rows, filenames, display, tags, panel state, copied contents and
stack balance. Directory counts exclude the caller and include the taken
branch page-cross cycle missing from the pinned VM. The panel and copy
columns below use the existing fixture's raw VM counts. The two fixed
arenas exercise continuation and EOF independently of available RAM.
They do not measure disk throughput.

| Program | Runtime | SwapWin | Copy, 256-byte arena | Copy, 512-byte arena |
|---|---|---:|---:|---:|
| TN | Cart | 1,020 → 1,020 | 37,815 → 38,619 | 245,477 → 255,297 |
| TN | Standalone | 874 → 874 | 37,017 → 37,821 | 243,002 → 252,789 |
| TNDBG | Cart | 1,026 → 1,026 | 40,982 → 41,779 | 258,883 → 268,655 |
| TNDBG | Standalone | 880 → 880 | 40,184 → 40,981 | 256,383 → 266,147 |

TN had 27 scaled-Y setups. Two lacked a matching global pointer recipe
and 12 failed the combined entry visibility and stack check.
The selected 13 were among the 21 uses of the same global, leaving eight
of those inline. Each 14-byte suffix becomes a three-byte call. One
15-byte helper brings the net saving to 128 bytes. The follow-up
[stack audit](../6502-outline-stack/README.md) examines the eight
remaining sites and measures two changes to the eligibility test.

TNDBG had 38 setups, two unsupported recipes and 14 rejected by the
same entry and stack check. Of 22 eligible
sites, 16 belonged to the best group. The estimated 161 bytes became
164 after branch relaxation. Both programs kept both loop rotations.
The selector runs before loop pricing so the latter sees final addresses.

PMG.DM1 and PMG.DM2 each saved seven bytes on cartridge. Both standalone
images had a matching pair but ended with an opaque machine body and an
unreachable terminator. The selector could not certify a closed insertion
point and skipped the trial. A three-site [word table test](../../../tools/vm-runtime-tests/tests/address_outlining.rs)
saved 18 bytes on both runtimes. The three extra JSR/RTS pairs cost 36
cycles. All 256 indices, both word lanes, page crossings and guard bytes
were checked at two origins.

## Speed and compiler work

The [ShiftMix fixture](../../../tools/vm-runtime-tests/tests/inline_scalar.rs)
grew from 60 to 94 XEX bytes. It took 77 cycles per call instead of 89,
including return, with matching results on all byte inputs. The measured
34-byte growth exceeds the balanced automatic limit. Keep the speed
automatic allowances of 192 bytes per site, 512 per caller and 1,024
per program. Requested groups retain their own account and priority.
The combined limit stays at 1,280 bytes. Timing evidence and the
16 trials per class still constrain growth.

At both tested origins, BSORT and the two sieves, Plasma's two updaters,
Unlimited Bobs DrawFrame, Boing and Lander matched balanced under both
alternative goals. The [cycle results](timings.csv) include taken branch
page penalties. Counted loops charge the fill JSR and exclude its body.
Flight records the first frame and the next 119 updates separately. These
are linked CPU measurements without display contention. The existing
oracles also check ordered writes, screen hashes and blitter overlap.

TN and TNDBG took three materializations on each runtime. Balanced and
speed used 23 emissions, size 24. Mr. Robot practice used five
materializations and 43 emissions for balanced and size. Speed admitted
three extra automatic trials, raising these to 11 and 52 respectively.
The cartridge comparisons proposed growth of 196, 59 and 48 bytes.
All three lacked a proved timing win. No growth was charged.

The four-worker matrix records elapsed compiler time including writing
the listing. For [separate serial timings](compiler_time.csv) each
invocation writes only the XEX and checks it against its matrix image.
Single-process CPU seconds for the same compiler were as follows.

| Program | Runtime | Balanced | Size | Speed |
|---|---|---:|---:|---:|
| TN | Cart | 2.98 | 3.45 | 3.32 |
| TN | Standalone | 3.25 | 3.86 | 3.64 |
| Mr. Robot | Cart | 10.02 | 8.81 | 11.27 |
| Mr. Robot | Standalone | 8.94 | 9.00 | 11.47 |

These are single observations on a shared build host with other tests
running. The trial and emission counts are more reproducible.

## Verification scope

The release run passed 2,792 MIR6502 and code generation library tests,
225 MIR6502 and listing integration tests, 18 opt-in MADS tests and 667
VM runtime tests. The TN qualification ran separately. The focused API,
CLI and runner checks passed, including the three goal-specific tests
rebuilt from the isolated CRLF checkout. The full test commands follow
the [backend qualification checklist](../../archive/implementation-plans/mir6502/MIR6502_LOOP_LAYOUT_IMPLEMENTATION_PLAN.md#7-qualify-both-runtimes-and-decide-the-default)
with `--release`. Optional inventories and benchmark exports were outside
the test runs.

## Reproduction

Run from the repository root with release builds, MADS, Python 3 and
py65. The recorded host used macOS arm64, rustc 1.99.0 and py65 1.2.0.
The control was built at `32275705`, the inline-only pair at `5e97887f`
and the final pair with the optimized outline switch enabled. The same
local edits were present throughout, including runtime and home analysis,
KALSCOPE, Plasma and Bobs. An independent build from the staged files
alone in a CRLF checkout reproduced all eight TN and TNDBG executables
for balanced and size, and passed the goal-specific CLI and trace tests.
Other sample hashes can depend on the local changes. Keep inputs and
patches consistent across variants and save large artifacts under
ignored `build/`.

For each revision build `actionc` and `actionc-emit` together with
`cargo build --locked --release --bin actionc --bin actionc-emit`.
Save the pairs under the names `base` and `base-emit`, `inline` and
`inline-emit`, `final` and `final-emit` in a fresh work directory.
Use the final revision's scripts. The trace directories must be new.

```sh
work=build/goals
scripts=docs/benchmarks/6502-optimization-goals
python3 "$scripts/measure.py" "$work/base" "$work/control"
python3 "$scripts/measure.py" "$work/inline" "$work/inline-only" -Os
python3 "$scripts/measure.py" "$work/final" "$work/omitted"
python3 "$scripts/measure.py" "$work/final" "$work/short" -O2
python3 "$scripts/measure.py" "$work/final" "$work/balanced" --optimize-for=balanced
python3 "$scripts/measure.py" "$work/final" "$work/size" -Os
python3 "$scripts/measure.py" "$work/final" "$work/speed" -O3
python3 "$scripts/verify.py" "$work" "$work/final"
python3 "$scripts/compiler_time.py" "$work" "$work/final"
cargo build --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --lib --target-dir "$work/measure-target"
python3 "$scripts/timings.py" "$work" "$work/final" "$work/measure-target"
ACTIONC_TN_HOME_CYCLES=1 cargo test --release --locked \
    --manifest-path tools/vm-runtime-tests/Cargo.toml --test tn_dispatch \
    optimization_goal_directory -- --ignored --nocapture
```

[measure.py](measure.py) uses the [source matrix](../6502-constant-scaling/images.csv)
plus TNDBG. [verify.py](verify.py) checks controls and reassembly.
[compiler_time.py](compiler_time.py) uses POSIX child process times.
[timings.py](timings.py) uses a dedicated VM build directory with one
copy of each dependency and the existing [loop](../6502-loop-layout/linked.py),
[flight](../6502-word-results/replay.py) and [demo](../6502-word-results/demos.py)
oracles. It needs directory symlinks. For full decision traces, repeat
the inspection command with `--trace-routine SetWin` for TN or
`--trace-routine r0` for Mr. Robot and `--trace-max-bytes 64000000`.
