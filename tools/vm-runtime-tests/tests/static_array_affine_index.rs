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

#[test]
fn widened_static_byte_indexes_cross_pages_in_every_mode_and_runtime() {
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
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

#[test]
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
