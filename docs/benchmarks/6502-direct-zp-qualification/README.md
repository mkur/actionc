# MIR6502 direct zero-page pointer access qualification

25 December 2026 · [Design](../../MIR6502_DIRECT_ZP_POINTER_HOMES_DESIGN.md)
· [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_DIRECT_ZP_POINTER_HOMES_IMPLEMENTATION_PLAN.md)
· [Image comparisons](images.csv) · [Compiler work](work.csv)

**Keep direct access enabled for all optimized goals.** TN gains 83 bytes
of copy space on each runtime. The production compiler removes all 56
setups identified in the [audit](../6502-direct-zp-homes/README.md)
while keeping the 26 copies that still lack a proof.

## Linked output

The control is `cd46f259`. The final MIR6502 source tree is `4b9664ca`
in the commit that introduces this report. All sizes include Atari load
headers and the run vector. The savings column applies independently
to the default, `-O2`, `-O3` and `-Os` builds against their own controls.

| Program | Control `-Os` cart / standalone | Final `-Os` cart / standalone | Bytes saved cart / standalone |
|---|---:|---:|---:|
| TN | 9,218 / 9,232 | 9,135 / 9,149 | 83 / 83 |
| TNDBG | 12,064 / 12,078 | 11,981 / 11,995 | 83 / 83 |
| Boing | 6,223 / 6,876 | 6,207 / 6,860 | 16 / 16 |
| KALSCOPE | 3,016 / 3,859 | 2,992 / 3,835 | 24 / 24 |
| Mr. Robot practice | 11,708 / 11,974 | 11,692 / 11,958 | 16 / 16 |
| ALLOCATE | 827 / 1,313 | 811 / 1,313 | 16 / 0 |

For each goal, 11 images shrank. The remaining 21 XEX files, listings and
maps are byte-identical. Default and `-O2` agree throughout. Every `-Os`
hash, buffer address and physical copy site matches the audit's corresponding
control or final experiment. The [site list](../6502-direct-zp-homes/sites.csv)
counts complete, contiguous zero-page copies, including arithmetic operands.

* Each TN and TNDBG image drops four setups in `Range`, two in `InputLine`,
  one each in `Print` and `PrintFname` and two in `Convert`. In `Range`,
  the shorter body lets the retry use a relative branch in place of a
  branch around a jump. This removes one relocation per image. Across
  the matrix, 56 eight-byte setups and four three-byte jumps save 460
  bytes per goal. Repeated library copies contribute once per image.
* The original outlined helpers retain the same ordered calls. TN still
  uses four helpers at 33 sites per size build, TNDBG five at 46 sites.
  There are no new helpers, runtime guards or reserved zero-page bytes.
* Boing retains both zero stores and KALSCOPE all three masked stores.
  Mr. Robot redirects the destination in `Compose` and both reads in
  `Label`. Cartridge `Alloc` redirects two word reads, preserving low-byte
  staging and carry.
* The remaining copies comprise four temporary pairs in `Pull`, four
  address computations in Plasma and QR and 18 ALLOCATE sites. These
  include other pointer pairs, multi-path uses and arithmetic data.
  Standalone `Alloc` also keeps the two word setups because the resident
  `PrintF` machine operand can observe `$A3–$AF`, including `$AC/$AD`.

## VM measurements

The production images match all 52 entries in the final column of the
[cycle and stack measurements](../6502-direct-zp-homes/timings.csv).
The two directory panels have 64 files each. The 256 and 512 columns
are copy arena capacities in bytes. Each cell shows control → final,
at load origin `$2C00`.

| Image | Buffer start | Copy 256 cycles | Copy 512 cycles | Open panels, cycles | Branch page penalties |
|---|---|---:|---:|---:|---:|
| TN cart | `$5AD6` → `$5A83` | 39,977 → 39,305 | 262,895 → 257,883 | 721,760 → 721,718 | 116 → 6 |
| TN standalone | `$5AE4` → `$5A91` | 39,179 → 38,507 | 260,364 → 255,403 | 721,800 → 722,632 | 116 → 900 |
| TNDBG cart | `$65F4` → `$65A1` | 43,137 → 42,465 | 276,258 → 271,285 | 721,830 → 721,944 | 132 → 258 |
| TNDBG standalone | `$6602` → `$65AF` | 42,339 → 41,667 | 273,766 → 268,765 | 721,902 → 721,940 | 116 → 258 |

Panel setup never enters the five edited routines. Layout alone can
increase its cost. On standalone TN it adds 832 cycles, including 784
extra branch page crossings. Peak stack remains ten bytes and swapping
panels costs the same. These are CPU measurements with I/O stubs.

The [TN tests](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs)
exercise both bounds and retries with keys at `$70FF` and input at
`$75FF`. They check the order of length and character reads and
`Putchar` calls at lengths 0, 1, 2, 3, 16, 254 and 255. Both loops in
`Convert` must read a nonzero byte twice and a terminating zero once.
The test also checks the converted filename and the original row.
The [pointer tests](../../../tools/vm-runtime-tests/tests/pointer_retention.rs)
check Boing page crossings, allocation results, guards, Mr. Robot's
eight-byte composition, guarded label reads and ordered HUD writes.
The cartridge VM reports attempted writes to ROM. Standalone also
checks the four written bytes in RAM. The [KALSCOPE test](../../../tools/vm-runtime-tests/tests/kalscope.rs)
checks the framebuffer through the first erase.

## Compile cost

TN and TNDBG stay at three materializations, 24 emissions and 144 inner
probes in each size build. No case adds a materialization or a pipeline
attempt. Two existing placement trials now find an extra nonempty
pointer-retention candidate.

| Size build | Emissions | Inner probes | Extra candidate |
|---|---:|---:|---|
| ALLOCATE cart | 9 → 10 | 44 → 44 | `Alloc` inside the cross-call home trial |
| Mr. Robot, each runtime | 43 → 44 | 344 → 352 | `Label` inside the parameter home trial |

The full ALLOCATE trace and the traces filtered to `Label` show the
same top-level trials. Both Mr. Robot builds also add `Label` to two
existing selections containing `Compose`. Each candidate gets a single
linked comparison for the batch. The [work counters](work.csv) include
shared rewrite driver builds, which omit private analysis snapshots.

Profiling slice 5 exposed an avoidable cost. Checking two fixed scratch
bytes built storage certificates for every eligible routine. The final
check uses the [same ABI lane set](../../../src/mir6502/parameter_homes/observations.rs)
and rejects all overlapping source storage. Only clients that can accept
overlap request the full certificates. All four goals retain the same
images, listings, maps and trace work as slice 5.

[Four alternating pairs](compile-time.csv) of serial `-Os` compiles used
the release CLI without tracing or listing output. Each timed image was
checked against its matrix build. The table gives medians in milliseconds.
The VM suite was active on the same host, so small wall time differences
should be treated as noise. CPU time rose by about 2% in TN and 4–5% in
Mr. Robot. Cartridge ALLOCATE added about 11 ms.

| Case | Wall control → final | CPU control → final |
|---|---:|---:|
| TN cart | 3,263 → 3,323.5 | 3,248.5 → 3,319.5 |
| TN standalone | 3,307 → 3,297 | 3,223.5 → 3,283.5 |
| ALLOCATE cart | 102 → 112.5 | 100.5 → 111 |
| Mr. Robot cart | 8,980.5 → 9,381 | 8,961.5 → 9,340.5 |
| Mr. Robot standalone | 9,220 → 9,624.5 | 9,155.5 → 9,609.5 |

## Release checks

All [MIR6502 release checks](../6502-outline-stack/QUALIFICATION.md#backend-checks)
passed. The run covered 1,978 MIR6502 unit tests, 833 code generation
tests, 226 integration tests and 668 VM tests. All 19 opt-in MADS
tests and the TN directory and copy matrix also passed. Run the VM
suite and the instrumented timing replay in separate Cargo target
directories so their test binaries cannot be reused across checkouts.

For 11 changed listings, [MADS reassembly](relocate.py) checked both
LF and CRLF at the original and a second origin, 44 comparisons in all.
The second origin is `$0200` higher, including `$2C00` and `$2E00` for TN.
Independent compiles matched every assembled XEX. Output identities in
the trace manifests agree with untraced artifacts. Maps, output identities and
work agree between detailed and bounded traces. The detailed traces
retain the selected snapshot, including the two `$A1` reads in `Label`
and four additional `$E0` reads in `Alloc`.

The [disabled configurations](controls.sh) use isolated compiler copies.
With loop retention off, call retention only or promotion only, all 32
cases match their controls. With peepholes off, six artifacts and all
26 pre-emission failures match, including diagnostics with tracing on
and off. No experiment switches are part of the production compiler.

## Reproduction

Use a clean checkout with Python 3.10 or later, Rust, MADS and the
repository ROMs. Measurements used an Apple M1 Pro, Rust 1.99.0 and
MADS 2.1.8. The [matrix driver](../6502-optimization-goals/measure.py)
uses the [source inventory](../6502-constant-scaling/images.csv) plus
TNDBG on both runtimes. The following commands keep control builds and
their diagnostics outside the production checkout.

```sh
set -eu
mkdir -p build
W=$(mktemp -d "$PWD/build/qualify-zp.XXXXXXXX")
export W CARGO_INCREMENTAL=0
q=docs/benchmarks/6502-direct-zp-qualification
rev=$(git log -1 --format=%H --diff-filter=A HEAD -- "$q/README.md")
mkdir "$W/tree" "$W/control"
git archive "$rev" | tar -xf - -C "$W/tree"
git archive cd46f259 | tar -xf - -C "$W/control"
for side in base final
do
    src="$W/tree"
    ref="$rev"
    if [ "$side" = base ]; then src="$W/control"; ref=cd46f259; fi
    mkdir "$W/$side"
    export CARGO_TARGET_DIR="$W/$side-target"
    (cd "$src" && cargo build --release --locked --bin actionc --bin actionc-emit)
    cp "$CARGO_TARGET_DIR/release/actionc" "$CARGO_TARGET_DIR/release/actionc-emit" "$W/$side/"
    for goal in default O2 O3 Os
    do
        set --
        if [ "$goal" != default ]; then set -- "-$goal"; fi
        (cd "$W/tree" && python3 docs/benchmarks/6502-optimization-goals/measure.py \
            "$W/$side/actionc" "$W/$side-$goal" "$@")
    done
    sh "$q/controls.sh" "$side" "$ref"
done
(
    cd "$W/tree"
    sh "$q/traces.sh"
    python3 "$q/qualify.py" "$W"
    cmp "$q/images.csv" "$W/images.csv"
    cmp "$q/work.csv" "$W/work.csv"
    python3 "$q/relocate.py" "$W"
    python3 "$q/compile_time.py" "$W"
)
```

[Verification](qualify.py) reuses the historical listing parser. It
compares the trace identity against the untraced binary and checks default
against `-O2`. [Detailed traces](traces.sh) retain the final selection
event and snapshot for each extra emission. [Timing](compile_time.py)
requires a Unix host and writes fresh measurements to `$W/compile-time.csv`.

For the [cycle replay](../6502-direct-zp-homes/vm.patch), use a separate
archive of `07761085`, where the original test patch applies. Set a
dedicated Cargo target directory for this archive. The patched tests
assert that the VM receives the production bytes, including after the
analysis cost change. No compiler patch is applied.

```sh
mkdir "$W/replay"
git archive 07761085 | tar -xf - -C "$W/replay"
(
    cd "$W/replay"
    patch -p1 < docs/benchmarks/6502-direct-zp-homes/vm.patch
    export CARGO_TARGET_DIR="$W/replay-target" ZP_IMAGES="$W/final-Os"
    ACTIONC_TN_HOME_CYCLES=1 cargo test --release --locked \
        --manifest-path tools/vm-runtime-tests/Cargo.toml --test tn_dispatch \
        --test kalscope direct_zp_ -- --nocapture --test-threads=1
) > "$W/check-edge.log" 2>&1
```

Use this log for `edge` with the [audit timing extractor](../6502-direct-zp-homes/timings.py)
and the two earlier logs from the [audit reproduction](../6502-direct-zp-homes/README.md#reproduction).
Only the `edge` column was replayed here. The other columns describe the
historical control and single-block trial.
