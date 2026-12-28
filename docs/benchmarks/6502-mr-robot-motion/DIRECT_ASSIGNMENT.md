# Direct aggregate assignment on MIR6502

28 December 2026 · [Copy contract](../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#direct-aggregate-assignment) · [Placement](../../MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#selection-boundary-and-lifetime-rules) · [Game](../../../samples/mr-robot/README.md#build-and-test)

The 22-room Datamost image shrank **401 bytes**, from **25,601 to
25,200 bytes**, with the same Action! variant source. This recovers 56%
of the 716-byte increase measured in the motion audit. The final byte of
the 128-byte bitmap address table moved from `$955C` to `$93CB`, leaving
**1,076 bytes** before the work font at `$9800`. These figures include
storage after the loaded segment.

## Eight assignments

Standalone `-O3` at `$3000` with DLIs. Ranges exclude the end address and
cover just construction and transfer. They exclude the enclosing return,
calls and subsequent uses of the payload.

| PLAY routine | Control range | Selected range | Code bytes | Inline bytes | 6502 cycles |
| --- | --- | --- | ---: | ---: | ---: |
| StartWalking | `62FB–6344` | `62DB–62E5` | 73 → 10 | 6 → 0 | 113 → 12 |
| TryClimb | `686A–68B3` | `67EA–67F4` | 73 → 10 | 6 → 0 | 113 → 12 |
| Fall | `6AB8–6B01` | `69C3–69CD` | 73 → 10 | 6 → 0 | 113 → 12 |
| Slide | `6B0F–6B58` | `69D9–69E3` | 73 → 10 | 6 → 0 | 113 → 12 |
| Launch | `68F5–691A` | `6836–6840` | 37 → 10 | 2 → 0 | 54 → 12 |
| Walk | `6C8C–6CB1` | `6B17–6B21` | 37 → 10 | 2 → 0 | 54 → 12 |
| Travel | `6735–675D` | `66D5–66E0` | 40 → 11 | 2 → 0 | 60 → 14 |
| Jump | `6A8B–6AB5` | `69B1–69C0` | 42 → 15 | 2 → 0 | 63 → 20 |
| **Total bytes** | | | **448 → 86** | **32 → 0** | |

The four empty states and two constant payloads each use two immediate
loads and two absolute stores. `Travel` loads its already decremented
parameter once. `Jump` enters with the tested phase in A, subtracts one
and saves the result in ZP across the tag store. The assignment still
needs that temporary byte. The compiler removed four indirect clears,
eight indirect transfers and 28 private writes in one batch. Sixteen
of the 20 discarded two-byte slots were inline. The other four were
placed pointers sharing the ZP pool. The occupied ZP set did not grow.

The assignments save 362 code bytes and 32 data bytes. Reusing the
accumulator after the final store saves two more bytes in `Fall` and
three in `Travel`. The remaining two bytes come from same-page carry
branches replacing jumps in `PLAY.TakeItem` and `MACHINE.Label`. No
other procedure changed size.

For the cycle measurements, load each linked image in py65, poison
uninitialized memory, enter each listed range and stop at its end.
Set the corresponding parameter and A to 1, 13, 31 and 255 in separate
runs. Check the two stores at offsets 9 and 10, in that order, with
no other writes to the 11-byte actor. These measurements isolate the
assignment. The compiler's speed check bounds complete affected blocks
using the final branch addresses. Frame timing is measured separately.

## Compiler work

The [compile-time audit](../6502-mr-robot-compile-time/README.md)
separates inlining candidates from baseline work and measures repeated
analysis across the two images.

The selector runs downstream optimization on the control and on one
combined proposal. Both sides include inlining, home placement, code
sharing and final branch layout. The selected artifact is reused.
No retry was needed for this program.

| `-O3` image | Materializations | Emission invocations | Home trials |
| --- | ---: | ---: | ---: |
| Mr. Robot, 22 rooms, standalone | 67 → 102 | 196 → 312 | 2 → 4 |
| TN, cartridge at `$2C00` | 3 → 3 | 24 → 24 | 1 → 1 |

The main remaining cost is repeating selection for a matching program.
Of the 35 additional materializations, 32 belong to inlining. Counts come
from the trace manifest's work counters, which continue after truncation
of the detailed event journal.

### Release compilation time

Median of three invocations per compiler, alternating the order of the
pair. Use the `-O3` release case arguments without listing or tracing.
Check each XEX against that compiler's matrix entry. The timing runs used
the practice game, while the work counts above use the full game.

| Case | CPU seconds before → after | Wall seconds before → after |
| --- | ---: | ---: |
| Mr. Robot practice, standalone | 59.21 → 100.49 | 69.90 → 136.16 |
| TN, cartridge | 4.02 → 4.07 | 4.43 → 4.70 |

Other qualification jobs were active. The selected practice builds ranged
from 113 to 272 seconds of wall time, so use the CPU medians and work
counts to judge the cost. The practice build used about **70% more CPU
time**. Retaining placement and checking the true linked result currently
requires a second selection on matching programs. Reusing the unchanged
parts of inlining would be worth investigating before expanding the rule.

## Release matrix

Built the [62 cases](../6502-release-quality/cases.csv) on the same
working-tree sources with each compiler and each goal. The six changed
XEX files were the two practice images below. The other **180 images
matched byte for byte**. The historical release results are separate.

Paired trace manifests for those 180 builds agreed on output identity,
materializations and emissions in every case. None started an aggregate
trial. Across the 60 unaffected programs, each goal used 153
materializations. Both `-O2` and `-O3` used 736 emissions each and
`-Os` used 774.

| Practice runtime | `-O2` bytes | `-O3` bytes | `-Os` bytes |
| --- | ---: | ---: | ---: |
| Cartridge | 15,894 → 15,495 | 15,894 → 15,495 | 15,655 → 15,255 |
| Standalone | 16,165 → 15,768 | 16,165 → 15,768 | 16,075 → 15,675 |

For independent probes, compile an empty two-byte variant and a
decremented payload assigned to an inline field, then a filled nine-byte
variant assigned to a global. Use cartridge and standalone, all three
goals, LF and CRLF. The small program shrank from 151 to 51 bytes under
`-O2` and `-O3`. Under `-Os`, sharing the last store and return reduced this to
50 bytes. The nine-byte case stayed at 189 bytes. Default and explicit
`-O2` agreed.

MADS reconstructed the changed practice images, both full games and
the probes at `$3000`. At `$3020` and `$3200` check segment bounds, entry
point and every direct destination operand against its original address
plus the displacement. LF and CRLF listings assembled identically at
each origin. Under `-Os`, the practice games share the payload store and
return from `StartWalking` with two other sites.

## Gameplay checks

Run the [reference driver](../../../tools/mr-robot/check.py) with
`--routes` against the supplied disk. All 17,600 expanded cells and
ordered slots matched. All 22 routes completed with matching movement
and sound, including the 116 transport frames. The practice VM checks
cover the two fuse updates on arrival, once during transit and once
during resolution.

Use [Atari800 in PAL mode](../../../tools/mr-robot/pal.py) with live
collisions at `$3000`, `-O3` for Datamost and default `-O2` for the sample
art. Compare each artwork mode against its own variant run. Frame counts, scores, reserves, redraws and overlaps agreed
in every room. Both progressions returned to room 1 after room 22.

| Artwork | Ticks | Final score | Reserves | Redraws | Overlaps | Missed | Peak VCOUNT before → after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Datamost | 38,315 | 220,530 | 10 | 392 | 0 | 0 | 154 → 154 |
| Sample | 38,481 | 217,830 | 10 | 393 | 0 | 0 | 147 → 147 |

The Datamost peak leaves about four scanlines. The routes exercise the
recorded inputs and cannot establish a worst case for every possible
game state. Separate checks passed for title and level selection, pause,
spring recovery, bot scanout, animation, death and restart.

## Compiler checks

All 2,066 active MIR6502 library tests and 218 integration tests passed.
A separate run passed 19 opt-in MADS checks. The broad VM run identified
two assumptions in the fixtures. Rerunning the affected targets on the
final implementation passed 90 active tests across 12 targets.

- [Variant initialization](../../../tools/vm-runtime-tests/tests/variant_initialization.rs)
  watches each direct destination byte and also checks tag-last private
  construction with store removal disabled when the slot disappears.
- [Scalar captures](../../../tools/vm-runtime-tests/tests/scalar_captures.rs)
  compares forwarding with placement held fixed and checks the cost of
  placement independently. Forwarding saves 16 bytes at fixed placement
  (340 → 324). With placement enabled the comparison reverses (320 → 324)
  in both the pre-change workspace and the final compiler. Only the
  control gets a placement trial. This case does not enter the
  aggregate selector. The four-byte scalar regression remains open.

## Reproduction inputs

The control was built from `91a516c2` plus the pending workspace changes,
including the copy-forwarding checkpoint fix and the variant sample.
Use the same workspace inputs for the selected compiler through
`0d75f2f3`. The two commit IDs alone omit those pre-existing edits.
Both builds used Cargo release binaries with the locked dependencies.
Keep the same generated PACK and ATARIART modules for the full images.

| SHA-256 input or output | Digest |
| --- | --- |
| Variant PLAY source | `ee2db5945a40e71d85df78c11162b1878ae68b356c7a5fb34015617e52a3c263` |
| Datamost control | `79c43879f4efba73ed9b61d32e3a4866c64ec04d6dea611b4afbd85b97e018de` |
| Datamost selected | `7d895575ea05154391946055900371af8a7909b818b063a842fb2fded3ff7bcf` |
| Sample artwork selected | `da44fb4476be10e1479f2ae5e46d45acf520b6b11518324563e5b5461742699f` |
