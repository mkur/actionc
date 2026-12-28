# Mr. Robot graphics

Run [graphics.py](graphics.py) from the repository root with the
[sample's Python environment](../../samples/mr-robot/README.md#play-the-22-atari-rooms)
(Python 3.10+ and `py65==1.2.0`).

```sh
py=build/mr-robot/.venv/bin/python
"$py" tools/mr-robot/graphics.py
"$py" tools/mr-robot/graphics.py --check
"$py" tools/mr-robot/test_graphics.py
```

The script defaults to the Datamost ATR in [corpora/mr-robot/atr](../../corpora/mr-robot/atr).
An optional disk path must contain the same verified `MRROBOT.COM`.
The [existing loader](../../docs/benchmarks/6502-mr-robot-feasibility/audit.py)
checks the program digest and runs the Atari relocation code before extraction.
Use `-o DIR` to change the output directory from `build/mr-robot/graphics/`.
Use `--check` to compare the expected files without writing them.
To play with these graphics and DLI row colors, run `./samples/mr-robot/run.sh`.
The launcher generates the gameplay arrays in `atariart.act` and selects
[the Atari artwork module](../../samples/mr-robot/atari/artwork.act).
The extractor packs each robot pose into two bottom-aligned 30-row planes
and groups tile animations by phase. The binary extracts below retain
their original layouts.

## Binary layouts

All addresses refer to relocated Atari RAM. The first two files include
the smaller assets listed directly below them. Each glyph has eight scanlines
in top-to-bottom order with the leftmost pixel in the high bits.

| File | Source | Layout |
|---|---|---|
| `bank60.bin`, `bank64.bin` | `$6000`, `$6400` | Two 1,024-byte character banks before room setup |
| `tiles.bin` | `$6000` | Codes 0–44, four 2-bit ANTIC 4 pixels per scanline, including blank slots and editor markers |
| `text.bin` | `$6400` | Codes 0–44, including letters and digits at eight bits per scanline and title blocks |
| `enemies.bin` | `$6580` | Six 48-byte frames, each three glyphs across by two down in row order |
| `animations.bin` | `$66A0` | Codes 1–11, four consecutive glyphs per code in phase order |
| `cursor.bin` | `$8728` | Editor cursor with its original padding, 40 rows |
| `blast.bin` | `$88FA` | Robot hit by a blast, 28 rows |
| `climb.bin` | `$8916` | Two 30-row ladder poses |
| `shield.bin` | `$8952` | 30 rows each for P2 (right) and P3 (left), before random masking |
| `head-p1.bin`, `head-p0.bin` | `$898E`, `$89A8` | Two 13-row heads per player plane, right then left |
| `bodies.bin` | `$89C2` | Sixteen 16-row P0 bodies in storage order |

Three files contain assembled data.

- `robot.bin` follows the body pointers at `$97C0`. Nine right-facing
  slots precede nine left-facing slots, including the repeated poses.
  Each slot has 29 P0 bytes followed by 29 P1 bytes. Each player byte
  is eight one-bit pixels. P1 is clear below the head.
- `ending.bin` and `title.bin` are 40 × 20 screen codes decoded by the
  original game from the two records after the playable rooms. Render
  both in ANTIC 4 using `tiles.bin` for the ending and `text.bin` for the title.
  The generated `ATARIART.logo` keeps columns 7 through 33 of the first
  11 title rows. The game draws the conveyor and room selector below them.
  `ATARIART.ending` keeps columns 10 through 29 of rows 2–6 and 9–13.
  These 200 bytes contain all 124 bombs in **THE END**. The game restores
  the blank margins and animates the bombs by changing a single glyph.

The PNG sheets show the shapes at integer scale. Colors are illustrative.
The game varies playfield hues, blinks tile 7 and masks the shield with
random bits. The previews show the complete shapes and omit those effects.
