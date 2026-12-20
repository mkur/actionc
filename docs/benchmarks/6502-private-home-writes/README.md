# MIR6502 private homes across indexed writes

**A runtime subscript no longer forces an otherwise private caller word
out of zero page when the writer has a proven ordinary array base.** The
focused programs save eight bytes each. All eight application images are
byte-identical. SORT still needs evidence about the mutable pointer cells.

The [measurements](measurements.md) give whole XEX sizes, placement trials,
sort cycles, per-object addresses and blocking calls. We compared clean
exports of `9cf3cc3e` and `ab7ab9b9` on 2026-12-20 with Rust 1.99.0 on
Apple silicon. Both used the same sources, entry-reachable link, optimized
policy D and ActionCart and standalone runtimes. This is a new run of the
[admission audit](../6502-zp-admission/README.md) with DM2 added separately.

## Where the change helps

The [VM controls](../../../tools/vm-runtime-tests/tests/home_admission/indexed.rs)
use origin `$3000`, optimized settings, no leaf inlining and no argument
handoff. Both runtimes produced the following results with cross-call homes
enabled. Sizes include the load and run headers.

| Store in the test program | Earlier `Runner.keep` | New `Runner.keep` | Earlier XEX | New XEX |
| --- | --- | --- | ---: | ---: |
| In `Runner` itself | `$A0` | `$A0` | 107 | 107 |
| In `Write` | `$3000` | `$A2` | 102 | 94 |
| Through `Relay` | `$3000` | `$A2` | 102 | 94 |
| Through a mutable pointer and `Relay`, with a second numeric caller | `$3004` | `$A2` | 187 | 179 |

The VM supplies index 301, checks the byte and its neighbors and observes
`$1234` and `$1235` after the call. The caller that assigns `$7000` to the
same pointer stays inline. Swapping the order of the two indices in the
byte swap also changes the decision. A bounded first store protects the
reload. With an unbounded first store the compiler cannot assume the cell
still holds the same pointer. Both orders execute correctly.

The [manual binding check](../../../src/mir6502/parameter_homes/cross_call/tests.rs)
also rejects the unproven reload. The existing
[retargeting test](../../../tools/vm-runtime-tests/tests/home_admission.rs#L713)
executes a first write that changes the second destination to `$0721`.
A later store to `$A3` excludes both word placements overlapping that byte.
An exposed sibling stays inline, as does a caller word live across an
unreviewed assembly descendant. The stronger proof for retaining a prepared
address across `Plot` remains independent of private residence.

## Why SORT still keeps six words inline

All five [Partition calls](../../../samples/toolkit/modern/SORT.ACT#L238)
reach [Swap](../../../samples/toolkit/modern/SORT.ACT#L196). The call trace now
reports `unresolved indexed pointer base`. The table identifies each site
by block. The call is operation 2 in retained MIR and operation 5 after
expansion. The final column is where the backward search stops for each
of `BArray`, `CArray` and `IArray`, in both demos and both runtimes.

| Block | Arguments | Live words blocked | First missing fact |
| ---: | --- | --- | --- |
| 1 | low, mid | low, high, mid | Preservation across `Compare` in block 0 |
| 3 | low, high | low, high, mid | Preservation across `Compare` in block 2 |
| 5 | mid, high | low, high | Preservation across `Compare` in block 4 |
| 16 | i, j | high, i, j, pivot | Reaching values at the join in block 15 |
| 18 | i, high | i | Reaching values at the loop header in block 7 |

The normal write query stops on the first failure. To check the remaining
branches, a separate diagnostic build walked the same calls with the
[observation traversal](../../../src/mir6502/analysis/known_callees/native_writes/indexed_cells/calls.rs)
and recorded each store and the [origin lookup](../../../src/mir6502/analysis/known_callees/native_writes.rs)
exit. All 15 combinations per build had the same failure on the first
store. The diagnostic build reproduced the release images, outputs and
events. No branch was excluded using a source-level assumption about
`SortKind`.

* `BSwap` needs the current value of `BArray`. The second store reloads
  the cell after an unresolved first write. Neither store has a usable
  base. There is no established value to reuse.
* `CSwap` and `ISwap` use the corresponding two-byte pointer cells and
  scaled indices. Both destinations lack the base. Where word stores
  expand into separate byte stores the unresolved low store also prevents
  proving the address pair survives for the high store.

[SortB](../../../samples/toolkit/modern/SORT.ACT#L304) sets kind 0 and
`BArray`. [SortS](../../../samples/toolkit/modern/SORT.ACT#L341) sets kind 3
and `CArray`. The missing evidence is a current kind and coherent pointer
value reaching the swap through `QuickSort`, intervening calls and joins,
plus preservation or a fresh proof at each reload. A length alone cannot
supply these facts.

The two planning passes report the same six objects. Independent conflicts
already exclude `$A0–$A3`, `$AE–$AF` and `$E0–$E6`. Standalone also excludes
the restricted `$AA–$AB` pair. The nine SArgs bytes `$E7–$EF` remain before
other checks. The six words fail during call analysis, before layout replay
or whole-image cost comparison.

## Other application controls

* In TN, all 24 pool bytes remain excluded independently for each of the
  eight `Copy` scalars. `Bget` lacks a proven reviewed buffer destination.
  `Bput` lacks a bounded return footprint. `Window` still has an unbounded
  indirect write and `SwapWin` lacks a proven indexed preparation.
* In KALSCOPE the default formatter still occupies the SArgs pool across
  [the relevant calls](../6502-zp-admission/README.md#separate-reasons-for-staying-inline).
  `GetParam` cannot capture its six-byte frame. Its local `resultC` stays
  at `$E0`.

## Reproduction

Run from the root of a clean checkout containing these tests. The
[driver](driver.py) extends the [release harness](../6502-analysis-reuse/driver.py)
with DM2, mapped scalar homes and sort entry addresses. The
[VM test](../../../tools/vm-runtime-tests/tests/placement_trials.rs) calls
`SortB` on 500 deterministic bytes, ascending and then descending, and
`SortS` on 40 counted strings. It checks every element against a host sort,
the unchanged string pool, buffer sentinels and stack balance. Cycles start
at the sort entry and include its return. The full DM1 demo also runs.

```sh
set -eu
suite="$PWD/docs/benchmarks/6502-private-home-writes"
work=$(mktemp -d)
for rev in 9cf3cc3e ab7ab9b9; do
    mkdir "$work/$rev"
    git archive "$rev" | tar -x -C "$work/$rev"
    (
        cd "$work/$rev"
        export CARGO_TARGET_DIR="$PWD/target"
        cargo build --locked --release --lib
        python3 "$suite/driver.py" driver.rs
        rustc --edition 2024 -O driver.rs -L dependency=target/release/deps \
            --extern actionc=target/release/libactionc.rlib \
            --extern serde_json="$(find target/release/deps -name 'libserde_json-*.rlib' | head -1)" \
            -o driver
        for input in Sort Sort2 TN Kal; do
            for runtime in cart standalone; do
                ./driver "$PWD" D "$input" "$runtime"
            done
        done
    )
    ACTIONC_PLACEMENT_IMAGES="$work/$rev/D" cargo test --locked --release \
        --manifest-path tools/vm-runtime-tests/Cargo.toml --test placement_trials \
        -- --ignored --nocapture > "$work/$rev.log"
done
python3 "$suite/compare.py" "$work/9cf3cc3e" "$work/ab7ab9b9" \
    "$work/9cf3cc3e.log" "$work/ab7ab9b9.log" > "$work/results.md"
diff -u "$suite/measurements.md" "$work/results.md"
```

The [comparison](compare.py) requires identical XEX files, complete
compiler output, placement decisions, work counts and cycles for these
four applications. It permits only the two observed refinements of the
generic indexed-write rejection in the event stream. The focused programs
above have intentional changes and use their own placement and VM checks.
