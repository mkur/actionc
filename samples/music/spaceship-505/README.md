# Spaceship 505 for stereo POKEY

Stereo conversion of *Spaceship 505* by Zzzax (Sebastiaan Lentfert), made
from the supplied Amiga SoundMon module. The original music remains credited
to its composer. These assets use two POKEYs at $D200 and $D210.

## Choose a playback format

| File | Use |
| --- | --- |
| [Spaceship505-Stereo.xex](Spaceship505-Stereo.xex) | Run directly on a PAL XL/XE with BASIC off and stereo POKEY enabled. |
| [Spaceship505-Stereo.sap](Spaceship505-Stereo.sap) | Listen in a stereo SAP player. This Type B file includes its own 6502 player. |
| [stereo.obx](stereo.obx) | Link the compact music segment into an Atari program with its own VBI. |
| [MUSIC.SPACESHIP505](../spaceship505.act) | Import the song data into an Action! program using the embedded stream player. |

The song loops after 8,160 music ticks, about 2 minutes 44 seconds on PAL.
All four versions play the same sequence of POKEY register values.
The compact player has a different memory layout and entry points from
the SAP player.

## Play it from Action!

[Unlimited Bobs for VBXE](../../demoscene/unlimited-bobs-vbxe.act) uses
the [embedded player](../../../embedded/modules/atari/pokey/stream.act)
and the checked-in song module. Compile from the repository root with
`--module-path samples`. Python and a separate OBX load are unnecessary.

```action
USE ATARI.POKEY
USE ATARI.POKEY.STREAM AS Player
USE MUSIC.SPACESHIP505 AS Tune

VOLATILE BYTE stereo

PROC StartMusic()
  stereo=POKEY.DetectStereo()
  IF stereo THEN Player.Init(@Tune.Stream) FI
RETURN
```

Call `StartMusic()` at startup before installing your vertical blank
handler. The [stereo probe](../../../embedded/modules/atari/pokey.act)
briefly resets the primary POKEY on mono machines. Use it with normal OS
settings before starting serial I/O, timers or music.

In the handler, issue `jsr Player.Tick` when `stereo` is nonzero and
chain to the OS on every frame. The player skips every sixth NTSC call.
`Tune.LOOP_TICKS` gives the loop duration in 50 Hz ticks. Disable the
calls before `Player.Stop()` or selecting another stream. The player
requires writable code and exclusive access to both chips. See the
[stream format and packing tools](../../../tools/pokey-stream/README.md).

## Load the fixed-address OBX

The OBX contains a six-byte Atari load header followed by 8,001 bytes of
code and data. It has no launch vector. Load the segment before starting
the host program and keep $9C00 through $BB40 in writable RAM. Disable
BASIC and keep banked memory windows clear of this range.

1. Call `JSR $9C00` once before enabling playback.
2. Call `JSR $9C03` once per vertical blank, including frames where the
   program repeats the previous picture. The routine skips every sixth
   call on NTSC.
3. To stop, disable the tick call and silence the volume registers on
   both chips.

The routines change A, X, Y and flags. The player uses self-modifying
absolute loads, no zero-page workspace and no timer IRQ. It controls
both chips, including AUDCTL. A host that needs simultaneous sound
effects must coordinate register writes with the player.

## Rebuild and verify

[stereo.z](stereo.z) contains the zlib-compressed reference stream.
Each tick has three bytes per chip for AUDF1, AUDF2 and AUDC2, followed
by five shared bytes for AUDCTL, AUDF3, AUDC3, AUDF4 and AUDC4.
The [packer](../../../tools/pokey-stream/pack.py)
groups them into 12-tick sequences and eight-step patterns. The original
OBX exporter and the Action! module share the same packed tables.

From this directory, run `python3 player.py` to rebuild both outputs.
Use `--check` to verify the checked-in files without changing them.
With py65 installed, check register writes over two PAL and NTSC loops.
`--module` uses `target/release/actionc` or the compiler named by `ACTIONC`
to time the library directly in both standalone modes. Supply a Bobs
executable to exercise its startup probe, silent mono path and stereo VBI.

```sh
python3 player.py --check
python3 test_player.py --module ../../../build/demos/unlimited-bobs-vbxe.xex
```

The [playback measurements](../../../docs/ATARI_POKEY_STREAM_IMPLEMENTATION_PLAN.md#qualification-results)
cover the original OBX, library and demo VBI. The SAP and standalone
XEX are separate playback exports.
