use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{RunRequest, StopReason, VmRunner};

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
use std::path::Path;

#[test]
fn mode_d_list_is_loaded_relocated_and_writable() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let program = compile_file(
                root.join("fixtures/runtime/compile_time_generators.act"),
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap();
            let (mut vm, profile) = support::vm_for(runtime);
            let load = vm
                .load_atari_object_for_execution(profile, program.object_bytes())
                .unwrap();
            let ram = vm.bus().ram();
            let base = load
                .segments
                .iter()
                .flat_map(|s| s.start..=s.end)
                .find(|&a| (0..3).all(|i| ram.read(a + i) == 0x70) && ram.read(a + 3) == 0x4d)
                .unwrap();
            for row in 0..96 {
                let address = base + 3 + 3 * row;
                assert_eq!(ram.read(address), 0x4d);
                assert_eq!(ram.read_word(address + 1), 0x5400);
            }
            assert_eq!(ram.read(base + 291), 0x41);
            assert_eq!(ram.read_word(base + 292), base);
            vm.bus_mut().ram_mut().write(0x600, 20);
            let result = VmRunner::new(vm).run(RunRequest {
                max_steps: 500,
                ..Default::default()
            });
            assert_eq!(
                result.stop_reason(),
                StopReason::StepLimit { max_steps: 500 }
            );
            assert_eq!(result.memory().read(0x601), 0x54);
            assert_eq!(result.memory().read(base + 20), 99);
        }
    }
}

#[test]
fn generated_sine_tables_are_readable_at_runtime() {
    let text = include_str!("../../../fixtures/runtime/generated_sine.act")
        .replace("\r\n", "\n")
        .replace("BYTE index,result", "BYTE index=$600,result=$601");
    for source in [text.clone(), text.replace('\n', "\r\n")] {
        let file = support::Source::new(&source);
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in [Runtime::ActionCart, Runtime::Standalone] {
                let program = compile_file(
                    &file.0,
                    &CompileOptions::for_mode(mode).with_runtime(runtime),
                )
                .unwrap();
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, program.object_bytes())
                    .unwrap();
                vm.bus_mut().ram_mut().write(0x600, 8);
                let result = VmRunner::new(vm).run(RunRequest {
                    max_steps: 500,
                    ..Default::default()
                });
                assert_eq!(
                    result.stop_reason(),
                    StopReason::StepLimit { max_steps: 500 }
                );
                assert_eq!(result.memory().read(0x601), 8 + 0x52);
            }
        }
    }
}

#[test]
fn const_array_reads_observe_external_writes_and_placed_mutable_data_can_change() {
    // The second name and the machine block model agents outside the
    // read-only source binding. Neither load may be replaced by a literal.
    let src = "
CONST BYTE ARRAY data(2) AT $5000=[11 23]
BYTE ARRAY view(2)=$5000
BYTE ARRAY writable(2) AT $5100=[31 47]
BYTE i=$600, first=$601, second=$602, third=$603
PROC Touch()
  view(i)=71
RETURN
PROC Main()
  first=data(i)
  Touch()
  second=data(i)
  [$A9 $52 $8D $01 $50]
  third=data(i)
  writable(i)==+2
  DO OD
RETURN";
    let file = support::Source::new(src);
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let program = compile_file(
                &file.0,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap();
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, program.object_bytes())
                .unwrap();
            let ram = vm.bus_mut().ram_mut();
            assert_eq!(ram.read(0x5001), 23);
            assert_eq!(ram.read(0x5101), 47);
            ram.write(0x600, 1);
            ram.write(0x5001, 49);
            let result = VmRunner::new(vm).run(RunRequest {
                max_steps: 500,
                ..Default::default()
            });
            assert_eq!(
                result.stop_reason(),
                StopReason::StepLimit { max_steps: 500 }
            );
            let ram = result.memory();
            assert_eq!(ram.read(0x601), 49);
            assert_eq!(ram.read(0x602), 71);
            assert_eq!(ram.read(0x603), 82);
            assert_eq!(ram.read(0x5101), 49);
        }
    }
}

#[test]
fn rebinding_a_placed_word_array_changes_only_its_descriptor() {
    let file = support::Source::new(
        "
CARD ARRAY table(2) AT $5200=[$2345 $4567]
BYTE ARRAY adr(2) AT $5300=[<table >table]
CARD before=$0600, after=$0602
BYTE i=$0604
PROC Main()
  before=table(i)
  table=$5400
  table(i)=42
  after=table(i)
  DO OD
RETURN
",
    );
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let program = compile_file(
                &file.0,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap();
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, program.object_bytes())
                .unwrap();
            let ram = vm.bus_mut().ram_mut();
            assert_eq!(ram.read_word(0x5300), 0x5200);
            ram.write(0x604, 1);
            let result = VmRunner::new(vm).run(RunRequest {
                max_steps: 500,
                ..Default::default()
            });
            assert_eq!(
                result.stop_reason(),
                StopReason::StepLimit { max_steps: 500 }
            );
            let ram = result.memory();
            assert_eq!(ram.read_word(0x600), 0x4567);
            assert_eq!(ram.read_word(0x602), 42);
            assert_eq!(ram.read_word(0x5202), 0x4567);
            assert_eq!(ram.read_word(0x5402), 42);
        }
    }
}
