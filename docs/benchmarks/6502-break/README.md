# Atari 6502 parameter capture and BREAK

24 December 2026 · [Policy](../../ATARI_BREAK_POLICY_DESIGN.md) · [Plan](../../archive/implementation-plans/mir6502/ATARI_BREAK_POLICY_IMPLEMENTATION_PLAN.md) · [All images and compiler work](matrix.csv)

**Mr. Robot used 5.9% fewer cycles with four enemies.** Removing automatic
polling saved 2,480 cycles over 64 ticks. Inlining the two remaining
parameter copies saved another 41,744. Both changes leave BREAK pending
until an explicit check or another consumer such as CIO handles it.

## Linked sizes

All three builds used the same 14 programs on both runtimes. Numbers are
complete MIR6502 load files in bytes. The two corpus rows sum the 14
separate images for that runtime.

| Image | Polling | Generic | Selected |
| --- | ---: | ---: | ---: |
| Cartridge corpus | 58,342 | 58,937 | 58,930 |
| Standalone corpus | 66,976 | 66,517 | 66,510 |
| Mr. Robot cartridge | 12,238 | 12,283 | 12,276 |
| Mr. Robot standalone | 12,584 | 12,551 | 12,544 |
| TN cartridge | 9,429 | 9,480 | 9,480 |
| TN standalone | 9,557 | 9,494 | 9,494 |
| Boing cartridge | 6,270 | 6,315 | 6,315 |
| Boing standalone | 7,001 | 6,968 | 6,968 |
| MUSIC cartridge | 3,117 | 3,162 | 3,162 |
| MUSIC standalone | 3,818 | 3,785 | 3,785 |
| Lander cartridge | 7,753 | 7,798 | 7,798 |
| Lander standalone | 8,553 | 8,520 | 8,520 |

Inline selection saved seven bytes on both Mr. Robot images. The other
26 images were byte-identical to generic. **The cartridge policy still
costs 38 bytes for Mr. Robot** compared with using the polling ROM routine.
Standalone saves 40 bytes overall.

## Mr. Robot practice

Standalone at `$3000` with no error-vector declaration. Cycles cover 64
ticks. Peak is the cost of the busiest tick. For both enemy counts, all
320,576 bytes of player, enemy, room cell and display state agreed between
builds when compared tick by tick. The display at `$A000` overlaps cartridge
ROM, so the cartridge practice measurement is size only. Separate
[entry and dispatcher probes](../../../tools/vm-runtime-tests/tests/break_policy.rs)
run in safe RAM on both providers.

| Enemies | Build | Play | Draw | Total | Peak |
| ---: | --- | ---: | ---: | ---: | ---: |
| 0 | All three | 173,552 | 126,089 | 299,641 | 5,731 |
| 4 | Polling | 224,775 | 529,601 | 754,376 | 13,548 |
| 4 | Generic | 224,775 | 527,121 | 751,896 | 13,488 |
| 4 | Selected | 224,775 | 485,377 | 710,152 | 12,472 |

The four-enemy run made 400 captures. The zero-enemy run made none.
Including six cycles for each call to the shared helper, capture cost fell
from 67,960 to 65,560 to 23,816 cycles. These counts come from summing
the third column of `visits-true.csv` over the helper and entry ranges
in the corresponding listing. Changes elsewhere in the layout account
for the remaining 80 cycles between polling and generic.

| Owner | Visits | Argument bytes | Selected code | Bytes | Cycles per visit | Cycles |
| --- | ---: | ---: | --- | ---: | ---: | ---: |
| Compose | 264 | 6 | Staged unroll to ZP with `CLV` | 33 | 49 | 12,936 |
| DrawRow | 136 | 5 | Descending loop to absolute frame | 17 | 80 | 10,880 |

Together the copies use 50 bytes. Generic uses 45 for the helper and 12
for the two calls and descriptors. The compiler could not prove that removing
the three staging writes was safe. The VM also
exercises direct stores on eligible frames, including a live overflow
flag and the `$8000` fallback.

## What changed in the generic images

Each of the 13 cartridge programs with a wide entry acquired a 45-byte
copy routine. The former call went to the cartridge ROM. ALLOCATE had
no such entry and stayed byte-identical. PMG.DM1 and PMG.DM2 each
retained an extra two-byte store in `PMAdr`. TN retained one in each of
`Draw`, `Tag` and `TagAll`. These are the only additional cartridge
size changes in the generic MIR6502 comparison.

Standalone saved 33 bytes in twelve programs, including Boing, MUSIC,
Lander and Mr. Robot. TN saved 63. Its additional 30 bytes came from
removing four instructions in `SetWin` and six in `FormatDirectoryRow`
that loaded the pointer `s` or saved spill bytes. Inspecting the linked
images includes any remaining dependencies on the original error routines.

For modern classic, 26 images built in all three configurations. The two
Mr. Robot cases still exceed classic's scalar IF support. Among those
26 images, ALLOCATE stayed unchanged. Generic capture added 45 bytes to
each of the other twelve cartridge programs and saved 18 to 36 bytes
standalone. Selection changes MIR6502 only.

## Decisions and compiler work

The same decision held for cartridge and standalone on each program.

| Programs | Outcome |
| --- | --- |
| ALLOCATE | No wide entry, no helper. |
| Mr. Robot | Both entries selected. The shared helper disappears. |
| Lander | Six entries exceed the size budget before a proposal is needed. |
| TN | An opaque machine block prevents the scratch proof. |
| BENCH, Boing, both CIRCLE demos, KALSCOPE, MUSIC, both PMG and both SORT demos | The scratch proof lacks coverage for a provider. The helper stays. MUSIC has four entries, so it passes the size bound. |

The [scratch observation audit](../6502-sargs-observations/README.md)
identifies the calls behind those refusals and measures how many would
remain after broader SYS coverage.

The four-loop control in the [selector tests](../../../src/mir6502/sargs/selector.rs)
saves exactly one byte on either provider. Five entries retain the generic
image. Direct copies are enabled and covered by the [VM](../../../tools/vm-runtime-tests/tests/cross_call_homes.rs).
The scratch proof rejected them on the two images where staged copies won.

| Build | Descriptors | Materializations | Parameter trials | Cross-call trials | Capture trials | Emissions | Inner probes | Untraced seconds |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Polling | 44 | 84 | 42 | 28 | 0 | 373 | 2,090 | 41.206 |
| Generic | 44 | 84 | 42 | 28 | 0 | 371 | 2,078 | 40.791 |
| Selected | 40 | 84 | 42 | 28 | 8 | 379 | 2,142 | 44.615 |

The eight extra emissions belong to Mr. Robot. Each runtime evaluated one
proposal on each of four eligible compiler inputs. Standalone compile
time rose from 5.597 to 7.131 seconds and cartridge from 5.469 to 7.069.
The timing run overlapped other tests on the same host. The extra compiler
work is measurable even though the exact wall time varies.

## Reproduction

Use clean worktrees with the same root sources and includes. The controls
are `e2e18774` for polling and `0c218b21` for modern generic capture. Use
this revision for selection. The scripts use the origins and inputs in
the [clean corpus](../6502-byte-products/images.csv). Keep the original
[specialization study](../6502-sargs/README.md) separate.

Run the following from each worktree with a fresh absolute output directory
in `out` and the path to this revision's `docs/benchmarks` in `bench`.
Keep the VM crate's default target directory separate so the driver sees
one release library per dependency.

```sh
cargo build --locked --release --bin actionc --bin actionc-emit
cargo build --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml
python3 "$bench/6502-codegen-refresh/images.py" "$out"
python3 "$bench/6502-sargs/measure.py" target/release/actionc-emit "$out"
python3 "$bench/6502-codegen-refresh/practice.py" "$out" --state mir6502
```

From the selected source root, supply the three directories and matching
executables in the same order. [compare.py](compare.py) rotates compiler
order, checks each output against that build's own SHA-256, rejects growth
against generic and collects selection events in a separate traced run.
The [matrix](matrix.csv) records the first occurrence of each distinct
selector outcome in trace order, plus final owner and form. Counts include
speculative attempts. Times are one untraced process per image and include
startup. They are descriptive and unsuitable for small speed comparisons.

```sh
python3 docs/benchmarks/6502-break/compare.py "$polling" "$generic" "$selected" \
    "$polling_emit" "$generic_emit" "$selected_emit" > matrix.csv
for key in false true
do
    for build in "$generic" "$selected"
    do
        cmp "$polling/mir6502/state-$key.bin" "$build/mir6502/state-$key.bin"
    done
done
```
