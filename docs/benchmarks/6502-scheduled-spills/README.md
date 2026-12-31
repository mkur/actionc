# Scheduled pointer writes and spill reservations on standalone MIR6502

31 December 2026 · [PopUp audit](../6502-direct-capture/POPUP.md)
· [Implementation plan](../../MIR6502_SCHEDULED_POINTER_AND_SPILL_IMPLEMENTATION_PLAN.md)
· [Storage design](../../MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md)
· [Non-graphics `-Os` spill audit](NONGRAPHICS.md)

**TN recovers four bytes and matches release at 9,193 bytes.** The
private `callee-first` selector lowers each routine once. Its default
setting remains unchanged.

| Standalone `-O2` XEX | Release | Scheduled control | Candidate |
|---|---:|---:|---:|
| TN | 9,193 | 9,197 | 9,193 |
| Full Mr. Robot | 25,200 | 25,196 | 25,196 |
| Mr. Robot practice | 15,690 | 15,684 | 15,684 |

The [image hashes](images.csv) identify release (`base`, `a33860a2`),
scheduled control (`357e95d8`) and candidate (`1cba9a24`). The default
build matches release for all nine application and optimization goal
combinations. Scheduled `-O3` and `-Os` also match release. Diagnostics
match throughout.

## What changed

1. At `a82855ad`, the forward analysis follows the matched five-byte
   SArgs capture. The comparisons in `Range` still lose the pointer.
2. At `4f136ce4`, the forward analysis uses the same branch decisions
   as the exit summary. It resolves both stores through the third
   argument. The rejection of `PopUp.d` changes to a lack of free
   bytes. Both intermediate TN images match the scheduled control.
3. At `1cba9a24`, six of ten provisional spill slots need no reservation.
   The remaining four fit in `$E2–$E5`. The generic SArgs frame stays
   at `$EA–$EE`. The caller places `d` at `$EF`, removes its inline
   cell and uses zero-page `STA`, `CMP` and `LDY`. The [procedure
   lengths](ranges.csv) show `PopUp` shrinking from 248 to 245 bytes.

TN differs from release at 152 byte positions. Each game differs from
the scheduled control at 32 byte positions, all operands for changed
zero-page placements in `PLAY.TakeItem` (20), `MACHINE.Footprint` (7)
and `MACHINE.TitleMenu` (5). No game procedure changed length.

## Execution and compiler work

The [menu harness](../../../tools/vm-runtime-tests/tests/support/tn_menus.rs)
supplied keys at `Getchar` and ran the real `Range`, including retries
at both limits. All [12 menu cases](menus.csv) matched release cycles
individually. They saved 52 cycles in total against the scheduled
control. Checks covered the returned key, lookups, highlights, stack,
arena and position. Drawing and keyboard input were simulated.

| VM cycles | Release | Scheduled control | Candidate |
|---|---:|---:|---:|
| TN menus, 12 calls | 60,101 | 60,153 | 60,101 |
| TN panel setup, 64 files | 639,458 | 639,384 | 639,458 |
| TN copies | 35,791 / 234,339 | 35,791 / 234,355 | 35,791 / 234,339 |
| Full game play / draw | 3,669 / 9,206 | 3,659 / 9,206 | 3,659 / 9,206 |
| Practice, four enemies, play / draw | 220,937 / 482,875 | 220,393 / 481,697 | 220,393 / 481,697 |

The [VM replays](vm.csv) used the exact captured images. Panel setup
cost 74 more cycles than control. The longer copy saved 16. Game state
and measured game cycles matched control, including the [practice
profile](practice.csv).

The [work counters](work.csv) show one program scan, one materialization,
one layout solve and one encoding per scheduled image. TN lowered 97
routines, full Mr. Robot 101 and practice 99. None required recovery
or a binding trial. No host timing claim is made.

## Reproduction

Run from the repository root with the original Mr. Robot assets and
generated graphics available. The [driver](qualify_spills.py) uses the
[direct capture tools](../6502-direct-capture/qualify_captures.py)
with the revisions above and writes results under `CAPTURE_WORK`.
Use a fresh directory for the build. The [focused checks](focused.csv)
exercise parameter capture, pointer relocation, cross-call storage,
late cleanup and layout.

```sh
export CAPTURE_WORK="$PWD/build/scheduled-spills"
python3 -B docs/benchmarks/6502-scheduled-spills/qualify_spills.py
cargo test --locked --lib -- standalone_callee_first_pointer_ standalone_callee_first_branch_ standalone_callee_first_published_capture standalone_callee_first_nested_siblings standalone_callee_first_spill_placement standalone_callee_first_late_edit_checks_the_consumed_byte
cargo test --locked --lib -- --ignored standalone_callee_first_range_capture standalone_callee_first_compare_placements standalone_callee_first_fixed_workloads
```
