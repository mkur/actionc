"""Compare extracted graphics with the Atari program's own drawing routines."""

import tempfile
import unittest
from pathlib import Path

import graphics
from pack import audit


class GraphicsTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.memory = audit.relocate(audit.read_game(graphics.DISK))
        cls.assets = graphics.extract(cls.memory)

    def draw(self, start, stop, initial, y=0):
        mem = self.memory.copy()
        mem[0x4000:0x5000] = bytes(0x1000)
        for address, value in initial.items():
            mem[address] = value
        cpu = audit.MPU(memory=mem, pc=start)
        cpu.y = y
        audit.run_to(cpu, stop)
        return mem

    def test_robot_planes(self):
        for slot in range(18):
            with self.subTest(slot=slot):
                direction = 1 if slot < 9 else 255
                mem = self.draw(0x95DF, 0x961F, {0xAC: 128, 0xB0: direction, 0xB4: slot % 9})
                planes = mem[0x4464:0x4481] + mem[0x4564:0x4581]
                self.assertEqual(self.assets["robot"][58 * slot : 58 * (slot + 1)], planes)

    def test_climbing(self):
        for index, bottom in enumerate((128, 132)):
            mem = self.draw(0x94F5, 0x9517, {0xAC: bottom})
            end = 0x4400 + bottom + 1
            frame = self.assets["climb"][30 * index : 30 * (index + 1)]
            self.assertEqual(frame, mem[end - 30 : end])

    def test_shield_mask_and_flash(self):
        # A fixed RANDOM value exposes which bits the Atari routine keeps.
        for timer, noise, color in (
            (80, 255, 0x9A),
            (56, 0x55, 0x9A),
            (55, 0xAA, 0),
            (47, 0x33, 0x9A),
        ):
            with self.subTest(timer=timer):
                mem = self.draw(0x8C50, 0x8CA6, {0xD8: timer, 0xAC: 128, 0xD20A: noise})
                pixels = mem[0x4663:0x4681] + mem[0x4763:0x4781]
                self.assertEqual(pixels, bytes(b & noise for b in self.assets["shield"]))
                self.assertEqual(mem[0x02C2:0x02C4], bytes([color, color]))
                self.assertEqual(mem[0xD8], timer - 1)

    def test_blast_and_cursor(self):
        mem = self.draw(0x9B22, 0x9B35, {0xAC: 128})
        self.assertEqual(self.assets["blast"], mem[0x4465:0x4481])
        mem = self.draw(0x871B, 0x8727, {}, y=128)
        self.assertEqual(self.assets["cursor"], mem[0x4459:0x4481])

    def test_animation_phases(self):
        for phase in range(4):
            mem = self.draw(0x8FBA, 0x9016, {0xA9: 0, 0xC0: (phase - 1) & 255, 0xD3: 255})
            strips = graphics.blocks(self.assets["animations"], 32)
            frame = b"".join(strip[phase * 8 : phase * 8 + 8] for strip in strips)
            self.assertEqual(frame, mem[0x6008:0x6060])

    def test_enemies_on_empty_background(self):
        # Four horizontal phases and two vertical phases, composed in slot 0.
        codes = self.memory[0x9865:0x9869] + self.memory[0x986D:0x986F]
        for index, code in enumerate(codes):
            mem = self.draw(0x9A51, 0x9A8D, {0x89: code, 0x8A: 0, 0x8B: 0})
            screen = mem[0x4804:0x4807] + mem[0x482C:0x482F]
            frame = b"".join(mem[0x6000 + c * 8 : 0x6008 + c * 8] for c in screen)
            self.assertEqual(self.assets["enemies"][48 * index : 48 * (index + 1)], frame)

    def test_pixel_order_and_width(self):
        self.assertEqual(graphics.antic4(0x1B), bytes([0, 0, 1, 1, 2, 2, 3, 3]))
        self.assertEqual(graphics.mono(0x80), bytes([1]) + bytes(7))
        self.assertEqual(graphics.pmg(0x01), bytes(14) + bytes([1, 1]))

    def test_player_padding_for_incremental_redraw(self):
        # ARTWORK.Player only clears the old position for moves over three lines.
        planes = graphics.blocks(self.assets["climb"] + self.assets["shield"], 30)
        for frame in graphics.blocks(self.assets["robot"], 58):
            body, trim = graphics.blocks(frame, 29)
            planes.extend([b"\0" + body, b"\0" + trim[:13]])
            self.assertEqual(trim[13:], bytes(16))
        for plane in planes:
            self.assertEqual(plane[:3] + plane[-3:], bytes(6))

    def test_files_and_stale_check(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            graphics.run(graphics.DISK, output)
            graphics.run(graphics.DISK, output, check=True)
            self.assertEqual((output / "bank64.bin").read_bytes(), self.memory[0x6400:0x6800])
            preview = output / "robot.png"
            self.assertTrue(preview.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"))
            preview.write_bytes(b"stale")
            with self.assertRaisesRegex(ValueError, "robot.png"):
                graphics.run(graphics.DISK, output, check=True)
            self.assertEqual(preview.read_bytes(), b"stale")

    def test_unknown_revision_cannot_write(self):
        with tempfile.TemporaryDirectory() as directory:
            disk = Path(directory) / "changed.atr"
            output = Path(directory) / "out"
            image = bytearray(graphics.DISK.read_bytes())
            sector = audit.word(image, 360 * 128 + 16 + 3)
            image[(sector - 1) * 128] ^= 1
            disk.write_bytes(image)
            with self.assertRaisesRegex(ValueError, "Unknown program revision"):
                graphics.run(disk, output)
            self.assertFalse(output.exists())


if __name__ == "__main__":
    unittest.main()
