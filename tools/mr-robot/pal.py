"""Feed joystick samples to an intact XEX in Atari800. Leave collisions live."""

import os
import re
import select
import subprocess
import tempfile
import time
from pathlib import Path

from check import BUILD, ROOT, symbols
from replay import MOTION_OFFSET, TELEPORTING, WALKING, motion


class Atari:
    def __init__(self, stem, *, title=False):
        self.title = title
        self.dir = tempfile.TemporaryDirectory(dir=BUILD)
        self.work = Path(self.dir.name)
        (self.work / "config").write_text(
            "Atari 800 Emulator, Version 7.0.0\nCARTRIDGE_FILENAME=\nCARTRIDGE_TYPE=0\n"
        )
        listing = (BUILD / (stem + ".asm")).read_text()
        self.addr = symbols(listing, 0)
        # The 64 CARD addresses in MACHINE.bitmap follow the loaded bytes.
        # A check of the XEX length alone misses a collision with WorkFont.
        bitmap_end = self.addr["MACHINE_bitmap"] + 64 * 2
        if bitmap_end > 0x9800:
            raise AssertionError(f"MACHINE.bitmap reaches ${bitmap_end - 1:04X}, past $97FF")
        for key, p in re.findall(
            r"^; ===== DATA (\S+) \$([0-9A-F]{4})", listing, re.MULTILINE
        ):
            self.addr[key] = int(p, 16)
        self.bp = (
            int(re.search(r"PROC MACHINE.Sample .{7}\$(....)", listing)[1], 16) - 1
        )
        args = [
            "atari800",
            "-config",
            "config",
            "-no-autosave-config",
            "-xl",
            "-pal",
            "-nobasic",
            "-xl-rev",
            "custom",
            "-xlxe_rom",
            ROOT / "roms/altirraos-xl.rom",
            "-no-video-accel",
            "-nosound",
            "-turbo",
            "-refresh",
            "1",
            "-bpc",
            f"{self.bp:04x}",
            "-run",
            BUILD / (stem + ".xex"),
        ]
        self.proc = subprocess.Popen(
            args,
            cwd=self.work,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            env={**os.environ, "SDL_VIDEODRIVER": "dummy"},
        )

    def __enter__(self):
        try:
            self.wait()
            if not self.title:
                self.press_fire()
            return self
        except BaseException:
            self.close()
            raise

    def close(self):
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait(timeout=3)
        self.dir.cleanup()

    def __exit__(self, *args):
        self.close()

    def wait(self, pattern=None):
        data = bytearray()
        deadline = time.monotonic() + 6
        if not pattern:
            pattern = rf"PC={self.bp:04X}: [^\n]*\n".encode()
        while (
            len(data) < 65536
            and select.select(
                [self.proc.stdout], [], [], max(0, deadline - time.monotonic())
            )[0]
        ):
            chunk = os.read(self.proc.stdout.fileno(), 4096)
            if not chunk:
                break
            data.extend(chunk)
            if re.search(pattern, data):
                return bytes(data)
        raise RuntimeError(f"Atari800 did not reach {pattern}: {data[-500:]!r}")

    def command(self, text):
        self.proc.stdin.write((text + "\n").encode())
        self.proc.stdin.flush()

    def scanline(self, line):
        self.command(f"BLINE {line}\nG\nCONT")
        self.wait(rf"\s{line}\s+\d+ A=.* PC=[0-9A-F]{{4}}: [^\n]*\n".encode())

    def read(self, addr, size):
        self.command(f"WRITE {addr:04x} {addr + size - 1:04x} mem.bin")
        self.wait(rb"Wrote [^\n]*\n")
        return (self.work / "mem.bin").read_bytes()

    def run(self, stick, frames=1, fire=0):
        p = self.addr["MACHINE_input"]
        for _ in range(frames):
            self.command(f"C {p:04x} {stick:02x} {fire:02x}\nG\nCONT")
            self.wait()

    def press_fire(self):
        self.run(0, fire=1)
        self.run(0)

    def motion(self):
        return motion(self.read(self.addr["PLAY_robot"], MOTION_OFFSET + 2))

    def state(self):
        data = self.read(0x3000, 0x7000)

        def value(name, size=1):
            p = self.addr[name] - 0x3000
            return int.from_bytes(data[p : p + size], "little")

        p = self.addr["PLAY_robot"] - 0x3000
        return (
            value("MAIN.Main.index") + 1,
            data[p],
            data[p + 2],
            value("ROOM_remaining", 2),
            value("MACHINE.missed", 2),
        )


def title_screen(stem):
    with Atari(stem, title=True) as atari:
        def check_room(level):
            digits = bytes(c + 32 for c in f"{level:02}".encode())
            if atari.read(0xA2A8 + 12, 2) != digits:
                raise AssertionError(f"Expected room {level} on the title")

        def console(button):
            atari.command(f"C {atari.addr['MACHINE_console']:04x} {button:02x}")
            atari.run(0)

        if stem == "atari":
            title = (BUILD / "graphics/title.bin").read_bytes()
            if atari.read(0xA000, 11 * 40) != title[:11 * 40]:
                raise AssertionError("Title logo differs from the original screen")
        check_room(1)
        robot = atari.read(atari.addr["MACHINE_walker"], 1)
        atari.run(4, 17)
        check_room(22)
        if robot == atari.read(atari.addr["MACHINE_walker"], 1):
            raise AssertionError("Title robot did not walk")
        atari.run(4)
        check_room(21)
        atari.run(8)
        check_room(22)
        atari.run(0)
        console(5)
        console(5)
        check_room(1)
        console(7)
        atari.run(4)
        check_room(22)
        if stem == "atari":
            console(6)
            console(7)
        else:
            atari.run(0, 3, 1)
            check_room(22)
            atari.run(0)
        if atari.state() != (22, 68, 72, 64, 0):
            raise AssertionError(("Starting room", atari.state()))
        if atari.read(0x0230, 2) != b"\x50\xa3" or atari.read(0x02F4, 1) != b"\xa4":
            raise AssertionError("Title display list or font survived room entry")
    print("PAL title, wraparound, held input and direct start in room 22 passed")


def practice():
    with Atari("game") as atari:
        for stick, frames, expected in [
            (8, 302, (1, 155, 152, 14, 0)),
            (4, 115, (1, 98, 152, 14, 0)),
            (1, 60, (1, 99, 96, 13, 0)),
            (4, 96, (1, 51, 96, 2, 0)),
            (8, 120, (1, 11, 152, 50, 0)),
        ]:
            atari.run(stick, frames)
            state = atari.state()
            if state != expected:
                raise AssertionError((state, expected))
            ptr = int.from_bytes(atari.read(atari.addr["ROOM_cells"], 2), "little")
            if atari.read(ptr, 800) != atari.read(0xA000, 800):
                raise AssertionError("terrain redraw")
        print("PAL practice route completed and restarted")


def controlled(atari, stick, fire=0, decision=0):
    # Control the independent random input, leaving the GTIA contact byte intact.
    atari.command(f"C {atari.addr['MACHINE_input'] + 3:04x} {decision:02x}")
    atari.run(stick, 1, fire)


def pause_and_redraw():
    # Synthetic display cases are separate from replays with live actors.
    with Atari("game") as atari:
        addr = atari.addr
        before = atari.state()
        select_button = f"C {addr['MACHINE_console']:04x} 05"
        atari.command(select_button)
        atari.run(0)
        atari.run(8, 10, 1)
        if atari.state() != before or atari.read(addr["PLAY_tick"], 1)[0]:
            raise AssertionError("Pause advanced play")
        redraw(atari)
        atari.command(select_button)
        atari.run(0, 1, 1)
        if atari.motion()[0] != WALKING or atari.state()[3] != 51:
            raise AssertionError("Resume created a fire edge")
        redraw(atari)
    with Atari("game") as atari:
        # Two sparks overlap, one clips on the right, one covers a changing light.
        # For a color-space character the high bit must not select PM memory.
        grid = int.from_bytes(atari.read(atari.addr["ROOM_cells"], 2), "little")
        atari.command(f"C {grid + 130:04x} 90")
        atari.command("C A880 FF FF FF FF FF FF FF FF")
        base = atari.addr["PLAY_bots"]
        for i, (x, y) in enumerate([(40, 6), (41, 6), (156, 36), (4, 36)]):
            atari.command(f"C {base + 7 * i:04x} {x:02x} {y:02x} 01 00 00 00 00")
        atari.run(0)
        if not redraw(atari):
            raise AssertionError("Expected overlapping sparks")
        for i in [0, 3]:
            atari.command(f"C {base + 7 * i + 2:04x} 00")
        atari.run(0)
        if redraw(atari) or atari.state()[3] != 51:
            raise AssertionError("Stale enemy or light")
    print("PAL pause, held fire, overlap, terrain restoration and clipping passed")


def collide(atari, frames=306):
    for tick in range(frames):
        controlled(atari, 8 if tick < 294 else 1)


def check_ending(atari):
    """Compare the live screen and animated bomb glyph with the raw disk extracts."""
    assets = BUILD / "graphics"
    ending = (assets / "ending.bin").read_bytes()
    bomb = (assets / "tiles.bin").read_bytes()[19 * 8 : 20 * 8]
    frames = (assets / "animations.bin").read_bytes()
    previous = 0
    for tick in (0, 75, 76, 80, 84, 88, 150, 151, 155, 159, 163, 224):
        atari.run(0, tick - previous)
        previous = tick
        expected = bomb
        if tick >= 76:
            tile, start = (9, 76) if tick < 151 else (10, 151)
            phase = ((tick - start) // 4) % 4
            offset = (tile - 1) * 32 + phase * 8
            expected = frames[offset : offset + 8]
        if atari.read(0xA000, 800) != ending or atari.read(0x9898, 8) != expected:
            raise AssertionError(f"Ending picture differs at tick {tick}")
        if atari.read(0xA498, 8) != bomb:
            raise AssertionError("Ending changed the gameplay font")


def restart(stem):
    with Atari(stem) as atari:
        addr = atari.addr
        for remaining in [3, 2, 1, 0, 0]:
            # The taller Datamost robot touches the enemy four ticks earlier.
            collide(atari, 302 if stem == "atari" else 306)
            if atari.read(addr["PLAY_lives"], 1)[0] != remaining:
                raise AssertionError("Unexpected reserves after death")
        if (
            atari.read(0x022F, 1) != b"\x22"
            or atari.read(0x02F4, 1) != b"\x98"
            or any(atari.read(0xAB00, 1280))
            or set(atari.read(0xA000, 800)) != {0, 19}
        ):
            raise AssertionError("The ending must replace the room and sprites")
        # Five passes over the same 37 lights earn 1,850 points.
        status = b" GAME OVER  PTS 001850    FIRE TO SKIP  "
        if atari.read(0xA320, 40) != bytes(c + 32 for c in status):
            raise AssertionError("Missing game over message, final score or prompt")
        if stem == "atari":
            check_ending(atari)
            atari.run(0)  # The last blast frame returns directly to the title.
        else:
            atari.run(0, 80)
            atari.run(0, 5, fire=1)  # Hold the skip through the title transition.
            atari.run(0)
        if atari.read(0xA2A8 + 6, 4) != bytes(c + 32 for c in b"ROOM"):
            raise AssertionError("Game over did not return to the title")
        atari.press_fire()
        if (
            atari.state() != (1, 4, 152, 110, 0)
            or atari.read(0x02F4, 1) != b"\xa4"
            or atari.read(addr["PLAY_lives"], 1)[0] != 4
            or any(atari.read(addr["PLAY_score"], 2))
            or any(atari.read(addr["PLAY_thousands"], 2))
        ):
            raise AssertionError("Game over did not reset the session")
    print("PAL game over and restart passed")


def room_one():
    from replay import route

    with Atari("original") as atari:
        collide(atari)
        if (
            atari.state() != (1, 4, 152, 110, 0)
            or atari.read(atari.addr["PLAY_lives"], 1)[0] != 3
        ):
            raise AssertionError("Expected collision with slot 1 and a fresh room")
        steps = route(1)
        for i, (stick, fire, _, _) in enumerate(steps):
            if i == len(steps) - 1 and atari.state()[-1]:
                raise AssertionError("Missed PAL deadline")
            controlled(atari, stick, fire)
        if atari.state()[0] != 2:
            raise AssertionError(atari.state())
        print(f"PAL death, retry and room 1 completion in {len(steps)} ticks")


def redraw(atari, enemies=None):
    """Reconstruct visible character bytes from the logical grid and actor positions."""
    memory = bytes(0x3000) + atari.read(0x3000, 0x7800)
    addr = atari.addr
    grid = int.from_bytes(memory[addr["ROOM_cells"] : addr["ROOM_cells"] + 2], "little")
    codes = bytearray(memory[grid : grid + 800])
    bounce = memory[addr["PLAY_bounce"]]
    if bounce:
        # The Atari routine at $8BBE draws these five codes on the screen
        # and leaves the collision grid flat. The outer two never move.
        center = addr["PLAY_springCenter"]
        x, y = memory[center : center + 2]
        start = y * 40 + x - 2
        if codes[start : start + 5] != bytes([25] * 5):
            raise AssertionError("Trampoline animation changed the collision surface")
        shape = min(8 - bounce, bounce - 1)
        side, middle = [(25, 25), (28, 28), (28, 29), (29, 31)][shape]
        codes[start : start + 5] = bytes([25, side, middle, side, 25])

    def glyph(code):
        start = 0xA400 + (code & 127) * 8
        return bytearray(memory[start : start + 8])

    if enemies is None:
        ptr = addr["ARTWORK_spark"]
        spark = int.from_bytes(memory[ptr : ptr + 2], "little")
    pixels = {}
    overlapping = False
    for i in range(4):
        base = addr["PLAY_bots"] + i * 7
        x, y, alive = memory[base : base + 3]
        if not alive:
            continue
        if enemies is not None:
            frame = 4 + y % 2 if memory[base + 5] else x % 4
        for line in range(2):
            for column in range(2 if enemies is None else 3):
                r = y // 2 + line
                c = x // 4 + column
                if r >= 20 or c >= 40:
                    continue
                cell = r * 40 + c
                if cell in pixels:
                    overlapping = True
                data = pixels.setdefault(cell, glyph(0 if codes[cell] == 0x90 else codes[cell]))
                for k in range(8):
                    if enemies is not None:
                        data[k] |= enemies[48 * frame + 24 * line + 8 * column + k]
                        continue
                    src = line * 8 + k - 2 - (y % 2) * 4
                    if 0 <= src < 10:
                        shape = memory[spark + src]
                        data[k] |= (shape << 8) >> (
                            2 * (x % 4) + 8 * (1 - column)
                        ) & 255
                codes[cell] = 40 + i * 6 + line * 3 + column
    for cell, code in enumerate(codes):
        actual = memory[0xA000 + cell]
        if actual != code or (cell in pixels and glyph(actual) != pixels[cell]):
            raise AssertionError(
                f"Redraw mismatch at ({cell % 40}, {cell // 40}), got {actual}, expected {code}"
            )
    return overlapping


def trampoline(stem):
    """Room 5's first jump lands on the right edge of one of seven mats."""
    from replay import route

    original = stem == "atari"
    enemies = (BUILD / "graphics/enemies.bin").read_bytes() if original else None
    with Atari(stem, title=True) as atari:
        for _ in range(4):
            atari.run(8)
            atari.run(0)
        atari.press_fire()
        font = 0xA400 + 25 * 8
        glyphs = atari.read(font, 7 * 8)
        if original and glyphs != (BUILD / "graphics/tiles.bin").read_bytes()[200:256]:
            raise AssertionError("Unexpected trampoline glyphs")
        for tick, (stick, fire, _, decision) in enumerate(route(5)[:60], 1):
            controlled(atari, stick, fire, decision)
            if tick < 51:
                continue
            # $4804 in the supplied game first bends on tick 53 and is flat by 59.
            if atari.read(font, len(glyphs)) != glyphs:
                raise AssertionError(f"Shared trampoline font changed on tick {tick}")
            bounce = atari.read(atari.addr["PLAY_bounce"], 1)[0]
            if bounce != (60 - tick if 52 <= tick <= 59 else 0):
                raise AssertionError(f"Unexpected bounce timer {bounce} on tick {tick}")
            if bounce and atari.read(atari.addr["PLAY_springCenter"], 2) != bytes([31, 15]):
                raise AssertionError("Wrong trampoline selected")
            redraw(atari, enemies)
    print("PAL trampoline flex, neighboring mats and recovery passed")


def bot_scanout(stem, enemies=None):
    """Room 1's top bot moves on tick 3 while ANTIC fetches its two rows."""
    with Atari(stem) as atari:
        atari.run(0, 2)
        redraw(atari, enemies)

        def display():
            return atari.read(0xA000, 800), atari.read(0xA400 + 40 * 8, 24 * 8)

        before = display()
        # A check at the next input sample alone misses a temporary erasure.
        for line in (64, 72, 199):
            atari.scanline(line)
            if display() != before:
                raise AssertionError(f"Live bot display changed at scanline {line}")

        # A scanline outside the PAL frame disables the monitor breakpoint.
        atari.command("BLINE 1000\nG\nCONT")
        atari.wait()
        redraw(atari, enemies)
        if display() == before:
            raise AssertionError("Missing bot update after scanout")
    print("PAL bot codes and glyphs stayed stable during scanout")


def row_palette():
    """Check the live playfield and status colors across vertical blank."""
    colors = bytes.fromhex("3c 2a 2a 3a 4a 5a 6a 7a 8a 9a aa ba ca da ea fa 2a 2a 2a 3a")
    with Atari("atari") as atari:
        def check_colors(line, platform, background):
            atari.scanline(line)
            atari.command("GTIA")
            registers = atari.wait(rb"PRIOR= *[0-9A-F]{2}")
            if not re.search(rb"PRIOR= *11\b", registers):
                raise AssertionError(f"Expected fifth-player priority $11 on line {line}")
            # GTIA ignores bit zero of the original's $0F white for both colors.
            expected = (platform, 0x0E, background, 0x0E)
            for index, value in enumerate(expected):
                if f"COLPF{index}={value:02X}".encode() not in registers:
                    raise AssertionError(f"Expected COLPF{index}=${value:02X} on line {line}")

        if int.from_bytes(atari.read(0x0200, 2), "little") != atari.addr["ARTWORK.RowDli"]:
            raise AssertionError("Missing display list interrupt vector")
        opcodes = atari.read(0xA354, 22)
        for row, color in enumerate(colors):
            change = row + 1 < len(colors) and colors[row + 1] != color
            opcode = opcodes[0 if row == 0 else row + 2]
            if bool(opcode & 0x80) != change:
                raise AssertionError(f"Unexpected DLI flag on row {row}")
            check_colors(41 + 8 * row, color, 0x98)

        # Mode 2 reuses the playfield's blue COLPF2 for its background.
        check_colors(199, colors[-1], 0x98)
        check_colors(208, colors[-1], 0)
        check_colors(215, colors[-1], 0)
        atari.command("BLINE 1000\nG\nCONT")
        atari.wait()
        check_colors(41, colors[0], 0x98)
    print("PAL playfield and missile colors, black status background and VBI restore passed")


def shield_animation(shield):
    """Check both halves at rest, through a jump and during the final flashes."""
    with Atari("atari") as atari:
        atari.command(f"C {atari.addr['PLAY_shield']:04x} ff")
        right, left = set(), set()
        for timer in range(255, 1, -1):
            controlled(atari, 0, fire=int(timer == 100))
            top = 42 + atari.state()[2] - 29
            pixels = atari.read(0xAE00, 512)
            mask = b"".join(
                (bytes(top) + half).ljust(256, b"\0") for half in (shield[:30], shield[30:])
            )
            if any(bits & ~allowed for bits, allowed in zip(pixels, mask)):
                raise AssertionError(f"Shield outside its mask at timer {timer}")
            if timer > 100:
                right.add(pixels[:256])
                left.add(pixels[256:])
            color = 0x9A if timer >= 60 or timer & 8 else 0
            if atari.read(0x02C2, 2) != bytes([color, color]):
                raise AssertionError(f"Shield flash mismatch at timer {timer}")
        if min(len(right), len(left)) < 100:
            raise AssertionError("Expected both shield halves to sparkle while idle")
        controlled(atari, 0)
        if any(atari.read(0xAE00, 512)):
            raise AssertionError("Shield still present after expiry")
    print("PAL shield animation, expiry flash and removal passed")


def original_graphics():
    """Compare live video RAM with the raw extracts, independent of the generated module."""
    from replay import route

    def asset(name):
        return (BUILD / "graphics" / (name + ".bin")).read_bytes()

    tiles, text, animations = map(asset, ("tiles", "text", "animations"))
    robot, climb, enemies = map(asset, ("robot", "climb", "enemies"))
    row_palette()
    bot_scanout("atari", enemies)
    shield_animation(asset("shield"))
    with Atari("atari") as atari:
        if (
            atari.read(0xA460, 28 * 8) != tiles[96:320]
            or atari.read(0xA680, 80) != text[264:344]
            or atari.read(0xA708, 208) != text[8:216]
        ):
            raise AssertionError("Original terrain or HUD font mismatch")
        # The floor starts on line 40 + 19 * 8 in the first room.
        if len(atari.read(0xAC00, 256).rstrip(b"\0")) != 192:
            raise AssertionError("The robot's feet must touch the starting platform")
        missiles = bytearray(256)
        bots = atari.read(atari.addr["PLAY_bots"], 4 * 7)
        for slot in range(4):
            # The original missile ends eight lines below the player origin.
            bottom = 42 + 8 + 4 * bots[7 * slot + 1]
            for line in range(bottom - 3, bottom + 1):
                missiles[line] |= 1 << (2 * slot)
        if atari.read(0xAB00, 256) != missiles:
            raise AssertionError("Room 1 missile positions differ from the original")
        poses = set()
        for i, (stick, fire, _, decision) in enumerate(route(1)):
            if i < 16 or i % 25 == 0:
                phase = ((i + 1) // 4) % 4
                expected = b"".join(animations[p : p + 8] for p in range(8 * phase, 352, 32))
                if atari.read(0xA408, 88) != expected:
                    raise AssertionError(f"Animation mismatch at tick {i}")
                pose = atari.read(atari.addr["ARTWORK_oldPose"], 1)[0]
                poses.add(pose)
                if pose < 18:
                    start = 58 * pose
                    body = b"\0" + robot[start : start + 29]
                    trim = b"\0" + robot[start + 29 : start + 58]
                else:
                    start = 30 * (pose - 18)
                    body = climb[start : start + 30]
                    trim = bytes(30)
                top = 42 + atari.state()[2] - 29
                for address, shape in ((0xAC00, body), (0xAD00, trim)):
                    if atari.read(address, 256) != (bytes(top) + shape).ljust(256, b"\0"):
                        raise AssertionError(f"Player plane mismatch at tick {i}")
                redraw(atari, enemies)
            controlled(atari, stick, fire, decision)
        if atari.state()[0] != 2 or not {0, 1, 18, 19}.issubset(poses):
            raise AssertionError((atari.state(), poses))
        print("PAL original graphics, animation, walk, climb and room 1 completion passed")


def progression(use_atari_art=False):
    import csv
    import sys

    from replay import route

    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(
        [
            "room",
            "frames",
            "score",
            "reserves",
            "peak_vcount",
            "missed",
            "redraws",
            "overlaps",
        ]
    )
    enemies = (BUILD / "graphics/enemies.bin").read_bytes() if use_atari_art else None
    with Atari("atari" if use_atari_art else "original") as atari:

        def value(name, size=1):
            return int.from_bytes(atari.read(atari.addr[name], size), "little")

        for room in range(1, 23):
            frames = checks = overlaps = 0
            steps = route(room, original_graphics=use_atari_art)
            for i, (stick, fire, _, decision) in enumerate(steps, 1):
                if i % 100 == 1 or i == len(steps):
                    overlaps += redraw(atari, enemies)
                    checks += 1
                if i == len(steps):
                    missed = value("MACHINE_missed", 2)
                    peak = value("MACHINE_worst")
                controlled(atari, stick, fire, decision)
                frames += 1
                if fire:
                    tag, payload = atari.motion()
                    ticks_left = payload if tag == TELEPORTING else 0
                    for _ in range(ticks_left):
                        controlled(atari, 0, 0, decision)
                    frames += ticks_left
            state = atari.state()
            if state[0] != room % 22 + 1:
                raise AssertionError((room, state))
            score = value("PLAY_thousands", 2) * 1000 + value("PLAY_score", 2)
            writer.writerow(
                [
                    room,
                    frames,
                    score,
                    value("PLAY_lives"),
                    peak,
                    missed,
                    checks,
                    overlaps,
                ]
            )
            sys.stdout.flush()
            if missed:
                raise AssertionError(f"Room {room} missed {missed} PAL frames")


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--original", action="store_true")
    parser.add_argument("--original-graphics", action="store_true")
    parser.add_argument("--progression", action="store_true")
    args = parser.parse_args()
    if args.progression:
        progression(args.original_graphics)
    elif args.original_graphics:
        title_screen("atari")
        trampoline("atari")
        original_graphics()
        restart("atari")
    else:
        practice()
        pause_and_redraw()
        if args.original:
            title_screen("original")
            trampoline("original")
            bot_scanout("original")
            room_one()
            restart("original")
