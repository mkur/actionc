# Stereo POKEY stream implementation plan

Implemented 2027-01-01. Qualified on Atari 6502 with the standalone runtime.
See the [stream format](../tools/pokey-stream/README.md) and
[qualification results](#qualification-results).

## Goal

Let a demo select a tune by passing its address to one reusable player.
Keep hardware detection in the existing POKEY module, playback in an
embedded library module, and the composer's data in the sample tree.
Changing songs must leave the player source and the VBI unchanged.

| Owner | Public interface | Responsibility |
| --- | --- | --- |
| [`ATARI.POKEY`](../embedded/modules/atari/pokey.act) | `BYTE FUNC DetectStereo()` | Probe the standard second POKEY at `$D210` on explicit request. |
| [`ATARI.POKEY.STREAM`](../embedded/modules/atari/pokey/stream.act) | `Init(BYTE POINTER stream)`, `Tick()`, `Stop()` | Decode one packed stereo stream, handle PAL/NTSC timing and write both chips. |
| [`MUSIC.SPACESHIP505`](../samples/music/spaceship505.act) | `DATA Stream`, `CONST CARD LOOP_TICKS` | Supply relocatable tables and the duration in 50 Hz ticks. |
| [VBXE Bobs](../samples/demoscene/unlimited-bobs-vbxe.act) | Owns the immediate VBI | Detect hardware, flip pages, call the player and chain to the OS. |

The demo imports `ATARI.POKEY`, `ATARI.POKEY.STREAM AS Player` and
`MUSIC.SPACESHIP505 AS Tune`. At startup it calls `POKEY.DetectStereo()`
once. On success it calls `Player.Init(@Tune.Stream)` before installing the
VBI. The handler issues `jsr Player.Tick` after the page flip on every
vertical blank, including repeated pictures. On mono or inconclusive
hardware the animation runs silently and the VBI still chains to the OS.

## Packed stream contract

Support the [existing stereo conversion](../samples/music/spaceship-505/README.md)
first. Each source tick contains three independent bytes per chip
(`AUDF1`, `AUDF2`, `AUDC2`), then five shared bytes (`AUDCTL`, `AUDF3`,
`AUDC3`, `AUDF4`, `AUDC4`). Both `AUDC1` registers stay silent. General
18-register dumps, tracker modules and SAP files need separate converters.

Keep the current two dictionaries of 12-tick sequences, one for the first
six columns and one for the remaining five. A pattern holds eight one-byte
sequence IDs. One order position spans 96 ticks. Generate the following
53-byte descriptor at the start of `Stream`.

| Offset | Contents |
| --- | --- |
| 0 | Position count, 1 through 255. Playback wraps to position zero. |
| 1–44 | Eleven pairs of pointers, one pair per column in source order. Each pair points to the low and high address tables for that column's patterns. |
| 45–52 | One pair of pointers per dictionary, low address table first, then high. |

Use little-endian word relocations for the 26 pointers and split low/high
relocations within the tables. Keep the payload private and addressable in
writable, continuously mapped RAM. Compute `LOOP_TICKS = positions * 96`
from the same input. Spaceship 505 has 85 positions and 8,160 ticks.
Validate the format at packing time. The player accepts trusted generated
data and spends no VBI time checking it.

## Implementation slices

### 1. Add standalone stereo detection

Add `PUBLIC BYTE FUNC DetectStereo()` to `ATARI.POKEY`. Return 1 when the
standard stereo address window is independent of the primary chip and 0
for mono or inconclusive results. Use volatile register accesses. Importing
the module must perform no probe.

- Probe at program startup with the primary POKEY running, before
  playback, custom timer use or serial transfers. Write zero to the second
  `SKCTL` at `$D21F`. On stock mono machines this also resets the primary.
- Allow at least 18 POKEY clocks for reset to settle. Read the primary
  `RANDOM` at `$D20A` eight times. A mirrored reset holds it at `$FF`.
  Require at least two distinct samples for a positive result, so even
  a fixed non-`$FF` response is inconclusive.
- Always write `SKCTL_NORMAL` (`$03`) to `$D21F` before returning. Confirm
  the primary resumes normal operation in the mono test. Document the
  temporary interruption of keyboard scanning, serial hardware and clocks
  on mono. `SKCTL` is write-only. The cleanup selects normal OS settings
  and cannot recover custom settings. Leave IRQ enables, audio registers
  and OS vectors alone.

Read only the primary chip. [Atari800's POKEY implementation](https://github.com/atari800/atari800/blob/master/src/pokey.c)
returns zero for secondary reads in stereo mode. This probe assumes the
usual mirror or second-chip wiring. It cannot distinguish an unmapped
window that ignores writes from a stereo upgrade.

The [Altirra Hardware Reference, chapter 5](https://lira.epac.to/DOCS-TECH/Retro%20Archives/ATARI%20Archive/Altirra%20Hardware%20Reference%20%282018-08-12%29.pdf#page=80)
describes mirroring, reset side effects and the delay before `RANDOM`
settles. The [stereo programming guide](https://atari8.com/news/stereo-pokey-programming)
describes the primary-chip mirror probe.

Extend [embedded module coverage](../tests/embedded_modules.rs) and use a
small device model for mirrored and independent writes, including a
write-only secondary. Cover delayed reset, an initial random `$FF`, a
constant primary, repeated calls and cleanup on each exit. Check Atari800
with and without `-stereo`.

### 2. Separate packing from playback

Extract the packing logic from [player.py](../samples/music/spaceship-505/player.py)
into `tools/pokey-stream/pack.py`. Generate `MUSIC.SPACESHIP505` in a
temporary module tree with the credit, descriptor, tables and duration.
Emit only data and constants. Keep the existing OBX exporter
working against the same packed tables. Preserve the OBX, SAP, XEX and
compressed source bytes. Keep the old Action! include usable until slice 4.

Add a deterministic `--check` mode and an independent host decoder.
Round-trip the supplied stream and short synthetic register fixtures.
Cover one and multiple positions, the 255-position boundary, empty or
partial positions, oversized inputs and dictionary overflow beyond 256
entries per bank. Reject unsupported input with clear diagnostics. Never
pad, truncate or silently change the loop duration.

### 3. Implement the reusable ASM player

Create `embedded/modules/atari/pokey/stream.act`. Use the
[inline assembler's operand labels](SYNTAX_EXTENSIONS.md#mads-style-inline-assembler)
and `ASM OPAQUE` for self-modifying code. Keep one private playback state.

- `Init` resets playback, determines the video standard, initializes both
  chips and binds the order and dictionary addresses once. Keep the code
  that patches operands in the same ASM block as the labels it patches.
  A private initialization state can route a synchronous call into that
  block before the VBI is installed. It must return without consuming tick 0.
- `Tick` uses direct absolute indexed loads. Refresh pattern addresses
  every 96 ticks and sequence addresses every 12 ticks. Preserve the
  current register write order. Advance every PAL call and skip every
  sixth NTSC call without writing or advancing. Wrap at the supplied
  position count. Use no zero-page workspace or compiler scratch in the VBI.
- The caller must suspend tick delivery before `Stop` or reinitialization.
  `Stop` silences both chips. A subsequent `Init` may select another stream.
  Document A/X/Y and flags as clobbered, balanced stack, writable code,
  exclusive ownership of both chips and no timer IRQ or VBI installation.

Compile a small standalone host with two different synthetic streams.
Switch between them, restart the first and relocate the image. Verify
first tick, loop boundary, silence, stack and zero-page sentinels. Inspect
the listing for a direct `JSR` and absence of per-frame descriptor reads.

### 4. Migrate VBXE Bobs and the nightly build

Check in the generated `samples/music/spaceship505.act` together with its
first consumer and sample catalog entry. Replace the include,
`Spaceship505+3` and local `MUSIC_TICKS` with the
public API above. Use `2*Tune.LOOP_TICKS/PAGES` for the two-loop schedule.
Keep the existing NTSC correction, page flip order and `SYSVBV` chain.
Skip both initialization and tick calls when stereo is unavailable.

Set `module_path = "."` for this entry in [demos.toml](../samples/demos.toml)
and use `--module-path samples` from the repository root. Update the
[sample matrix](../tests/sample_build_matrix.rs) and its dependency entry,
the [VBXE instructions](../samples/vbxe/README.md), music documentation
and generated nightly hardware label. Remove the obsolete mixed code/data
include and its generator path after migrating the last consumer. Move
the [register-trace harness](../samples/music/spaceship-505/test_player.py)
to the new generated module in this commit. Distinguish probe writes,
initialization and playback. A normal demo build must need only actionc
and the checked-in sources.

### 5. Qualify the player and document the results

Compare the compiled module and the actual demo VBI against the original
stream over two loops on PAL and NTSC. Check every write and skipped frame, including
the first tick after wrapping. Verify silent mono operation still flips
pages and chains to the OS. Keep the fixed-address OBX comparison separate.

Use focused standalone MIR6502 and optimized builds. Preserve the demo
load range `$2000–$9BFF` below the ANTIC list. Record XEX size, player
code/state bytes, packed bytes and min/mean/max cycles for the direct
player call and full demo VBI separately. Compare the direct PAL call
with the current documented 149 / 172.17 / 567 cycles, including JSR/RTS.
Investigate any increase, especially worst-case position transitions.
Check the nightly manifest and README link table. Exercise LF and CRLF
through any text-sensitive fixture checks and compare binary assets exactly.

## Qualification results

These measurements describe the player migration at `ce0c1050`. The
subsequent [VBXE Bobs generator migration](../samples/vbxe/README.md#unlimited-bobs)
changed the demo's size and table placement.

The [register checks](../samples/music/spaceship-505/test_player.py) matched
16,320 music ticks per television standard in the direct host and Bobs
builds, including wraparound. All 3,264 skipped NTSC frames per run had
no audio writes. Stack depth and zero-page contents were preserved. The
silent VBI wrote the page address and reached `SYSVBV`. Atari800 7.3.2
returned 0 with `-nostereo` and 1 with `-stereo` in the startup probe.

The [synthetic host](../tools/pokey-stream/test_playback.py) switched
between one- and two-position streams, stopped and restarted playback at
`$2200` and `$51EC`. Overwriting the descriptor after initialization had
no effect on playback. Both listings show a direct VBI call to `Tick`.

### Space in the VBXE Bobs executable

| Standalone build | XEX bytes | Last load address before RUNAD | Player code | Player storage |
| --- | ---: | --- | ---: | ---: |
| MIR6502 `-O2` | 29,442 | `$92F5` | 655 | 7 |
| Optimized | 29,628 | `$93AF` | 648 | 5 |

Both images start at `$2000`. The ANTIC list starts at `$9C00`. Player
code includes `Init`, `Tick` and `Stop`. Storage includes private globals,
the parameter and any compiler temporaries. The stereo probe takes another
42 bytes including its result slot. The 7,488-byte payload gains a 53-byte
descriptor. Compared with the imported demo, the MIR6502 XEX grew by
269 bytes and the optimized XEX by 258 bytes.

### CPU cycles per active tick

Each cell gives minimum / mean / maximum py65 cycles. Direct calls include
JSR and RTS. VBI measurements start at handler entry and end on arrival at
`SYSVBV`. They include the page flip and stereo check. They exclude DMA,
OS time and NTSC frames skipped by the rate divider.

| Measurement | PAL | NTSC |
| --- | ---: | ---: |
| Original fixed OBX | 149 / 172.17 / 567 | 163 / 186.17 / 581 |
| Direct MIR6502 | 141 / 164.23 / 565 | 156 / 179.23 / 580 |
| Direct optimized | 141 / 164.96 / 571 | 156 / 179.96 / 586 |
| Imported Bobs VBI, MIR6502 | 172 / 195.59 / 598 | 186 / 209.59 / 612 |
| Bobs VBI, MIR6502 | 170 / 193.86 / 597 | 185 / 208.86 / 612 |
| Bobs VBI, optimized | 170 / 193.85 / 598 | 185 / 208.85 / 613 |

Eleven ticks out of twelve fall through to the register stores. The
twelfth takes an extra jump after refreshing the sequence addresses.
The longest calls also refresh all pattern addresses. The two direct
PAL builds spend 552 cycles on that path before page crossings. Tracing
the peak at tick 7,776 showed 13 additional cycles in MIR6502 and 19 in
optimized. Table placement accounts for the higher optimized peak.
