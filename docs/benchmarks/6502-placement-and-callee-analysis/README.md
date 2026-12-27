# MIR6502 placement and callee analysis qualification

The [implementation plan](../../archive/implementation-plans/mir6502/MIR6502_PLACEMENT_AND_CALLEE_ANALYSIS_IMPLEMENTATION_PLAN.md)
isolates two decisions. The [run record](measurements.json) includes inputs,
effective settings, trials, packaged sizes, hashes, work counters, decline
reasons, VM results and the raw timing samples.

## TN on cartridge at `$2C00`

| Run | Placement | First published callee facts | Core runs | Tail retries | Emissions | XEX bytes | Median seconds |
|---|---|---|---:|---:|---:|---:|---:|
| A | Staged | After home assignment | 5 | 5 | 119 | 9,544 | 19.867 |
| B | Guarded | After home assignment | 4 | 4 | 81 | 9,544 | 15.772 |
| C | Staged | After spill remapping | 5 | 0 | 119 | 9,427 | 17.438 |
| D | Guarded | After spill remapping | 4 | 0 | 81 | 9,427 | 13.861 |

**Placement.** The [guard](../../../src/mir6502/parameter_homes/consolidation.rs)
finds the same two leaf choices in the complete proposal for TN and TNDBG.
On cartridge, A measured 10,023 → 9,935 → 9,544 bytes for TN. B went
directly from 10,023 to 9,544. C measured 9,904 → 9,816 → 9,427 and D went
directly from 9,904 to 9,427. Both runtimes save a core run and 38 emissions
with either publication policy. All 11 A/B pairs and all 11 C/D pairs match
byte for byte. No measured case lost a smaller intermediate image. This is
still possible in general. A verified 9,960-byte batch wins against 10,023
bytes but loses against an already selected 9,935-byte leaf image. The
selector tests exercise both comparisons.

**Publication.** Remapping adds physical writes to `Pull` in TN and TNDBG.
Publishing afterwards includes those writes from the start. C avoids five
retries relative to A and D avoids four relative to B, in both runtimes.
Every materialization still builds its own summaries. The later contract
checks remain active. A synthetic covered trial that loses an accumulator
guarantee at core output retries its own tail once, including when the
whole candidate is subsequently rejected.

The [optimized preset](../../../src/mir6502/passes.rs) enables both
policies. Guarded placement preserves the measured output at lower cost on
covered programs. Delayed publication independently removes redundant
retries and improves the images reviewed here. The conservative preset
disables both. Either control can be reverted independently.

## Other effects

| Input | Runtime | A/B bytes | C/D bytes | Change | Guard under D |
|---|---|---:|---:|---:|---|
| TN | Cartridge | 9,544 | 9,427 | −117 | Covered |
| TN | Standalone | 9,681 | 9,566 | −115 | Covered |
| TNDBG | Cartridge | 12,523 | 12,394 | −129 | Covered |
| TNDBG | Standalone | 12,662 | 12,535 | −127 | Covered |
| SORT | Cartridge | 3,860 | 3,855 | −5 | Different leaf choices |
| SORT | Standalone | 4,727 | 4,722 | −5 | Different leaf choices |
| Fixed Mandelbrot | Cartridge | 1,894 | 1,693 | −201 | No leaf batch |
| Huffman | Cartridge | 3,781 | 3,768 | −13 | No leaf batch |
| Dijkstra | Cartridge | 2,387 | 2,387 | 0 | No current checkpoint |
| KALSCOPE | Cartridge | 3,046 | 3,046 | 0 | No leaf batch |
| Non-graphics suite | Cartridge | 4,029 | 4,029 | 0 | No leaf batch |

- SORT stays staged. It retains both savings in each runtime, avoiding the
  44-byte cartridge growth of the unconditional skip experiment. The
  tentative discovery adds no continuation. All runs use four cores and
  21 emissions.
- Mandelbrot avoids four read-set retries. The newly retained checkpoint
  permits an additional 1,770 → 1,693 byte cross-call trial. This takes
  five cores and 35 emissions compared with four and 18 in A. Huffman
  avoids both read-set retries without increasing its trial count.
- An intermediate delayed build grew Dijkstra by six bytes and failed the
  layout census. The exit accumulator proof for word results was unavailable
  at the old pass position. Scheduling the pass once after checked call-result
  reuse restores the original image, including `Main`. Dijkstra, KALSCOPE
  and the non-graphics suite match A exactly.
- The non-graphics suite retains two retries. Delaying publication removes
  the early read-set conflicts, exposing an accumulator change in
  `COUNTDOWN_WHILE.Run` at `core-output`. Both affected tails retry
  conservatively.

Two additional integration controls affected qualification.

- A numeric pointer into an inline frame exposed a 13-byte lost leaf
  saving in the first guard. A combined relocation failed and restored the
  original 92-byte image. Checking the entering layout first keeps these
  trials staged. Leaf placement succeeds and a later conflict retains the
  entire 79-byte image. All 22 guarded builds were repeated after
  this change with identical images and work counts.
- With optimized NIR, `CheckRoom` saves the high byte returned in A by
  `ReadPosition` before loading the low byte. Avoiding the redundant
  two-byte load shortens this routine from 75 to 73 bytes and the control
  image from 378 to 376. The tests pin both settings. Both source mutation
  routines remain 68 bytes and retain their word snapshots in the VM.

## Timing

Use a prebuilt release driver with tracing disabled. Each measurement starts
at source loading and ends at XEX packaging. Each run compares the resulting
bytes with its recorded image outside the timed interval. Two compiler
processes run concurrently within each pair.
The warm-up pairs are AD and BC. The measured rounds use AB/CD, DC/BA,
CA/DB and BD/AC. Each policy appears once in each position. The numbers
are local wall-clock medians over four runs.
They are advisory and have no CI thresholds.

| Cartridge seconds | A | B | C | D |
|---|---:|---:|---:|---:|
| TN | 19.867 | 15.772 | 17.438 | 13.861 |
| SORT | 3.393 | 3.434 | 2.929 | 2.952 |
| Fixed Mandelbrot | 1.177 | 1.177 | 1.313 | 1.313 |

On TN, placement alone reduces median time by 20.6% and delayed analysis
alone by 12.2%. With delayed analysis already enabled, placement saves
20.5%. With consolidation already enabled, delay saves 12.1%. Together
they save 6.01 seconds, or 30.2% of the original time.

SORT pays for a tentative proposal that the guard discards. Discovery
adds 40 ms with early analysis and 23 ms with delayed analysis. The
combined settings still reduce the median by 13.0%. Fixed Mandelbrot
takes 135 ms longer (+11.5%) because delayed analysis exposes a profitable
additional placement trial. The optimized preset accepts that cost for a
201-byte smaller image. Consolidation has no measurable effect there.

## Validation and provenance

The [original audit](../6502-zp-allocation-audit/README.md) measured a
working tree with local changes. These comparisons retain that source
context, including the then-current KALSCOPE and compiler changes. The
record pins the Rust tree, host sources and embedded modules by SHA-256.
For the Rust tree, sort `Path("src").rglob("*.rs")` by path component,
then hash the concatenated UTF-8 lines `<path> <sha256>\n`. The hashes
include the local changes present at each measurement.

All eight A cartridge images and their complete work counters matched the
original audit. A and C reuse the staged runs where the corresponding
code path was unchanged. For the original A traces the first publication
follows directly from the early policy. The later traces record it explicitly.
The driver checks complete traced and untraced output equality, including
map and relocations, for every configuration. C and D include the rescheduled
word-result pass. The timing runs use the same binary for all four policies.

The VM checks cover both distinct images in each runtime where A and D
differ. Byte-identical policies share that evidence.

- TN and TNDBG compare the measured files with the compiler output used by
  the dispatch, panel, directory and file-copy tests. SORT executes the
  measured files with varying RANDOM values and checks both sort directions.
- Both measured cartridge Mandelbrot images matched all 192 rows of the
  integer oracle. The optimized standalone image also passed all 192 rows.
  KALSCOPE matched the measured cartridge file and passed the framebuffer,
  row-table and joystick checks.
- Direct checks on the measured cartridge images exercised queue insertion
  in Dijkstra, a 12-bit read across two bytes in Huffman and both countdowns
  through entry to the first sieve in the non-graphics suite. Dijkstra and
  Huffman separately passed the full C-state vectors with their VM drivers
  on both runtimes. The suite check covers startup and the affected loops
  only.

Qualification covered the filtered MIR6502 library tests, all 35
`mir6502_*` integration targets, 13 MADS reconstruction and relocation
checks and 583 enabled tests in the VM crate. Both integration failures
above passed on focused reruns. After the entering-layout guard changed,
the selector, cross-call integration and cross-call VM tests passed again.
The focused selector and rollback controls also passed in a separate
checkout without the unrelated working-tree changes.

## Reproduction

From the repository root, build the [comparison driver](../../../tools/compare6502/placement_trials.rs)
once with an isolated target directory. The following shell commands use
the current source tree. Substitute the corresponding reference build when
checking A against its normal compiler output.

```sh
work=$(mktemp -d)
export CARGO_TARGET_DIR="$work/target"
cargo build --release --locked --lib
release="$CARGO_TARGET_DIR/release"
rustc --edition 2024 -O tools/compare6502/placement_trials.rs \
  -L dependency="$release/deps" --extern actionc="$release/libactionc.rlib" \
  --extern serde_json="$(find "$release/deps" -name 'libserde_json-*.rlib' | head -1)" \
  -o "$work/probe"
for policy in A B C D; do
  for input in TN DBG Sort Dijk Huff Kal MB Suite; do
    "$work/probe" "$work" "$policy" "$input" cart
  done
  for input in TN DBG Sort; do
    "$work/probe" "$work" "$policy" "$input" standalone
  done
done
"$work/probe" "$work" D TN cart time
export ACTIONC_PLACEMENT_IMAGES="$work/D"
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test tn_dispatch -- --include-ignored tn_dispatch_and_panel_state_preserve_behavior standalone_tn
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test placement_trials -- --ignored
```
