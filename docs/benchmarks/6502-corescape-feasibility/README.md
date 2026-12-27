# Corescape port feasibility for Action! on a PAL Atari XL/XE

> **Historical study.** See the [feasibility measurements](results.txt) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

21 December 2026 · [Oscar64 source at `c29b2a3`](https://github.com/drmortalwombat/corescape/tree/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9) · [VM measurements](results.txt)

**Defer the port until a renderer can handle overlapping enemies on a
stock 64 KB Atari.** The terrain fits ANTIC mode 4 with per-level character
allocation. The intact boss alone needs five overlapping sprite parts on
17 scanlines. A complete 50 Hz frame and the RAM footprint remain unproven.

The target is a PAL XL/XE with the standalone MIR6502 runtime. Action! can
express the level sequencing, integer movement and software collision tests
directly. The VIC-II display routines need an Atari renderer, and the
[SID player](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/gamemusic.c)
needs a POKEY replacement.

The [original Oscar64 project](https://github.com/drmortalwombat/corescape)
has [GPLv3 license text](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/LICENSE).
The [author](https://drmortalwombat.itch.io/corescape) credits Crisps for music.
Verify the terms for third-party music separately before distribution.

## Terrain

The [CharPad v8 terrain file](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/tiles.ctm)
was decoded using the layout in Oscar64's `ReadCharPad`. It has 171 character
definitions, 64 tiles of 4 × 4 characters, and 256 map rows of 16 tiles.
Each step in the level sequence selects four row references from
[levelrows.h](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/levelrows.h).
[The stage table](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/corescape.cpp#L47-L63)
uses the first four layouts twice and has eight interludes.

The analysis expands the 12 distinct sequences into row IDs and counts unique
character IDs over all 1,812 sliding windows of eight tile rows. Each window covers a
full 64 × 32 character buffer across all possible horizontal positions.
The base count uses only the terrain. The conservative count includes the
original tiles and every replacement reachable through repeated hits in
[tile_collide](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/display.cpp#L880-L960)
plus all 24 animated slots even if offscreen.
The separate impact flash needs one additional slot in each case.

| Sequence | Steps | Windows | Base peak | Conservative peak | Fixed slots per sequence |
|---|---:|---:|---:|---:|---:|
| 1 | 92 | 361 | 98 | 101 | 111 |
| 2 | 56 | 217 | 98 | 102 | 110 |
| 3 | 82 | 321 | 110 | 110 | 114 |
| 4 | 100 | 393 | 108 | 112 | 120 |
| 11 | 18 | 65 | 93 | 93 | 93 |
| 12 | 18 | 65 | 93 | 93 | 93 |
| 13 | 18 | 65 | 98 | 98 | 98 |
| 14 | 18 | 65 | 105 | 105 | 105 |
| 15 | 18 | 65 | 99 | 99 | 99 |
| 16 | 18 | 65 | 98 | 99 | 99 |
| 17 | 18 | 65 | 103 | 104 | 107 |
| 18 | 18 | 65 | 110 | 111 | 115 |

The last column assigns each character ID a stable slot per sequence.
Two IDs can share a slot only if they never occur in the same window.
The greedy allocator first chooses the ID with the most distinct slots
already assigned to incompatible IDs, breaking ties by the number of
incompatible IDs. All 1,812 windows passed the distinct-slot check.
The largest allocation takes 120 slots, or 121 with the impact flash.
The same heuristic across all sequences together used 130 slots.

The renderer must update the shape in a shared slot as the window advances.
Keeping the logical collision data independent of the displayed character
codes is essential. The slot counts establish capacity only. Replacement
timing, overlay space, and the complete 64 KB memory map remain unverified.

The [C64 renderer](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/display.cpp#L188-L234)
rebuilds a second screen over eight frames. On Atari, the display list could
read the circular terrain buffer directly and avoid those screen copies.
[ANTIC mode 4](https://en.wikipedia.org/wiki/ANTIC) uses 128
shapes, with four color clocks by eight scanlines per cell. A row-specific
load memory scan address can point straight into the ring. Allow for the
[48-byte fetch on horizontally scrolling rows](https://www.playermissile.com/scrolling_tutorial/index.html)
and pad the edges. At the original cadence, populate one new 64-character
row per eight ticks on average. Preserve the subpixel camera phase for
horizontal movement.

## Moving objects

The [Oscar64 build](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/make.bat)
allows 24 virtual sprites. Gameplay reserves one for the ship, four for
[player shots](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/player.cpp#L8-L28),
two for the [score](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/status.cpp#L88-L89),
and eight each for [enemies and enemy bullets](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/enemies.h).
These are capacity limits. Actual demand varies by scanline.

The sprite measurements count nontransparent two-bit pixels within the
102 multicolor frame positions from player through the last boss piece in
[sprites.spd](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/sprites.spd).
Of these, 77 have occupied bounding boxes more than eight pixels wide and
83 use all three opaque color codes. The centered ship measures 12 × 21.
Using the [boss part offsets](https://github.com/drmortalwombat/corescape/blob/c29b2a3bfcf670c6724bb3e3723ee5a00bb7b1b9/enemies.cpp#L54-L58),
five parts contain visible pixels on the same 17 lines in the intact formation.
GTIA provides four eight-bit players and four two-bit missiles.
[Vertical multiplexing](https://playermissile.com/dli_tutorial/index.html)
helps disjoint bands. A stock Atari could reserve players and missiles
for the ship and dangerous projectiles, draw the score in a fixed strip,
and use software drawing for overlapping enemies. An optional
[VBXE blitter](https://atariki.krap.pl/index.php/VBXE) would ease that
constraint but require additional hardware.

## Synthetic performance probes

Two synthetic Action! probes ran in the headless VM with standalone
MIR6502 at origin `$3000`. The [cycle counts](results.txt) include JSR and
RTS. The collision loop compared eight positions against four others
using separate X and Y arrays. Each pair passed to the X test if the
unsigned byte difference in Y was below 20. The X test added 8 to the
difference and compared the unsigned result with 16. The VM verified
the expected match counts of 0, 0 and 32 and all 64 bytes of each copy.

| Operation | World X using CARD | Screen X using BYTE |
|---|---:|---:|
| 32 pairs rejected on Y | 1,556 | 1,077 |
| All pass Y and miss on X | 4,340 | 1,621 |
| All pass both and increment a counter | 4,628 | 1,781 |

The screen probe subtracted 200 from each world X position in advance.
Using bytes saved 2,719 cycles when all pairs passed the Y test and
missed on X. These measurements omit
projection and clipping. Reject offscreen objects before narrowing coordinates
and account for bounds to avoid wrapping at edges. An independent 64-byte
copy took 4,304 cycles using two global pointers, 2,896 using absolute arrays,
and 1,276 using `SYS.MoveBlock` with the same data. The copy probes exclude
masking, compositing and frame synchronization.

## Frame and memory budgets

A planning estimate for a normal-width horizontally scrolling 192-line
playfield with player/missile DMA is about 21,000 CPU cycles per PAL frame.
Start with [35,568 cycles](https://www.atarimax.com/jindroush.atari.org/atanttim.html)
and allow approximately 2,808 for refresh, 1,200 for players and missiles,
10,368 for glyph and screen fetches, and 72 for row addresses and opcodes.
DMA overlap, partial rows and display list layout affect the actual figure.
Interrupt handlers, music and gameplay still have to fit. The VM measures
CPU instructions only. No complete game frame was timed.

The preliminary memory estimate spans 42–61 KB. The upper end leaves
little room for reserved addresses, alignment and the operating system.
An actual link map would determine whether the game needs level loading
or banked memory.

| Component | Estimated KB |
|---|---:|
| Game logic and rendering code | 18–26 |
| Terrain and level data | 8–9 |
| Circular terrain buffer | 2 |
| Active character set | 1 |
| Single-line player/missile memory | 2 |
| Sprite graphics and tables | 4–8 |
| Music and sound | 4–8 |
| Runtime, state and miscellaneous | 3–5 |

## What would justify revisiting the port

The deciding experiment is a dense overlapping formation over a scrolling
background. Use placeholder shapes, a separate status strip, and prioritize
the player and dangerous projectiles. Measure worst-frame time, missed
updates, missing hazards and RAM with DMA and music active.
