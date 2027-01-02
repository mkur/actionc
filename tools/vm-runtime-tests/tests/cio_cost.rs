//! Run unchanged against each revision, including its embedded modules.
use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, Runtime, compile_file};
use actionc_vm::{CH_KEY_CODE, CompilerVm, ExecutionProfile, SAVMSC_SCREEN_MEMORY_POINTER};
use std::path::Path;

#[derive(Clone, Copy, Debug)]
enum Workload {
    Digit,
    Copy,
    Image,
    Koala,
}

#[test]
#[ignore = "standalone comparative measurements"]
fn checked_cio_cost() {
    use Workload::*;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file: Vec<u8> = (0..=255).chain([0, 0x0d, 0x0a, 0x88, 0xff]).collect();
    let island = include_bytes!("../../../samples/graphics/koala/ISLAND.PIC");
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(Runtime::Standalone)
            .with_optimization_goal(goal);
        for (case, path) in [
            (Digit, "samples/option-result/main.act"),
            (Copy, "tools/vm-runtime-tests/fixtures/cio-burst.act"),
            (Image, "samples/graphics/koala/viewer.act"),
            (Koala, "samples/graphics/koala/high-level.act"),
        ] {
            let program = compile_file(root.join(path), &options).unwrap();
            let mut vm = CompilerVm::default();
            vm.load_bundled_altirra_os().unwrap();
            vm.load_atari_object_for_execution(
                ExecutionProfile::StandaloneObject,
                program.object_bytes(),
            )
            .unwrap();
            let ram = vm.bus_mut().ram_mut();
            ram.write(0x0350, 0x0f);
            ram.write(0x0360, 0xff);
            ram.write(0x0370, 0xff);
            match case {
                Digit => {
                    let [lo, hi] = program.run_address().to_le_bytes();
                    ram.map(0x600, &[0x20, lo, hi, 0xea]).unwrap();
                    vm.set_pc(0x600);
                    vm.add_host_file_bytes("D:DIGIT.TXT", b"7");
                }
                Copy => {
                    vm.add_host_file_bytes("D:BLOCK.BIN", file.as_slice());
                    vm.add_host_output("D:COPY.BIN");
                }
                Image | Koala => {
                    ram.write_word(SAVMSC_SCREEN_MEMORY_POINTER, 0x8000);
                    ram.write(CH_KEY_CODE, 0x0c);
                    vm.add_host_file_bytes("D:ISLAND.PIC", island);
                }
            }
            let finished = |vm: &CompilerVm| match case {
                Digit => vm.cpu().registers().pc == 0x603,
                Copy => vm.cpu().registers().pc == 0x7f0,
                Image | Koala => vm.bus().ram().read(CH_KEY_CODE) == 0xff,
            };
            for _ in 0..3_000_000 {
                if finished(&vm) {
                    break;
                }
                vm.step_cpu().unwrap();
            }
            assert!(finished(&vm));
            match case {
                Digit => assert_eq!(vm.bus().cio_channel0_output(), b"7\x9b"),
                Copy => assert_eq!(vm.host_file_bytes("D:COPY.BIN"), Some(file.as_slice())),
                Image | Koala => {
                    let hash = (0x8000..0x8000 + 7680).fold(0x811c9dc5u32, |v, addr| {
                        (v ^ u32::from(vm.bus().ram().read(addr))).wrapping_mul(16777619)
                    });
                    assert_eq!(hash, 0xfc84d034);
                }
            }
            let calls = vm
                .bus()
                .cio_observations()
                .iter()
                .filter(|o| o.channel == Some(2) || (matches!(case, Copy) && o.channel == Some(3)))
                .map(|o| (o.command, o.length))
                .collect::<Vec<_>>();
            let mut data = 0;
            let mut in_data = false;
            for line in program.source_listing().lines() {
                if line.starts_with("; =====") {
                    in_data = line.starts_with("; ===== DATA ");
                } else if in_data && let Some(bytes) = line.trim_start().strip_prefix(".BYTE ") {
                    data += bytes.split(';').next().unwrap().split(',').count();
                }
            }
            eprintln!(
                "{goal:?} {case:?} XEX={} data={data} cycles={} calls={calls:?}",
                program.object_bytes().len(),
                vm.cpu().cycles()
            );
        }
    }
}
