use actionc::compiler::{CompileMode, CompileOptions, CompiledProgram, Runtime, compile_file};
use actionc_vm::CompilerVm;
use std::path::Path;

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
#[path = "support/tn_symbols.rs"]
mod symbols;

struct Game {
    vm: CompilerVm,
    listing: String,
}

impl Game {
    fn new() -> Self {
        static DRIVER: std::sync::OnceLock<CompiledProgram> = std::sync::OnceLock::new();
        Self::from_image(DRIVER.get_or_init(|| Self::compile("tools/mr-robot/test.act")))
    }

    fn compile(entry: &str) -> CompiledProgram {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let sample = root.join("samples/mr-robot");
        compile_file(
            root.join(entry),
            &CompileOptions::for_mode(CompileMode::Mir6502)
                .with_runtime(Runtime::Standalone)
                .with_module_path(&sample)
                .with_module_path(sample.join("practice")),
        )
        .unwrap()
    }

    fn from_image(image: &CompiledProgram) -> Self {
        let (mut vm, profile) = support::vm_for(Runtime::Standalone);
        vm.load_atari_object_for_execution(profile, image.object_bytes())
            .unwrap();
        Self {
            vm,
            listing: image.source_listing(),
        }
    }

    fn addr(&self, name: &str) -> u16 {
        symbols::global_address(&self.listing, name)
    }
    fn read(&self, addr: u16) -> u8 {
        self.vm.bus().ram().read(addr)
    }
    fn word(&self, name: &str) -> u16 {
        let p = self.addr(name);
        u16::from_le_bytes([self.read(p), self.read(p + 1)])
    }
    fn write(&mut self, addr: u16, n: u8) {
        self.vm.bus_mut().ram_mut().write(addr, n);
    }
    fn until(&mut self, name: &str) {
        self.until_pc(symbols::routine_address(&self.listing, name));
    }
    fn until_pc(&mut self, pc: u16) {
        self.run_to(pc, |_, _| {});
    }
    fn run_to(&mut self, pc: u16, mut charge: impl FnMut(u16, u64)) {
        for _ in 0..500_000 {
            let at = self.vm.cpu().registers().pc;
            let start = self.vm.cpu().cycles();
            self.vm.step_cpu().unwrap();
            charge(at, self.vm.cpu().cycles() - start);
            if self.vm.cpu().registers().pc == pc {
                return;
            }
        }
        panic!("did not reach ${pc:04X}");
    }
    fn load(&mut self) -> u8 {
        let grid = self.word("ROOM_cells");
        let guards = [self.read(grid - 1), self.read(grid + 800)];
        self.until("DRIVER.Done");
        assert_eq!(guards, [self.read(grid - 1), self.read(grid + 800)]);
        self.read(self.addr("DRIVER_result"))
    }
}

#[test]
fn practice_and_bounded_records() {
    let mut g = Game::new();
    assert_eq!(g.load(), 0);
    assert_eq!(g.word("ROOM_spawn"), 0x1201);
    assert_eq!(g.word("ROOM_remaining"), 52);
    let grid = g.word("ROOM_cells");
    g.write(grid + 761, 17);
    assert_eq!(g.load(), 0);
    assert_eq!(g.read(grid + 761), 18);
    let end = g.word("PACK_offsets") + 2;
    let data = g.word("PACK_data");
    for (record, status) in [
        (&[][..], 1),
        (&[0x80], 2),
        (&[0xff], 4),
        (&[0x80, 0, 0x80, 0, 0x80, 0, 0x80, 0], 3),
        (&[7], 5),
        (&[0], 2),
        (&[0x80, 0, 0x80, 0, 0x80, 0, 0x90, 28, 255], 6),
        (&[44, 0x80, 0, 0x80, 0, 0x80, 0, 0x80, 26, 44, 255], 0),
        (&[44, 0x80, 0, 0x80, 0, 0x80, 0, 0x80, 27, 255, 1], 4),
        (&[44, 0x80, 0, 0x80, 0, 0x80, 0, 0xab, 27, 255], 7),
    ] {
        g.write(end, record.len() as u8);
        for (i, &byte) in record.iter().enumerate() {
            g.write(data + i as u16, byte)
        }
        assert_eq!(g.load(), status, "{record:?}");
        if status == 0 {
            assert_eq!(g.word("ROOM_spawn"), 0);
        }
        if status == 6 {
            assert_eq!(g.read(grid + 799), 0x90);
        }
    }
    g.write(end, 47);
    assert_eq!(g.load(), 1);
}

#[test]
fn landing_precedes_collection() {
    let mut game = Game::new();
    assert_eq!(game.load(), 0);
    game.write(game.addr("DRIVER_command"), 1);
    let controls = game.addr("DRIVER_keys");
    let actor = game.addr("PLAY_robot");
    game.write(controls, 8);
    for tick in 1..=35 {
        game.write(controls + 1, u8::from(tick == 3));
        game.until("DRIVER.Done");
        if tick >= 34 {
            assert_eq!(game.read(actor), 21);
            assert_eq!(game.read(actor + 2), 152);
            assert_eq!(game.word("ROOM_remaining"), 85 - tick);
        }
    }
}

#[test]
fn slot_contact_and_retry() {
    let mut game = Game::new();
    let command = game.addr("DRIVER_command");
    let hits = game.addr("DRIVER_keys") + 2;
    let result = game.addr("DRIVER_result");
    let shield = game.addr("PLAY_shield");
    for protected in [true, false] {
        game.write(command, 0);
        game.until("ROOM.IndexMarkers");
        let grid = game.word("ROOM_cells");
        game.write(grid + 49, 43);
        if protected {
            game.write(grid + 16 * 40 + 1, 8);
        }
        game.until("DRIVER.Done");
        assert_eq!(game.word("ROOM_remaining"), 52);
        game.write(command, 1);
        game.write(hits, 1);
        game.until("DRIVER.Done");
        assert_eq!(game.read(result), if protected { 0 } else { 2 });
        if protected {
            assert_eq!(game.read(shield), 254);
            assert_eq!(game.word("PLAY_score"), 610);
            game.write(shield, 1);
            game.until("DRIVER.Done");
            assert_eq!(game.read(shield), 0);
            assert_eq!(game.read(result), 0, "the defeated slot is inactive");
        }
    }
}

impl Game {
    fn surface(&mut self, kind: u8) {
        self.write(self.addr("DRIVER_command"), 0);
        assert_eq!(self.load(), 0);
        self.write(self.addr("DRIVER_command"), 1);
        self.write(self.word("ROOM_cells") + 761, kind);
    }
    fn advance(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.until("DRIVER.Done");
        }
    }
}
#[test]
fn expiry_and_session_counters() {
    let mut game = Game::new();
    game.surface(18);
    let energy = game.addr("PLAY_energy");
    let tick = game.addr("PLAY_tick");
    let sound = game.addr("PLAY_sound");
    let score = game.addr("PLAY_score");
    let thousands = game.addr("PLAY_thousands");
    // Contact with the switch and a light can occur on the same tick.
    game.write(game.word("ROOM_cells") + 641, 14);
    game.write(sound, 1);
    for (field, value) in [(score, 890u16), (thousands, 999u16)] {
        let [lo, hi] = value.to_le_bytes();
        game.write(field, lo);
        game.write(field + 1, hi);
    }
    game.write(tick, 63);
    game.write(energy, 1);
    game.advance(1);
    assert_eq!(game.read(sound), 0);
    assert_eq!(game.read(energy), 0);
    assert_eq!(game.word("PLAY_score"), 0);
    assert_eq!(game.word("PLAY_thousands"), 0);
    assert_eq!(game.read(game.addr("DRIVER_result")), 0);
    game.advance(64);
    assert_eq!(game.read(game.addr("DRIVER_result")), 2);
    game.surface(18);
    assert_eq!(game.read(energy), 99);
    assert_eq!(game.read(sound), 0);
}

#[test]
fn surfaces_move_on_their_own_cadence() {
    let mut game = Game::new();
    let actor = game.addr("PLAY_robot");
    for (tile, x, y) in [
        (1, 5, 152),
        (6, 5, 152),
        (2, 3, 152),
        (5, 3, 152),
        (3, 4, 151),
        (4, 4, 156),
    ] {
        game.surface(tile);
        game.advance(4);
        assert_eq!(
            (game.read(actor), game.read(actor + 2)),
            (x, y),
            "tile {tile}"
        );
    }
}

#[test]
fn ignition_explosion_and_expiry() {
    let mut game = Game::new();
    game.surface(19);
    let tile = game.word("ROOM_cells") + 761;
    game.advance(99);
    assert_eq!(game.read(tile), 9);
    game.advance(1);
    assert_eq!(game.read(tile), 10);
    game.advance(1);
    assert_eq!(game.read(game.addr("DRIVER_result")), 2);
    game.advance(19);
    assert_eq!(game.read(tile), 0);
    game.surface(19);
    let fuse = game.addr("PLAY_fuse");
    game.write(fuse, 100);
    game.advance(1);
    assert_eq!(game.read(tile), 19, "busy next slot");

    game.surface(19);
    let next = game.addr("PLAY_nextBomb");
    game.write(next, 15);
    game.advance(1);
    assert_eq!(game.read(next), 0);
    assert_eq!(game.read(fuse + 15), 119);
    // Light a second bomb and let both timers reach detonation together.
    game.write(tile + 1, 19);
    game.write(game.addr("PLAY_robot"), 8);
    game.advance(1);
    assert_eq!(game.read(next), 1);
    for slot in [0, 15] {
        game.write(fuse + slot, 21);
    }
    game.advance(1);
    assert_eq!([game.read(tile), game.read(tile + 1)], [10, 10]);
    game.surface(19);
    assert_eq!(game.read(game.addr("PLAY_burning")), 0);
    assert!((0..16).all(|slot| game.read(fuse + slot) == 0));
}

#[test]
fn spring_relaunches_and_bonus_life_is_optional() {
    let mut game = Game::new();
    game.surface(25);
    let controls = game.addr("DRIVER_keys");
    let actor = game.addr("PLAY_robot");
    game.write(game.word("ROOM_cells") + 641, 15);
    game.advance(1);
    assert_eq!(game.word("ROOM_remaining"), 52);
    assert_eq!(game.read(game.addr("PLAY_lives")), 1);
    game.write(controls + 1, 1);
    game.advance(1);
    game.write(controls + 1, 0);
    game.advance(32);
    assert_eq!(game.read(actor + 8), 31);
    assert_eq!(game.read(game.addr("PLAY_bounce")), 8);
}

#[test]
fn transport_advances_enemies_and_skips_the_entrance() {
    let mut game = Game::new();
    game.until("ROOM.IndexMarkers");
    let grid = game.word("ROOM_cells");
    for x in [1, 9, 17, 25] {
        game.write(grid + 760 + x, 11);
    }
    game.until("DRIVER.Done");
    let controls = game.addr("DRIVER_keys");
    let transit = game.addr("PLAY_transit");
    game.write(game.addr("DRIVER_command"), 1);
    game.advance(1);
    game.write(controls + 1, 1);
    game.advance(1);
    assert_eq!(game.read(transit), 116);
    game.write(controls + 1, 0);
    game.advance(56);
    assert_eq!(game.word("PLAY_robot"), 68);
    game.advance(60);
    assert_eq!(game.read(transit), 0);
    assert_eq!(game.read(game.addr("PLAY_tick")), 118);
    game.advance(1);
    game.write(controls + 1, 1);
    game.advance(1);
    assert_eq!(game.read(transit), 116);
    game.advance(56);
    assert_eq!(game.word("PLAY_robot"), 36);
}

#[test]
fn magnets_pull_every_four_ticks_and_housings_support_weight() {
    let mut game = Game::new();
    for (bonus, x) in [(12, 3), (13, 5)] {
        game.surface(32);
        game.write(game.word("ROOM_cells") + 641, bonus);
        game.advance(3);
        assert_eq!(game.word("PLAY_robot"), 4);
        game.advance(1);
        assert_eq!(game.word("PLAY_robot"), x);
        assert_eq!(game.read(game.addr("PLAY_magnetic")), 252);
    }
    for tile in 32..=39 {
        game.surface(tile);
        game.advance(2);
        assert_eq!(game.read(game.addr("PLAY_robot") + 2), 152);
    }
}

// Listing PROC ranges are half open. Charge each instruction to its own
// routine so the runtime helpers are counted separately from their callers.
fn routine_costs<'a>(listing: &'a str, cycles: &[u64]) -> Vec<(u64, &'a str, usize)> {
    let mut costs = Vec::new();
    for header in listing
        .lines()
        .filter_map(|s| s.strip_prefix("; ===== PROC "))
    {
        let mut fields = header.split_whitespace();
        let name = fields.next().unwrap();
        let (start, end) = fields.next().unwrap().split_once("..").unwrap();
        let address = |s: &str| usize::from_str_radix(s.strip_prefix('$').unwrap(), 16).unwrap();
        let range = &cycles[address(start)..address(end)];
        let total = range.iter().sum();
        if total > 0 {
            costs.push((total, name, range.len()));
        }
    }
    costs.sort_unstable_by_key(|row| std::cmp::Reverse(row.0));
    costs
}

// Full standalone image, same controls in both runs. See the baseline in
// docs/benchmarks/6502-address-generation. The VM advances RTCLOK on reads,
// so count CPU work from PlayTick to Paint and from Paint to the next Sample.
// Full PAL deadlines, including DMA, are tested separately in Atari800.
#[test]
fn practice_frame_cost() {
    let image = Game::compile("samples/mr-robot/main.act");
    let bytes = image.object_bytes().len();
    assert!(bytes <= 13_250, "practice XEX grew to {bytes} bytes");
    for (actors, play_limit, draw_limit, peak_limit) in [
        (false, 365_000, 130_000, 9_000),
        (true, 435_000, 540_000, 17_300),
    ] {
        let mut game = Game::from_image(&image);
        game.until("ROOM.IndexMarkers");
        if actors {
            let grid = game.word("ROOM_cells");
            // Four markers over the upper walkway. Draw against nonblank
            // glyphs so the workload includes the compositor's OR path.
            for x in [14, 17, 20, 23] {
                game.write(grid + 11 * 40 + x, 43);
            }
            for x in 14..=26 {
                game.write(grid + 10 * 40 + x, 8);
            }
        }
        let entry = |name| symbols::routine_address(&game.listing, name);
        let sample = entry("MACHINE.Sample");
        let play = entry("PLAY.PlayTick");
        let paint = entry("MACHINE.Paint");
        let keys = game.addr("MACHINE_keys");
        let console = game.addr("MACHINE_console");
        game.until_pc(sample);
        // The return address on the 6502 stack points one byte before
        // the next instruction. Replace sampled input after the real RTS.
        let sp = game.vm.cpu().registers().sp;
        let stack = 0x100 + u16::from(sp);
        let resume = u16::from_le_bytes([game.read(stack + 1), game.read(stack + 2)]) + 1;
        let (mut logic, mut draw, mut peak) = (0, 0, 0);
        let mut cycles = vec![0_u64; 65536];
        let mut charge = |pc: u16, cost| cycles[usize::from(pc)] += cost;
        for _ in 0..64 {
            game.until_pc(resume);
            game.write(console, 7);
            // Right, no fire, no contacts, fixed enemy decision.
            for (offset, value) in [8, 0, 0, 255].into_iter().enumerate() {
                game.write(keys + offset as u16, value);
            }
            game.until_pc(play);
            let start = game.vm.cpu().cycles();
            game.run_to(paint, &mut charge);
            let middle = game.vm.cpu().cycles();
            game.run_to(sample, &mut charge);
            let end = game.vm.cpu().cycles();
            logic += middle - start;
            draw += end - middle;
            peak = peak.max(end - start);
            assert_eq!(game.vm.cpu().registers().sp, sp);
        }
        println!("actors={actors} xex={bytes} play={logic} draw={draw} peak={peak}");
        let lf = game.listing.replace("\r\n", "\n");
        let costs = routine_costs(&lf, &cycles);
        assert_eq!(costs, routine_costs(&lf.replace('\n', "\r\n"), &cycles));
        assert_eq!(costs.iter().map(|r| r.0).sum::<u64>(), logic + draw);
        for (total, name, size) in costs {
            println!("mr-robot,{actors},{name},{size},{total}");
        }
        assert_eq!(game.read(game.addr("PLAY_tick")), 64);
        assert_eq!(game.word("PLAY_robot"), 36);
        assert_eq!(game.read(game.addr("PLAY_robot") + 2), 152);
        assert_eq!(game.word("ROOM_remaining"), 44);
        assert_eq!(game.word("PLAY_score"), 80);
        assert_eq!(
            game.read(game.addr("ROOM_enemies")),
            if actors { 4 } else { 0 }
        );
        if actors {
            for (slot, col) in [27, 24, 21, 18].into_iter().enumerate() {
                let code = 40 + 6 * slot as u8;
                assert_eq!(game.read(0xa000 + 10 * 40 + col), code);
            }
            // Slot 3 is over the power glyph at column 18. Check the
            // combined pixels, including bits contributed by each shape.
            assert_eq!(game.read(0xa400 + 58 * 8 + 3), 0xeb | 0x14);
            assert_eq!(game.read(0xa400 + 58 * 8 + 6), 0x28 | 0x7e);
        }
        assert!(
            logic <= play_limit,
            "actors={actors}, play took {logic} cycles"
        );
        assert!(
            draw <= draw_limit,
            "actors={actors}, draw took {draw} cycles"
        );
        assert!(
            peak <= peak_limit,
            "actors={actors}, peak was {peak} cycles"
        );
    }
}
