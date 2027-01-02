"""Run focused standalone checks with ACTIONC pointing at the built compiler."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from atari import Atari, INIT_WRITES, compile_host, expected_writes
from pack import action_module, pack

MODES = ("mir6502", "optimized")


class Playback(unittest.TestCase):
    def test_select_restart_and_relocate(self):
        source = """MODULE HOST
USE ATARI.POKEY.STREAM AS Player
USE FIRST AS One
USE SECOND AS Two
VOLATILE CARD entry=$0600, descriptor=$0602
PROC Ready=$0700()
PROC Main()
  entry=@Player.Tick
  descriptor=@One.Stream
  Player.Init(@One.Stream)
  Ready()
  Player.Stop()
  Ready()
  descriptor=@Two.Stream
  Player.Init(@Two.Stream)
  Ready()
  descriptor=@One.Stream
  Player.Init(@One.Stream)
  Ready()
RETURN
ENDMODULE
"""
        first = bytes((i * 13 + 1) & 255 for i in range(96 * 11))
        second = bytes((i * 3 + 9) & 255 for i in range(192 * 11))
        with TemporaryDirectory() as work:
            path = Path(work)
            for name, raw in [("first", first), ("second", second)]:
                (path / f"{name}.act").write_text(action_module(pack(raw), name.upper()))
            for mode in MODES:
                for origin in (0x2200, 0x51ec):
                    image = compile_host(path, f"ORG ${origin:04X}\n" + source, mode)
                    for ntsc in (False, True):
                        with self.subTest(mode=mode, origin=origin, ntsc=ntsc):
                            mem = Atari(ntsc=ntsc)
                            mem[0x700] = 0x60  # RTS to the next foreground operation
                            mem.run(mem.load(image), 0x700, 5000)
                            for n, raw in enumerate((first, second, first)):
                                if n:
                                    mem.cpu.step()
                                    mem.run(mem.cpu.pc, 0x700, 5000)
                                self.check_stream(mem, raw, ntsc)
                                if n == 0:
                                    mem.cpu.step()
                                    mem.run(mem.cpu.pc, 0x700)
                                    self.assertEqual(mem.trace, [(r, 0) for r in
                                                     (1, 3, 5, 7, 17, 19, 21, 23)])

    def check_stream(self, mem, raw, ntsc):
        self.assertEqual(mem.trace, INIT_WRITES)
        mem[0x610:0x613] = [0x20, *mem[0x600:0x602]]  # JSR Player.Tick
        desc = int.from_bytes(mem[0x602:0x604], "little")
        # Poison the descriptor after Init. All bindings must be complete.
        original = mem[desc:desc + 53]
        mem[desc:desc + 53] = [0xcc] * 53
        ticks = len(raw) // 11
        saved = mem[:256], mem.cpu.sp
        tick = 0
        for frame in range(ticks * (6 if ntsc else 5) // 5 + 2):
            mem.run(0x610, 0x613)
            if ntsc and frame % 6 == 5:
                self.assertEqual(mem.trace, [])
            else:
                self.assertEqual(mem.trace, expected_writes(raw, tick % ticks))
                tick += 1
            self.assertEqual((mem[:256], mem.cpu.sp), saved)
        mem[desc:desc + 53] = original
        mem.cpu.pc = 0x700  # return from Ready to the suspended host

    def test_detect(self):
        source = """MODULE PROBE
USE ATARI.POKEY
VOLATILE BYTE first=$0600, second=$0601
PROC Done=$0700()
PROC Main()
  first=POKEY.DetectStereo()
  second=POKEY.DetectStereo()
  Done()
RETURN
ENDMODULE
"""
        with TemporaryDirectory() as work:
            for mode in MODES:
                image = compile_host(Path(work), source, mode)
                for stereo, constant, expected in [(False, None, 0), (True, None, 1),
                                                    (True, 0, 0), (True, 0xff, 0)]:
                    with self.subTest(mode=mode, stereo=stereo, constant=constant):
                        mem = Atari(stereo=stereo, constant=constant)
                        mem[0x600:0x602] = [0xcc, 0xcc]
                        mem.run(mem.load(image), 0x700)
                        self.assertEqual(mem[0x600:0x602], [expected] * 2)
                        self.assertEqual(mem.trace, [(31, 0), (31, 3)] * 2)
                        self.assertEqual(len(mem.samples), 16)
                        self.assertGreaterEqual(min(mem.samples), 18)
                        self.assertIsNone(mem.reset)
                        if constant is None:
                            self.assertNotEqual(mem[0xd20a], mem[0xd20a])


if __name__ == "__main__":
    unittest.main()
