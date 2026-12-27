# MIR6502 stack checks for shared address calculations

25 December 2026 · [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_OUTLINE_STACK_IMPLEMENTATION_PLAN.md)
· [Original audit](README.md) · [32 production pairs](qualification.csv)

**Keep both rules enabled for optimized `-Os` builds.** TN gets another
66 bytes of copy space on each runtime. Opening two 64-file panels costs
about 3.1% more CPU cycles. Programs that favor speed can still use the
default goal. No source, ABI or CLI changes are required.

## Production results

All four TN images matched the [audit hashes](images.csv) at each
measured step. The other 28 retained their XEX, listing, map, relocation
records and compiler work. The original size build at `e8a61783` and the
first slice at `e5f60739` agree on all 32 cases. The second slice
(`f9397ad5`) admits `Delete` and `Rename`. The third (`a0e1df6f`) adds two
`Sort` arguments, `TagAll` and `View`.

| Image at `$2C00` | Previous bytes | Prior calls | Both rules | Shared sites | Buffer start |
|---|---:|---:|---:|---:|---|
| TN cartridge | 9,352 | 9,330 | 9,286 | 13 → 15 → 19 | `$5B5C` → `$5B1A` |
| TN standalone | 9,366 | 9,344 | 9,300 | 13 → 15 → 19 | `$5B6A` → `$5B28` |
| TNDBG cartridge | 12,285 | 12,263 | 12,219 | 16 → 18 → 22 | `$66D1` → `$668F` |
| TNDBG standalone | 12,299 | 12,277 | 12,233 | 16 → 18 → 22 | `$66DF` → `$669D` |

Each extra site replaces two absolute loads with one helper reference.
Each image therefore loses six relocations. All four still take three
materializations, 24 emissions, 144 inner probes, one outlining trial
and one rotation trial. The trial counts are included in those totals.
Compiler work counters agreed across every pair. The omitted goal,
`-O2`, `-O3` and `-Os` with outlining disabled also retained all 32
listings, XEX files and maps apiece.

### Which sites qualified

The cartridge trace for TN has 27 candidates. Two have unsupported
recipes. Two in `Handle` fail the owner check. `IsTagged` and `RowMarker`
lack a qualifying call because each ends in `JMP Value`. There are
21 eligible sites across all recipes. The chosen group of 19 saves
194 bytes relative to outlining off. The remaining two belong to a
different pointer. TNDBG selects 22 of 32 eligible sites. Its estimated
227-byte saving becomes 230 after branch relaxation. Both groups have
four later-call witnesses and zero invalid linked calls. Both rotation
trials preserved the original calls and the shared helper.

The [linked path checks](paths.py) compared the previous and current
size builds in 24,640 executions. The four observable commands went
through the real dispatch table. The focused checks stub the UI and
stop at the argument boundary for `Convert` and `Fnamecmp`. They cover
all byte indices for selected rows and tail transfers, and zero, one
and 64 rows for tagging. With caller SP `$03`, the setups and original
call reuse `$0101/$0100` sequentially. The two tail paths preserve
`$01FE/$01FF` even with caller SP `$01`.

On all four images the full isolated sort made 402 comparisons. Helper
executions rose from 264 to 1,068. At 12 cycles each, the additional
804 calls explain the increase from 206,066 to 215,714 cycles exactly.
The complete VM workloads exercise directory order, panel state, tags
and copied data. Directory cycles include the branch page-cross
correction. Swaps and copies use raw VM counts. The following cycle counts compare the previous
[measurements](timings.csv) with the production builds.

| Image | Two 64-file panels | Swap | 256-byte arena | 512-byte arena |
|---|---:|---:|---:|---:|
| TN cartridge | 671,544 → 692,364 | 1,020 | 38,619 → 38,708 | 255,297 → 257,002 |
| TN standalone | 671,566 → 692,407 | 874 | 37,821 → 37,910 | 252,789 → 254,494 |
| TNDBG cartridge | 671,534 → 692,348 | 1,026 | 41,779 → 41,863 | 268,655 → 270,411 |
| TNDBG standalone | 671,580 → 692,348 | 880 | 40,981 → 41,065 | 266,147 → 267,887 |

## Reproduce the comparisons

Use a clean checkout, Python 3 with py65, MADS and Rust. The recorded
build used rustc 1.99.0 on aarch64-apple-darwin, locked release builds
and a separate target directory per archive. The two off builds change
only the optimized default in disposable copies. The production checks
do not apply the historical audit patch.

```sh
set -eu
mkdir -p build
work=$(mktemp -d "$PWD/build/outline-check.XXXXXXXX")
audit="$PWD/docs/benchmarks/6502-outline-stack"
measure="$PWD/docs/benchmarks/6502-optimization-goals/measure.py"
export CARGO_INCREMENTAL=0
build_pair() (
    name=$1
    mkdir "$work/$name-src"
    git archive "$2" | tar -xf - -C "$work/$name-src"
    cd "$work/$name-src"
    case "$name" in
        off*) python3 - <<'PY'
from pathlib import Path
p = Path('src/mir6502/passes.rs')
s = p.read_text()
key = 'enable_address_outlining: true,'
assert s.count(key) == 1
p.write_text(s.replace(key, 'enable_address_outlining: false,'))
PY
        ;;
    esac
    export CARGO_TARGET_DIR="$work/$name-target"
    cargo build --locked --release --bin actionc --bin actionc-emit
    compiler="$CARGO_TARGET_DIR/release/actionc"
    python3 "$measure" "$compiler" "$work/$name-size" -Os
    case "$name" in
        base|three)
            python3 "$measure" "$compiler" "$work/$name-omitted"
            python3 "$measure" "$compiler" "$work/$name-balanced" -O2
            python3 "$measure" "$compiler" "$work/$name-speed" -O3
        ;;
    esac
)
build_pair base e8a61783
build_pair one e5f60739
build_pair two f9397ad5
build_pair three a0e1df6f
build_pair offbase e8a61783
build_pair offfinal a0e1df6f
(cd "$work/three-src" && python3 "$audit/qualify.py" "$work" "$work/three-target/release/actionc")
python3 "$audit/paths.py" --production "$work/base-size" "$work/three-size"
```

[Qualification](qualify.py) verifies the artifacts and writes
`$work/qualification.csv`. MADS must reproduce each TN and TNDBG image
from LF and CRLF listings at `$2C00` and at `$2E00` against a fresh
compile. For the full event counts, run the following from the clean
checkout, substituting `TNDBG.ACT` and a fresh trace path for the debug
build.

```sh
"$work/three-target/release/actionc-emit" --profile modern --backend mir6502 \
    --runtime cart -Os --origin 0x2C00 --emit-map --trace-mir6502 "$work/trace-tn" \
    --trace-routine SetWin --trace-max-bytes 64000000 samples/tn/modern/TN.ACT
```

## Backend checks

The release runs passed 1,964 MIR6502 and 833 code generation library
tests, 225 standard integration tests and 662 standard VM tests. All 19
opt-in MADS tests and the TN workload matrix passed separately. Other
ignored tests were outside this qualification.

Run these from the checkout containing the final tests. The
[VM regression](../../../tools/vm-runtime-tests/tests/address_outlining.rs)
also compares outlining on and off at both origins on both runtimes.
It checks both word lanes over all 256 indices, the A/X/Y and `$A3`
argument bytes, returned registers and flags, pointer scratch, memory
guards, stack depth and callable table relocation. The
[trace regression](../../../tests/mir6502_phase_trace.rs) checks the
same selected image with tracing off, filtered or truncated.

```sh
cargo test --release --locked --lib mir6502::
cargo test --release --locked --lib codegen::
cargo test --release --locked --lib -- --ignored outlined_mads private_compaction_listings_reconstruct pruned_tail_mads_reconstruction checked_range_mads_relocation
cargo test --release --locked --test 'mir6502*' --test 'mads*'
cargo test --release --locked --test 'mir6502*' -- --ignored mads late_producer_listings_relocate
cargo test --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml
ACTIONC_TN_HOME_CYCLES=1 cargo test --release --locked \
    --manifest-path tools/vm-runtime-tests/Cargo.toml --test tn_dispatch \
    optimization_goal_directory -- --ignored --nocapture
```
