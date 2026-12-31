//! Independent bitwise values, preserved C/V, retained stores and ordered reads.
use actionc::{
    compiler::Runtime,
    mir6502::{self, Mir6502Config},
};
use actionc_vm::{BusAccess, VmRunHooks};
use std::path::{Path, PathBuf};
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
#[allow(dead_code)]
#[path = "support/tn_machine.rs"]
mod machine;
#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
struct Hooks;
impl VmRunHooks for Hooks {
    type Error = String;
}
fn compile_flags(
    text: &str,
    opt: bool,
    rt: Runtime,
    origin: u16,
    enabled: bool,
    predecessors: [bool; 3],
) -> actionc::codegen::CodegenOutput {
    compile_with_homes(text, opt, rt, origin, enabled, predecessors, false)
}
fn compile_with_homes(
    text: &str,
    opt: bool,
    rt: Runtime,
    origin: u16,
    enabled: bool,
    predecessors: [bool; 3],
    parameter_homes: bool,
) -> actionc::codegen::CodegenOutput {
    let source = support::Source::new(text);
    let loaded = actionc::includes::load_program_with_expanded_source(&source.0).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &loaded.program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let raw = actionc::nir::lower_program(&actionc::semantic::ir::lower_program(
        &loaded.program,
        &model,
    ));
    actionc::nir::verify_program(&raw).unwrap();
    let nir = if opt {
        actionc::nir::optimize_program(&raw).unwrap()
    } else {
        raw
    };
    mir6502::generate_output_with_config_and_runtime(
        &nir,
        origin,
        &Mir6502Config {
            // Isolate exact traffic/cycle deltas from terminal store deletion.
            // The combined oracle also runs with both default features enabled.
            enable_late_private_store_cleanup: parameter_homes,
            enable_parameter_home_selection: parameter_homes,
            enable_argument_x_bitwise_forwarding: enabled,
            enable_argument_staging_reduction: predecessors[0],
            enable_pointer_byte_plus_one_fusion: predecessors[1],
            enable_pointer_load_sharing: predecessors[2],
            ..Mir6502Config::optimized()
        },
        rt,
    )
    .unwrap()
}
#[atari_test::case]
fn argument_x_bitwise_values_flags_and_images_with_lf_and_crlf() {
    check_bitwise(false);
}

#[atari_test::case]
fn parameter_homes_compose_with_argument_x_bitwise() {
    check_bitwise(true);
}

fn check_bitwise(parameter_homes: bool) {
    let lf = include_str!("../../../fixtures/runtime/argument_x_bitwise.act").replace("\r\n", "\n");
    for opt in [false, true] {
        for rt in atari_test::runtimes!(Runtime) {
            for origin in [0x3000, 0x41C7] {
                let mut baseline = std::collections::BTreeMap::new();
                for enabled in [false, true] {
                    let mut lf_image = None;
                    for crlf in [false, true] {
                        let text = if crlf {
                            lf.replace('\n', "\r\n")
                        } else {
                            lf.clone()
                        };
                        let out = compile_with_homes(
                            &text,
                            opt,
                            rt,
                            origin,
                            enabled,
                            [true; 3],
                            parameter_homes,
                        );
                        let image = actionc::codegen::format_load_file(&out);
                        if crlf {
                            assert_eq!(lf_image.as_ref(), Some(&image));
                        } else {
                            lf_image = Some(image.clone());
                        }
                        if opt && !crlf && !parameter_homes {
                            if let Some(dir) =
                                std::env::var_os("ACTIONC_ARGUMENT_X_BITWISE_MEASURED_IMAGES")
                            {
                                assert_eq!(
                                    image,
                                    std::fs::read(PathBuf::from(dir).join(format!(
                                        "bitwise-neutral-{origin:04X}-{rt:?}-{enabled}.xex"
                                    )))
                                    .unwrap()
                                );
                            }
                        }
                        if opt && !crlf && !enabled && !parameter_homes {
                            if let Some(dir) =
                                std::env::var_os("ACTIONC_ARGUMENT_X_BITWISE_BASELINE")
                            {
                                let rtname = if rt == Runtime::ActionCart {
                                    "cart"
                                } else {
                                    "standalone"
                                };
                                assert_eq!(
                                    image,
                                    std::fs::read(
                                        PathBuf::from(dir)
                                            .join(format!("neutral-{rtname}-{origin:04X}.xex"))
                                    )
                                    .unwrap()
                                );
                            }
                        }
                        let (mut vm, profile) = support::vm_for(rt);
                        vm.load_atari_object_for_execution(profile, &image).unwrap();
                        let mut homes = Vec::new();
                        for s in &out.map.storage_symbols {
                            if matches!(&s.scope,actionc::codegen::CodegenSymbolScope::Routine(n) if n.starts_with("Forward"))
                            {
                                homes.extend(s.address..s.address + s.size);
                            }
                        }
                        for a in homes
                            .iter()
                            .copied()
                            .chain(0x680..=0x683)
                            .chain(0xE0..=0xE2)
                            .chain(0xAC..=0xAD)
                            .chain([0x7000, 0x7001])
                        {
                            vm.bus_mut().add_watchpoint(a);
                        }
                        for flags in [0, 1, 0x40, 0x41u8] {
                            for tag in
                                if opt && rt == Runtime::ActionCart && origin == 0x3000 && !crlf {
                                    (0..=255).collect::<Vec<u8>>()
                                } else {
                                    vec![0u8, 1, 127, 128, 254, 255]
                                }
                            {
                                for name in ["ForwardAnd", "ForwardOr", "ForwardXor"] {
                                    let address = out
                                        .routine_addresses
                                        .iter()
                                        .find(|r| r.name == name)
                                        .unwrap()
                                        .address;
                                    vm.bus_mut()
                                        .ram_mut()
                                        .map(
                                            0x740,
                                            &[
                                                0xA9,
                                                0x20 | flags,
                                                0x48,
                                                0xA9,
                                                0,
                                                0x28,
                                                0x20,
                                                address as u8,
                                                (address >> 8) as u8,
                                                0x60,
                                            ],
                                        )
                                        .unwrap();
                                    vm.bus_mut().ram_mut().map(0x7000, &[0x34, 0x12]).unwrap();
                                    vm.bus_mut().ram_mut().write(0x67F, 0xA5);
                                    vm.bus_mut().ram_mut().write(0x684, 0x5A);
                                    vm.bus_mut().clear_events();
                                    let cycles = vm.cpu().cycles();
                                    vm = machine::call(vm, &mut Hooks, 0x740, &[0, 0x70, tag]);
                                    let cycles = vm.cpu().cycles() - cycles;
                                    let expected = match name {
                                        "ForwardAnd" => tag & 127,
                                        "ForwardOr" => tag | 128,
                                        _ => tag ^ 127,
                                    };
                                    assert_eq!(
                                        machine::bytes(&vm, 0x680, 3),
                                        [0x34, 0x12, expected]
                                    );
                                    assert_eq!(
                                        vm.bus().ram().read(0x683) & 0xC3,
                                        flags | (expected & 128) | u8::from(expected == 0) * 2
                                    );
                                    assert_eq!(vm.bus().ram().read(0x67F), 0xA5);
                                    assert_eq!(vm.bus().ram().read(0x684), 0x5A);
                                    let r = vm.cpu().registers();
                                    let writes = vm
                                        .bus()
                                        .events()
                                        .iter()
                                        .filter(|e| e.access == BusAccess::Write)
                                        .map(|e| {
                                            let a = if let Some(i) =
                                                homes.iter().position(|a| *a == e.address)
                                            {
                                                0x10000 + i
                                            } else {
                                                e.address as usize
                                            };
                                            (a, e.value)
                                        })
                                        .collect::<Vec<_>>();
                                    let reads = vm
                                        .bus()
                                        .events()
                                        .iter()
                                        .filter(|e| {
                                            e.access == BusAccess::Read
                                                && [0x7000, 0x7001].contains(&e.address)
                                        })
                                        .map(|e| e.address)
                                        .collect::<Vec<_>>();
                                    assert_eq!(reads, [0x7000, 0x7001]);
                                    let state = (writes, (r.a, r.x, r.y, r.status, r.sp));
                                    let key = (crlf, flags, tag, name);
                                    if enabled {
                                        if parameter_homes {
                                            // Placement may delete private scratch stores.
                                            // Public writes, pointee reads and explicitly
                                            // observed flags retain their full oracle.
                                            let public = |writes: &Vec<(usize, u8)>| {
                                                writes
                                                    .iter()
                                                    .copied()
                                                    .filter(|(a, _)| (0x680..=0x683).contains(a))
                                                    .collect::<Vec<_>>()
                                            };
                                            let old: &(Vec<(usize, u8)>, (u8, u8, u8, u8, u8)) =
                                                baseline.get(&key).unwrap();
                                            assert_eq!(public(&old.0), public(&state.0));
                                        } else {
                                            assert_eq!(baseline.get(&key), Some(&state));
                                        }
                                    } else {
                                        baseline.insert(key, state);
                                    }
                                    if opt
                                        && !crlf
                                        && flags == 0
                                        && tag == 1
                                        && std::env::var_os("ACTIONC_ARGUMENT_X_BITWISE_METRICS")
                                            .is_some()
                                    {
                                        eprintln!(
                                            "bitwise,{name},{rt:?},{origin:04X},{enabled},cycles={cycles}"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[atari_test::case]
fn argument_x_bitwise_preserves_alias_reads_and_feature_composition() {
    let source =
        include_str!("../../../fixtures/runtime/argument_x_bitwise.act").replace("\r\n", "\n");
    for rt in atari_test::runtimes!(Runtime) {
        for enabled in [false, true] {
            for bits in 0..8 {
                let out = compile_flags(
                    &source,
                    true,
                    rt,
                    0x3000,
                    enabled,
                    [bits & 1 != 0, bits & 2 != 0, bits & 4 != 0],
                );
                let (mut vm, profile) = support::vm_for(rt);
                vm.load_atari_object_for_execution(
                    profile,
                    &actionc::codegen::format_load_file(&out),
                )
                .unwrap();
                for name in ["ForwardAnd", "ForwardOr", "ForwardXor"] {
                    let entry = out
                        .routine_addresses
                        .iter()
                        .find(|r| r.name == name)
                        .unwrap()
                        .address;
                    let home = |name_: &str| {
                        out.map
                            .storage_symbols
                            .iter()
                            .find(|s| {
                                s.name == name_
                                    && s.scope
                                        == actionc::codegen::CodegenSymbolScope::Routine(
                                            name.into(),
                                        )
                            })
                            .unwrap()
                            .address
                    };
                    let ph = home("p");
                    let th = home("tag");
                    let mut pointers = vec![0x70FFu16];
                    if bits == 7 {
                        pointers.extend([0xDF, 0xE0, 0xE1, 0xE2, 0xAC, 0xAD, ph]);
                        if ph + 2 == th {
                            pointers.push(ph + 1);
                        }
                    }
                    for pointer in pointers {
                        if pointer < 0x100 || pointer == 0x70FF {
                            vm.bus_mut().ram_mut().map(pointer, &[0x34, 0x12]).unwrap();
                        }
                        let mut state = std::collections::BTreeMap::new();
                        for a in [
                            pointer,
                            pointer.wrapping_add(1),
                            0xE0,
                            0xE1,
                            0xE2,
                            0xAC,
                            0xAD,
                            ph,
                            ph + 1,
                            th,
                        ] {
                            state.insert(a, vm.bus().ram().read(a));
                        }
                        let tag = 0xA5u8;
                        let [lo, hi] = pointer.to_le_bytes();
                        state.insert(ph, lo);
                        state.insert(ph + 1, hi);
                        state.insert(th, tag);
                        state.insert(0xAC, lo);
                        state.insert(0xAD, hi);
                        let first = state[&pointer];
                        state.insert(0xE0, first);
                        let second = state[&pointer.wrapping_add(1)];
                        state.insert(0xE1, second);
                        let tag = state[&th];
                        let expected = match name {
                            "ForwardAnd" => tag & 127,
                            "ForwardOr" => tag | 128,
                            _ => tag ^ 127,
                        };
                        vm.bus_mut()
                            .ram_mut()
                            .map(
                                0x740,
                                &[
                                    0xA9,
                                    0x61,
                                    0x48,
                                    0xA9,
                                    lo,
                                    0x28,
                                    0x20,
                                    entry as u8,
                                    (entry >> 8) as u8,
                                    0x60,
                                ],
                            )
                            .unwrap();
                        vm.bus_mut().add_watchpoint(pointer);
                        vm.bus_mut().add_watchpoint(pointer.wrapping_add(1));
                        vm.bus_mut().clear_events();
                        vm = machine::call(vm, &mut Hooks, 0x740, &[lo, hi, 0xA5]);
                        assert_eq!(
                            machine::bytes(&vm, 0x680, 3),
                            [first, second, expected],
                            "{rt:?}/{enabled}/{bits}/{name}/{pointer:04X}"
                        );
                        assert_eq!(
                            vm.bus().ram().read(0x683) & 0xC3,
                            0x41 | (expected & 128) | u8::from(expected == 0) * 2
                        );
                    }
                }
            }
        }
    }
}
