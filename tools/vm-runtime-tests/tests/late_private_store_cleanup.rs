//! Compare public writes and ABI state with only terminal cleanup toggled.
use actionc::{
    compiler::Runtime,
    mir6502::{self, Mir6502Config},
};
use actionc_vm::{BusAccess, CompilerVm, VmRunHooks};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
#[allow(dead_code)]
#[path = "support/tn_machine.rs"]
mod machine;
#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
struct Observe;
impl VmRunHooks for Observe {
    type Error = String;
    fn before_step(&mut self, _: &mut CompilerVm) -> Result<(), String> {
        Ok(())
    }
}

// The first two images measure cleanup alone. Check the same VM state
// under the default standalone scheduler as well.
fn cleanup_configs(runtime: Runtime) -> impl Iterator<Item = Mir6502Config> {
    let linked = [false, true].map(|enabled| Mir6502Config {
        enable_placement_consolidation: runtime != Runtime::Standalone,
        enable_late_private_store_cleanup: enabled,
        ..Mir6502Config::optimized()
    });
    linked
        .into_iter()
        .chain((runtime == Runtime::Standalone).then(Mir6502Config::optimized))
}

fn compile(
    text: &str,
    origin: u16,
    runtime: Runtime,
    config: &Mir6502Config,
) -> actionc::codegen::CodegenOutput {
    let source = support::Source::new(text);
    let loaded = actionc::includes::load_program_with_expanded_source(&source.0).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &loaded.program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let input = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&loaded.program, &model),
    ))
    .unwrap();
    mir6502::generate_output_with_config_and_runtime(&input, origin, config, runtime).unwrap()
}

#[test]
fn terminal_cleanup_preserves_argument_bytes_public_writes_and_returns() {
    let text = include_str!("../../../fixtures/runtime/argument_staging.act").replace("\r\n", "\n");
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for origin in [0x3000, 0x41c7] {
            let mut baseline = BTreeMap::new();
            let mut images = Vec::new();
            for config in cleanup_configs(runtime) {
                let mut lf = None;
                for crlf in [false, true] {
                    let text = if crlf {
                        text.replace('\n', "\r\n")
                    } else {
                        text.clone()
                    };
                    // Exercise CRLF through an actual source file and include loader.
                    let output = compile(&text, origin, runtime, &config);
                    let image = actionc::codegen::format_load_file(&output);
                    if let Some(lf) = &lf {
                        assert_eq!(lf, &image);
                    } else {
                        lf = Some(image.clone());
                    }
                    let (mut vm, profile) = support::vm_for(runtime);
                    vm.load_atari_object_for_execution(profile, &image).unwrap();
                    for address in 0x680..=0x684 {
                        vm.bus_mut().add_watchpoint(address);
                    }
                    for name in ["ForwardAdd", "ForwardSub", "FourByte", "FivePlain"] {
                        let entry = output
                            .routine_addresses
                            .iter()
                            .find(|r| r.name == name)
                            .unwrap()
                            .address;
                        for first in [0u16, 1, 0xff, 0x100, 0x7fff, 0x8000, 0xffff] {
                            let second = first ^ 0xa55a;
                            let tag = (first >> 8) as u8;
                            let mut args = first.to_le_bytes().to_vec();
                            args.extend(second.to_le_bytes());
                            if name != "FourByte" {
                                args.push(tag);
                            }
                            let value = match name {
                                "ForwardAdd" | "FourByte" => first.wrapping_add(1),
                                "ForwardSub" => first.wrapping_sub(1),
                                _ => first,
                            };
                            let mut expected = value.to_le_bytes().to_vec();
                            expected.extend(second.to_le_bytes());
                            if name != "FourByte" {
                                expected.push(tag);
                            }
                            vm.bus_mut().clear_events();
                            vm = machine::call(vm, &mut Observe, entry, &args);
                            assert_eq!(machine::bytes(&vm, 0x680, expected.len()), expected);
                            let writes = vm
                                .bus()
                                .events()
                                .iter()
                                .filter(|e| e.access == BusAccess::Write)
                                .map(|e| (e.address, e.value))
                                .collect::<Vec<_>>();
                            let r = vm.cpu().registers();
                            let state = (writes, r.a, r.x, r.y, r.sp, r.status);
                            let key = (name, first);
                            if !config.enable_late_private_store_cleanup && !crlf {
                                baseline.insert(key, state);
                            } else {
                                assert_eq!(
                                    state, baseline[&key],
                                    "{runtime:?}/{origin:04x}/{name}/{first}"
                                );
                            }
                        }
                    }
                }
                images.push(lf.unwrap());
            }
            assert!(images[1].len() < images[0].len(), "{runtime:?} at {origin:04x}");
        }
    }
}

#[test]
fn caller_pointer_observes_source_and_abi_storage_after_a_generated_routine_returns() {
    // Give the observed pool bytes source ownership. Undeclared compiler
    // temporaries have no source-visible value after their definition dies.
    let fixture = include_str!("../../../fixtures/runtime/argument_staging.act")
        .replace("\r\n", "\n");
    let instrument = |source: &str| {
        source
            .replace("\r\n", "\n")
            .replacen("MODULE\n", "MODULE\nBYTE probeE0=$E0,probeE1=$E1\n", 1)
            .replace("PROC Main()\n", "PROC ObserveAfter(CARD first,second BYTE tag)\nBYTE POINTER p\nForwardAdd(first,second,tag)\np=second observedTag=p^\nRETURN\nPROC Main()\n")
    };
    let text = instrument(&fixture);
    assert_eq!(text, instrument(&fixture.replace('\n', "\r\n")));
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for crlf in [false, true] {
            let source = if crlf {
                text.replace('\n', "\r\n")
            } else {
                text.clone()
            };
            let mut expected = None;
            for config in cleanup_configs(runtime) {
                let output = compile(&source, 0x41c7, runtime, &config);
                let entry = output
                    .routine_addresses
                    .iter()
                    .find(|r| r.name == "ObserveAfter")
                    .unwrap()
                    .address;
                let image = actionc::codegen::format_load_file(&output);
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, &image).unwrap();
                let mut results = Vec::new();
                for address in [0xe0u16, 0xe1, 0xa3, 0x7000] {
                    vm.bus_mut().ram_mut().write(address, 0x72);
                    let mut args = vec![0xff, 0];
                    args.extend(address.to_le_bytes());
                    args.push(0x80);
                    vm = machine::call(vm, &mut Observe, entry, &args);
                    assert_eq!(
                        machine::bytes(&vm, 0x680, 4),
                        vec![0, 1, address as u8, (address >> 8) as u8]
                    );
                    if matches!(address, 0xe0 | 0xe1 | 0x7000) {
                        assert_eq!(vm.bus().ram().read(address), 0x72);
                        assert_eq!(vm.bus().ram().read(0x684), 0x72);
                    }
                    let r = vm.cpu().registers();
                    results.push((vm.bus().ram().read(0x684), r.a, r.x, r.y, r.sp, r.status));
                }
                if let Some(expected) = &expected {
                    assert_eq!(&results, expected);
                } else {
                    expected = Some(results);
                }
            }
        }
    }
}
