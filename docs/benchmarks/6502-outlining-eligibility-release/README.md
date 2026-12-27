# MIR6502 size outlining eligibility release

26 December 2026 · [Design](../../MIR6502_GENERALIZED_OUTLINING_DESIGN.md#outlining-eligibility)
· [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_OUTLINING_ELIGIBILITY_IMPLEMENTATION_PLAN.md)
· [Eligibility audit](../6502-outlining-eligibility/README.md)
· [Images](images.csv) · [Selection](selection.csv) · [Work](work.csv) · [Timings](compile-time.csv)

**TN saves 50 bytes per runtime.** The cartridge XEX now occupies
8,995 bytes and standalone occupies 9,009. Across 32 `-Os` images,
22 shrink and ten remain byte-identical. The total falls from 148,717
to 147,446 bytes. Of the 1,271 bytes saved, 845 come from builds other
than TNDBG. No existing address group loses sites.

## Linked sizes

The [image table](images.csv) compares `9b1ec57a` with `4e5c3033`.
Every baseline hash matches the [previous release](../6502-generalized-outlining/images.csv).
Sizes include load headers. The TN programs use `$2C00`. Their buffer
columns record the initialized copy arena pointers in hexadecimal.
Deferred allocations make these addresses distinct from file lengths.

| Program | Cartridge bytes | Standalone bytes | Cartridge buffer | Standalone buffer |
|---|---:|---:|---|---|
| TN | 9,045 → 8,995 | 9,059 → 9,009 | `$5A29` → `$59F7` | `$5A37` → `$5A05` |
| TNDBG | 11,821 → 11,608 | 11,835 → 11,622 | `$6501` → `$642C` | `$650F` → `$643A` |

| Cumulative build | Revision | TN cart | TNDBG cart | Increment | Suite saving |
|---|---|---:|---:|---:|---:|
| `one`, final callee | `acfe4c1f` | 9,006 | 11,775 | 170 | 170 |
| `two`, fixed lanes | `5a583da7` | 8,997 | 11,619 | 588 | 758 |
| `three`, byte add/sub | `0778e3ef` | 8,995 | 11,608 | 350 | 1,108 |
| `four`, compiler ZP homes | `d7bd68fc` | 8,995 | 11,608 | 126 | 1,234 |
| `final`, AND and constant shifts | `4e5c3033` | 8,995 | 11,608 | 37 | 1,271 |

The `one` column isolates the new final-callee proof. Its only wins
are in TN and TNDBG. The `scalar` column restricts the final compiler
to the original callee shapes. Movable operations alone save 1,101
bytes, including 11 per TN and 167 per TNDBG. Combining the families
retains both gains. The later slices help other programs.

| Other program | Cartridge bytes saved | Standalone bytes saved |
|---|---:|---:|
| SORT.DM1 | 113 | 160 |
| Lander | 191 | 0 |
| CIRCLE.DM1 / DM2 | 0 / 0 | 32 / 35 |
| SORT.DM2 | 27 | 27 |
| Boing | 47 | 0 |
| KALSCOPE | 43 | 0 |
| PMG.DM1 / DM2 | 11 / 15 | 2 / 2 |
| Mr. Robot | 12 | 10 |
| Unlimited Bobs | — | 14 |
| MUSIC | 2 | 2 |

## Why the totals differ

The [audit](../6502-outlining-eligibility/README.md#interaction-and-recommendation)
predicted 1,258 bytes. Two selections account for the extra 13.

* KALSCOPE cart shares an eight-site leaf across `GenP` and `GenE`.
  The subtract uses the same fixed `$A0` lane in both routines.
  The existing owner-independent `$A0–$A3` rule permits one body saving
  45 bytes. The probe kept two four-site groups saving 17 bytes each.
  Newly admitted `$A4–$AF` operands retain their owners.
* Mr. Robot standalone has overlapping jump endings in `MoveEnemy`.
  With the production ordering of typed sequences, three longer
  occurrences save eight bytes and the remaining two shorter ones
  save two. The probe chose five short occurrences saving eight in total.

TN shares four prefixes ending in a jump to `Relpos` at 26 sites.
Their gross estimate is 40 bytes. A displaced one-byte leaf brings
the first increment to 39. The earlier call to `Window` stays in the
caller. The current bodies preserve all four address helpers at 33
sites in TN and five at 46 in TNDBG.

[Selection](selection.csv) records 1,524 tail windows, 25,626 leaf
windows and 367 final-call windows. The selector retained 59 endings
with 135 redirects, extracted 194 leaves with 629 calls and selected
20 final-call prefixes with 112 calls. These counts include existing
groups. The 20 address helpers at 162 sites have first claim on their
operations. Stack witnesses, occupied operations and competing callees
further limit selection. An open end still prevents appended helpers,
including in standalone Mr. Robot.

The estimates include the address groups and total 3,553 bytes.
The 24 linked trials actually save 3,523 bytes against their inputs
before outlining. SORT.DM1 alone loses 12 and 18 bytes from the
estimates on cart and standalone. The 1,271-byte release improvement
compares **two** compilers that both outline code. The two end columns
give exclusive decimal allocation ends immediately before and after
an outlining trial. Both are empty when there was no trial.

## Execution

The [TN workload](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs)
checks two panels with 64 files, sorting, tags, swaps, menus, copies
and guards on both runtimes. Panel comparisons use the [previous
release measurements](../6502-generalized-outlining/README.md#execution-and-controls).
The ten-byte panel stack peak is unchanged. The new panel cost is
about 1.3% in TN and 1.2% in TNDBG. The measured cycles agree with
the audit's shortlist.

| Image | Panel cycles | Swap | Copy 256 | Copy 512 |
|---|---:|---:|---:|---:|
| TN cart | 733,830 → 743,166 | 1,044 | 40,691 | 270,985 |
| TN standalone | 733,809 → 743,286 | 898 | 39,893 | 268,461 |
| TNDBG cart | 734,094 → 742,976 | 1,050 | 45,164 | 289,926 |
| TNDBG standalone | 734,118 → 743,063 | 904 | 44,366 | 287,418 |

The [independent VM tests](../../../tools/vm-runtime-tests/tests/address_outlining.rs)
compare outlining disabled and enabled over all 256 byte inputs. Both
runtimes give the same totals. The final jump costs three cycles per
invocation. Four leaf calls cost 48 extra cycles per input.
The single word-shift leaf costs 12 cycles per input and reduces code
from 195 to 151 bytes. The VM checks that the helper executes ASL,
LSR and ROR, including both values of the carry into the low byte. The tests
also check registers, flags, live arguments, pointer bytes, results,
the stack pointer and continuation. These tight examples expose a
higher proportional cost than the panel workload.

| Fixture | Cycles over 256 inputs |
|---|---:|
| [Final callee](../../../tests/fixtures/outline_byte_call.act) | 21,504 → 22,272 |
| [Byte arithmetic](../../../tests/fixtures/outline_words.act) | 36,864 → 49,152 |
| [Word homes](../../../tests/fixtures/outline_zp_homes.act) | 42,240 → 54,528 |
| [AND and shifts](../../../tests/fixtures/outline_shifts.act) | 36,864 → 49,152 |
| [Word shifts](../../../tests/fixtures/outline_rotate.act) | 35,328 → 38,400 |

## Compiler work

[Work counters](work.csv) show six new trials, one per standalone
CIRCLE and PMG demo and one per MUSIC runtime. All 24 proposals
passed on the first attempt. No image needed a second trial. Across
the suite emissions rose from 536 to 542, inner probes from 2,940 to
2,968 and late cleanup preservation replays from 282 to 289. There
were still 96 materializations, 1,532 pipeline attempts and 12 loop
layout trials. TN, TNDBG and Mr. Robot have unchanged work counts.

[Raw timings](compile-time.csv) use serial untraced release compiles,
two pairs per image with the order reversed on the second pair. Both
runs reproduce the measured XEX exactly. Wall and process CPU times
are means. RSS is the larger peak per pair. Other release builds
and tests were running on the host. The variation in wall time is
too large to attribute a speed change to this selector.

| Image | Wall ms | CPU ms | Peak RSS MiB |
|---|---:|---:|---:|
| TN cart | 4,739 → 4,523 | 3,736 → 3,566 | 104.2 → 108.9 |
| TN standalone | 4,063 → 4,730 | 3,625 → 3,814 | 101.7 → 106.7 |
| TNDBG cart | 7,687 → 8,410 | 5,595 → 5,739 | 127.3 → 124.1 |
| TNDBG standalone | 8,474 → 9,082 | 5,790 → 5,885 | 125.8 → 128.6 |
| Mr. Robot cart | 13,504 → 15,388 | 11,064 → 11,378 | 144.4 → 148.2 |
| Mr. Robot standalone | 13,089 → 11,606 | 11,239 → 11,016 | 155.4 → 146.0 |

## Correctness and controls

The mapped entry names at RUNAD and the signatures at their new
addresses match for every pair. Full and truncated traces agree on
maps, image identity, size and work. The [trace tests](../../../tests/mir6502_phase_trace.rs)
also exercise filtered and disabled traces. The [selector tests](../../../src/mir6502/outline/tests.rs)
check competing redirects, corrupted proofs and rollback. The 16-operation
bound includes whole arithmetic expansions even when they encode more
than 16 instructions.

Default, `-O2`, `-O3` and disabled outlining each match their own
baseline on all 32 images, listings, maps and work records. With
peepholes disabled the same six succeed. The other 26 retain the
same pre-emission diagnostics from both drivers and the same work.

MADS reproduced all 22 changed XEX files from fresh listings at their
original origins and `+$0200` with both LF and CRLF, giving 88 exact
matches. Editing the origin of the original listing also works for
20 images. Both MUSIC builds reproduce the [existing branch-range
failure](../6502-outlining-eligibility/README.md#execution-and-listing-checks)
on both compilers. The listing decodes embedded data in
[`DL15`](../../../samples/toolkit/modern/MUSIC.DEM#L39) as branches with
fixed numeric targets. Regenerating the listing at the new origin works.

Release qualification used isolated sources and the locked VM dependency.
The MIR6502, code generation and compiler artifact filters passed 2,837
library tests. Four opt-in library MADS checks, 228 active integration
tests, 15 opt-in integration checks, 673 active VM tests and the opt-in
TN workload passed. A subsequent focused run of all 11 address-outlining
VM tests includes the added word-shift fixture. Its listings also passed
eight MADS checks across both origins, runtimes and line endings.

The first two measurement builds preceded a change to the order of
failure diagnostics for a corrupt jump. Rebuilding the exact commits
and comparing all 32 XEX files per commit gave 64 byte-identical matches.

## Reproduction

Use a clean checkout with Python 3, Cargo and MADS on PATH.
This run used Darwin 24.6.0 on arm64, rustc and Cargo 1.99.0,
Python 3.15.3 and MADS 2.1.8. Start in the repository root. The [matrix driver](../6502-optimization-goals/measure.py)
uses the [source inventory](../6502-constant-scaling/images.csv) and
adds TNDBG on both runtimes. Keep one Cargo target per archive so
older archive timestamps cannot reuse another revision's compiler.

```sh
set -eu
W=$(mktemp -d)
W=$(cd "$W" && pwd)
D=docs/benchmarks/6502-outlining-eligibility-release
G=docs/benchmarks/6502-generalized-outlining
measure=docs/benchmarks/6502-optimization-goals/measure.py
for pair in base:9b1ec57a one:acfe4c1f two:5a583da7 three:0778e3ef four:d7bd68fc final:4e5c3033
do
    side=${pair%:*}
    dir="$W/$side"
    mkdir "$dir"
    git archive "${pair#*:}" | tar -xf - -C "$dir"
    (
        cd "$dir"
        export CARGO_TARGET_DIR="$dir/target"
        cargo build --release --locked --bin actionc --bin actionc-emit
        cp target/release/actionc target/release/actionc-emit .
        python3 "$measure" "$dir/actionc" "$W/$side-Os" -Os
        case "$side" in
            base|final)
                python3 "$measure" "$dir/actionc" "$W/$side-default"
                python3 "$measure" "$dir/actionc" "$W/$side-O2" -O2
                python3 "$measure" "$dir/actionc" "$W/$side-O3" -O3
                ;;
        esac
        cargo clean --target-dir "$dir/target"
    )
done
sh "$D/controls.sh" "$W" base 9b1ec57a
sh "$D/controls.sh" "$W" final 4e5c3033
python3 "$G/details.py" "$W"
python3 "$D/relocate.py" "$W"
python3 "$D/qualify.py" "$W"
python3 "$G/compile_time.py" "$W"
```

[Controls](controls.sh) change disposable source archives only.
The [trace collector](../6502-generalized-outlining/details.py) verifies
complete traces, [relocation](relocate.py) finds changed images from
their bytes and [qualification](qualify.py) checks controls and writes
the three comparison tables under `$W`. The [timing runner](../6502-generalized-outlining/compile_time.py)
checks untraced output and writes the fourth table. Timings vary by host.

Run the [backend checks](../6502-outline-stack/QUALIFICATION.md#backend-checks)
on the qualified tree, including `compiler::artifacts::` in the library
filters. The two commands below print the VM timings.

```sh
manifest=tools/vm-runtime-tests/Cargo.toml
cargo test --release --locked --manifest-path "$manifest" --test address_outlining -- --nocapture --test-threads=1
ACTIONC_TN_HOME_CYCLES=1 cargo test --release --locked --manifest-path "$manifest" --test tn_dispatch optimization_goal_directory -- --ignored --nocapture
```
