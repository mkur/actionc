"""Packing checks require only the Python standard library."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
import zlib

from pack import action_module, pack, write_module

REFERENCE = Path(__file__).resolve().parents[2] / "samples/music/spaceship-505/stereo.z"


def unpack(song):
    frames = bytearray()
    for pos in range(song.positions):
        for step in range(8):
            columns = []
            for c, order in enumerate(song.orders):
                sequence = song.patterns[order[pos]][step]
                columns.append(song.banks[int(c >= 6)][sequence])
            for tick in zip(*columns):
                frames.extend(tick)
    return bytes(frames)


def distinct_sequences(column, count):
    data = bytearray(33 * 96 * 11)
    for i in range(count):
        start = i * 12 * 11 + column
        data[start] = i & 255
        data[start + 11] = i >> 8
    return bytes(data)


class Packing(unittest.TestCase):
    def test_round_trip(self):
        for raw in (bytes(range(11)) * 96, bytes(255 * 96 * 11),
                    zlib.decompress(REFERENCE.read_bytes())):
            self.assertEqual(unpack(pack(raw)), raw)

    def test_boundaries(self):
        for size in (0, 1, 96 * 11 - 1, 96 * 11 + 1, 256 * 96 * 11):
            with self.assertRaisesRegex(ValueError, "complete positions"):
                pack(bytes(size))
        for column in (0, 6):
            raw = distinct_sequences(column, 256)
            self.assertEqual(unpack(pack(raw)), raw)
            with self.assertRaisesRegex(ValueError, "exceeds 256"):
                pack(distinct_sequences(column, 257))

    def test_generated_text(self):
        song = pack(bytes(96 * 11))
        module = action_module(song, "MUSIC.TEST")
        with TemporaryDirectory() as work:
            path = Path(work) / "test.act"
            write_module(path, module, check=False)
            self.assertEqual(path.read_bytes(), module.encode())
            write_module(path, module, check=True)
            path.write_bytes(module.replace("\n", "\r\n").encode())
            write_module(path, module, check=True)
            with self.assertRaisesRegex(ValueError, "stale"):
                write_module(path, module + " ", check=True)


if __name__ == "__main__":
    unittest.main()
