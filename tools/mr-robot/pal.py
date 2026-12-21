"""Feed joystick samples to an intact XEX in Atari800. Leave collisions live."""

import os
import re
import select
import subprocess
import tempfile
import time
from pathlib import Path

from check import BUILD, ROOT, symbols


class Atari:
    def __init__(self, stem):
        self.dir = tempfile.TemporaryDirectory(dir=BUILD)
        self.work = Path(self.dir.name)
        (self.work / "config").write_text(
            "Atari 800 Emulator, Version 7.0.0\nCARTRIDGE_FILENAME=\nCARTRIDGE_TYPE=0\n"
        )
        listing = (BUILD / (stem + ".asm")).read_text()
        self.addr = symbols(listing, 0)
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

    def read(self, addr, size):
        self.command(f"WRITE {addr:04x} {addr + size - 1:04x} mem.bin")
        self.wait(rb"Wrote [^\n]*\n")
        return (self.work / "mem.bin").read_bytes()

    def run(self, stick, frames=1, fire=0):
        p = self.addr["MACHINE_keys"]
        for _ in range(frames):
            self.command(f"C {p:04x} {stick:02x} {fire:02x}\nG\nCONT")
            self.wait()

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
    atari.command(f"C {atari.addr['MACHINE_keys'] + 3:04x} {decision:02x}")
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
        if atari.read(addr["PLAY_robot"] + 8, 1)[0] != 255 or atari.state()[3] != 51:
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


def collide(atari):
    for tick in range(306):
        controlled(atari, 8 if tick < 294 else 1)


def restart():
    with Atari("original") as atari:
        addr = atari.addr
        for remaining in [3, 2, 1, 0, 0]:
            collide(atari)
            if atari.read(addr["PLAY_lives"], 1)[0] != remaining:
                raise AssertionError("Unexpected reserves after death")
        if atari.read(0xA325, 9) != bytes(c + 32 for c in b"GAME OVER"):
            raise AssertionError("Missing game over message")
        atari.run(0)
        atari.run(0, 1, 1)
        atari.run(0)
        if (
            atari.state() != (1, 4, 152, 110, 0)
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


def redraw(atari):
    """Reconstruct visible character bytes from the logical grid and actor positions."""
    memory = bytes(0x3000) + atari.read(0x3000, 0x7800)
    addr = atari.addr
    grid = int.from_bytes(memory[addr["ROOM_cells"] : addr["ROOM_cells"] + 2], "little")
    codes = bytearray(memory[grid : grid + 800])

    def glyph(code):
        start = 0xA400 + (code & 127) * 8
        return bytearray(memory[start : start + 8])

    ptr = addr["MACHINE_spark"]
    spark = int.from_bytes(memory[ptr : ptr + 2], "little")
    pixels = {}
    overlapping = False
    for i in range(4):
        base = addr["PLAY_bots"] + i * 7
        x, y, alive = memory[base : base + 3]
        if not alive:
            continue
        for line in range(2):
            for column in range(2):
                r = y // 2 + line
                c = x // 4 + column
                if r >= 20 or c >= 40:
                    continue
                cell = r * 40 + c
                if cell in pixels:
                    overlapping = True
                data = pixels.setdefault(cell, glyph(codes[cell]))
                for k in range(8):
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


def progression():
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
    with Atari("original") as atari:

        def value(name, size=1):
            return int.from_bytes(atari.read(atari.addr[name], size), "little")

        for room in range(1, 23):
            frames = checks = overlaps = 0
            steps = route(room)
            for i, (stick, fire, _, decision) in enumerate(steps, 1):
                if i % 100 == 1 or i == len(steps):
                    overlaps += redraw(atari)
                    checks += 1
                if i == len(steps):
                    missed = value("MACHINE_missed", 2)
                    peak = value("MACHINE_worst")
                controlled(atari, stick, fire, decision)
                frames += 1
                if fire:
                    travel = value("PLAY_transit")
                    for _ in range(travel):
                        controlled(atari, 0, 0, decision)
                    frames += travel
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
    parser.add_argument("--progression", action="store_true")
    args = parser.parse_args()
    if args.progression:
        progression()
    else:
        practice()
        pause_and_redraw()
        if args.original:
            room_one()
            restart()
