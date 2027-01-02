# Stereo POKEY stream player

The [Action! player](../../embedded/modules/atari/pokey/stream.act) plays
one packed, looping 50 Hz stream. [Spaceship 505](../../samples/music/spaceship-505/README.md)
shows how to import the song and call the player. The caller owns the VBI.
Keep the code in writable RAM and both code and data mapped during playback.
`Tick` clobbers A, X, Y and flags and uses no zero-page workspace.

## Generate a song module

Run the packer from the repository root with Python 3.9 or later.

```sh
python3 tools/pokey-stream/pack.py samples/music/spaceship-505/stereo.z \
  samples/music/spaceship505.act --module MUSIC.SPACESHIP505 \
  --credit 'Spaceship 505 by Zzzax (Sebastiaan Lentfert).' --check
```

Omit `--check` to write the module. Supply raw frames or a zlib-compressed
file with the extension `.z`. Each frame must contain exactly 11 bytes.

| Bytes | Registers in order |
| --- | --- |
| 0–2 | Left AUDF1, AUDF2, AUDC2 |
| 3–5 | Right AUDF1, AUDF2, AUDC2 |
| 6–10 | Shared AUDCTL, AUDF3, AUDC3, AUDF4, AUDC4 |

Both AUDC1 registers stay silent. Other register layouts need conversion
before packing. The song must contain 1 to 255 complete 96-tick positions.
The packer never pads a partial position.

## Packed representation

The public `Stream` descriptor holds a position count and 26 little-endian
addresses. Each pair points to separate low and high address tables.

| Offset | Tables |
| --- | --- |
| 0 | Position count in one byte |
| 1–44 | One address pair per column in frame order |
| 45–48 | Sequence dictionary for columns 0–5 |
| 49–52 | Sequence dictionary for columns 6–10 |

Once per position the player looks up an eight-step pattern per column.
Each step selects a 12-byte sequence by its one-byte dictionary index.
Each dictionary supports up to 256 unique sequences. The compiler resolves
all addresses when placing the private tables. `Init` binds them directly
into the load instructions, so normal playback never reads the descriptor.

## Focused checks

Run `python3 tools/pokey-stream/test_pack.py` for packing and text checks.
With py65 installed, run `python3 tools/pokey-stream/test_playback.py` for
mono and stereo detection, stream switching, restarts and relocation.
It uses `target/release/actionc` by default. Set `ACTIONC` to select another
compiler. Both Atari compiler modes use the standalone runtime.
