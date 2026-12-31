use std::path::{Path, PathBuf};

use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{
    BusAccess, CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind, OS_ROM_BASE, RunRequest,
    StopReason, VmRunner,
};

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture() -> PathBuf {
    repository_root().join("fixtures/runtime/static_array_affine_index.act")
}

fn vm_for_runtime(runtime: Runtime) -> CompilerVm {
    let mut vm = CompilerVm::default();
    if runtime == Runtime::ActionCart {
        let roms = repository_root().join("roms");
        vm.load_image_bytes(
            ImageKind::Cartridge,
            "action.rom",
            DEFAULT_CART_BASE,
            std::fs::read(roms.join("action.rom")).expect("read Action! cartridge"),
        )
        .expect("load Action! cartridge");
        vm.load_image_bytes(
            ImageKind::Rom,
            "altirraos-xl.rom",
            OS_ROM_BASE,
            std::fs::read(roms.join("altirraos-xl.rom")).expect("read Atari OS ROM"),
        )
        .expect("load Action! cartridge");
    }
    vm
}

#[atari_test::case]
fn widened_static_byte_indexes_cross_pages_in_every_mode_and_runtime() {
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        for runtime in atari_test::runtimes!(Runtime) {
            let compiled = compile_file(
                fixture(),
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap_or_else(|error| panic!("compile {mode:?}/{runtime:?}: {error}"));
            let profile = match runtime {
                Runtime::ActionCart => ExecutionProfile::CartridgeObject,
                Runtime::Standalone => ExecutionProfile::StandaloneObject,
            };
            let mut vm = vm_for_runtime(runtime);
            vm.load_atari_object_for_execution(profile, compiled.object_bytes())
                .unwrap_or_else(|error| panic!("load {mode:?}/{runtime:?}: {error}"));
            let outcome = VmRunner::new(vm).run(RunRequest {
                max_steps: 20_000,
                history_len: 8,
                ..RunRequest::default()
            });
            assert_eq!(
                outcome.stop_reason(),
                StopReason::StepLimit { max_steps: 20_000 },
                "unexpected stop for {mode:?}/{runtime:?}: {:?}",
                outcome.report
            );
            let results = (0x0600..=0x0604)
                .map(|address| outcome.memory().read(address))
                .collect::<Vec<_>>();
            assert_eq!(results, [10, 20, 30, 40, 50], "{mode:?}/{runtime:?}");
            let writes = [0x403F, 0x4120, 0x4121, 0x413D, 0x413E]
                .map(|address| outcome.memory().read(address));
            assert_eq!(writes, [11, 21, 31, 41, 51], "{mode:?}/{runtime:?}");
        }
    }
}

#[atari_test::case]
fn indexed_stores_keep_their_index_reads_before_volatile_input() {
    let source = support::Source::new(
        r#"
VOLATILE BYTE input=$6100
BYTE index=$E0
BYTE POINTER target=$6120
BYTE ARRAY direct(320)=$7400

PROC Main()
  target(index)=input&15
  direct(CARD(index)+30)=input&15
  DO OD
RETURN
"#,
    );
    for (runtime, profile) in [
        (Runtime::ActionCart, ExecutionProfile::CartridgeObject),
        (Runtime::Standalone, ExecutionProfile::StandaloneObject),
    ] {
        if atari_test::standalone_only!() && runtime != Runtime::Standalone {
            continue;
        }
        let compiled = compile_file(
            &source.0,
            &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime),
        )
        .unwrap_or_else(|error| panic!("compile {runtime:?}: {error}"));
        let mut vm = vm_for_runtime(runtime);
        vm.load_atari_object_for_execution(profile, compiled.object_bytes())
            .unwrap();
        vm.bus_mut().ram_mut().write(0xE0, 0xFF);
        vm.bus_mut().ram_mut().write(0x6100, 0x9B);
        vm.bus_mut().ram_mut().write_word(0x6120, 0x7200);
        for address in [0xE0, 0x6100, 0x72FF, 0x751D] {
            vm.bus_mut().add_watchpoint(address);
        }
        let outcome = VmRunner::new(vm).run(RunRequest {
            max_steps: 1000,
            ..Default::default()
        });
        assert_eq!(
            outcome.stop_reason(),
            StopReason::StepLimit { max_steps: 1000 },
            "{runtime:?}",
        );
        let vm = outcome.into_vm();
        let events: Vec<_> = vm
            .bus()
            .events()
            .iter()
            .filter(|event| {
                matches!(event.address, 0xE0 | 0x6100) || event.access == BusAccess::Write
            })
            .map(|event| (event.access, event.address, event.value))
            .collect();
        assert_eq!(
            events,
            [
                (BusAccess::Read, 0xE0, 0xFF),
                (BusAccess::Read, 0x6100, 0x9B),
                (BusAccess::Write, 0x72FF, 0x0B),
                (BusAccess::Read, 0xE0, 0xFF),
                (BusAccess::Read, 0x6100, 0x9B),
                (BusAccess::Write, 0x751D, 0x0B),
            ],
            "{runtime:?}",
        );
    }
}

#[atari_test::case]
fn guarded_index_keeps_the_reload_only_on_the_swap_path() {
    use BusAccess::{Read, Write};
    let source = support::Source::new(
        "BYTE i=$F0,value=$F1 BYTE ARRAY cells(256)=$7200 PROC Main() \
         IF i<255 THEN IF cells(i+1)<cells(i) THEN \
         value=cells(i+1) cells(i+1)=cells(i) cells(i)=value FI FI DO OD RETURN",
    );
    for runtime in atari_test::runtimes!(Runtime) {
        let compiled = compile_file(
            &source.0,
            &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime),
        )
        .unwrap();
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, compiled.object_bytes())
            .unwrap();
        for address in [0x72FE, 0x72FF] {
            vm.bus_mut().add_watchpoint(address);
        }
        for (i, left, right) in [(254, 5, 3), (254, 3, 5), (255, 5, 3)] {
            let mut case = vm.clone();
            case.bus_mut().ram_mut().write(0xF0, i);
            case.bus_mut()
                .ram_mut()
                .map(0x72FD, &[0xAA, left, right, 0xBB])
                .unwrap();
            let vm = VmRunner::new(case)
                .run(RunRequest {
                    max_steps: 300,
                    ..Default::default()
                })
                .into_vm();
            let events = vm.bus().events();
            let reads: Vec<_> = events
                .iter()
                .take_while(|e| e.access == Read)
                .map(|e| e.address)
                .collect();
            let writes: Vec<_> = events
                .iter()
                .filter(|e| e.access == Write)
                .map(|e| (e.address, e.value))
                .collect();
            if i == 255 {
                assert!(events.is_empty());
            } else if left > right {
                assert_eq!(reads, [0x72FF, 0x72FE, 0x72FF, 0x72FE]);
                assert_eq!(writes, [(0x72FF, left), (0x72FE, right)]);
            } else {
                assert_eq!(reads, [0x72FF, 0x72FE]);
                assert!(writes.is_empty());
            }
            assert_eq!(vm.bus().ram().read(0x72FD), 0xAA);
            assert_eq!(vm.bus().ram().read(0x7300), 0xBB);
        }
    }
}

#[atari_test::case]
fn guarded_displacement_preserves_page_crossings_and_unguarded_byte_wrap() {
    let source = support::Source::new(
        "BYTE i=$F0,a=$600,b=$601 BYTE ARRAY cells(256)=$70FC PROC Main() \
         IF i<=252 THEN a=cells(i+3) FI b=cells(i+3) DO OD RETURN",
    );
    for runtime in atari_test::runtimes!(Runtime) {
        for origin in [0x3000, 0x41C7] {
            let compiled = compile_file(
                &source.0,
                &CompileOptions::for_mode(CompileMode::Mir6502)
                    .with_runtime(runtime)
                    .with_origin(origin),
            )
            .unwrap();
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, compiled.object_bytes())
                .unwrap();
            for offset in 0..=255 {
                vm.bus_mut().ram_mut().write(0x70FC + offset, offset as u8);
            }
            for i in [0u8, 1, 252, 253, 255] {
                let mut case = vm.clone();
                case.bus_mut().ram_mut().write(0xF0, i);
                case.bus_mut().ram_mut().map(0x600, &[0xCC; 2]).unwrap();
                let result = VmRunner::new(case).run(RunRequest {
                    max_steps: 300,
                    ..Default::default()
                });
                assert_eq!(
                    result.memory().read(0x600),
                    i.checked_add(3).unwrap_or(0xCC)
                );
                assert_eq!(result.memory().read(0x601), i.wrapping_add(3));
            }
        }
    }
}
