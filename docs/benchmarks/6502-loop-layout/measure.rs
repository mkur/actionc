// Feed a manifest of native entry points on stdin. All addresses are hexadecimal.
use actionc_vm::{CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind, OS_ROM_BASE};
use std::{fs, io};

fn reference(kernel: &str) -> (Vec<u8>, Vec<u16>, u16) {
    if kernel == "BSORT" {
        // Check the two stores for every swap, including order and values, below.
        return ((1..=255).collect(), vec![], 0);
    }
    let odd = kernel == "SIEVE1899";
    let mut flags = vec![1; 8192];
    let mut marks = vec![];
    let mut empty = 0;
    for i in if odd { 0..8192 } else { 2..92 } {
        if flags[i] == 0 {
            continue;
        }
        let p = if odd { 2 * i + 3 } else { i };
        if i + p >= 8192 {
            empty += 1;
        }
        for j in (i + p..8192).step_by(p) {
            flags[j] = 0;
            marks.push(0x8000 + j as u16);
        }
    }
    assert_eq!(
        flags[if odd { 0 } else { 2 }..]
            .iter()
            .map(|&v| u16::from(v))
            .sum::<u16>(),
        kernel[5..].parse::<u16>().unwrap()
    );
    (flags, marks, empty)
}

fn run(build: &str, kernel: &str, image: &str, lo: u16, hi: u16) {
    let (expected, marks, empty) = reference(kernel);
    let mut vm = CompilerVm::default();
    let profile = if build.starts_with("cart") {
        for (kind, name, base) in [
            (ImageKind::Cartridge, "action.rom", DEFAULT_CART_BASE),
            (ImageKind::Rom, "altirraos-xl.rom", OS_ROM_BASE),
        ] {
            vm.load_image_bytes(kind, name, base, fs::read(format!("roms/{name}")).unwrap())
                .unwrap();
        }
        ExecutionProfile::CartridgeObject
    } else {
        ExecutionProfile::StandaloneObject
    };
    let data = fs::read(image).unwrap();
    if matches!(build, "mp" | "oscar") {
        // Both peer XEXs have one code/data segment and a $02e0 run vector.
        // The VM's Action! object profile expects a $02e2 vector.
        assert_eq!(data[..4], [255, 255, 0, 32]);
        let end = u16::from_le_bytes([data[4], data[5]]) as usize;
        let size = end + 1 - 0x2000;
        assert_eq!(data.len(), size + 12);
        assert_eq!(data[6 + size..10 + size], [0xe0, 2, 0xe1, 2]);
        vm.bus_mut()
            .ram_mut()
            .map(0x2000, &data[6..6 + size])
            .unwrap();
    } else {
        vm.load_atari_object_for_execution(profile, &data).unwrap();
    }
    let sp = vm.cpu().registers().sp;
    let ram = vm.bus_mut().ram_mut();
    ram.map(0x600, &[0xa2, 0xff, 0x20, lo as u8, (lo >> 8) as u8, 0xea])
        .unwrap();
    if build == "mp" {
        ram.write(0x80, 0);
    }
    if build == "oscar" {
        ram.write_word(0xa1, 0x77fe);
    }
    let after = 0x8000 + expected.len() as u16;
    ram.write(0x7fff, 0x33);
    ram.write(after, 0x77);
    vm.set_pc(0x600);
    vm.step_cpu().unwrap();
    vm.step_cpu().unwrap();
    assert_eq!(vm.cpu().registers().pc, lo);
    let start = vm.cpu().cycles();
    let mut local = 0;
    let mut fills = 0;
    let mut fill_return = None;
    let mut writes = 0;
    let mut comparisons = 0;
    let mut sort = [0u8; 255];
    let mut branches = std::collections::BTreeMap::new();
    let mut jumps = std::collections::BTreeMap::new();
    loop {
        let reg = vm.cpu().registers();
        let pc = reg.pc;
        if pc == 0x605 {
            break;
        }
        let t = vm.cpu().cycles();
        assert!(
            t - start < 50_000_000,
            "{build} {kernel} timeout at {pc:04x}"
        );
        if !(lo..hi).contains(&pc) {
            vm.step_cpu().unwrap();
            continue;
        }
        let ram = vm.bus().ram();
        if let Some(ret) = fill_return.take() {
            assert_eq!(pc, ret);
            assert!((0x8000..0xa000).all(|p| ram.read(p) == 1));
        }
        let op = ram.read(pc);
        match op {
            0x20 => {
                assert_eq!(writes, fills * marks.len());
                assert_ne!(kernel, "BSORT");
                if fills != 0 {
                    for (i, &v) in expected.iter().enumerate() {
                        assert_eq!(ram.read(0x8000 + i as u16), v);
                    }
                }
                fills += 1;
                fill_return = Some(pc + 3);
            }
            0x4c => *jumps.entry(pc).or_insert(0_u64) += 1,
            0x91 => {
                let ptr = ram.read(pc + 1) as u16;
                let dst = ram.read_word(ptr).wrapping_add(reg.y as u16);
                assert_eq!((dst, reg.a), (marks[writes % marks.len()], 0));
                writes += 1;
            }
            0xd9 | 0xdd if kernel == "BSORT" => {
                let i = if op == 0xdd { reg.x } else { reg.y } as usize;
                assert_eq!(ram.read_word(pc + 1), 0x8000);
                assert_eq!(i, comparisons % 254);
                assert_eq!(reg.a, sort[i + 1]);
                comparisons += 1;
            }
            0x99 | 0x9d if kernel == "BSORT" => {
                let i = if op == 0x9d { reg.x } else { reg.y } as usize;
                let dst = (ram.read_word(pc + 1) - 0x8000) as usize + i;
                if writes < 255 {
                    assert_eq!((dst, reg.a), (writes, 255 - writes as u8));
                    sort[dst] = reg.a;
                } else {
                    assert_eq!(i, (comparisons - 1) % 254);
                    if (writes - 255) % 2 == 0 {
                        assert!(sort[i] > sort[i + 1]);
                        sort.swap(i, i + 1);
                        assert_eq!(dst, i + 1);
                    } else {
                        assert_eq!(dst, i);
                    }
                    assert_eq!(reg.a, sort[dst]);
                }
                writes += 1;
            }
            _ => {}
        }
        vm.step_cpu().unwrap();
        let elapsed = vm.cpu().cycles() - t;
        local += elapsed;
        if op & 0x1f == 0x10 && elapsed >= 3 {
            // The pinned VM charges no extra cycle across a page boundary.
            assert_eq!(elapsed, 3);
            let dst = vm.cpu().registers().pc;
            *branches.entry((pc + 2, dst)).or_insert(0_u64) += 1;
        }
    }
    assert_eq!(vm.cpu().registers().sp, sp);
    let ram = vm.bus().ram();
    assert_eq!((ram.read(0x7fff), ram.read(after)), (0x33, 0x77));
    for (i, &v) in expected.iter().enumerate() {
        assert_eq!(ram.read(0x8000 + i as u16), v, "{build} {kernel} [{i}]");
    }
    if kernel == "BSORT" {
        assert_eq!(
            (fills, comparisons, writes),
            (0, 254 * 254, 255 + 2 * 32385)
        );
    } else {
        assert_eq!((fills, writes), (10, 10 * marks.len()));
        let result = if build == "oscar" {
            0x0608
        } else if kernel == "SIEVE1028" {
            0xe6
        } else {
            0xe0
        };
        assert_eq!(ram.read_word(result), kernel[5..].parse::<u16>().unwrap());
    }
    let total = vm.cpu().cycles() - start;
    // Shift all local control-flow PCs together. Nothing here changes branch length.
    let mut page = [0u64; 256];
    for ((next, dst), hits) in branches {
        for (offset, p) in page.iter_mut().enumerate() {
            if (next as usize + offset) >> 8 != (dst as usize + offset) >> 8 {
                *p += hits;
            }
        }
    }
    let peak = jumps.values().max().copied().unwrap_or_default();
    println!(
        "{build},{kernel},{lo:04X},{},{total},{local},{},{},{peak},{writes},{},{}",
        hi - lo,
        page[0],
        local + page[0],
        10 * empty,
        page.iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    );
}

fn main() {
    for line in io::stdin().lines() {
        let line = line.unwrap();
        let f: Vec<_> = line.split('\t').collect();
        run(
            f[0],
            f[1],
            f[2],
            u16::from_str_radix(f[3], 16).unwrap(),
            u16::from_str_radix(f[4], 16).unwrap(),
        );
    }
}
