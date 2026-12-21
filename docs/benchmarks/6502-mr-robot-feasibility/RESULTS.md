# Mr. Robot gameplay results

21 December 2026 · MIR6502 standalone · 64 KB PAL XL/XE

**All 22 rooms cleared in one Atari800 session.** The game returned to
room 1 with 217,830 points and ten spare lives. The [per-room results](pal.csv)
record 38,481 play ticks, 393 screen comparisons and zero missed gameplay
deadlines. No room required a retry in this run.

## What was compared

- The [production loader check](../../../tools/mr-robot/check.py) matched
  17,600 expanded cells and the terrain after marker removal. It checked
  starts, pickup counts, ordered enemy and pad positions and all 64
  entrance and cursor combinations against the supplied Atari program.
  The independent [decoder probe](README.md) still produces [the same inventory](rooms.csv).
- The [CPU replay](../../../tools/mr-robot/replay.py) ran the same
  [input files](../../../tools/mr-robot/routes/) through the original
  program and the Action! game logic. Each room starts independently.
  The Action! session starts with zero points, four reserves and sound on.
  On each return to play, the check compares player coordinates, jump
  phase, lights, shield, enemy cursor, active slots and enemy positions.
  Both programs reached completion on the final recorded input of each
  route. The comparison ends at the original's bonus routine.
- The [PAL replay](../../../tools/mr-robot/pal.py) used the playable XEX
  with OS interrupts, display DMA and live GTIA contacts. One session
  carried score and lives through the entire sequence. The monitor supplied
  controls and decision bytes. It left positions, contacts and game state
  untouched. An independent redraw compared all 800 screen codes and the
  composed enemy glyphs at entry, every 100 inputs and before completion.
  No sampled overlaps occurred on the run. A separate practice test placed
  overlapping enemies, clipped one at the right edge, covered a changing
  light and removed two enemies. It also checked the color bit on a blank
  tile against a deliberately nonblank byte outside the font.

The route files use W for neutral, L/R/U/D for directions and J for fire,
optionally followed by a direction. The decimal suffix counts inputs.
`random=` sets the decision byte until changed, initially zero. The CPU
comparison supplies zero contact bits. A transporter takes 116 extra
frames inside the original routine. The 36,161 recorded inputs include
20 trips, adding 2,320 frames to the PAL run.

## Timing, transitions and display

The [CSV](pal.csv) gives the completion tick within the room, cumulative
score and spare lives after the bonus, peak elapsed VCOUNT, missed frames,
redraw checks and sampled overlaps. Atari800 7.3.1 used the repository's
Altirra XL OS, PAL, BASIC off, refresh 1, turbo and host audio muted.
The game still executed the sound code and POKEY writes.

`MACHINE.Sample` checks the OS clock before waiting for the next vertical
blank. A change before the wait counts as a missed deadline. The peak is
the largest elapsed VCOUNT from the vertical blank at 124, modulo 156.
One unit spans two scanlines. The measurement includes sampling, rules,
rendering and sound for continuing play. The final input is counted in
the room length. Bonus processing, loading and the first redraw between
rooms fall outside the deadline measurement.

| Room and tick | Peak units | Work in that update |
|---|---:|---|
| 2, 163 | 145 | Energizer pickup, shield activation and four active enemies |
| 10, 230 | 150 | Moving shielded player, enemy defeat, score change and sound |
| 22, 697 | 132 | Magnetic pickup, one burning fuse and four active enemies |

The busiest measured frame left about 12 scanlines. Caching row addresses,
drawing the player first and recomposing only the changed spark pixels
kept the implementation in Action!. Each enemy reserves six glyphs. The
new spark art needs two visible columns within its three-column logical
footprint.

In a separate room 1 run, 294 right inputs then 12 up inputs with the
decision byte at zero caused a live collision. The retry restored 110
lights at (4, 152) with three reserves. The next 1,519 inputs cleared the
room. Repeating the collision five times from a fresh start reached game
over. Pressing and releasing fire restored room 1, four reserves and zero
points. The practice replay also checked pause, held fire on resume and
wrap after the only room.

## Memory and limits

Both builds use the default origin of `$3000`. The main XEX segment
includes the standalone runtime. The last column includes the uninitialized
arrays following that segment.

| Pack | File bytes | Loaded segment | Last array byte |
|---|---:|---|---|
| Practice | 13,893 | `$3000–$6638` | `$683C` |
| 22 rooms | 19,466 | `$3000–$7BFD` | `$7E01` |

The screen starts at `$A000`, status at `$A320`, display list at `$A350`,
font at `$A400` and player/missile allocation at `$A800–$AFFF`. The display
requires BASIC off. The OS ROM stays enabled. See the [build and replay commands](../../../samples/mr-robot/README.md).

These are successful controlled routes on an emulator. Live play samples
one POKEY decision byte per tick. The original can read it more than once.
The comparison covers the listed fields and completion timing. It does
not establish identical scores, collision silhouettes, art, sound or all
possible inputs. The artwork and sound effects are new. Physical hardware
and NTSC remain untested.

One known difference occurs when holding left in room 3. At player height
176 the original reads `$A4` beyond row 19 and treats it as support. It
kills the player on tick 132 at height 177. The bounded grid treats that
space as empty and reaches the explicit height limit of 178 one tick later.
