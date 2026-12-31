//! Standalone-only differential measurements for the callee-first study.
use actionc_vm::{CompilerVm, ExecutionProfile, VmRunHooks};
use std::path::PathBuf;
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
#[allow(dead_code)]
#[path = "support/tn_machine.rs"]
mod machine;

struct Calls {
    target: u16,
    args: Vec<(u8, u8)>,
}
impl VmRunHooks for Calls {
    type Error = String;

    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let r = vm.cpu().registers();
        if r.pc == self.target {
            self.args.push((r.a, r.x));
        }
        Ok(())
    }
}

fn run(image: &[u8], caller: u16, target: u16, init: u16) -> u64 {
    let mut vm = CompilerVm::default();
    vm.load_atari_object_for_execution(ExecutionProfile::StandaloneObject, image)
        .unwrap();
    let mut calls = Calls {
        target,
        args: vec![],
    };
    let tn = init != 0;
    if tn {
        vm = machine::call(vm, &mut calls, init, &[]);
        calls.args.clear();
    }
    let ram = vm.bus_mut().ram_mut();
    ram.map(0x58, &[0, 0x90, 2, 1]).unwrap();
    ram.map(0x9000, &[0x35; 960]).unwrap();
    let start = vm.cpu().cycles();
    let vm = machine::call(vm, &mut calls, caller, &[5]);
    let ram = vm.bus().ram();
    assert_eq!(ram.read(0xfe), 6);
    if tn {
        assert_eq!(calls.args, [(0, 5), (11, 5), (15, 5)]);
        assert_eq!(ram.read(0xff), 17);
        for i in 0..960 {
            let changed = matches!(i, 242..=251 | 253..=255 | 257..=259);
            assert_eq!(
                ram.read(0x9000 + i),
                if changed { 0xb5 } else { 0x35 },
                "pixel {i}"
            );
        }
    } else {
        assert_eq!(calls.args, [(5, 1), (3, 5)]);
        assert_eq!(ram.read(0xff), 5);
    }
    vm.cpu().cycles() - start
}

#[test]
#[ignore = "requires images from the standalone compiler study"]
fn standalone_single_caller_placement() {
    let dir = PathBuf::from(std::env::var_os("ACTIONC_CALLEE_STUDY").unwrap());
    for name in ["byte", "tn"] {
        for kind in ["before", "after"] {
            let base = dir.join(format!("{name}-{kind}"));
            let image = std::fs::read(base.with_extension("xex")).unwrap();
            let entries = std::fs::read_to_string(base.with_extension("entry")).unwrap();
            let mut addresses = entries.split_whitespace().map(|n| n.parse().unwrap());
            let cycles = run(
                &image,
                addresses.next().unwrap(),
                addresses.next().unwrap(),
                addresses.next().unwrap(),
            );
            eprintln!("{name} {kind} {} bytes {cycles} cycles", image.len());
        }
    }
}
