# Standalone zero-page allocation

30 December 2026 · Compiler `43a95329` · Apple M4 Pro, macOS 15.8.5, rustc 1.99.0

## Results

Pool was 24.6% faster than B on TN and 59.1% faster on the game.
Against Estimated, which uses the same procedure optimizations, it
reduced elapsed time by 13.9% and 16.6%. This second comparison isolates
the change in placement and late work more closely.

| Median seconds | B | Estimated | Pool | Paired saving vs Estimated | Noise |
|---|---:|---:|---:|---:|---:|
| TN | 1.905 | 1.668 | 1.435 | 233 ms | 5 ms |
| Full game | 6.564 | 3.222 | 2.687 | 535 ms | 12 ms |

The forward and reverse savings against Estimated were 234 and 231 ms
on TN, 533 and 537 ms on the game. Both exceeded the largest difference
between repeated controls on the corresponding input (22 and 59 ms).

| Program | Policy | Allocations | Program / declaration scans | Late / cleanup / final | Regional links | XEX bytes |
|---|---|---:|---:|---:|---:|---:|
| TN | B | 21,848,366 | 2 / 3 | 2 / 2 / 4 | 0 | 9,182 |
| TN | Estimated | 18,587,391 | 1 / 5 | 2 / 2 / 2 | 18 | 9,193 |
| TN | Pool | 16,557,094 | 4 / 0 | 1 / 1 / 1 | 11 | 9,193 |
| Full game | B | 73,710,608 | 3 / 10 | 4 / 4 / 6 | 0 | 25,170 |
| Full game | Estimated | 34,706,649 | 1 / 7 | 2 / 2 / 2 | 15 | 25,200 |
| Full game | Pool | 30,333,620 | 6 / 0 | 1 / 1 / 1 | 9 | 25,200 |

Each Pool request made one decision, completed one late continuation,
verified one final image and took no fallback. Each retained input gets
its own scan. Other procedure trials account for the additional scans.
The selected core still binds procedures once before late optimization.
Neither application needed a new cross-call spill. The loop regression
exercises that path separately.

**Generated program cost.** All six VM checks passed. Compared with B,
TN grew by 11 bytes and used 700 more cycles for directory initialization,
the same 874 cycles per swap, two more for the short copy and 26 fewer
for the long copy. The game grew by 30 bytes and used 17 more play and
14 more draw cycles. Both Pool images matched Estimated in size and
measured cycles. The hashes differ because the private addresses changed.

**Scope.** The broad experimental switch also changed a custom configuration
that disables inlining and suppressed loop rotation for a program with
no parameter, local or call. These failed two standalone integration
checks. The final default uses the standard standalone modern `-O2`
preset with parameters, locals or calls. Other configurations retain the
established selector. Both failed checks then passed without changing
their expectations. The default release build reproduced both measured
Pool XEX files, listings, diagnostics and recorded work counts.

## Method

The [driver](study.py) builds three release compilers from the same
source with the private `ACTIONC_MIR6502_SELECTION` setting. `plan` is B,
the default at the measured revision. `estimated` runs the existing joint
selector after ordinary completion. `pool` chooses private storage at the
selected core. Each uses modern MIR6502, standalone, balanced `-O2`.

| Application | Input | Origin |
|---|---|---|
| TN | [Modern TN](../../../samples/tn/modern/TN.ACT) | `$2C00` |
| Full Mr. Robot | [Game](../../../samples/mr-robot/main.act) with original packed levels and graphics | `$3000` |

For each input, one warm-up per compiler captures the image and diagnostics.
Six paired rounds follow in two serial batches. The first runs B, Estimated,
Pool and a second Estimated request in that order. The second reverses
the order. Each [sample](samples.csv) measures a fresh CLI process, including
frontend, optimizer, placement, recovery, packaging and writing the XEX.
The driver checks every image and diagnostics against the warm-up for that
policy outside the timer. No allocator hooks, compiler tracing or VM tests
run in the timed processes.

The [timing table](timing.csv) reports microseconds. A saving is the
median of the paired differences. Noise is the median absolute difference
between the two Estimated runs in each round. The reverse column gives
the order, with 0 for forward and 1 for reverse.

[Allocation requests](work.csv) include reallocations. The
[counting allocator](../6502-compiler-performance/alloc.rs) links to the
same release library as the corresponding CLI. A separate trace invocation
checks that the traced XEX is identical and records work for the whole
request, including unsuccessful attempts. Program scans collect the full
reservation inventory. Declaration scans count separate scratch inventories
during expansion. Independent checks of expanded instructions and the
chosen physical map are still required.

For every image, the driver links the VM tests with that policy's compiler.
The [loader](../../../tools/vm-runtime-tests/tests/support/selection.rs)
recompiles the source and checks all XEX bytes before execution.
The [VM results](vm.csv) cover TN directory initialization with 64 files,
panel swaps, copies and menus, plus one full game frame. All cycle counts
are guest 6502 cycles. These checks cover the exercised paths only.

## Discovery

The independent comparison builds a fresh prefix with the pool before
running ordinary Estimated. Against the ordinary winner, eight TN and
twelve game routines changed private addresses. In every changed routine
the same objects and byte lanes were resident. The pool protects existing
scratch during placement, including scratch inherited from callees.
For example, TN's `Draw` argument moved from `$E2` to `$E4`. The two
bytes of the local in `Init` occupied `$E3–$E4` instead of `$E2–$E3`.

TN had five numeric buffer ranges across retained and expanded views.
The previous relocation check needed the earlier inline inventory.
An initial private assignment resolves those accesses in the selected
image. Existing observable storage still uses the relocation checks.
The game needs the final address of global `SymbolId(16)` in routine
`r2` to check indexing through 255 and 16-bit wrap. An unresolved
address rejects the allocation. A removed load or store can still matter
because the retained and expanded views are both checked.

## Reproduction

Use a checkout at the measured compiler revision with this study directory
and the generated original game modules under `build/mr-robot`. Run from
the repository root. The driver writes to `build/zp/bench` and leaves
the published CSVs untouched.

```sh
cargo test --locked --lib standalone_initial_zp_applications -- --ignored --nocapture
python3 docs/benchmarks/6502-zero-page-allocation/study.py build timed audit vm
```

To verify adoption, keep these captures and use the checkout with the
new default. Leave `ACTIONC_MIR6502_SELECTION` unset.

```sh
cargo build --locked --release --lib --bin actionc --bin actionc-emit
python3 docs/benchmarks/6502-zero-page-allocation/study.py verify
```
