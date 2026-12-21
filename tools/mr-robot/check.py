"""Run the production Action! modules against the local Atari disk in py65."""

import argparse
import re
import subprocess
from pathlib import Path

from pack import BUILD, ROOT, audit

SAMPLE = ROOT / "samples/mr-robot"


def symbols(listing, end):
    """The first uninitialized record array may be labelled at segment end."""
    out = {}
    pending = []
    for line in listing.splitlines():
        if line.startswith("; ===== PROC "):
            name, address = line.split()[3:5]
            out[name] = int(address[1:5], 16)
        if line.startswith("global_"):
            name = line[7:].split()[0].rstrip(":")
            if line.endswith(":"):
                pending.append(name)
            else:
                value = int(line.rsplit("$", 1)[1], 16)
                out[name] = value + (0x3000 if "ACTIONC_ORIGIN" in line else 0)
        if pending and (match := re.search(r"; \$([\dA-F]{4}):", line)):
            for label in pending:
                out[label] = int(match[1], 16)
            pending.clear()
    for label in pending:
        out[label] = end
    return out


class Driver:
    def __init__(self, pack):
        target = BUILD / "driver"
        subprocess.run(
            [
                ROOT / "target/release/actionc",
                "--mode",
                "mir6502",
                "--runtime",
                "standalone",
                "--origin",
                "0x3000",
                "--module-path",
                SAMPLE,
                "--module-path",
                pack,
                "--listing",
                target.with_suffix(".asm"),
                "-o",
                target.with_suffix(".xex"),
                Path(__file__).with_name("test.act"),
            ],
            check=True,
        )
        raw = target.with_suffix(".xex").read_bytes()
        end = audit.word(raw, 4) + 1
        audit.check(
            end - 0x3000 == len(raw) - 12 and raw[-6:-2] == b"\xe2\x02\xe3\x02",
            "Unexpected XEX",
        )
        self.ram = bytearray(65536)
        self.ram[0x3000:end] = raw[6:-6]
        self.cpu = audit.MPU(memory=self.ram, pc=audit.word(raw, len(raw) - 2))
        listing = target.with_suffix(".asm").read_text()
        self.addr = symbols(listing, end)
        audit.check(
            self.addr == symbols(listing.replace("\n", "\r\n"), end), "CRLF mismatch"
        )

    def until(self, name):
        dest = self.addr[name]
        for _ in range(500000):
            self.cpu.step()
            if self.cpu.pc == dest:
                return
        raise RuntimeError(f"Did not reach {name} from ${self.cpu.pc:04x}")

    def byte(self, name):
        return self.ram[self.addr[name]]

    def word(self, name):
        return audit.word(self.ram, self.addr[name])

    def grid(self):
        start = self.word("ROOM_cells")
        return self.ram[start : start + 800]


def compare(game, routes):
    driver = Driver(BUILD / "original")
    for index in range(22):
        ref = game.copy()
        ref[0xBF] = index
        cpu = audit.MPU(memory=ref, pc=0x80BA)
        audit.run_to(cpu, 0x9C23)
        driver.ram[driver.addr["DRIVER_index"]] = index
        driver.until("ROOM.IndexMarkers")

        def same(value, expected, what, number=index + 1):
            audit.check(value == expected, f"Room {number} {what} mismatch")

        same(driver.grid(), ref[0x4C04 : 0x4C04 + 800], "expansion")
        audit.run_to(cpu, 0x7F7C)
        driver.until("DRIVER.Done")
        same(driver.byte("DRIVER_result"), 0, "status")
        same(driver.grid(), ref[0x4C04 : 0x4C04 + 800], "terrain")
        same(driver.word("ROOM_spawn"), audit.word(ref, 0x5410), "start")
        same(driver.word("ROOM_remaining"), ref[0x5412], "lights")
        for group, count, table in (
            ("enemies", 0x4067, "foes"),
            ("portals", 0x4028, "pads"),
        ):
            same(driver.byte("ROOM_" + group), ref[count], group)
            for i in range(ref[count]):
                pos = driver.addr["ROOM_" + table] + 2 * i
                x, y = driver.ram[pos : pos + 2]
                if table == "foes":
                    same(
                        (4 * x, 2 * (y - 1)), (ref[0x4084 + i], ref[0x408C + i]), table
                    )
                else:
                    same((x, y), (ref[0x4020 + i], ref[0x4024 + i]), table)
        if ref[0x4028]:
            driver.ram[driver.addr["DRIVER_command"]] = 2
            for prev in range(4):
                for i in range(4):
                    selector = audit.MPU(memory=ref.copy(), pc=0x8B0A)
                    for key, address, value in [
                        ("previous", 0x4028, prev),
                        ("x", 0xAD, ref[0x4020 + i]),
                        ("y", 0xAE, ref[0x4024 + i]),
                    ]:
                        selector.memory[address] = value
                        driver.ram[driver.addr["DRIVER_" + key]] = value
                    audit.run_to(selector, 0x8B4F)
                    driver.until("DRIVER.Done")
                    same(
                        driver.byte("DRIVER_result"),
                        selector.memory[0x4028],
                        "transporter",
                    )
            driver.ram[driver.addr["DRIVER_command"]] = 0
    print("22 rooms matched, including 17,600 expanded cells and ordered slots")
    from replay import movements, route, trace

    movements(driver, game)
    if routes:
        for room in range(1, 23):
            steps = route(room)
            result = trace(driver, game, room, steps, complete=True)
            audit.check(result == 1, f"Room {room} did not clear")
            print(
                f"Room {room} matched through completion ({len(steps)} inputs)",
                flush=True,
            )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("disk", type=Path)
    parser.add_argument(
        "--routes", action="store_true", help="compare all 22 complete replays"
    )
    args = parser.parse_args()
    compare(audit.relocate(audit.read_game(args.disk)), args.routes)
