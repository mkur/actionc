// Copy into the archived VM tests crate. Run binaries built by trial.py directly.
use actionc::compiler::Runtime;
#[path = "support/fixed_point.rs"]
#[allow(dead_code)]
mod support;

#[test]
fn different_indices_around_a_call() {
    let dir = std::path::PathBuf::from(std::env::var_os("AUDIT_DIR").unwrap());
    for (rt, runtime) in [
        ("cart", Runtime::ActionCart),
        ("standalone", Runtime::Standalone),
    ] {
        for case in ["different", "differentzp", "write", "writezp"] {
            for side in ["base", "read"] {
                let image = std::fs::read(dir.join(format!("{side}-Os/{case}-{rt}.xex"))).unwrap();
                assert_eq!(
                    &image[image.len() - 6..image.len() - 2],
                    &[0xe2, 2, 0xe3, 2]
                );
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, &image).unwrap();
                let [lo, hi] = image[image.len() - 2..] else {
                    unreachable!()
                };
                vm.bus_mut()
                    .ram_mut()
                    .map(0x680, &[0xa2, 0xf0, 0x9a, 0x20, lo, hi, 0xea])
                    .unwrap();
                let start = vm.cpu().cycles();
                for seed in 0u8..=255 {
                    let ram = vm.bus_mut().ram_mut();
                    for address in [0x71ff, 0x7208, 0x73ff, 0x7404] {
                        ram.write(address, 0x5a);
                    }
                    for i in 0..4 {
                        ram.write(0x7200 + i, seed.wrapping_add(i as u8));
                        ram.write(0x7204 + i, 0);
                        ram.write(0x7400 + i, 0xcc);
                    }
                    vm.set_pc(0x680);
                    for _ in 0..500 {
                        if vm.cpu().registers().pc == 0x686 {
                            break;
                        }
                        vm.step_cpu().unwrap();
                    }
                    let reg = vm.cpu().registers();
                    assert_eq!((reg.pc, reg.sp), (0x686, 0xf0));
                    let m = vm.bus().ram();
                    for i in 0..4 {
                        let c = seed.wrapping_add(i as u8);
                        let result = match c {
                            0..32 => c + 64,
                            32..96 => c - 32,
                            _ => c,
                        };
                        assert_eq!(m.read(0x7200 + i), c);
                        assert_eq!(m.read(0x7204 + i), result);
                        assert_eq!(
                            m.read(0x7403 - i),
                            if case.starts_with("write") { c } else { 0xcc }
                        );
                    }
                    for address in [0x71ff, 0x7208, 0x73ff, 0x7404] {
                        assert_eq!(m.read(address), 0x5a);
                    }
                }
                eprintln!("{case}-{rt} {side} {} cycles", vm.cpu().cycles() - start);
            }
        }
    }
}
