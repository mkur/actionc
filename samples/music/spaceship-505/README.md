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

The song loops after 8,160 music ticks, about 2 minutes 44 seconds on PAL.
All three versions play the same sequence of POKEY register values.
The compact player has a different memory layout and entry points from
the SAP player.

## Embed the compact player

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
by five shared bytes for AUDCTL, AUDF3, AUDC3, AUDF4 and AUDC4. The
host-side [generator](player.py) packs those columns into dictionaries
of 12-tick sequences and eight-step patterns. The Atari reads these
tables directly.

From this directory, rebuild the compact segment with Python 3.

```sh
python3 player.py
```

With py65 installed, run the [regression test](test_player.py) to compare
the checked-in OBX with the generator output and verify the writes to
both chips over two loops on PAL and NTSC.

```sh
python3 test_player.py
```

Measured PAL playback takes 149 to 567 CPU cycles per call, averaging
172.17 cycles including JSR and RTS. This excludes the OS interrupt
handler and DMA. The SAP and standalone XEX are separate playback
exports. The generator rebuilds only the OBX.
