# MIR6502 release quality audit · inputs and reproduction

27 December 2026 · [Plan](../../MIR6502_RELEASE_AUDIT_AND_CONSOLIDATION_PLAN.md)
· [Cases](cases.csv) · [Measurements](MEASUREMENTS.md)
· [Original inventory](inventory.csv) · [Final decisions and replay](CONSOLIDATION.md)

**Use `23dd30d5` as the comparison build.** The compiler, runtime, ROMs,
fixtures and sample modules all come from its Git tree. The audit tools
live in this checkout. The clean replay verifies the inputs and four
CIRCLE images. Continue with the measurement commands for the full matrix.

## Clean replay

Use a POSIX shell and a checkout containing the pinned revision. Run
from the repository root with Python assertions enabled. Keep the two
Cargo target directories separate so the replay finds one copy of each
library. The first run may need to fetch locked dependencies.

```sh
set -eu
audit="$PWD/docs/benchmarks/6502-release-quality"
revision=23dd30d5819f7750715d958834e9a7a0a872b934
work=$(mktemp -d)
work=$(cd "$work" && pwd -P)
export CARGO_INCREMENTAL=0 PYTHONDONTWRITEBYTECODE=1
unset CARGO_TARGET_DIR
mkdir "$work/tree"
git archive "$revision" | tar -xf - -C "$work/tree"
python3 "$audit/references.py" > "$work/references.csv"
(
  cd "$work/tree"
  python3 "$audit/freeze.py" "$work"
  cargo build --locked --release --bin actionc --bin actionc-emit
  cargo build --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --lib --target-dir "$work/vm"
  python3 "$audit/freeze.py" "$work" --circle
)
```

[The input check](freeze.py) compares file names and raw Git blob IDs
for all 6,651 files in tree `100f1d5a78aae352c37b23d209ffc256a012481a`.
Only the root build directory is excluded. It checks inventory coverage
and reconstructs `$work/cases.csv` outside the archive. A changed include,
additional module or unexpected generated file fails the check. Keep the
work directory for the measurements below.

| Freeze environment | Recorded value |
|---|---|
| Host | Apple M1 Pro, arm64, macOS 15.8.5, Darwin 24.6.0 |
| Rust | rustc 1.99.0 (`b940084d7`), LLVM 23.1.1, Cargo 1.99.0 (`5f94df478`), aarch64-apple-darwin |
| Other tools | Git 2.50.1, Python 3.15.3. MADS 2.1.8 available. No MADS or py65 required for slice 1. |
| VM | actionc-vm `7ec0cc454ebf43b088b7bcd11515533085ea1964` from the archived VM lockfile |
| Compiler Cargo.lock SHA-256 | `a9c55b511f32f2bda90c7588e8fb344c035d4981435e975c5d0bf376c156c7cb` |
| VM Cargo.lock SHA-256 | `c525f876386f1c5f5c1f590ac7d5dd8f6f5146c8e75425616cb1020760d53953` |

### Using the cases

[The collector](../6502-address-across-calls/collect.py) supplies 32
original cases and 16 extras. [The focused generator](../6502-address-across-calls/focused.py)
supplies 14 more. The IDs match the [size controls](../6502-size-only/images.csv).
There are 30 runtime pairs, Plasma cartridge and Unlimited Bobs standalone.
Mr. Robot uses the practice module. Preserve each row's own origin.

The SHA-256 covers the entry file's exact bytes. The Git tree pins the
transitive inputs. For `focused.cases`, the four generated files live
above `tree/`. The generator checks both LF and CRLF inputs. Each goal
column contains the shell-quoted argument list for `target/release/actionc`
relative to `$work/tree`. Create the corresponding `Os`, `O2` and `O3`
directories under `$work` first. Use `shlex.split` and pass the arguments
directly to the compiler. For the omitted-goal control, remove only
`-O2` and redirect the two output paths to a separate directory.

### CIRCLE dependency

The frozen tree references [circles.py](../6502-codegen-after-dispatch/circles.py)
from [replay.py](../6502-word-results/replay.py) and its
[guide](../6502-word-results/reproduce.md) but omits the file. The
current checkout supplies it at the original path. The check verifies
the four balanced XEX hashes, then passes those binaries and listings to
the original point and pixel tests through `--circle-only`. It compares
the driver generated from LF and CRLF source and checks all 16 circles
in each run. Inspect `$work/control/circle.log`.

| Demo | Cart XEX bytes | Standalone XEX bytes | Ordered points per runtime |
|---|---:|---:|---:|
| DM1 | 562 | 936 | 3,488 |
| DM2 | 821 | 1,424 | 1,536 |

This check exercises the live dependency independently of the older
word-result experiments. Their edited variants require their own inputs.

## Reproduce the measurements

Continue in the same shell after the clean replay. Allow several GiB
of scratch space. Use the archived tree as the working directory for
every driver. Keep Python assertions enabled. The timing harness needs
py65 1.2.0 and the serial compiler measurements use POSIX child CPU time.

```sh
python3 -m venv "$work/py"
py="$work/py/bin/python"
"$py" -m pip install py65==1.2.0
(
  cd "$work/tree"
  "$py" "$audit/matrix.py" "$work"
  "$py" "$audit/cycles.py" "$work"
  "$py" "$audit/layout.py" "$work"
  "$py" "$audit/images.py" "$work"
  "$py" "$audit/vm.py" "$work"
  "$py" "$audit/bobs.py" "$work"
  "$py" "$audit/compiler_time.py" "$work"
)
for file in procedures cycles ordered-writes
do
  cmp "$work/$file.csv" "$audit/$file.csv"
done
python3 - "$work" "$audit" <<'PY'
import csv, pathlib, sys
def stable(folder):
    with (pathlib.Path(folder) / "images.csv").open(newline="") as stream:
        return [{k: v for k, v in r.items() if k not in ("wall_s", "default_wall_s")}
                for r in csv.DictReader(stream)]
assert stable(sys.argv[1]) == stable(sys.argv[2])
PY
```

* [Matrix](matrix.py) uses four workers. It reconstructs the controls
  from the frozen [images](../6502-size-only/images.csv) and
  [trials](../6502-size-only/trials.csv), applying `compare` followed by
  `same-page`. It checks input lengths at both steps and independently
  checks the [size controls](../6502-displaced-stores/release/production.csv).
  It writes `builds.csv` and compares both files in `default/` with their
  `O2/` equivalents for every case.
* [Cycles](cycles.py) runs the pinned [CPU harness](../6502-size-only/timing.py)
  with three workers. [Layout](layout.py) runs three separate traced
  `actionc-emit` builds at a time, verifies their XEXs, extracts the final
  snapshot, storage map, home addresses and work counters, then discards
  each full trace. [Images](images.py) combines those records with the
  original XEXs and listings.
* [VM replay](vm.py) compiles temporary copies of the original tests
  against the locked libraries. It verifies identical instrumentation
  for LF and CRLF, and compares each selected compiled object with its
  matrix XEX. Inspect `tn_dispatch.log`, `mr_robot.log`, `reaction.log`,
  `kalscope.log` and `home_admission.log` under `$work`. It also runs
  the [ordered-write checks](../6502-loop-layout/measure.rs) on the linked
  images. [Bobs](bobs.py) checks all nine startup results independently.
* Run [serial builds](compiler_time.py) after the other compiler jobs,
  traces and VM tests finish. The recorded run overlapped CPU profiling,
  VM tests and trace collection where independent. The serial compiler
  measurements had no concurrent builds. Compare the ranges in
  `compiler-time.csv` separately. Host timings vary.

All generated files stay under `$work`. Preserve the listings there for
procedure inspection or regenerate them with the same commands.

## Reproduce the inspection

The [inspection](INSPECTION.md) needs the clean replay, py65 environment
and `matrix.py` run above. The published slice 2 CSVs supply the range
and timing controls. A new run can skip the serial repeats and layout
traces. Keep the two locked release builds and all the matrix listings.

| Tool | Recorded version | Executable SHA-256 on the measurement host |
|---|---|---|
| Oscar64 | 1.32.273, `4da3147c1f53bfa543382a7e3febd113ceaec48f` | `0c3fa4716e9f97a717ca7bc9b549da7333c0b8a4395426bb63d98dfce5c84e52` |
| Mad Pascal | 1.7.9 (2026-09-01), libraries `ca4ca990b523fa8a10ee67217ab3fee1b49a40d3` | `44deebe2b68a9571cb3169804fe6c1766eb4c30eb5b8370b04b967959da264ea` |
| MADS | 2.1.8 (2026-04-14) | `ba89693a2881906d9fafca1b2d2ecf800b3d69aa374ce77fe83d9cfba864d1ef` |

Put `mp`, `mads` and Atari800 7.3.1 on PATH. Set `OSCAR64` to the
absolute path of the executable or use `oscar64` on PATH. This run used
the local `build/tn-c-oscar64/oscar64/bin/oscar64` executable. No TN C
sources are used. Set `MP_ROOT` to the Mad Pascal checkout if needed.

```sh
export MP_ROOT="${MP_ROOT:-$HOME/atari/Mad-Pascal}"
export OSCAR64="${OSCAR64:-oscar64}"
(
  cd "$work/tree"
  "$py" "$audit/peers.py" "$work"
  "$py" "$audit/counts.py" "$work"
  "$py" "$audit/probes.py" "$work"
  "$py" "$audit/routines.py" "$work"
  "$py" "$audit/display.py" "$work" > "$work/display.log"
)
for file in peers rotations probes routines
do
  cmp "$work/$file.csv" "$audit/$file.csv"
done
cat "$work/display.log"
```

* [Peers](peers.py) uses the frozen [native recipes](../6502-loop-layout/run.sh).
  Oscar64 gets `-n -tm=atari -Os -g` and `-n -tm=atari -O3 -g`.
  Mad Pascal gets its default options and both library paths. MADS gets
  `-x`, the base include directory, listing and labels. The driver
  reads native map entries and MADS exit labels. It avoids the historical
  MIR6502 rewrites. The native VM harness sets the Oscar64 software stack
  pointer to `$77FE`, clears the Pascal pointer low byte at `$80` and
  supplies X = `$FF` at entry. It checks matching [peer controls](../6502-loop-layout/results.csv).
  Adjusted origins use the frozen source and goal arguments with just
  the origin and output paths replaced. Verify all 36 local totals with
  the independent py65 runner, including the 12 placement checks.
* [Visit counts](counts.py) first runs the original SORT entry tests
  on the exact XEXs, then the practice and reaction tests with the same
  object assertions as slice 2. It repeats each test with host-side
  instruction counters. Original and counted VM totals must agree.
  Both LF and CRLF copies must produce the same temporary Rust tests.
  See `*_control.log`, `*_visits.log` and `visits.json` in the work
  directory. SORT orders 0 and 1 are ascending and descending. Practice
  false and true are zero and four actors. The first graphics interval
  stops at the first frame boundary. Updates cover the next 119.
* [Direct probes](probes.py) use the pinned [row](../6502-loop-alignment/measure.py)
  and [blit](../6502-codegen-refresh/calls.py) harnesses plus two cases
  from the [allocator tests](../../../tools/vm-runtime-tests/tests/word_load_sharing.rs).
  [Instruction extraction](routines.py) verifies the procedure ranges,
  byte comments and raw XEXs before publishing the selected sequences.
* [Display checks](display.py) reuse the [Bobs](../6502-loop-counters/measure_masked.py)
  and [Plasma](../6502-loop-counters/measure_lms.py) checks in assembly
  mode on each distinct shipped image. The Bobs CPU harness corrects
  py65 1.2.0's absolute DEC timing to six cycles. The monitor runs in
  an isolated temporary home with XL AltirraOS, BASIC off, refresh 1,
  PAL and NTSC. It samples 5,100 Bobs blanks and 1,026 Plasma entries.
  Compare the reported addresses, frame intervals and cycles with the
  [display results](INSPECTION.md#plasma-and-unlimited-bobs).

## Checking listing relocation

Run [the listing checker](listings.py) after the matrix is ready. Allow
an extra locked release build and put MADS on PATH. The checker uses
a second temporary archive of `23dd30d5` and the existing [branch
inventory hook](../6502-branch-destinations/probe.rs). Run this separately
from serial compiler timing.

```sh
(
  cd "$work/tree"
  "$py" "$audit/listings.py" "$work" > "$work/listings.log"
)
```

The hook records final relocation entries after selection. Both line
endings of its Rust input must generate the same instrumented source.
Each observed XEX and listing must match the clean compiler output.
[The independent relocation code](../6502-branch-destinations/link.py)
projects the main segment, operands and entry address without changing
the selected instructions. MADS assembles LF and CRLF copies of each
listing at its original origin, `+$0020` and `+$0200`. The only edit to
the listing is the `ACTIONC_ORIGIN` definition. The smaller shift can
change page crossings and the choices of a fresh compile. Compare with
the relocated bytes of the *same* original layout.

## Reading the inventory

[The inventory](inventory.csv) describes the tree and local work **before**
slice 1. Its 533 rows cover 1,027 tracked files, 12 modified copies and
65 untracked files. These include the plan and the CIRCLE helper, both
recorded as untracked at capture. Local files are observations only.
A clean replay does not need the unpublished studies.

* The 121 tracked benchmark directories contain 853 files. The inventory
  also covers 174 tracked top-level notes, including all MIR6502 documents
  and related 6502, NIR and sample contracts. The remaining rows cover
  local changes. Each of the three nested release reports has its own row.
* A file row names its path directly. A directory row lists relative
  `members` separated by `|`. Keep the report, drivers and data separately
  reviewable. The `git` column distinguishes a tracked version from a
  local edit at the same path. An edit row focuses on added dependencies.
* `revision_refs` records commits cited by the document or its parent
  study. It can include baselines, experiments and follow-ups. Consult
  the original report for their roles. A blank or `unrecorded` does not
  imply the release compiler. `successor` names a replacement for a
  recommendation. The [release report](README.md) reconciles the recommendations.
* `inputs` and `consumers` list reference candidates. Expand `@` to
  `docs/benchmarks/6502-`, `~` to `docs/MIR6502_` and `D/` to `docs/`.
  Other names are repository relative. A trailing `/*` groups large
  source lists. Consult the live scan for individual paths and anchors.

| Proposed action | Rows | Treatment before consolidation |
|---|---:|---|
| Active | 49 | Keep current contracts, workflows and the required helper. |
| Retain | 299 | Protect measurements, regression evidence, drivers and negative results. |
| Supersede | 29 | Reconcile old rankings and point readers to the successor. |
| Archive | 83 | Check remaining references and open work before moving historical material. |
| Review | 73 | Resolve local changes, missing provenance or incomplete plans individually. |

No deletion is authorized by an empty reference list. The inventory
combines a static scan and review of the high-risk dependencies. The
[scanner](references.py) checks tracked working files from the repository
root. Add `--local` for non-ignored untracked material. It records
Markdown links and anchors, path literals, directory hints, possible
Python imports and local file names. It neither executes scripts nor
resolves every generated path. Review ambiguous names, indirect imports,
shell variables and historical revision references before moving files.

## Historical inputs and local changes

The [consolidation record](CONSOLIDATION.md)
gives the outcome for each group. The [decision table](dispositions.csv)
uses the original `path`, `git` and `role` as its key. The scanner skips
both inventory tables to keep historical paths out of live dependencies.

* The older addressing and dispatch priorities have [shared-index](../6502-shared-index/README.md)
  and [constant scaling](../6502-constant-scaling/README.md) results.
  Slice 1 preserved the CIRCLE helper. The [codegen refresh](../6502-codegen-refresh/README.md)
  still supplies practice, graphics and call drivers. The [TN profile](../6502-tn-reprofile/README.md)
  still supplies timing inputs. The scan found 21 consumers of benchmark
  material outside `docs/`, including 19 under `tools/`.
* The [TN reconciliation](README.md#earlier-recommendations) covers the two
  local size surveys, `ConvertRow`, outlining and the parallel-pointer study.
  The local PMG sharing trial cites `c8d6da5c` and both
  maintained PMG demos at `$3000`. Keep its linker probe separate from
  frame sharing and the [PMMove read analysis](../6502-intra-routine-zp-sharing/pmg-buffer-reads.md).
* The edited TN homes inventory pins compiler and samples to `6f7510b1`
  at `$3000`. Its 60 named homes use ten distinct ZP bytes. The release
  measurements use `$2C00`. Changing both the source revision and origin confounds a
  direct comparison.
* The edited KALSCOPE inventory uses a local `K32` constant. Its source
  SHA-256 `8fb3bfb1072fbd13db2c2f36b294cf814246d5f51d74fbf7ba54c946dd523093`
  matches the [earlier placement inputs](../6502-placement-and-callee-analysis/measurements.json).
  The [allocation audit](../6502-zp-allocation-audit/measurements.json)
  records the same cartridge hash on a workspace based on `62cbf55c`.
  The exact compiler overlay for both edited results is unknown. A
  diagnostic with the frozen compiler at `$5000` produced 2,992 / 3,835
  bytes for the committed sample and 2,955 / 3,654 for the local sample
  (cart / standalone). Keep the latter out of the matrix.
* Keep the proposed NIR call preservation note and pending framebuffer
  work separate from implemented contracts. The local shared-index plan
  describes completed work. Preserve its evidence before archiving.
  Leave page-aware ordering, parameter sharing under pressure and linker
  reachability as proposals.
