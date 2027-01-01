"""Run focused standalone checks with ACTIONC pointing at the built compiler."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from atari import Atari, compile_host

MODES = ("mir6502", "optimized")


class Playback(unittest.TestCase):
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
