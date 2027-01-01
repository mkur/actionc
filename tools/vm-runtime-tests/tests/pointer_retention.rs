//! Independent data/guard oracle for retained bases and changing pointers.
use actionc::{codegen, compiler::Runtime, mir6502};
use actionc_vm::{CompilerVm, VmRunHooks};
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "support/tn_machine.rs"]
mod machine;
#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
#[derive(Default)]
struct Traffic(usize, Vec<u16>);
impl VmRunHooks for Traffic {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let pc = vm.cpu().registers().pc;
        let ram = vm.bus().ram();
        if ram.read(pc) == 0xB1 {
            self.1.push(
                ram.read_word(u16::from(ram.read(pc + 1)))
                    .wrapping_add(u16::from(vm.cpu().registers().y)),
            );
        }
        if matches!(ram.read(pc), 0x85 | 0x86 | 0x84) && (0xAA..=0xAF).contains(&ram.read(pc + 1)) {
            self.0 += 1;
        }
        Ok(())
    }
}
fn exercise(output: &codegen::CodegenOutput) -> Vec<(String, u8, u64, usize)> {
    let (mut vm, profile) = support::vm_for(output.map.runtime);
    vm.load_atari_object_for_execution(profile, &codegen::format_load_file(output))
        .unwrap();
    let routine = |name| {
        output
            .map
            .routine_addresses
            .iter()
            .find(|r| r.name == name)
            .unwrap()
            .address
    };
    let global = |name| {
        output
            .map
            .storage_symbols
            .iter()
            .find(|s| s.name == name && s.scope == codegen::CodegenSymbolScope::Global)
            .unwrap()
            .address
    };
    let buffer = global("buffer");
    let data: Vec<_> = (0..512)
        .map(|n| (n as u8).wrapping_mul(37).wrapping_add(3))
        .collect();
    let mut measurements = vec![];
    for (name, counts) in [
        ("ReadAcrossCall", vec![0]),
        ("ConvertSpan", vec![0, 1, 127, 128, 254, 255]),
        ("ScanFixed", vec![0]),
        ("ReadFixed", vec![0]),
    ] {
        if !output.map.routine_addresses.iter().any(|r| r.name == name) {
            continue;
        }
        for count in counts {
            vm.bus_mut().ram_mut().map(buffer, &data).unwrap();
            let mut traffic = Traffic::default();
            let cycles = vm.cpu().cycles();
            let args = if name == "ReadAcrossCall" || name == "ReadFixed" {
                buffer.to_le_bytes().to_vec()
            } else {
                vec![count]
            };
            vm = machine::call(vm, &mut traffic, routine(name), &args);
            if name == "ReadFixed" {
                assert_eq!(
                    traffic.1,
                    (0..32)
                        .flat_map(|i| [buffer + i, buffer + i])
                        .collect::<Vec<_>>()
                );
            }
            measurements.push((name.into(), count, vm.cpu().cycles() - cycles, traffic.0));
            let mut expected = data.clone();
            match name {
                "ReadAcrossCall" => assert_eq!(vm.bus().ram().read(global("observed")), data[2]),
                "ReadFixed" => assert_eq!(vm.bus().ram().read(global("observed")), data[31]),
                "ConvertSpan" => {
                    expected[0] = 0;
                    for byte in &mut expected[..usize::from(count)] {
                        *byte ^= 0x5A;
                    }
                }
                "ScanFixed" => {
                    assert_eq!(vm.bus().ram().read(global("observed")), data[31]);
                    assert_eq!(
                        vm.bus().ram().read_word(global("finalPointer")),
                        buffer + 32
                    );
                }
                _ => unreachable!(),
            }
            assert_eq!(machine::bytes(&vm, buffer, 512), expected, "{name}/{count}");
        }
    }
    measurements
}

#[test]
fn pointer_calls_loops_and_scans_preserve_data_and_final_state() {
    qualify("pointer_retention.act");
}
#[test]
fn invariant_pointer_loops_preserve_both_reads_through_calls() {
    qualify("pointer_invariant_loop.act");
}
fn qualify(name: &str) {
    let source = std::fs::read_to_string(root().join("fixtures/runtime").join(name))
        .unwrap()
        .replace("\r\n", "\n");
    let mut lf_images = std::collections::BTreeMap::new();
    let mut promoted_carry_seen = false;
    for crlf in [false, true] {
        let file = support::Source::new(&if crlf {
            source.replace('\n', "\r\n")
        } else {
            source.clone()
        });
        let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
        let model = actionc::semantic::analyze_with_options(
            &loaded.program,
            actionc::semantic::SemanticOptions::modern(),
        )
        .unwrap();
        let raw = actionc::nir::lower_program(&actionc::semantic::ir::lower_program(
            &loaded.program,
            &model,
        ));
        for optimized_nir in [false, true] {
            let nir = if optimized_nir {
                actionc::nir::optimize_program(&raw).unwrap()
            } else {
                raw.clone()
            };
            for runtime in [Runtime::ActionCart, Runtime::Standalone] {
                for origin in [0x3000, 0x3023, 0x41C7] {
                    let mut controls = None;
                    let mut baseline_size = None;
                    let mut build = |config: &mir6502::Mir6502Config, stage: &str| {
                        let output = mir6502::generate_output_with_config_and_runtime(
                            &nir, origin, config, runtime,
                        )
                        .unwrap();
                        let image = codegen::format_load_file(&output);
                        let key = format!("{runtime:?}/{optimized_nir}/{origin}/{stage}");
                        if crlf {
                            assert_eq!(&image, &lf_images[&key]);
                        } else {
                            lf_images.insert(key, image);
                        }
                        output
                    };
                    let mut base = mir6502::Mir6502Config::optimized();
                    if name == "pointer_retention.act" {
                        // Start ScanFixed with an inline cursor so promotion has a candidate.
                        base.enable_acyclic_call_homes = false;
                    } else if runtime == Runtime::Standalone {
                        // Only the unmodified preset selects callee-first placement.
                        // Execute it too, then hold placement fixed for cost comparisons.
                        exercise(&build(&base, "preset"));
                        base.enable_address_outlining = false;
                    }
                    for stage in 0..=3 {
                        let mut config = base.clone();
                        config.enable_pointer_call_retention = stage > 0;
                        config.enable_pointer_loop_retention = stage > 1;
                        config.enable_pointer_promotion = stage > 2;
                        let output = build(&config, &stage.to_string());
                        let measured = exercise(&output);
                        if stage == 3
                            && name == "pointer_retention.act"
                            && output
                                .map
                                .storage_symbols
                                .iter()
                                .find(|s| s.name == "buffer")
                                .unwrap()
                                .address as u8
                                > 223
                        {
                            promoted_carry_seen = true;
                        }
                        if let Some(old) = &controls {
                            let old: &Vec<(String, u8, u64, usize)> = old;
                            assert!(output.bytes.len() <= baseline_size.unwrap());
                            assert!(measured[0].2 < old[0].2);
                            assert!(measured[0].3 < old[0].3);
                            if stage == 2 && name == "pointer_invariant_loop.act" {
                                assert_eq!(measured[0].3, 2);
                            }
                            if stage == 3 && name == "pointer_retention.act" {
                                let scan = measured.iter().find(|m| m.0 == "ScanFixed").unwrap();
                                let original = old.iter().find(|m| m.0 == "ScanFixed").unwrap();
                                assert!(scan.2 < original.2);
                                assert_eq!(scan.3, 2);
                            }
                        } else {
                            baseline_size = Some(output.bytes.len());
                            controls = Some(measured.clone());
                        }
                        if !crlf && optimized_nir && origin == 0x3000 {
                            for (name, count, cycles, stores) in measured {
                                println!(
                                    "pointer-retention,{runtime:?},stage={stage},{name},count={count},cycles={cycles},pair-stores={stores}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    if name == "pointer_retention.act" {
        assert!(
            promoted_carry_seen,
            "promotion must execute a low-byte carry"
        );
    }
}

#[test]
fn incoming_pointer_scans_keep_self_alias_and_full_word_wrap() {
    let file = support::Source::new(
        "CARD finalPointer\nBYTE observed\nPROC ParamScan(BYTE POINTER cursor)\nBYTE i\nFOR i=0 TO 31 DO\nobserved=cursor^\ncursor==+1\nOD\nfinalPointer=CARD(cursor)\nRETURN\nPROC Main()\nParamScan(BYTE POINTER(0))\nRETURN\n",
    );
    let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &loaded.program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&loaded.program, &model),
    ))
    .unwrap();
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for origin in [0x3000, 0x41C7] {
            let mut baseline = None;
            for enabled in [false, true] {
                let mut config = mir6502::Mir6502Config::optimized();
                config.enable_pointer_call_retention = enabled;
                config.enable_pointer_loop_retention = enabled;
                config.enable_pointer_promotion = enabled;
                let output = mir6502::generate_output_with_config_and_runtime(
                    &nir, origin, &config, runtime,
                )
                .unwrap();
                let image = codegen::format_load_file(&output);
                if let Some(old) = &baseline {
                    assert_eq!(&image, old);
                } else {
                    baseline = Some(image.clone());
                }
                let symbol = |name: &str| {
                    output
                        .map
                        .storage_symbols
                        .iter()
                        .find(|s| s.name == name)
                        .unwrap()
                        .address
                };
                let entry = output
                    .map
                    .routine_addresses
                    .iter()
                    .find(|r| r.name == "ParamScan")
                    .unwrap()
                    .address;
                let parameter = symbol("cursor");
                for base in [parameter, 0xFFF0] {
                    let (mut vm, profile) = support::vm_for(runtime);
                    vm.load_atari_object_for_execution(profile, &image).unwrap();
                    vm.bus_mut().ram_mut().write(0x000F, 0xC7);
                    let final_byte = vm.bus().ram().read(base.wrapping_add(31));
                    vm = machine::call(vm, &mut Traffic::default(), entry, &base.to_le_bytes());
                    assert_eq!(
                        vm.bus().ram().read_word(symbol("finalPointer")),
                        base.wrapping_add(32)
                    );
                    assert_eq!(vm.bus().ram().read(symbol("observed")), final_byte);
                }
            }
        }
    }
}

#[allow(dead_code)]
#[path = "support/tn_symbols.rs"]
mod symbols;

fn direct_program(source: &str, runtime: Runtime, modules: Option<&str>) -> (CompilerVm, String) {
    use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, compile_file};
    let mut options = CompileOptions::for_mode(CompileMode::Mir6502)
        .with_runtime(runtime)
        .with_origin(0x3000)
        .with_optimization_goal(OptimizationGoal::Size);
    if let Some(path) = modules {
        options = options.with_module_path(root().join(path));
    }
    let compiled = compile_file(root().join(source), &options).unwrap();
    let (mut vm, profile) = support::vm_for(runtime);
    if runtime == Runtime::Standalone {
        vm.load_bundled_altirra_os().unwrap();
    }
    vm.load_atari_object_for_execution(profile, compiled.object_bytes())
        .unwrap();
    vm.bus_mut().ram_mut().write(machine::RETURN, 0x60);
    (vm, compiled.source_listing().to_owned())
}

#[test]
fn direct_pointer_stores_keep_the_zero_fill_and_guards_across_a_page() {
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (mut vm, listing) = direct_program("samples/reaction/boing.act", runtime, None);
        let routine = symbols::routine_address(&listing, "ATARI.REAL.TruncateForFloor");
        for (exponent, keep, result) in [
            (0x3f, 0, 0),
            (0xbf, 0, 128),
            (0x40, 2, 0),
            (0xc1, 3, 1),
            (0x44, 6, 0),
        ] {
            let mut data = [0x88, exponent, 1, 2, 3, 4, 5, 0xaa];
            vm.bus_mut().ram_mut().map(0x71fd, &data).unwrap();
            vm = machine::call(vm, &mut Traffic::default(), routine, &[0xfe, 0x71]);
            data[1 + keep..7].fill(0);
            assert_eq!(machine::bytes(&vm, 0x71fd, 8), data);
            assert_eq!(vm.bus().ram().read(0xa0), result);
        }
    }
}

#[test]
fn direct_word_reads_preserve_carry_and_the_free_list() {
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (mut vm, listing) = direct_program(
            "fixtures/runtime/allocate_word_load_sharing.act",
            runtime,
            None,
        );
        let alloc = symbols::routine_address(&listing, "Alloc");
        let list = symbols::global_address(&listing, "FreeList");
        for (size, amount, expected) in [
            (0x20, 0x20u16, 0x7000),
            (0x40, 0x10, 0x7030),
            (0xff, 0x100, 0x7408),
        ] {
            let ram = vm.bus_mut().ram_mut();
            ram.write_word(list, 0x6000);
            ram.write_word(0x6002, 0x7000);
            ram.write_word(0x7000, size);
            ram.write_word(0x7002, 0x7400);
            ram.write_word(0x7400, 0x108);
            ram.write_word(0x7402, 0);
            let mut traffic = Traffic::default();
            vm = machine::call(vm, &mut traffic, alloc, &amount.to_le_bytes());
            assert_eq!(vm.bus().ram().read_word(0xa0), expected);
            assert_eq!(
                vm.bus().ram().read_word(0x6002),
                if size == 0x20 { 0x7400 } else { 0x7000 }
            );
            assert!(traffic.1.windows(2).any(|w| w == [0x7000, 0x7001]));
        }
    }
}

#[test]
fn direct_destination_and_guarded_label_keep_ordered_writes() {
    use actionc_vm::{AddressRange, BusAccess, BusRegion};
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (mut vm, listing) = direct_program(
            "samples/mr-robot/main.act",
            runtime,
            Some("samples/mr-robot/practice"),
        );
        // Compose looks up both glyph addresses in the uninitialized bitmap
        // table. Keep the page crossings explicit when bypassing MACHINE.Setup.
        let offset = listing
            .lines()
            .find_map(|line| line.strip_prefix("global_MACHINE_bitmap = ACTIONC_ORIGIN + $"))
            .unwrap();
        let bitmap = 0x3000 + u16::from_str_radix(offset, 16).unwrap();
        let ram = vm.bus_mut().ram_mut();
        ram.write_word(bitmap + 2, 0x71fc);
        ram.write_word(bitmap + 40 * 2, 0x73fb);
        ram.map(0x71fc, &[0x90; 8]).unwrap();
        ram.map(0x72ff, &[0x0b; 8]).unwrap();
        ram.map(0x73fa, &[0x37; 10]).unwrap();
        vm = machine::call(
            vm,
            &mut Traffic::default(),
            symbols::routine_address(&listing, "MACHINE.Compose"),
            &[1, 40, 0xff, 0x72],
        );
        assert_eq!(machine::bytes(&vm, 0x73fb, 8), [0x9b; 8]);
        for a in [0x73fa, 0x7403] {
            assert_eq!(vm.bus().ram().read(a), 0x37);
        }

        vm.bus_mut()
            .ram_mut()
            .map(0x78fe, &[4, 4, 8, 12, 16])
            .unwrap();
        vm.bus_mut().add_watch_range(AddressRange {
            start: 0xa320,
            end: 0xa33f,
        });
        let mut traffic = Traffic::default();
        vm = machine::call(
            vm,
            &mut traffic,
            symbols::routine_address(&listing, "MACHINE.Label"),
            &[3, 0xfe, 0x78],
        );
        // Label captures text(0) once as the FOR limit. Each subsequent
        // read fetches the next character, including the page crossing.
        assert_eq!(traffic.1, [0x78fe, 0x78ff, 0x7900, 0x7901, 0x7902]);
        let writes: Vec<_> = vm
            .bus()
            .events()
            .iter()
            .filter(|e| e.access == BusAccess::Write)
            .map(|e| (e.address, e.value, e.region))
            .collect();
        // HUD addresses under the cartridge are visible only as bus writes.
        let region = if runtime == Runtime::ActionCart {
            BusRegion::Cartridge
        } else {
            BusRegion::Ram
        };
        assert_eq!(
            writes,
            [
                (0xa323, 36, region),
                (0xa324, 40, region),
                (0xa325, 44, region),
                (0xa326, 48, region)
            ]
        );
        if runtime == Runtime::Standalone {
            assert_eq!(machine::bytes(&vm, 0xa323, 4), [36, 40, 44, 48]);
        }
    }
}

#[path = "../../../tests/support/pointer_zp_read_image.rs"]
mod zp_read;

#[test]
fn different_indices_preserve_both_buffers_guards_and_return_stack() {
    let config = mir6502::Mir6502Config::optimized();
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for origin in [0x3000, 0x41c7] {
            for zp in [false, true] {
                for writes in [false, true] {
                    let image = zp_read::image(runtime, origin, zp, writes, &config);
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
                            assert_eq!(m.read(0x7403 - i), if writes { c } else { 0xcc });
                        }
                        for address in [0x71ff, 0x7208, 0x73ff, 0x7404] {
                            assert_eq!(m.read(address), 0x5a);
                        }
                    }
                }
            }
        }
    }
}
