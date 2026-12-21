"""Feed joystick samples to an intact XEX in Atari800. Leave collisions live."""

import os
import re
import select
import subprocess
import tempfile
import time
from pathlib import Path
from check import ROOT, BUILD, symbols


class Atari:
    def __init__(self, stem):
        self.dir = tempfile.TemporaryDirectory(dir=BUILD)
        self.work = Path(self.dir.name)
        (self.work / "config").write_text(
            "Atari 800 Emulator, Version 7.0.0\nCARTRIDGE_FILENAME=\nCARTRIDGE_TYPE=0\n"
        )
        listing = (BUILD / (stem + ".asm")).read_text()
        self.addr = symbols(listing, 0)
        for key, p in re.findall(r"^; ===== DATA (\S+) \$([0-9A-F]{4})", listing, re.M):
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
            value("MACHINE.missed"),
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


def controlled(atari, stick, fire=0):
    # Control the independent random input, leaving the GTIA contact byte intact.
    atari.command(f"C {atari.addr['MACHINE_keys'] + 3:04x} 00")
    atari.run(stick, 1, fire)


def room_one():
    from replay import route

    with Atari("original") as atari:
        for tick in range(306):
            controlled(atari, 8 if tick < 294 else 1)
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


if __name__ == "__main__":
    import sys

    practice()
    if "--original" in sys.argv:
        room_one()
