// Build as a temporary test in tools/vm-runtime-tests using the pinned actionc-vm.
include!("mr_robot.rs");

// VM 7ec0cc4 counts taken branches and indexed reads at a fixed cost.
// Charge an extra cycle on each actual page crossing for these NMOS opcodes.
fn timed(game: &mut Game, stop: u16) -> u64 {
    let start = game.vm.cpu().cycles();
    let mut extra = 0;
    for _ in 0..500_000 {
        let regs = game.vm.cpu().registers();
        let pc = regs.pc;
        let op = game.read(pc);
        let low = game.read(pc + 1);
        let crossed = match op {
            0x1d | 0x3d | 0x5d | 0x7d | 0xbc | 0xbd | 0xdd | 0xfd => {
                low.checked_add(regs.x).is_none()
            }
            0x19 | 0x39 | 0x59 | 0x79 | 0xb9 | 0xbe | 0xd9 | 0xf9 => {
                low.checked_add(regs.y).is_none()
            }
            0x11 | 0x31 | 0x51 | 0x71 | 0xb1 | 0xd1 | 0xf1 => {
                game.read(u16::from(low)).checked_add(regs.y).is_none()
            }
            _ => false,
        };
        game.vm.step_cpu().unwrap();
        let next = game.vm.cpu().registers().pc;
        extra += u64::from(crossed || (op & 0x1f == 0x10 && (pc + 2) >> 8 != next >> 8));
        if next == stop {
            return game.vm.cpu().cycles() - start + extra;
        }
    }
    panic!("did not reach ${stop:04x}");
}

#[test]
fn paired_frames() {
    let stem = std::path::PathBuf::from(std::env::var_os("IMAGE").unwrap());
    let image = std::fs::read(stem.with_extension("xex")).unwrap();
    let practice = stem.file_name().unwrap() == "robot-standalone";
    for actors in [false, true] {
        if actors && !practice {
            continue;
        }
        let (mut vm, profile) = support::vm_for(Runtime::Standalone);
        vm.load_atari_object_for_execution(profile, &image).unwrap();
        let listing = std::fs::read_to_string(stem.with_extension("asm")).unwrap();
        let mut game = Game { vm, listing };
        game.start_practice();
        if actors {
            let grid = game.word("ROOM_cells");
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
        let sp = game.vm.cpu().registers().sp;
        let resume = game.return_pc();
        let (mut logic, mut draw, mut peak) = (0, 0, 0);
        for _ in 0..64 {
            game.until_pc(resume);
            game.write(console, 7);
            for (offset, value) in [8, 0, 0, 255].into_iter().enumerate() {
                game.write(input + offset as u16, value);
            }
            game.until_pc(play);
            let p = timed(&mut game, paint);
            let d = timed(&mut game, sample);
            logic += p;
            draw += d;
            peak = peak.max(p + d);
            assert_eq!(game.vm.cpu().registers().sp, sp);
        }
        assert_eq!(game.read(game.addr("PLAY_tick")), 64);
        println!("actors_added={actors} logic={logic} draw={draw} peak={peak}");
    }
}
