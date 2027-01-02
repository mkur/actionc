use actionc::compiler::{CompileMode, CompileOptions, CompiledProgram, Runtime, compile_file};
use actionc_vm::{AddressRange, BusAccess, CompilerVm};
use std::path::Path;

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
#[path = "support/tn_symbols.rs"]
mod symbols;

// PLAY.Actor stores moveDir, the two-byte Motion variant, then the magnet timer.
const MOVE_DIR_OFFSET: u16 = 8;
const MOTION_OFFSET: u16 = MOVE_DIR_OFFSET + 1;
const MAGNETIC_OFFSET: u16 = MOTION_OFFSET + 2;
const WALKING: u8 = 1;
const JUMPING: u8 = 2;
const CLIMBING: u8 = 4;
const TELEPORTING: u8 = 6;
const RIDING_ELEVATOR: u8 = 7;

// The replay driver preserves its numeric outcome and records PLAY.Death on loss.
const DEATH_BLAST: u8 = 0;
const DEATH_COLLISION: u8 = 1;
const DEATH_LONG_FALL: u8 = 2;
const DEATH_OUT_OF_ENERGY: u8 = 3;

struct Game {
    vm: CompilerVm,
    listing: String,
}

impl Game {
    fn new() -> Self {
        static DRIVER: std::sync::OnceLock<CompiledProgram> = std::sync::OnceLock::new();
        Self::from_image(DRIVER.get_or_init(|| Self::compile("tools/mr-robot/test.act")))
    }

    fn practice_image() -> &'static CompiledProgram {
        static IMAGE: std::sync::OnceLock<CompiledProgram> = std::sync::OnceLock::new();
        IMAGE.get_or_init(|| Self::compile("samples/mr-robot/main.act"))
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
    fn motion(&self) -> (u8, u8) {
        let p = self.addr("PLAY_robot") + MOTION_OFFSET;
        (self.read(p), self.read(p + 1))
    }
    fn set_motion(&mut self, tag: u8, payload: u8) {
        let p = self.addr("PLAY_robot") + MOTION_OFFSET;
        self.write(p, tag);
        self.write(p + 1, payload);
    }
    fn until(&mut self, name: &str) {
        self.until_pc(symbols::routine_address(&self.listing, name));
    }
    fn until_pc(&mut self, pc: u16) {
        self.run_to(pc, |_, _| {});
    }
    // Replace the input record immediately after the hardware sampler returns.
    fn input(&mut self, buttons: u8, stick: u8, fire: u8, hits: u8) {
        self.until_pc(self.return_pc());
        self.write(self.addr("MACHINE_console"), buttons);
        let input = self.addr("MACHINE_input");
        for (i, value) in [stick, fire, hits, 0].into_iter().enumerate() {
            self.write(input + i as u16, value);
        }
    }

    fn choose_practice(&mut self) {
        self.until("MACHINE.Sample");
        self.input(7, 0, 1, 0);
        self.until("MACHINE.Sample");
        self.input(7, 0, 0, 0);
    }

    fn start_practice(&mut self) {
        self.choose_practice();
        self.until("ROOM.IndexMarkers");
    }

    fn return_pc(&self) -> u16 {
        // The 6502 stacks the address one byte before the next instruction.
        let stack = 0x100 + u16::from(self.vm.cpu().registers().sp);
        u16::from_le_bytes([self.read(stack + 1), self.read(stack + 2)]) + 1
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
fn only_packed_data_errors_display_a_byte_offset() {
    for code in [5, 6, 7] {
        let mut game = Game::from_image(Game::practice_image());
        game.choose_practice();
        if code == 5 {
            game.until("ROOM.Unpack");
            game.write(game.word("PACK_data") + 2, 7); // Unknown token at offset 2.
            game.until("MACHINE.LoadError");
        } else {
            game.until("ROOM.IndexMarkers");
            let grid = game.word("ROOM_cells");
            if code == 6 {
                game.write(grid + 18 * 40 + 1, 0); // Missing start.
            } else {
                for col in 0..5 {
                    game.write(grid + col, 43); // One too many enemies.
                }
            }
            game.until("MACHINE.MarkerError");
        }
        // Both handlers enable the display after drawing the diagnostic, then stop.
        for _ in 0..50_000 {
            game.vm.step_cpu().unwrap();
            if game.read(0x022f) == 0x22 {
                break;
            }
        }
        assert_eq!(game.read(0x022f), 0x22);
        let hud = 0xa320;
        assert_eq!(game.read(hud + 16), 80 + code);
        let suffix: Vec<_> = (19..=27).map(|i| game.read(hud + i) - 32).collect();
        if code == 5 {
            assert_eq!(suffix, b"AT  00002");
        } else {
            assert_eq!(suffix, b"         ");
        }
    }
}

#[test]
fn landing_precedes_collection() {
    let mut game = Game::new();
    assert_eq!(game.load(), 0);
    game.write(game.addr("DRIVER_command"), 1);
    let controls = game.addr("DRIVER_input");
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
    let hits = game.addr("DRIVER_input") + 2;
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
        if !protected {
            assert_eq!(game.read(game.addr("DRIVER_cause")), DEATH_COLLISION);
        } else {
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
    assert_eq!(game.read(game.addr("DRIVER_cause")), DEATH_OUT_OF_ENERGY);
    game.surface(18);
    assert_eq!(game.read(energy), 99);
    assert_eq!(game.read(sound), 0);
}

#[test]
fn long_fall_reports_the_cause_and_retry_starts_running() {
    let mut game = Game::new();
    game.surface(17);
    game.advance(1);
    game.write(game.addr("PLAY_robot") + 4, 113); // Landing at y=152 after 39 scanlines.
    game.advance(1);
    assert_eq!(game.read(game.addr("DRIVER_result")), 2);
    assert_eq!(game.read(game.addr("DRIVER_cause")), DEATH_LONG_FALL);
    game.surface(17);
    game.advance(1);
    assert_eq!(game.read(game.addr("DRIVER_result")), 0);
}

#[test]
fn climbing_keeps_its_direction_until_the_next_row() {
    let mut game = Game::new();
    game.surface(22); // Left ladder half with a platform one row up.
    game.write(game.word("ROOM_cells") + 18 * 40 + 1, 17);
    let controls = game.addr("DRIVER_input");
    let y = game.addr("PLAY_robot") + 2;
    game.write(controls, 1);
    game.advance(4);
    assert_eq!((game.motion().0, game.read(y)), (CLIMBING, 151));
    game.write(controls, 0); // Releasing the stick between rows does not cancel the climb.
    game.advance(7);
    assert_eq!((game.motion().0, game.read(y)), (CLIMBING, 144));
    game.advance(1);
    assert_eq!((game.motion().0, game.read(y)), (WALKING, 144));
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
fn elevator_carries_the_robot_until_the_next_floor() {
    let mut game = Game::new();
    game.surface(3); // Cell.Escalator at the starting position.
    game.write(game.word("ROOM_cells") + 18 * 40 + 1, 17); // Platform one row up.
    let actor = game.addr("PLAY_robot");
    let controls = game.addr("DRIVER_input");
    game.write(controls, 8); // Hold right and fire during the ride.
    game.write(controls + 1, 1);
    for tick in 1..=32 {
        game.advance(1);
        assert_eq!(game.motion().0, RIDING_ELEVATOR, "tick {tick}");
        assert_eq!(game.word("PLAY_robot"), 4);
        assert_eq!(game.read(actor + 2), 152 - tick / 4);
    }

    game.write(controls + 1, 0);
    game.advance(1);
    assert_eq!(game.motion().0, WALKING);
    game.advance(1);
    assert_eq!(game.word("PLAY_robot"), 5);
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
    assert_eq!(game.read(game.addr("DRIVER_cause")), DEATH_BLAST);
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
    let setup = |game: &mut Game| {
        // Land at the left edge of the mat on the bottom row.
        game.surface(25);
        let mat = game.word("ROOM_cells") + 760;
        for (i, code) in [24, 25, 25, 25, 25, 25, 26].into_iter().enumerate() {
            game.write(mat + i as u16, code);
        }
        mat
    };
    let mat = setup(&mut game);
    let controls = game.addr("DRIVER_input");
    let actor = game.addr("PLAY_robot");
    game.write(game.word("ROOM_cells") + 641, 15);
    game.advance(1);
    assert_eq!(game.word("ROOM_remaining"), 52);
    assert_eq!(game.read(game.addr("PLAY_lives")), 1);
    game.write(controls + 1, 1);
    game.advance(1);
    game.write(controls + 1, 0);
    game.advance(32);
    assert_eq!(game.motion(), (JUMPING, 31));
    assert_eq!(game.read(game.addr("PLAY_bounce")), 8);
    let center = game.addr("PLAY_springCenter");
    assert_eq!((game.read(center), game.read(center + 1)), (3, 19));
    for remaining in (0..8).rev() {
        game.advance(1);
        assert_eq!(game.read(game.addr("PLAY_bounce")), remaining);
        assert!((1..=5).all(|x| game.read(mat + x) == 25));
        if remaining > 0 {
            assert_eq!(game.read(game.addr("ROOM_first") + 19), 2);
            assert_eq!(game.read(game.addr("ROOM_last") + 19), 4);
        }
    }

    // The Atari long-fall recovery relaunches without bending the mat.
    setup(&mut game);
    game.advance(1);
    game.write(actor + 4, 100); // Peak Y, 52 scanlines above this landing.
    game.advance(1);
    assert_eq!(game.motion(), (JUMPING, 31));
    assert_eq!(game.read(game.addr("PLAY_bounce")), 0);
}

#[test]
fn teleporting_advances_enemies_and_skips_the_entrance() {
    let mut game = Game::new();
    game.until("ROOM.IndexMarkers");
    let grid = game.word("ROOM_cells");
    for x in [1, 9, 17, 25] {
        game.write(grid + 760 + x, 11);
    }
    game.until("DRIVER.Done");
    let controls = game.addr("DRIVER_input");
    game.write(game.addr("DRIVER_command"), 1);
    game.advance(1);
    game.write(controls + 1, 1);
    game.advance(1);
    assert_eq!(game.motion(), (TELEPORTING, 116));
    game.write(controls + 1, 0);
    game.advance(56);
    assert_eq!(game.motion(), (TELEPORTING, 60));
    assert_eq!(game.word("PLAY_robot"), 68);
    game.advance(59);
    assert_eq!(game.motion(), (TELEPORTING, 1));
    game.advance(1);
    assert_eq!(game.motion().0, WALKING);
    assert_eq!(game.read(game.addr("PLAY_tick")), 118);
    game.advance(1);
    game.write(controls + 1, 1);
    game.advance(1);
    assert_eq!(game.motion(), (TELEPORTING, 116));
    game.advance(56);
    assert_eq!(game.motion(), (TELEPORTING, 60));
    assert_eq!(game.word("PLAY_robot"), 36);
}

#[test]
fn arrival_updates_fuses_once_in_transit_and_once_during_resolution() {
    // No built-in room has both a transporter and a bomb.
    for (initial, remaining, tile, points) in [(22, 20, 10, 50), (2, 0, 0, 0), (1, 0, 0, 0)] {
        let mut game = Game::new();
        game.surface(19);
        game.advance(1);
        let fuse = game.addr("PLAY_fuse");
        let score = game.word("PLAY_score");
        game.write(fuse, initial);
        game.set_motion(TELEPORTING, 1);
        game.advance(1);
        assert_eq!(game.motion().0, WALKING);
        assert_eq!(game.read(fuse), remaining);
        assert_eq!(game.read(game.word("ROOM_cells") + 761), tile);
        assert_eq!(game.word("PLAY_score"), score + points);
        assert_eq!(
            game.read(game.addr("PLAY_burning")),
            u8::from(remaining > 0)
        );
    }
}

#[test]
fn magnets_pull_every_four_ticks_and_housings_support_weight() {
    let mut game = Game::new();
    let magnetic = game.addr("PLAY_robot") + MAGNETIC_OFFSET;
    for (bonus, x) in [(12, 3), (13, 5)] {
        game.surface(32);
        assert_eq!(game.read(magnetic), 0);
        game.write(game.word("ROOM_cells") + 641, bonus);
        game.advance(3);
        assert_eq!(game.word("PLAY_robot"), 4);
        game.advance(1);
        assert_eq!(game.word("PLAY_robot"), x);
        assert_eq!(game.read(magnetic), 252);
    }
    for tile in 32..=39 {
        game.surface(tile);
        game.advance(2);
        assert_eq!(game.read(game.addr("PLAY_robot") + 2), 152);
    }
}

const AUDF1: u16 = 0xd200;

#[test]
fn magnet_color_and_sound_follow_the_timer_across_a_jump() {
    let mut game = Game::with_audio_trace();
    let magnetic = game.addr("PLAY_robot") + MAGNETIC_OFFSET;
    game.write(game.word("ROOM_cells") + 641, 13);

    for (fire, motion, ticks) in [(0, WALKING, 255), (1, JUMPING, 254)] {
        let voices = game.audio_frame(7, fire);
        assert_eq!(game.motion().0, motion);
        assert_eq!(game.read(magnetic), ticks);
        assert_eq!(game.read(0x02c0), ticks); // PCOLR0
        assert_eq!(voices[3], Some((100 + (ticks & 15), 0xa6)));
    }
}

#[test]
fn practice_title_waits_for_release_and_consumes_fire() {
    let mut game = Game::from_image(Game::practice_image());
    game.until("MACHINE.Sample");
    // Neither horizontal movement nor SELECT can leave the single practice room.
    for (buttons, stick, fire) in [(7, 4, 0), (5, 8, 0), (7, 0, 1), (7, 0, 1)] {
        game.input(buttons, stick, fire, 0);
        game.until("MACHINE.Sample");
        assert_eq!(game.read(0x02f4), 0x98, "title font");
        assert_eq!(game.read(game.addr("PLAY_tick")), 0);
        for (i, c) in b"PRACTICE".iter().enumerate() {
            assert_eq!(game.read(0xa2a8 + 6 + i as u16), c + 32);
        }
    }
    game.input(7, 0, 0, 0);
    game.until("MACHINE.Sample");
    assert_eq!(game.read(0x02f4), 0xa4, "game font");
    assert_eq!(game.word("ROOM_remaining"), 52);
    game.input(7, 0, 0, 0);
    game.until("MACHINE.Sample");
    assert_eq!(game.read(game.addr("PLAY_tick")), 1);
    assert_eq!(game.motion().0, WALKING, "no jump");
}

impl Game {
    fn with_audio_trace() -> Self {
        Self::with_audio_room(|_| {})
    }

    fn with_audio_room(setup: impl FnOnce(&mut Game)) -> Self {
        let mut game = Self::from_image(Self::practice_image());
        game.start_practice();
        setup(&mut game);
        game.until("MACHINE.Show");
        // POKEY reads at these addresses return paddle inputs. Trace writes instead.
        game.vm.bus_mut().add_watch_range(AddressRange {
            start: AUDF1,
            end: 0xd208,
        });
        game.until("MACHINE.Sample");
        assert!(game.sound_writes().is_empty(), "room entry played a cue");
        game
    }

    fn sound_writes(&mut self) -> Vec<(u16, u8)> {
        let bus = self.vm.bus_mut();
        let writes = bus
            .events()
            .iter()
            .filter(|e| e.access == BusAccess::Write)
            .map(|e| (e.address, e.value))
            .collect();
        bus.clear_events();
        writes
    }

    fn audio_frame(&mut self, buttons: u8, fire: u8) -> Voices {
        self.audio_frame_with_hits(buttons, fire, 0)
    }

    fn audio_frame_with_hits(&mut self, buttons: u8, fire: u8, hits: u8) -> Voices {
        let sample = self.vm.cpu().registers().pc;
        self.input(buttons, 0, fire, hits);
        self.until_pc(sample);
        self.voices()
    }

    fn call(&mut self, name: &str) {
        let [lo, hi] = symbols::routine_address(&self.listing, name).to_le_bytes();
        self.vm
            .bus_mut()
            .ram_mut()
            .map(0x600, &[0x20, lo, hi])
            .unwrap();
        self.vm.set_pc(0x600);
        self.until_pc(0x603);
    }

    fn voices(&mut self) -> Voices {
        // A silent channel retains its last frequency. Every update must
        // explicitly set all four controls, including channels going quiet.
        let mut regs = [None; 8];
        for (addr, value) in self.sound_writes() {
            regs[usize::from(addr - AUDF1)] = Some(value);
        }
        std::array::from_fn(|i| match regs[i * 2 + 1].expect("missing AUDC write") {
            0 => None,
            control => Some((regs[i * 2].expect("missing AUDF write"), control)),
        })
    }

    fn update(&mut self) -> Voices {
        self.call("AUDIO.Update");
        self.voices()
    }
}

type Voices = [Option<(u8, u8)>; 4];
const QUIET: Voices = [None; 4];

#[test]
fn running_ticks_advance_the_envelope_and_pause_freezes_it() {
    let mut game = Game::with_audio_trace();
    // An ordinary light has no sound. Launch, pause, release and resume.
    assert_eq!(game.audio_frame(7, 0), QUIET);
    assert_eq!(game.audio_frame(7, 1), [None, None, Some((73, 0xaa)), None]);
    assert_eq!(game.audio_frame(5, 0), QUIET);
    assert_eq!(game.audio_frame(7, 0), QUIET);
    assert_eq!(game.audio_frame(5, 0), [None, None, Some((71, 0xaa)), None]);
}

#[test]
fn retry_and_game_over_stop_the_active_effect() {
    for reserves in [1, 0] {
        let mut game = Game::with_audio_trace();
        assert_eq!(game.audio_frame(7, 1)[2], Some((73, 0xaa)));
        game.write(game.addr("PLAY_lives"), reserves);
        game.write(game.addr("PLAY_energy"), 0);
        game.write(game.addr("PLAY_tick"), 63);
        assert_eq!(game.audio_frame(7, 0), QUIET);
        assert_eq!(game.read(game.addr("AUDIO_jumpPitch")), 0);
    }
}

#[test]
fn redraws_leave_overlapping_voices_alone_and_sound_off_cancels_them() {
    let mut game = Game::with_audio_trace();
    // Ignite a bomb, collect a shield and jump on the same tick.
    let grid = game.word("ROOM_cells");
    game.write(grid + 761, 19);
    game.write(grid + 641, 8);
    assert_eq!(
        game.audio_frame(7, 1),
        [None, Some((9, 0xaf)), Some((73, 0xaa)), Some((0, 0x8f))]
    );
    for _ in 0..2 {
        game.call("MACHINE.Paint");
        assert!(game.sound_writes().is_empty());
    }
    game.set_motion(JUMPING, 30);
    game.call("PLAY.ClearEvents");
    assert_eq!(
        game.update(),
        [None, Some((19, 0xaf)), Some((71, 0xaa)), Some((0, 0x8f))]
    );

    game.write(game.addr("PLAY_sound"), 0);
    game.set_motion(TELEPORTING, 116);
    assert_eq!(game.update(), QUIET);
    game.write(game.addr("PLAY_sound"), 1);
    game.set_motion(WALKING, 0);
    game.write(game.addr("PLAY_shield"), 0);
    assert_eq!(game.update(), QUIET);
}

#[test]
fn defeated_enemy_waits_for_the_bonus_sweep() {
    let mut game = Game::with_audio_room(|game| {
        let grid = game.word("ROOM_cells");
        game.write(grid + 49, 43);
        game.write(grid + 641, 8);
    });
    assert_eq!(game.audio_frame_with_hits(7, 0, 1)[1], Some((9, 0xaf)));
    assert_eq!(game.word("PLAY_score"), 610);
    for pitch in (19..240).step_by(10).chain([0]) {
        assert_eq!(game.audio_frame(7, 0)[1], Some((pitch, 0xaf)));
    }
    assert_eq!(game.audio_frame(7, 0)[1], Some((1, 0x8f)));
    assert_eq!(game.audio_frame(7, 0)[1], Some((3, 0x8f)));
}

#[test]
fn blast_animation_depends_on_the_death_cause() {
    for fell_out_of_room in [false, true] {
        let mut game = Game::with_audio_trace();
        game.write(game.word("ROOM_cells") + 761, 10); // Blast under the robot.
        if fell_out_of_room {
            // A fall ends the tick before contact can refresh the old floor.
            game.write(game.addr("PLAY_floor"), 10);
            game.write(game.addr("PLAY_robot") + 2, 178);
        }
        game.input(7, 0, 0, 0);
        game.until("ROOM.Unpack");
        assert_eq!(
            game.sound_writes().contains(&(AUDF1 + 1, 0xaa)),
            !fell_out_of_room
        );
    }
}

#[test]
fn bonus_and_blast_death_play_their_pulses_before_room_change() {
    let mut game = Game::with_audio_trace();
    game.write(game.addr("PLAY_energy"), 2);
    game.call("MAIN.RoomBonus");
    let voice_one = |game: &mut Game| {
        game.sound_writes()
            .into_iter()
            .filter(|&(addr, _)| addr == AUDF1 || addr == AUDF1 + 1)
            .map(|(_, value)| value)
            .collect::<Vec<_>>()
    };
    assert_eq!(voice_one(&mut game), [0, 50, 0xaa, 0, 50, 0xaa, 0]);
    assert_eq!(game.word("PLAY_score"), 200);
    assert_eq!(game.read(game.addr("PLAY_energy")), 0);

    // Start near the end of the rising pitch sweep (Atari Y = 28).
    game.write(game.addr("PLAY_robot") + 2, 28u8.wrapping_sub(72));
    game.call("MAIN.BlastDeath");
    assert_eq!(voice_one(&mut game), [0, 28, 0xaa, 24, 0xaa, 20, 0xaa, 0]);
}

#[test]
fn transporter_covers_the_walking_voice_for_both_halves() {
    let mut game = Game::with_audio_trace();
    game.write(game.addr("PLAY_robot") + MOVE_DIR_OFFSET, 8);
    for (ticks_left, pitch) in [(116, 15), (61, 1), (60, 0), (1, 14)] {
        game.set_motion(TELEPORTING, ticks_left);
        assert_eq!(
            game.update(),
            [Some((pitch, 0x80 | pitch)), None, None, None]
        );
    }
    assert_eq!(game.read(game.addr("AUDIO_stepLevel")), 7);
}

#[test]
fn game_over_animates_the_bombs_in_step_with_the_sound() {
    let mut game = Game::with_audio_trace();
    game.write(game.addr("PLAY_lives"), 0);
    game.write(game.addr("PLAY_energy"), 0);
    game.write(game.addr("PLAY_tick"), 63);
    assert_eq!(game.audio_frame(7, 0), QUIET);

    // The disk-free ending draws THE and END as two rows of bomb lettering.
    let screen = |game: &Game| (0xa000..0xa320).map(|p| game.read(p)).collect::<Vec<_>>();
    let ending = screen(&game);
    assert!(ending.iter().all(|&tile| matches!(tile, 0 | 19)));
    assert_eq!(&ending[2 * 40 + 11..2 * 40 + 16], &[19; 5]);
    assert_eq!(&ending[9 * 40 + 11..9 * 40 + 16], &[19; 5]);
    let glyph = |game: &Game, base| std::array::from_fn::<_, 8, _>(|i| game.read(base + i as u16));
    let bomb = glyph(&game, 0xa498);
    for tick in 1..=224 {
        let noise = match tick {
            76..=135 => Some((0, 0x8f)),
            151..=187 => Some((15 + (tick - 151) * 5, 0x8f)),
            _ => None,
        };
        assert_eq!(
            game.audio_frame(7, 0),
            [None, None, None, noise],
            "tick {tick}"
        );
        let expected = match tick {
            76..=150 if (tick - 76) & 4 == 0 => [0x80, 0x28, 0x28, 0xbe, 0xbe, 0xbe, 0x28, 0],
            76..=150 => glyph(&game, 0xa400 + 9 * 8),
            151..=224 if (tick - 151) & 4 == 0 => [0, 0, 0x28, 0xaa, 0xaa, 0x28, 0, 0],
            151..=224 => glyph(&game, 0xa400 + 10 * 8),
            _ => bomb,
        };
        assert_eq!(glyph(&game, 0x9898), expected, "tick {tick}");
    }
    assert_eq!(glyph(&game, 0xa498), bomb);
    assert_eq!(screen(&game), ending);
    // At 225 frames the next sample must already be on the title.
    assert_eq!(game.audio_frame(7, 0), QUIET);
    assert_eq!(game.read(0xa2a8 + 6), b'P' + 32, "practice title");
    assert!(!screen(&game).contains(&19), "bombs reappeared");
}

#[test]
fn muted_game_over_keeps_animating_while_fire_is_held() {
    let mut game = Game::with_audio_trace();
    game.write(game.addr("PLAY_sound"), 0);
    game.write(game.addr("PLAY_lives"), 0);
    game.write(game.addr("PLAY_energy"), 0);
    game.write(game.addr("PLAY_tick"), 63);
    assert_eq!(game.audio_frame(7, 1), QUIET);
    for _ in 0..76 {
        game.input(7, 0, 1, 0);
        game.until("MACHINE.Sample");
    }
    assert!(game.sound_writes().is_empty());
    assert_eq!(game.read(0x9898), 0x80, "lit fuse");
    for _ in 76..225 {
        game.input(7, 0, 1, 0);
        game.until("MACHINE.Sample");
    }
    assert_eq!(game.read(0xa2a8 + 6), b'P' + 32, "automatic return");
    for fire in [1, 1, 0] {
        game.input(7, 0, fire, 0);
        game.until("MACHINE.Sample");
    }
    assert_eq!(game.read(0x02f4), 0x98, "held fire cannot start a game");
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
// so count CPU work from PlayTick through audio to Paint, then from Paint to Sample.
// Full PAL deadlines, including DMA, are tested separately in Atari800.
#[test]
fn practice_frame_cost() {
    check_practice_frames(Game::practice_image());
}

fn check_practice_frames(image: &CompiledProgram) {
    let bytes = image.object_bytes().len();
    // Includes the disk-free title, checked Motion variants and game-over screen.
    // Collect both workloads even when a selection policy misses a limit.
    let mut violations = Vec::new();
    if bytes > 16_200 { violations.push(format!("practice XEX grew to {bytes} bytes")); }
    for (actors, play_limit, draw_limit, peak_limit) in [
        (false, 365_000, 130_000, 9_000),
        (true, 435_000, 540_000, 17_300),
    ] {
        let mut game = Game::from_image(image);
        game.start_practice();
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
        let input = game.addr("MACHINE_input");
        let console = game.addr("MACHINE_console");
        game.until_pc(sample);
        // Replace sampled input after the real RTS.
        let sp = game.vm.cpu().registers().sp;
        let resume = game.return_pc();
        let (mut logic, mut draw, mut peak) = (0, 0, 0);
        let mut cycles = vec![0_u64; 65536];
        let mut charge = |pc: u16, cost| cycles[usize::from(pc)] += cost;
        for _ in 0..64 {
            game.until_pc(resume);
            game.write(console, 7);
            // Right, no fire, no contacts, fixed enemy decision.
            for (offset, value) in [8, 0, 0, 255].into_iter().enumerate() {
                game.write(input + offset as u16, value);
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
        for (name, value, limit) in [("play", logic, play_limit),
            ("draw", draw, draw_limit), ("peak", peak, peak_limit)] {
            if value > limit {
                violations.push(format!("actors={actors}, {name} took {value} cycles (limit {limit})"));
            }
        }
    }
    assert!(violations.is_empty(), "{}", violations.join(", "));
}

#[path = "support/selection.rs"]
mod selection;

#[test]
#[ignore = "requires a captured standalone practice image"]
fn standalone_selected_practice_frames() {
    check_practice_frames(&selection::image("robot-standalone"));
}

#[test]
#[ignore = "requires a captured standalone full image"]
fn standalone_selected_ladder_paths() {
    let image = selection::image("robot-full");
    // Enter through the actual tick so that the compiler owns the argument
    // convention. Substitute the tile only after the room lookup.
    for (tag, phase, stick, fire, tile, expected) in [
        (WALKING, 0, 0, 0, 22, WALKING),
        (WALKING, 0, 0, 1, 22, JUMPING),
        (WALKING, 0, 1, 0, 22, CLIMBING),
        (JUMPING, 8, 0, 0, 22, JUMPING),
        (JUMPING, 8, 0, 0, 17, WALKING),
        (JUMPING, 25, 0, 0, 17, JUMPING),
    ] {
        let mut game = Game::from_image(&image);
        game.start_practice();
        game.until("MACHINE.Sample");
        game.input(7, stick, fire, 0);
        game.until("PLAY.PlayTick");
        game.set_motion(tag, phase);
        game.write(game.addr("PLAY_fireHeld"), 0);
        let name = if tag == WALKING { "PLAY.Walk" } else { "PLAY.Jump" };
        game.until(name);
        game.write(game.addr("PLAY_floor"), tile);
        game.write(game.addr("PLAY_tick"), if stick == 1 { 4 } else { 1 });
        let resume = game.return_pc();
        let sp = game.vm.cpu().registers().sp;
        let start = game.vm.cpu().cycles();
        game.until_pc(resume);
        let cycles = game.vm.cpu().cycles() - start;
        println!("{name} phase={phase} stick={stick} fire={fire} tile={tile} cycles={cycles} state={:?}", game.motion());
        assert_eq!(sp.wrapping_add(2), game.vm.cpu().registers().sp);
        assert_eq!(game.motion().0, expected);
    }
}

#[test]
#[ignore = "requires the original packed levels, graphics and a captured standalone full image"]
fn standalone_selected_full_frame() {
    let image = selection::image("robot-full");
    let mut game = Game::from_image(&image);
    game.start_practice();
    game.until("MACHINE.Sample");
    let sp = game.vm.cpu().registers().sp;
    game.input(7, 8, 0, 0);
    game.until("PLAY.PlayTick");
    let start = game.vm.cpu().cycles();
    game.until("MACHINE.Paint");
    let draw = game.vm.cpu().cycles();
    game.until("MACHINE.Sample");
    let end = game.vm.cpu().cycles();
    assert_eq!(game.vm.cpu().registers().sp, sp);
    assert_eq!(game.read(game.addr("PLAY_tick")), 1);
    println!("full play={} draw={} state={:?}", draw-start, end-draw, [
        game.word("PLAY_robot"), game.word("ROOM_remaining"),
        game.word("PLAY_score"), u16::from(game.read(game.addr("ROOM_enemies"))),
    ]);
}
