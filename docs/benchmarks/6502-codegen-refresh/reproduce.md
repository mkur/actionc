# Reproducing the [MIR6502 audit](README.md)

Use a fresh POSIX directory, Python 3.10 or later with py65 (tested
with 1.2.0), MADS (2.1.8), Git and Rust (1.99.0). Run the blocks below
in one shell from the checkout containing this report. Python assertions
must be enabled. The scripts use the specific listing format, procedure
names and scratch assignments at `b6a2cf4b`. Treat a failed match as a
reason to inspect the new code.

## Compiler experiments

The [image runner](images.py) takes paths and origins from the
[byte product corpus](../6502-byte-products/images.csv), adds practice
cartridge and invokes both release backends. Mr. Robot uses the practice
module path. The baseline uses the committed inputs. The
[experiments](probes.py) change separate copies of the Rust sources.
Use fresh output directories to avoid mixing builds.

```sh
set -eu
bench="$PWD/docs/benchmarks/6502-codegen-refresh"
out="$(mktemp -d)"
mkdir "$out/clean"
git archive b6a2cf4b | tar -xf - -C "$out/clean"
cd "$out/clean"
unset CARGO_TARGET_DIR
export CARGO_INCREMENTAL=0
python3 -B "$bench/probes.py" "$out"
build_images() (
    cd "$out/$1"
    cargo build --locked --release --bin actionc
    python3 -B "$bench/images.py" "$out/$2"
)
build_images clean head
cmp "$out/head/images.csv" "$bench/images.csv"
build_images probe product-trial
build_images helper-probe helper-trial
mkdir "$out/repro"
python3 -B "$bench/probes.py" "$out/repro"
cp "$out/repro/probe/src/mir6502/materialize/runtime/products.rs" \
   "$out/repro/helper-probe/src/mir6502/materialize/runtime/products.rs"
build_images repro/helper-probe combined
```

[Changes](changes.csv) contains just the MIR6502 images whose SHA-256
changed versus clean HEAD. `operand` means product-trial. All other
clean XEX hashes are in [images.csv](images.csv). The optimized controls
stayed byte-identical across compiler experiments. In each image table,
`proc_bytes` sums half-open non-runtime procedure ranges. The counts
exclude `ACTION.RUNTIME.*`. They count instructions mentioning inline
spill names, adjacent accumulator loads without a label, named standalone
SArgs call sites, the exact two-spill GUESSING sequence and paired
one/zero stores to the same location. These are inspection aids. None
establishes that removing an access is safe.

The [workspace image table](workspace.csv) records a separate snapshot
with pending local edits. Its [Rust source fingerprint](../6502-post-layout/measure.py)
is `40edcb907b484d83bf594c17cf2fd52479c9ce92b55a6c32dc98ac5b4399e085`.
A checkout of the commit alone reproduces the clean results. The
workspace comparison uses the [same XEX and listing hashes](../6502-layout-transfer/qualification.csv)
as the preceding timing study.

## CPU measurements

```sh
vm=tools/vm-runtime-tests
cargo test --locked --release --manifest-path "$vm/Cargo.toml" \
    --test mr_robot practice_frame_cost -- --nocapture
export ACTIONC_TN_HOME_CYCLES=1
cargo test --locked --release --manifest-path "$vm/Cargo.toml" \
    --test tn_dispatch default_home_panel_and_copy_cycles -- --ignored --nocapture
deps="$PWD/$vm/target/release/deps"
set -- "$deps"/libactionc_vm-*.rlib
test "$#" -eq 1
rustc --edition 2024 -O -L "dependency=$deps" --extern "actionc_vm=$1" \
    "$bench/kernels.rs" -o "$out/kernels"
h="$out/head"
helper="$out/helper-trial"
"$out/kernels" "$h/optimized" "$h/mir6502"
ONLY=MONTECARLO "$out/kernels" "$out/product-trial/mir6502" "$out/combined/mir6502"
python3 -B "$bench/check_helper.py" "$h/mir6502" "$helper/mir6502"
python3 -B "$bench/graphics.py" "$h/mir6502" "$helper/mir6502"
python3 -B "$bench/trials.py" "$h"
python3 -B "$bench/trials.py" "$helper" --practice-only
ONLY=GUESSING "$out/kernels" "$h/store"
ONLY=BSORT "$out/kernels" "$h/reuse"
ONLY=SIEVE1028,SIEVE1899 "$out/kernels" "$h/bound"
python3 -B "$bench/calls.py" "$h" > "$out/calls.csv"
cmp "$out/calls.csv" "$bench/calls.csv"
python3 -B "$bench/practice.py" "$out" head/mir6502 head/take head/support \
    head/both head/fused helper-trial/mir6502 helper-trial/fused
```

* [Kernels](kernels.rs) use a fresh actionc-vm, JSR at $0600 and count
  entry through RTS. They check the stack, two buffer guards, seven final
  counters per countdown, both sieve counts, 255 sorted bytes and 1,000
  matches. For MONTECARLO redirect the POKEY loads to $0700. Advance
  `s = 1664525*s + 1013904223` modulo 2³² from zero before each read
  and supply its top byte. Check 10,000 pairs against the squared radius
  and verify the estimate 31,172. The actual volatile loads remain in
  the images. The VM substitutes the input addresses at execution time.
* [Listing trials](trials.py) first require a byte-identical MADS
  round trip of each control. They reassemble individual edits, move
  deferred storage by the change in image length and update procedure
  bounds from MADS symbols. Instruction comments retain the original
  addresses. `bound` changes both sieves in one image. `fused` is the
  row calculation followed by direct addition. The workspace helper-only
  control replaces just the generated MultB listing with the helper
  trial's body. This substitution matched the clean compiler trial
  byte for byte on the clean practice baseline.
* [Call checks](calls.py) run from procedure entry through RTS with
  py65. Source/destination are $7000/$9000 and $70FF/$90FE. Check the
  whole RAM window against a sequential reference including padding,
  source and guards. Repeat with destination at offsets −1, 0 and +1
  from $70FF. Range receives a two-letter string, maximum 5 and cursor 1.
  A stub returns the first or second letter. Check A, cursor and stack.
  The [graphics checks](graphics.py) verify every screen byte and guards
  for two text rows, a digit and the lives indicator in both runtimes.
* The [practice driver](practice.py) adapts a disposable copy of the
  [64-tick VM test](../../../tools/vm-runtime-tests/tests/mr_robot.rs#L377)
  to load each XEX and listing. Keep all existing state, pixel, stack,
  cycle-sum and peak assertions. The [trace totals](practice.csv) run
  from PlayTick through Paint to the next Sample, excluding input
  and frame waits. The CPU measurements omit display DMA. No full PAL
  replay or production backend qualification was done for the probes.
* TN uses the [panel and copy test](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L834)
  at $3000, separately from image sizing and Range at $2C00. File and UI
  services use test hooks. The two transfers cover 700/64/0 bytes with a
  256-byte arena and twenty 17-byte files with a 512-byte arena. To
  repeat the helper comparison with the same tests and VM, use the
  release library from the isolated helper directory.

```sh
prod="$out/helper-probe/target/release/deps"
CARGO_MANIFEST_DIR="$PWD/$vm" rustc --edition 2024 -O --test \
    -L "dependency=$prod" -L "dependency=$deps" \
    --extern actionc="$(echo "$prod"/libactionc-*.rlib)" \
    --extern actionc_vm="$(echo "$deps"/libactionc_vm-*.rlib)" \
    "$vm/tests/tn_dispatch.rs" -o "$out/helper-tn"
"$out/helper-tn" default_home_panel_and_copy_cycles --ignored --nocapture
```

The two [PMG](../../../samples/toolkit/modern/PMG.ACT) size controls
use temporary copies of each demo and its library. Keep the library
prefix before `BYTE FUNC PMHit(` for DM1, before `PROC PMCreate(` for
DM2, and close with `MODULE`. Build at $3000 on both runtimes. For the
practice predicate control use direct returns for each accepted range
in Known and for Ladder's first equality. Test each byte in py65
against the source conditions and repeat the practice VM run.

LF and CRLF copies of the listings were checked through the census,
MADS edits, kernel VM, blitters, Range and bitmap probes. Both versions
of the practice test source also ran through the external-image driver.
All trial binaries and matched cycle reports agreed.
