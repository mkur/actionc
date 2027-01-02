"""Compare sampled movement with the supplied program, with controlled input."""

import struct

from pack import audit

# PLAY.Actor has four INTs and moveDir before the Motion tag and payload.
MOTION_OFFSET = 9
WALKING, JUMPING, TELEPORTING, RIDING_ELEVATOR = 1, 2, 6, 7


def motion(data, actor=0):
    tag, payload = struct.unpack_from("BB", data, actor + MOTION_OFFSET)
    audit.check(WALKING <= tag <= RIDING_ELEVATOR, f"Bad motion tag {tag}")
    return tag, payload


def voices(memory):
    """Compare POKEY control and pitch, ignoring stale dividers on silent channels."""
    return tuple(
        (memory[p], memory[p + 1]) if memory[p + 1] else None
        for p in range(0xD200, 0xD208, 2)
    )


class Original:
    def __init__(self, game, room):
        m = self.m = game.copy()
        m[0xBF] = room - 1
        m[0xD01F] = m[0x600] = 7
        m[0xD010] = 1
        m[0x278] = 15
        self.cpu = audit.MPU(memory=m, pc=0x8016 if room == 1 else 0x80BA)
        audit.run_to(self.cpu, 0x7F7C)

    def advance(self, stick, fire, hits=0, random=0):
        m = self.m
        self.teleport_audio = []
        m[0x278] = stick ^ 15
        m[0xD010] = 1 - fire
        m[0xD20A] = random
        c = self.cpu
        c.step()
        for _ in range(500000):
            if c.pc == 0x7F7C:
                return 0
            if c.pc == 0x805B:
                return 2
            if c.pc in (0x8CAC, 0x8072):
                return 1
            if c.pc == 0x800A:
                m[0xD5] = (m[0xD5] + 1) % 256
            if c.pc == 0x8011:
                m[0x14] = (m[0x14] + 1) % 256
            if c.pc == 0x9B48:
                m[0xD008 + c.x] = (hits >> c.x) & 1
            if c.pc == 0x8BA0:  # After the transporter's channel 1 override.
                self.teleport_audio.append(voices(m))
            c.step()
        raise RuntimeError(f"Stalled at ${c.pc:04x}")


def trace(driver, game, room, steps, *, complete=False):
    original = Original(game, room)
    ram = driver.ram
    a = driver.addr
    # Each headless replay starts with a fresh session. The PAL run carries
    # the previous score and lives across all 22 rooms.
    ram[a["PLAY_lives"]] = 4
    ram[a["PLAY_sound"]] = 1
    for name in ("PLAY_score", "PLAY_thousands"):
        struct.pack_into("<H", ram, a[name], 0)
    ram[a["DRIVER_command"]] = 0
    ram[a["DRIVER_index"]] = room - 1
    driver.until("DRIVER.Done")
    ram[a["DRIVER_command"]] = 1
    for tick, controls in enumerate(steps, 1):
        inputs = bytes(controls).ljust(4, b"\0")
        expected = original.advance(*inputs)
        m = original.m
        p = a["DRIVER_input"]
        ram[p : p + 4] = inputs
        ram[0xD20A] = inputs[3]  # Match the original's random pitches.
        driver.until("DRIVER.Done")
        prefix = f"Room {room}, tick {tick}, inputs {inputs.hex()}"
        # The original waits inside its transporter routine for 116 frames.
        tag, payload = motion(ram, a["PLAY_robot"])
        if original.teleport_audio or tag == TELEPORTING:
            audit.check(tag == TELEPORTING and len(original.teleport_audio) == payload == 116,
                        f"{prefix} teleport start")
            for frame, audio in enumerate(original.teleport_audio, 1):
                audit.check(voices(ram) == audio, f"{prefix} teleport sound {frame}")
                driver.until("DRIVER.Done")
                tag, payload = motion(ram, a["PLAY_robot"])
                if frame < 116:
                    audit.check((tag, payload) == (TELEPORTING, 116 - frame),
                                f"{prefix} teleport frame {frame}")
                else:
                    audit.check(tag == WALKING, f"{prefix} teleport arrival")
        actual = driver.byte("DRIVER_result")
        audit.check(
            actual == expected, f"{prefix} outcome {actual} expected {expected}"
        )
        if expected:
            if complete:
                audit.check(tick == len(steps), f"{prefix} unexpected early finish")
            return expected
        actual_audio, expected_audio = voices(ram), voices(m)
        audit.check(actual_audio == expected_audio,
                    f"{prefix} sound {actual_audio} expected {expected_audio}")
        x, y = struct.unpack_from("<hh", ram, a["PLAY_robot"])
        phase = payload if tag == JUMPING else 255  # Original's inactive jump byte.
        for field, value, want in (
            ("x", x, m[0xAB] - 44),
            ("y", y, m[0xAC] - 72),
            ("enemy slot", driver.byte("PLAY_enemySlot"), m[0x4067]),
            ("shield", driver.byte("PLAY_shield"), m[0xD8]),
            ("phase", phase, m[0xB1]),
            ("remaining", driver.word("ROOM_remaining"), m[0x5412]),
        ):
            audit.check(value == want, f"{prefix} {field} {value} expected {want}")
        for i in range(driver.byte("ROOM_enemies")):
            bot = a["PLAY_bots"] + 7 * i
            audit.check(ram[bot + 2] == m[0x40A4 + i], f"{prefix} enemy {i} activity")
            if not ram[bot + 2]:
                continue
            audit.check(
                ram[bot : bot + 2] == bytes((m[0x4084 + i], m[0x408C + i])),
                f"{prefix} enemy {i}: {list(ram[bot : bot + 2])} vs {m[0x4084 + i]},{m[0x408C + i]}",
            )
    return 0


def movements(driver, game):
    for n in range(1, 23):
        trace(driver, game, n, [(0, 0)] * 4)
    right = (8, 0)
    trace(driver, game, 1, [right] * 35)
    trace(driver, game, 1, [right] * 2 + [(8, 1)] + [right] * 32)
    trace(driver, game, 1, [right] * 2 + [(8, 1)] * 48 + [(4, 0)] * 28)
    trace(driver, game, 1, [right] * 292 + [(1, 0)] * 61 + [(4, 0)] * 60)
    trace(driver, game, 18, [(0, 0)] * 4 + [(8, 1)] * 70)
    trace(driver, game, 3, [(4, 0)] * 131)
    audit.check(trace(driver, game, 10, [right] * 138) == 2, "Expected fatal landing")
    print("Room 1 walking, jumping, held fire, reversal and ladder traces matched")


def route(number, *, original_graphics=False):
    from pathlib import Path

    path = Path(__file__).with_name("routes") / f"{number:02}.txt"
    # The taller player changes which jumps clear a live GTIA missile.
    alternate = path.parent / "atari" / path.name
    if original_graphics and alternate.is_file():
        path = alternate
    return parse_route(path.read_text())


def parse_route(text):
    steps = []
    directions = {"W": 0, "L": 4, "R": 8, "U": 1, "D": 2, "": 0}
    decision = 0
    for token in text.split():
        if token.startswith("random="):
            decision = int(token.split("=")[1])
            continue
        action = token.rstrip("0123456789")
        count = int(token[len(action) :])
        steps.extend(
            [
                (
                    directions[action.removeprefix("J")],
                    int(action.startswith("J")),
                    0,
                    decision,
                )
            ]
            * count
        )
    return steps
