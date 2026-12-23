use actionc_vm::{CompilerVm, ExecutionProfile};
use std::fs;
fn num(s: &str) -> u16 {
    u16::from_str_radix(s, 16).unwrap()
}
fn main() {
    println!("build,kernel,body_bytes,total_cycles,local_cycles");
    for dir in std::env::args().skip(1) {
        let build = std::path::Path::new(&dir)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        let asm = fs::read_to_string(format!("{dir}/bench-standalone.asm")).unwrap();
        let image = fs::read(format!("{dir}/bench-standalone.xex")).unwrap();
        for name in [
            "COUNTDOWN_FOR",
            "COUNTDOWN_WHILE",
            "SIEVE1028",
            "SIEVE1899",
            "BSORT",
            "GUESSING",
            "MONTECARLO",
        ] {
            if std::env::var("ONLY").is_ok_and(|s| !s.split(',').any(|n| n == name)) {
                continue;
            }
            let key = format!("; ===== PROC BENCH.{name}.Run $");
            let tail = asm.lines().find_map(|s| s.strip_prefix(&key)).unwrap();
            assert!(!tail.contains(" entry "));
            let (begin, end) = (num(&tail[..4]), num(&tail[7..11]));
            let mut vm = CompilerVm::default();
            vm.load_atari_object_for_execution(ExecutionProfile::StandaloneObject, &image)
                .unwrap();
            let sp = vm.cpu().registers().sp;
            let ram = vm.bus_mut().ram_mut();
            ram.map(0x600, &[0x20, begin as u8, (begin >> 8) as u8, 0xea])
                .unwrap();
            ram.write(0x7fff, 0x33);
            ram.write(0xa000, 0x77);
            vm.set_pc(0x600);
            vm.step_cpu().unwrap();
            let start = vm.cpu().cycles();
            let mut counts = vec![(0u64, 0u64); 65536];
            let mut random = 0u32;
            let mut hits = 0;
            let mut last = 0;
            let mut ticks = 0;
            loop {
                let pc = vm.cpu().registers().pc;
                if pc == 0x603 {
                    break;
                }
                let ram = vm.bus().ram();
                if name == "MONTECARLO"
                    && [0xad, 0xae, 0xac].contains(&ram.read(pc))
                    && matches!(ram.read_word(pc + 1), 0xd20a | 0x0700)
                {
                    random = random.wrapping_mul(1664525).wrapping_add(1013904223);
                    let value = (random >> 24) as u8;
                    let ram = vm.bus_mut().ram_mut();
                    // use an ordinary input latch instead of the emulated POKEY register
                    ram.write(pc + 1, 0x00);
                    ram.write(pc + 2, 0x07);
                    ram.write(0x700, value);
                    if ticks % 2 == 1 && last * last + u32::from(value & 127).pow(2) <= 127 * 127 {
                        hits += 1
                    }
                    last = u32::from(value & 127);
                    ticks += 1;
                }
                let t = vm.cpu().cycles();
                assert!(t - start < 800_000_000, "{name} timeout");
                vm.step_cpu().unwrap();
                let c = &mut counts[pc as usize];
                c.0 += 1;
                c.1 += vm.cpu().cycles() - t;
            }
            assert_eq!(sp, vm.cpu().registers().sp);
            let ram = vm.bus().ram();
            assert_eq!((ram.read(0x7fff), ram.read(0xa000)), (0x33, 0x77));
            let total = vm.cpu().cycles() - start;
            let local = counts[begin as usize..end as usize]
                .iter()
                .map(|(_, x)| *x)
                .sum::<u64>();
            match name {
                "SIEVE1028" => assert_eq!(ram.read_word(0xe6), 1028),
                "SIEVE1899" => assert_eq!(ram.read_word(0xe0), 1899),
                "BSORT" => {
                    for i in 0..255 {
                        assert_eq!(ram.read(0x8000 + i), 1 + i as u8);
                    }
                }
                "GUESSING" => {
                    let l = asm
                        .lines()
                        .skip_while(|line| *line != "global_BENCH_GUESSING_matches:")
                        .find_map(|s| s.split_once("; $"))
                        .unwrap()
                        .1;
                    assert_eq!(ram.read_word(num(&l[..4])), 1000);
                }
                "MONTECARLO" => {
                    assert_eq!((ticks, hits), (20000, 7793));
                    assert_eq!(ram.read_word(0xe6), hits);
                    assert_eq!(ram.read_word(0xec), hits * 4);
                }
                _ => {
                    for p in 0xcb..=0xd1 {
                        assert_eq!(ram.read(p), if name == "COUNTDOWN_FOR" { 0 } else { 255 });
                    }
                }
            }
            assert_eq!(total, counts.iter().map(|r| r.1).sum::<u64>());
            println!("{build},{name},{},{total},{local}", end - begin);
            let trace: String = counts
                .iter()
                .enumerate()
                .filter(|(_, r)| r.0 > 0)
                .map(|(pc, r)| format!("{pc},{},{}\n", r.0, r.1))
                .collect();
            fs::write(format!("{dir}/{name}.csv"), trace).unwrap();
        }
    }
}
