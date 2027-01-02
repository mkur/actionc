#[cfg(test)]
mod atari_fpp_oracle;

#[cfg(test)]
mod sys_coverage;

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
    use actionc_vm::{
        CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind, OS_ROM_BASE, RunOutcome,
        RunRequest, StopReason, VmRunner,
    };

    mod real_input;

    #[atari_test::case]
    fn resident_real_input_uses_the_selected_channel_and_parses_returning_records() {
        real_input::qualify("resident_real_input.act");
    }

    const RESULT_START: u16 = 0x0600;
    const ERROR_TRAP: u16 = 0x0700;

    struct MemoryExpectation<'a> {
        start: u16,
        bytes: &'a [u8],
    }

    fn runtime_fixture(name: &str) -> PathBuf {
        repository_root()
            .join("fixtures")
            .join("runtime")
            .join(name)
    }

    fn repository_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn vm_for_profile(profile: ExecutionProfile) -> CompilerVm {
        let mut vm = CompilerVm::default();
        if profile == ExecutionProfile::CartridgeObject {
            let roms = repository_root().join("roms");
            let cartridge = std::fs::read(roms.join("action.rom")).expect("read Action! cartridge");
            let os = std::fs::read(roms.join("altirraos-xl.rom")).expect("read Atari OS ROM");
            vm.load_image_bytes(
                ImageKind::Cartridge,
                "action.rom",
                DEFAULT_CART_BASE,
                cartridge,
            )
            .expect("load Action! cartridge");
            vm.load_image_bytes(ImageKind::Rom, "altirraos-xl.rom", OS_ROM_BASE, os)
                .expect("load Atari OS ROM");
        }
        vm
    }

    fn assert_runtime_case(
        label: &str,
        fixture: &str,
        mode: CompileMode,
        max_steps: u64,
        expectations: &[MemoryExpectation<'_>],
    ) {
        assert_runtime_case_with_profile(
            label,
            fixture,
            mode,
            ExecutionProfile::StandaloneObject,
            max_steps,
            expectations,
        );
    }

    fn assert_cartridge_runtime_case(
        label: &str,
        fixture: &str,
        mode: CompileMode,
        max_steps: u64,
        expectations: &[MemoryExpectation<'_>],
    ) {
        assert_runtime_case_with_profile(
            label,
            fixture,
            mode,
            ExecutionProfile::CartridgeObject,
            max_steps,
            expectations,
        );
    }

    fn assert_runtime_case_with_profile(
        label: &str,
        fixture: &str,
        mode: CompileMode,
        profile: ExecutionProfile,
        max_steps: u64,
        expectations: &[MemoryExpectation<'_>],
    ) {
        let fixture = runtime_fixture(fixture);
        let mut options = CompileOptions::for_mode(mode);
        if profile == ExecutionProfile::CartridgeObject {
            options = options.with_runtime(Runtime::ActionCart);
        }
        let compiled = compile_file(&fixture, &options)
            .unwrap_or_else(|error| panic!("compile {label} with {mode:?}: {error}"));
        let mut vm = vm_for_profile(profile);
        let load = vm
            .load_atari_object_for_execution(profile, compiled.object_bytes())
            .unwrap_or_else(|error| panic!("load {label} with {mode:?}: {error}"));
        assert_eq!(load.run_address, Some(compiled.run_address()));

        let outcome = VmRunner::new(vm).run(RunRequest {
            max_steps,
            history_len: 8,
            ..RunRequest::default()
        });
        assert_eq!(
            outcome.stop_reason(),
            StopReason::StepLimit { max_steps },
            "unexpected VM stop for {label} with {mode:?}: {:?}",
            outcome.report
        );

        for expectation in expectations {
            let actual: Vec<_> = (0..expectation.bytes.len())
                .map(|offset| {
                    outcome
                        .memory()
                        .read(expectation.start.wrapping_add(offset as u16))
                })
                .collect();
            assert_eq!(
                actual, expectation.bytes,
                "VM memory at ${:04X} for {label} with {mode:?}",
                expectation.start
            );
        }
    }

    fn assert_both_backends(
        label: &str,
        fixture: &str,
        max_steps: u64,
        expectations: &[MemoryExpectation<'_>],
    ) {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            assert_runtime_case(label, fixture, mode, max_steps, expectations);
        }
    }

    fn assert_both_cartridge_backends(
        label: &str,
        fixture: &str,
        max_steps: u64,
        expectations: &[MemoryExpectation<'_>],
    ) {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            assert_cartridge_runtime_case(label, fixture, mode, max_steps, expectations);
        }
    }

    fn hex_bytes(hex: &str) -> Vec<u8> {
        hex.split_ascii_whitespace()
            .map(|byte| u8::from_str_radix(byte, 16).expect("valid expected byte"))
            .collect()
    }

    fn run_standalone_fixture(name: &str, mode: CompileMode, max_steps: u64) -> RunOutcome {
        run_runtime_fixture(name, mode, Runtime::Standalone, false, max_steps)
    }

    fn run_runtime_fixture(
        name: &str,
        mode: CompileMode,
        runtime: Runtime,
        load_os: bool,
        max_steps: u64,
    ) -> RunOutcome {
        run_runtime_fixture_with_setup(name, mode, runtime, load_os, max_steps, |_| {})
    }

    fn run_runtime_fixture_with_setup(
        name: &str,
        mode: CompileMode,
        runtime: Runtime,
        load_os: bool,
        max_steps: u64,
        setup: impl FnOnce(&mut CompilerVm),
    ) -> RunOutcome {
        let mut vm = load_runtime_fixture(name, mode, runtime, load_os);
        setup(&mut vm);
        VmRunner::new(vm).run(RunRequest {
            max_steps,
            history_len: 8,
            ..RunRequest::default()
        })
    }

    fn load_runtime_fixture(name: &str, mode: CompileMode, runtime: Runtime, load_os: bool) -> CompilerVm {
        let fixture = runtime_fixture(name);
        let compiled = compile_file(
            &fixture,
            &CompileOptions::for_mode(mode).with_runtime(runtime),
        )
        .unwrap_or_else(|error| panic!("compile {runtime:?} {name} with {mode:?}: {error}"));
        load_runtime_object(compiled.object_bytes(), runtime, load_os)
    }

    fn load_runtime_object(object: &[u8], runtime: Runtime, load_os: bool) -> CompilerVm {
        let profile = match runtime {
            Runtime::ActionCart => ExecutionProfile::CartridgeObject,
            Runtime::Standalone => ExecutionProfile::StandaloneObject,
        };
        let mut vm = vm_for_profile(profile);
        if load_os && runtime == Runtime::Standalone {
            let os = repository_root().join("roms/altirraos-xl.rom");
            vm.load_image_bytes(
                ImageKind::Rom,
                "altirraos-xl.rom",
                OS_ROM_BASE,
                std::fs::read(os).expect("read Atari OS ROM"),
            )
            .expect("load Atari OS ROM for standalone runtime call");
        }
        vm.load_atari_object_for_execution(profile, object)
            .unwrap_or_else(|error| panic!("load {runtime:?} runtime fixture: {error}"));
        vm
    }

    #[atari_test::case]
    fn native_real_core_arithmetic_uses_atari_fpp_in_both_runtimes() {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let outcome =
                    run_runtime_fixture("native_real_core.act", mode, runtime, true, 10_000);
                let result = (0..6)
                    .map(|offset| outcome.memory().read(0x0600 + offset))
                    .collect::<Vec<_>>();
                assert_eq!(
                    result,
                    [0x40, 0x03, 0, 0, 0, 0],
                    "native REAL result for {mode:?}/{runtime:?}: {:?}",
                    outcome.report
                );
                for (address, expected) in [
                    (0x0606, [0x40, 0x03, 0x25, 0, 0, 0]),
                    (0x060C, [0xBF, 0x75, 0, 0, 0, 0]),
                    (0x0612, [0x40, 0x02, 0x50, 0, 0, 0]),
                    (0x0618, [0x3F, 0x62, 0x50, 0, 0, 0]),
                ] {
                    let actual = (0..6)
                        .map(|offset| outcome.memory().read(address + offset))
                        .collect::<Vec<_>>();
                    assert_eq!(actual, expected, "{mode:?}/{runtime:?} at ${address:04X}");
                }
            }
        }
    }

    #[atari_test::case]
    fn native_real_constant_promotion_and_compact_negation_run_in_both_runtimes() {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let outcome =
                    run_runtime_fixture("native_real_compaction.act", mode, runtime, true, 10_000);
                let bytes = |address: u16| {
                    (0..6)
                        .map(|offset| outcome.memory().read(address + offset))
                        .collect::<Vec<_>>()
                };
                let context = format!("{mode:?}/{runtime:?}: {:?}", outcome.report);

                assert_eq!(bytes(0x0600), [0x40, 0x12, 0, 0, 0, 0], "{context}");
                assert_eq!(bytes(0x0606), [0xC1, 0x01, 0x23, 0, 0, 0], "{context}");
                assert_eq!(bytes(0x060C), [0, 0, 0, 0, 0, 0], "{context}");
                assert_eq!(bytes(0x0612), [0xC0, 0x12, 0, 0, 0, 0], "{context}");
                assert_eq!(bytes(0x0618), [0x41, 0x01, 0x23, 0, 0, 0], "{context}");
                assert_eq!(bytes(0x061E), [0x40, 0x65, 0, 0, 0, 0], "{context}");
                assert_eq!(bytes(0x0624), [0x42, 0x06, 0x55, 0x35, 0, 0], "{context}");
                assert_eq!(outcome.memory().read(0x062A), 0xA7, "{context}");
            }
        }
    }

    #[atari_test::case]
    fn native_real_assignment_is_overlap_safe() {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let outcome =
                    run_runtime_fixture("native_real_overlap.act", mode, runtime, true, 1_000);
                let destination = (0..6)
                    .map(|offset| outcome.memory().read(0x0602 + offset))
                    .collect::<Vec<_>>();
                assert_eq!(
                    destination,
                    [0x44, 0x12, 0x34, 0x56, 0x78, 0x90],
                    "{mode:?}/{runtime:?}"
                );
                let forward_destination = (0..6)
                    .map(|offset| outcome.memory().read(0x0610 + offset))
                    .collect::<Vec<_>>();
                assert_eq!(
                    forward_destination,
                    [0x44, 0x98, 0x76, 0x54, 0x32, 0x10],
                    "forward overlap for {mode:?}/{runtime:?}"
                );
            }
        }
    }

    #[atari_test::case]
    fn native_real_control_and_conversion_surface_runs_in_both_runtimes() {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let outcome =
                    run_runtime_fixture("native_real_control.act", mode, runtime, true, 100_000);
                let bytes = |address: u16, length: u16| {
                    (0..length)
                        .map(|offset| outcome.memory().read(address + offset))
                        .collect::<Vec<_>>()
                };
                assert_eq!(bytes(0x0600, 6), [0xC1, 0x01, 0x23, 0, 0, 0]);
                assert_eq!(bytes(0x0606, 6), [0x41, 0x01, 0x23, 0, 0, 0]);
                assert_eq!(bytes(0x060C, 2), [0x85, 0xFF]);
                assert_eq!(bytes(0x060E, 2), [0xFF, 0xFF]);
                assert_eq!(bytes(0x0610, 1), [0xFF]);
                assert_eq!(bytes(0x0611, 3), [1, 3, 65]);
                assert_eq!(bytes(0x0614, 6), [0, 1, 1, 1, 0, 0]);
                assert_eq!(bytes(0x061A, 4), [1, 1, 1, 1]);
                assert_eq!(bytes(0x061E, 2), [2, 0]);
            }
        }
    }

    #[atari_test::case]
    fn signed_native_real_to_int_preserves_source_exponents() {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let outcome =
                    run_runtime_fixture("native_real_to_int.act", mode, runtime, true, 25_000);
                let bytes = |address: u16, length: u16| {
                    (0..length)
                        .map(|offset| outcome.memory().read(address + offset))
                        .collect::<Vec<_>>()
                };
                let context = format!("{mode:?}/{runtime:?}: {:?}", outcome.report);

                assert_eq!(
                    bytes(0x0600, 6),
                    [0x41, 0x01, 0x23, 0x50, 0, 0],
                    "{context}"
                );
                assert_eq!(
                    bytes(0x0606, 6),
                    [0xC1, 0x04, 0x56, 0x50, 0, 0],
                    "{context}"
                );
                assert_eq!(bytes(0x060C, 2), [124, 0], "{context}");
                assert_eq!(bytes(0x060E, 2), [0x37, 0xFE], "{context}");
                assert_eq!(bytes(0x0610, 6), bytes(0x0600, 6), "{context}");
                assert_eq!(bytes(0x0616, 6), bytes(0x0606, 6), "{context}");
                assert_eq!(bytes(0x061C, 1), [0xA7], "{context}");
                // Converting the second word must preserve the tag and first word.
                assert_eq!(bytes(0x061D, 5), [17, 124, 0, 0x37, 0xFE], "{context}");
            }
        }
    }

    #[atari_test::case]
    fn native_real_fpp_calls_restore_binary_decimal_mode() {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let mut os = std::fs::read(repository_root().join("roms/altirraos-xl.rom"))
                    .expect("read Atari OS ROM");
                let fpi_offset = usize::from(0xD9D2u16 - OS_ROM_BASE);
                os[fpi_offset..fpi_offset + 2].copy_from_slice(&[0xF8, 0x60]); // SED; RTS
                let outcome = run_runtime_fixture_with_setup(
                    "native_real_decimal_mode.act",
                    mode,
                    runtime,
                    true,
                    25_000,
                    move |vm| {
                        vm.bus_mut()
                            .map_os_rom(OS_ROM_BASE, os)
                            .expect("install decimal-returning FPI test shim");
                    },
                );
                let read = |address| outcome.memory().read(address);
                let context = format!("{mode:?}/{runtime:?}: {:?}", outcome.report);

                assert_eq!(read(0x060C) & 0x08, 0, "decimal flag after FPI: {context}");
                assert_eq!(read(0x060A), 10, "binary addition after FPI: {context}");
                assert_eq!(read(0x060B), 0xA7, "completion marker: {context}");
            }
        }
    }

    #[atari_test::case]
    fn native_real_aggregate_storage_runs_in_both_runtimes() {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let outcome =
                    run_runtime_fixture("native_real_storage.act", mode, runtime, true, 100_000);
                let bytes = |address: u16| {
                    (0..6)
                        .map(|offset| outcome.memory().read(address + offset))
                        .collect::<Vec<_>>()
                };
                for (address, expected) in [
                    (0x0600, [0x40, 0x04, 0x75, 0, 0, 0]),
                    (0x0606, [0x40, 0x01, 0x25, 0, 0, 0]),
                    (0x060C, [0xC0, 0x02, 0x50, 0, 0, 0]),
                    (0x0612, [0x40, 0x03, 0, 0, 0, 0]),
                    (0x0618, [0xC0, 0x04, 0x50, 0, 0, 0]),
                    (0x061E, [0x40, 0x05, 0x50, 0, 0, 0]),
                    (0x0624, [0xC0, 0x07, 0x50, 0, 0, 0]),
                    (0x062A, [0x40, 0x08, 0x50, 0, 0, 0]),
                    (0x0630, [0x40, 0x01, 0x25, 0, 0, 0]),
                    (0x0636, [0x40, 0x09, 0x25, 0, 0, 0]),
                ] {
                    assert_eq!(
                        bytes(address),
                        expected,
                        "{mode:?}/{runtime:?} at ${address:04X}"
                    );
                }
            }
        }
    }

    #[atari_test::case]
    fn native_real_library_runs_in_both_backends_and_runtimes() {
        const RANDOM: u16 = 0xD20A;
        const SAMPLES: [u8; 2] = [0x34, 0xA0];

        struct SecondSample(Option<u8>);
        impl actionc_vm::VmRunHooks for SecondSample {
            type Error = std::convert::Infallible;

            fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), Self::Error> {
                if let Some(next) = self.0
                    && vm.bus().events().last().is_some_and(|event| {
                        event.address == RANDOM && event.access == actionc_vm::BusAccess::Read
                    })
                {
                    vm.bus_mut().write(RANDOM, next);
                    self.0 = None;
                }
                Ok(())
            }
        }

        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let mut vm = load_runtime_fixture("native_real_library.act", mode, runtime, true);
                // ValR must copy the final character of a maximum-length counted string.
                let mut text = [b' '; 256];
                text[0] = 255;
                text[254..].copy_from_slice(b"-7");
                vm.bus_mut().ram_mut().map(0x0700, &text).unwrap();
                vm.bus_mut().ram_mut().map(0x06A8, &[0xCC; 8]).unwrap();
                vm.bus_mut().ram_mut().map(0x06C0, &[0xCC; 19]).unwrap();
                vm.bus_mut().write(RANDOM, SAMPLES[0]);
                vm.bus_mut().add_watchpoint(RANDOM);
                let outcome = VmRunner::new(vm)
                    .run_with_hooks(
                        RunRequest {
                            max_steps: 1_000_000,
                            history_len: 8,
                            ..RunRequest::default()
                        },
                        &mut SecondSample(Some(SAMPLES[1])),
                    )
                    .unwrap();
                let bytes = |address: u16, length: u16| {
                    (0..length)
                        .map(|offset| outcome.memory().read(address + offset))
                        .collect::<Vec<_>>()
                };
                let context = format!("{mode:?}/{runtime:?}: {:?}", outcome.report);
                assert_eq!(
                    bytes(0x0606, 6),
                    [0x3F, 0x99, 0x99, 0x99, 0x99, 0x98],
                    "{context}"
                );
                assert_eq!(
                    bytes(0x060C, 6),
                    [0x40, 0x99, 0x99, 0x99, 0x99, 0x98],
                    "{context}"
                );
                assert_eq!(
                    bytes(0x0612, 6),
                    [0x3B, 0x04, 0x60, 0x51, 0x70, 0x18],
                    "{context}"
                );
                assert_eq!(bytes(0x0618, 6), [0x40, 0x02, 0, 0, 0, 0], "{context}");
                assert_eq!(bytes(0x061E, 6), [0x40, 0x02, 0, 0, 0, 0], "{context}");
                assert_eq!(bytes(0x06A8, 8), [0xCC, 0xC0, 7, 0, 0, 0, 0, 0xCC], "{context}");
                assert_eq!(bytes(0x06C0, 19), b"\xCC\x10-1.234567891E+33\xCC", "{context}");
                assert_eq!(bytes(0x06B0, 1), [0x6D], "caller byte after ValR: {context}");
                for (address, expected) in [
                    (0x0624, [0x40, 0x01, 0x41, 0x42, 0x13, 0x56]),
                    (0x062A, [0x3F, 0x47, 0x94, 0x25, 0x53, 0x86]),
                    (0x0630, [0x3F, 0x87, 0x75, 0x82, 0x56, 0x44]),
                    (0x0636, [0x3F, 0x54, 0x63, 0x02, 0x48, 0x82]),
                    (0x063C, [0x3F, 0x78, 0x53, 0x98, 0x16, 0x34]),
                    (0x0642, [0x40, 0x03, 0, 0, 0, 0]),
                    (0x0660, [0x40, 0x02, 0x50, 0, 0, 0]),
                    (0x0666, [0xC0, 0x01, 0, 0, 0, 0]),
                    (0x066C, [0, 0, 0, 0, 0, 0]),
                    (0x0672, [0x40, 0x01, 0, 0, 0, 0]),
                ] {
                    assert_eq!(bytes(address, 6), expected, "{context}");
                }
                assert_eq!(bytes(0x0648, 2), [1, b'2'], "{context}");
                assert_eq!(bytes(0x065C, 1), [0xA5], "{context}");
                assert_eq!(
                    bytes(0x067E, 1),
                    [1],
                    "{context}; rnd={:?}",
                    bytes(0x0678, 6)
                );
                let reads: Vec<_> = outcome.vm.bus().events().iter()
                    .filter(|event| event.address == RANDOM && event.access == actionc_vm::BusAccess::Read)
                    .map(|event| event.value)
                    .collect();
                assert_eq!(reads, SAMPLES, "{context}");
                assert_eq!(bytes(0x067F, 2), [SAMPLES[1], SAMPLES[0]], "{context}");
                for (address, expected) in [
                    (0x0682, [0x40, 0x02, 0, 0, 0, 0]),
                    (0x0688, [0xC0, 0x03, 0, 0, 0, 0]),
                    (0x068E, [0, 0, 0, 0, 0, 0]),
                    (0x0694, [0xC0, 0x01, 0, 0, 0, 0]),
                    (0x069A, [0x42, 0x12, 0x34, 0x56, 0, 0]),
                    (0x06A0, [0xC0, 0x42, 0, 0, 0, 0]),
                ] {
                    assert_eq!(bytes(address, 6), expected, "{context}");
                }
            }
        }
    }

    #[atari_test::case]
    fn native_real_trig_reduction_is_bounded_in_both_backends_and_runtimes() {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let outcome =
                    run_runtime_fixture("native_real_trig.act", mode, runtime, true, 250_000);
                let bytes = |address: u16, length: u16| {
                    (0..length)
                        .map(|offset| outcome.memory().read(address + offset))
                        .collect::<Vec<_>>()
                };
                let context = format!("{mode:?}/{runtime:?}: {:?}", outcome.report);
                for (address, expected) in [
                    (0x0606, [0, 0, 0, 0, 0, 0]),
                    (0x060C, [0x40, 0x01, 0, 0, 0, 0x01]),
                    (0x0612, [0xC0, 0x01, 0, 0, 0, 0x01]),
                    (0x0618, [0x3F, 0x65, 0x69, 0x86, 0x59, 0x88]),
                    (0x061E, [0xBF, 0x65, 0x69, 0x86, 0x59, 0x88]),
                    (0x0624, [0xBF, 0x41, 0x61, 0x46, 0x83, 0x97]),
                    (0x062A, [0x3F, 0x82, 0x68, 0x79, 0x54, 0x15]),
                    (0x0630, [0xBF, 0x97, 0x73, 0x52, 0x00, 0x26]),
                    (0x0636, [0, 0, 0, 0, 0, 0]),
                    (0x063C, [0, 0, 0, 0, 0, 0]),
                    (0x0642, [0, 0, 0, 0, 0, 0]),
                ] {
                    assert_eq!(bytes(address, 6), expected, "{context}");
                }
                assert_eq!(bytes(0x0648, 1), [0xA6], "{context}");
            }
        }
    }

    #[atari_test::case]
    fn vbxe_spheres_scene_matches_selected_reference_pixels() {
        let sample =
            repository_root().join("samples/vbxe/raytracer/spheres/spheres_scene_probe.act");
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let compiled = compile_file(
                    &sample,
                    &CompileOptions::for_mode(mode).with_runtime(runtime),
                )
                .unwrap_or_else(|error| {
                    panic!("compile spheres scene probe for {mode:?}/{runtime:?}: {error}")
                });
                let profile = match runtime {
                    Runtime::ActionCart => ExecutionProfile::CartridgeObject,
                    Runtime::Standalone => ExecutionProfile::StandaloneObject,
                };
                let mut vm = vm_for_profile(profile);
                if runtime == Runtime::Standalone {
                    let os = repository_root().join("roms/altirraos-xl.rom");
                    vm.load_image_bytes(
                        ImageKind::Rom,
                        "altirraos-xl.rom",
                        OS_ROM_BASE,
                        std::fs::read(os).expect("read Atari OS ROM"),
                    )
                    .expect("load Atari OS ROM for spheres scene");
                }
                vm.load_atari_object_for_execution(profile, compiled.object_bytes())
                    .unwrap_or_else(|error| {
                        panic!("load spheres scene probe for {mode:?}/{runtime:?}: {error}")
                    });
                let max_steps = 2_000_000;
                let outcome = VmRunner::new(vm).run(RunRequest {
                    max_steps,
                    history_len: 8,
                    ..RunRequest::default()
                });
                let bytes = |address: u16, length: u16| {
                    (0..length)
                        .map(|offset| outcome.memory().read(address + offset))
                        .collect::<Vec<_>>()
                };
                let context = format!("{mode:?}/{runtime:?}: {:?}", outcome.report);
                assert_eq!(
                    bytes(0x0700, 10),
                    [82, 110, 149, 148, 148, 148, 149, 76, 102, 103],
                    "{context}"
                );
                assert_eq!(
                    bytes(0x0710, 10),
                    [0, 0, 0, 0, 0, 0, 0, 0, 0, 4],
                    "{context}"
                );
                assert_eq!(bytes(0x0720, 1), [0xA5], "{context}");
            }
        }
    }

    #[atari_test::case]
    fn vbxe_neon_scene_kernel_matches_selected_reference_pixels() {
        let sample = repository_root().join("samples/vbxe/raytracer/neon/neon_scene_probe.act");
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let compiled = compile_file(
                    &sample,
                    &CompileOptions::for_mode(mode).with_runtime(runtime),
                )
                .unwrap_or_else(|error| {
                    panic!("compile neon scene probe for {mode:?}/{runtime:?}: {error}")
                });
                let profile = match runtime {
                    Runtime::ActionCart => ExecutionProfile::CartridgeObject,
                    Runtime::Standalone => ExecutionProfile::StandaloneObject,
                };
                let mut vm = vm_for_profile(profile);
                if runtime == Runtime::Standalone {
                    let os = repository_root().join("roms/altirraos-xl.rom");
                    vm.load_image_bytes(
                        ImageKind::Rom,
                        "altirraos-xl.rom",
                        OS_ROM_BASE,
                        std::fs::read(os).expect("read Atari OS ROM"),
                    )
                    .expect("load Atari OS ROM for neon scene kernel");
                }
                vm.load_atari_object_for_execution(profile, compiled.object_bytes())
                    .unwrap_or_else(|error| {
                        panic!("load neon scene probe for {mode:?}/{runtime:?}: {error}")
                    });
                let max_steps = 500_000;
                let outcome = VmRunner::new(vm).run(RunRequest {
                    max_steps,
                    history_len: 8,
                    ..RunRequest::default()
                });
                let bytes = |address: u16, length: u16| {
                    (0..length)
                        .map(|offset| outcome.memory().read(address + offset))
                        .collect::<Vec<_>>()
                };
                let context = format!("{mode:?}/{runtime:?}: {:?}", outcome.report);
                assert_eq!(
                    bytes(0x0700, 11),
                    [4, 62, 86, 127, 182, 176, 90, 255, 74, 202, 229],
                    "{context}"
                );
                assert_eq!(bytes(0x0710, 1), [0xA5], "{context}");
            }
        }
    }

    #[atari_test::case]
    fn vbxe_fuji_scene_kernel_matches_selected_reference_pixels() {
        let sample = repository_root().join("samples/vbxe/raytracer/fuji/fuji_scene_probe.act");
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let compiled = compile_file(
                    &sample,
                    &CompileOptions::for_mode(mode).with_runtime(runtime),
                )
                .unwrap_or_else(|error| {
                    panic!("compile Fuji scene probe for {mode:?}/{runtime:?}: {error}")
                });
                let profile = match runtime {
                    Runtime::ActionCart => ExecutionProfile::CartridgeObject,
                    Runtime::Standalone => ExecutionProfile::StandaloneObject,
                };
                let mut vm = vm_for_profile(profile);
                if runtime == Runtime::Standalone {
                    let os = repository_root().join("roms/altirraos-xl.rom");
                    vm.load_image_bytes(
                        ImageKind::Rom,
                        "altirraos-xl.rom",
                        OS_ROM_BASE,
                        std::fs::read(os).expect("read Atari OS ROM"),
                    )
                    .expect("load Atari OS ROM for Fuji scene kernel");
                }
                vm.load_atari_object_for_execution(profile, compiled.object_bytes())
                    .unwrap_or_else(|error| {
                        panic!("load Fuji scene probe for {mode:?}/{runtime:?}: {error}")
                    });
                let max_steps = 1_250_000;
                let outcome = VmRunner::new(vm).run(RunRequest {
                    max_steps,
                    history_len: 8,
                    ..RunRequest::default()
                });
                let bytes = |address: u16, length: u16| {
                    (0..length)
                        .map(|offset| outcome.memory().read(address + offset))
                        .collect::<Vec<_>>()
                };
                let context = format!("{mode:?}/{runtime:?}: {:?}", outcome.report);
                assert_eq!(
                    bytes(0x0700, 16),
                    [
                        4, 116, 116, 140, 116, 140, 116, 116, 140, 116, 116, 231, 210, 200, 88,
                        142,
                    ],
                    "{context}"
                );
                assert_eq!(
                    bytes(0x0710, 16),
                    [0, 1, 1, 2, 1, 2, 1, 1, 2, 1, 1, 0, 0, 0, 0, 0],
                    "{context}"
                );
                assert_eq!(bytes(0x0720, 1), [0xA5], "{context}");
            }
        }
    }

    #[test]
    fn initialized_arrays_execute_through_the_vm_library() {
        assert_both_backends(
            "initialized arrays",
            "initialized_arrays.act",
            200,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &[0x02, 0x22, 0x22, 0x05, 0x44, 0x44],
            }],
        );
    }

    #[test]
    fn card_loop_crosses_the_byte_boundary() {
        assert_both_backends(
            "CARD loop above the BYTE range",
            "card_loop_above_byte_range.act",
            10_000,
            &[
                MemoryExpectation {
                    start: RESULT_START,
                    bytes: &[0x3F, 0x01, 0xA5],
                },
                MemoryExpectation {
                    start: 0x093F,
                    bytes: &[1],
                },
            ],
        );
    }

    #[atari_test::case]
    fn selectively_linked_sargs_executes_without_a_cartridge() {
        let max_steps = 1_000;
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            let outcome = run_standalone_fixture("standalone_sargs.act", mode, max_steps);
            assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
            assert_eq!(outcome.memory().read(RESULT_START), 5, "{mode:?}");
        }
    }

    #[atari_test::case]
    fn selectively_linked_arithmetic_executes_without_a_cartridge() {
        let max_steps = 10_000;
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            let outcome = run_standalone_fixture("standalone_arithmetic.act", mode, max_steps);
            assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
            assert_eq!(
                (0..10)
                    .map(|offset| outcome.memory().read(RESULT_START + offset))
                    .collect::<Vec<_>>(),
                hex_bytes("6c 7f 99 02 05 00 a0 91 46 02"),
                "{mode:?}"
            );
        }
    }

    #[atari_test::case]
    fn descending_for_steps_execute_in_all_public_modes() {
        let max_steps = 10_000;
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ] {
            let outcome = run_standalone_fixture("descending_for_steps.act", mode, max_steps);
            assert_eq!(
                outcome.stop_reason(),
                StopReason::StepLimit { max_steps },
                "{mode:?}: {:?}",
                outcome.report
            );
            assert_eq!(
                (0..7)
                    .map(|offset| outcome.memory().read(RESULT_START + offset))
                    .collect::<Vec<_>>(),
                [3, 2, 3, 2, 3, 2, 0xA5],
                "{mode:?}: {:?}",
                outcome.report
            );
        }
    }

    #[atari_test::case]
    fn ascending_for_steps_execute_in_all_public_modes() {
        let max_steps = 20_000;
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ] {
            let outcome = run_standalone_fixture("ascending_for_steps.act", mode, max_steps);
            assert_eq!(
                outcome.stop_reason(),
                StopReason::StepLimit { max_steps },
                "{mode:?}: {:?}",
                outcome.report
            );
            assert_eq!(
                (0..8)
                    .map(|offset| outcome.memory().read(RESULT_START + offset))
                    .collect::<Vec<_>>(),
                [0, 1, 2, 3, 2, 3, 2, 0xA5],
                "{mode:?}: {:?}",
                outcome.report
            );
        }
    }

    #[atari_test::case]
    fn byte_underflow_while_boundaries_execute_in_mir6502() {
        let max_steps = 50_000;
        let outcome =
            run_standalone_fixture("byte_underflow_while.act", CompileMode::Mir6502, max_steps);
        assert_eq!(
            outcome.stop_reason(),
            StopReason::StepLimit { max_steps },
            "{:?}",
            outcome.report
        );
        assert_eq!(
            (0..11)
                .map(|offset| outcome.memory().read(RESULT_START + offset))
                .collect::<Vec<_>>(),
            [1, 0xFF, 2, 0xFF, 129, 0xFF, 130, 0xFF, 0, 0xFF, 0xA5],
            "{:?}",
            outcome.report
        );
    }

    #[atari_test::case]
    fn record_assignments_execute_in_all_public_modes() {
        let max_steps = 20_000;
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ] {
            for runtime in atari_test::runtimes!(Runtime) {
                let outcome =
                    run_runtime_fixture("record_assignment.act", mode, runtime, true, max_steps);
                let context = format!("{mode:?}/{runtime:?}: {:?}", outcome.report);
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "{context}"
                );
                let bytes = |address: u16, count: u16| {
                    (0..count)
                        .map(|offset| outcome.memory().read(address + offset))
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    bytes(0x0600, 5),
                    [1, 1, 2, 3, 4],
                    "right overlap: {context}"
                );
                assert_eq!(bytes(0x0610, 5), [5, 6, 7, 8, 8], "left overlap: {context}");
                assert_eq!(bytes(0x0620, 4), [20, 21, 22, 23], "indexed: {context}");
                assert_eq!(bytes(0x0630, 4), [10, 11, 12, 13], "nested: {context}");
                assert_eq!(bytes(0x0640, 4), [10, 11, 12, 13], "pointer: {context}");
                assert_eq!(outcome.memory().read(0x0650), 0xA5, "completion: {context}");
                assert_eq!(bytes(0x0651, 2), [1, 1], "single evaluation: {context}");
                assert_eq!(bytes(0x0660, 4), [10, 11, 12, 13], "evaluated: {context}");
            }
        }
    }

    #[atari_test::case]
    fn resident_sys_zero_matches_under_both_runtimes_and_backends() {
        let max_steps = 1_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture(
                    "standalone_sys_memory.act",
                    mode,
                    runtime,
                    false,
                    max_steps,
                );
                assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
                assert_eq!(
                    (0..8)
                        .map(|offset| outcome.memory().read(RESULT_START + offset))
                        .collect::<Vec<_>>(),
                    vec![0; 8],
                    "{runtime:?}/{mode:?}"
                );
            }
        }
    }

    #[atari_test::case]
    fn resident_sys_block_operations_match_under_both_runtimes_and_backends() {
        let max_steps = 2_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture(
                    "standalone_sys_blocks.act",
                    mode,
                    runtime,
                    false,
                    max_steps,
                );
                assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
                for start in [0x0600, 0x0610] {
                    assert_eq!(
                        (0..4)
                            .map(|offset| outcome.memory().read(start + offset))
                            .collect::<Vec<_>>(),
                        vec![0x5A; 4],
                        "{runtime:?}/{mode:?}"
                    );
                }
            }
        }
    }

    #[atari_test::case]
    fn printh_implementations_print_hex_and_preserve_following_output() {
        let max_steps = 20_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome =
                    run_runtime_fixture("resident_printh.act", mode, runtime, true, max_steps);
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected VM stop for {runtime:?}/{mode:?}: {:?}",
                    outcome.report
                );
                assert_eq!(
                    outcome.vm.bus().cio_channel0_output(),
                    b"$1234\x9BX",
                    "following Put must work for {runtime:?}/{mode:?}"
                );
            }
        }
    }

    #[atari_test::case]
    fn resident_sys_strings_match_under_both_runtimes_and_backends() {
        let max_steps = 5_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture(
                    "standalone_sys_strings_runtime.act",
                    mode,
                    runtime,
                    false,
                    max_steps,
                );
                assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
                assert_eq!(
                    (0..4)
                        .map(|offset| outcome.memory().read(0x0600 + offset))
                        .collect::<Vec<_>>(),
                    b"\x03ABC",
                    "SCopy with {runtime:?}/{mode:?}"
                );
                assert_eq!(
                    (0..3)
                        .map(|offset| outcome.memory().read(0x0610 + offset))
                        .collect::<Vec<_>>(),
                    b"\x02AB",
                    "SCopyS with {runtime:?}/{mode:?}"
                );
                assert_eq!(
                    outcome.memory().read(0x0620),
                    1,
                    "SCompare with {runtime:?}/{mode:?}"
                );
            }
        }
    }

    #[atari_test::case]
    fn resident_sys_graphics_state_matches_under_both_runtimes_and_backends() {
        let max_steps = 2_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let color_addresses = [0xd01a, 0xd01b, 0xd09a, 0xd09b, 0xd115, 0xd018];
                let outcome = run_runtime_fixture_with_setup(
                    "standalone_sys_graphics_runtime.act",
                    mode,
                    runtime,
                    false,
                    max_steps,
                    |vm| {
                        for address in color_addresses {
                            vm.bus_mut().add_watchpoint(address);
                        }
                    },
                );
                assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
                assert_eq!(
                    outcome.memory().read(0x0054),
                    0x56,
                    "ROWCRS with {runtime:?}/{mode:?}"
                );
                assert_eq!(
                    outcome.memory().read(0x0055),
                    0x34,
                    "COLCRS low with {runtime:?}/{mode:?}"
                );
                assert_eq!(
                    outcome.memory().read(0x0056),
                    0x12,
                    "COLCRS high with {runtime:?}/{mode:?}"
                );
                assert_eq!(
                    outcome.memory().read(0x02C6),
                    0xAC,
                    "COLOR2 with {runtime:?}/{mode:?}"
                );
                assert_eq!(
                    (0x5a..=0x5c).map(|address| outcome.memory().read(address)).collect::<Vec<_>>(),
                    [0x56, 0x34, 0x12],
                    "previous coordinates with {runtime:?}/{mode:?}"
                );
                let writes = outcome.vm.bus().events().iter().filter_map(|event| {
                    (event.access == actionc_vm::BusAccess::Write).then_some((event.address, event.value))
                }).collect::<Vec<_>>();
                assert_eq!(writes, [(0xd01a, 0x12), (0xd09b, 0x12), (0xd115, 0x12), (0xd018, 0xac)]);
            }
        }
    }

    #[atari_test::case]
    fn resident_sys_output_matches_under_both_runtimes_and_backends() {
        let max_steps = 20_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture(
                    "standalone_sys_output_runtime.act",
                    mode,
                    runtime,
                    true,
                    max_steps,
                );
                assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
                assert_eq!(
                    outcome.vm.bus().cio_channel0_output(),
                    b"value=\x9B",
                    "CIO output with {runtime:?}/{mode:?}"
                );
            }
        }
    }

    #[atari_test::case]
    fn resident_numeric_values_match_under_both_runtimes_and_backends() {
        let max_steps = 50_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture(
                    "resident_numeric_values.act",
                    mode,
                    runtime,
                    false,
                    max_steps,
                );
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected VM stop for {runtime:?}/{mode:?}: {:?}",
                    outcome.report
                );
                assert_eq!(
                    (0..4)
                        .map(|offset| outcome.memory().read(0x0600 + offset))
                        .collect::<Vec<_>>(),
                    hex_bytes("00 ff 00 0e"),
                    "ValB and live parameter with {runtime:?}/{mode:?}"
                );
                assert_eq!(
                    (0..6)
                        .map(|offset| outcome.memory().read(0x0610 + offset))
                        .collect::<Vec<_>>(),
                    hex_bytes("00 00 d2 04 ff ff"),
                    "ValC with {runtime:?}/{mode:?}"
                );
                assert_eq!(
                    (0..10)
                        .map(|offset| outcome.memory().read(0x0620 + offset))
                        .collect::<Vec<_>>(),
                    hex_bytes("00 80 ff ff 00 00 ff 7f f4 ff"),
                    "ValI with {runtime:?}/{mode:?}"
                );
            }
        }
    }

    #[atari_test::case]
    fn long_integer_conversions_preserve_full_width_and_destination_guards() {
        let mut expected = vec![0xCC; 0x100];
        for (offset, text) in [
            (1, "0"), (0x11, "4294967295"), (0x21, "-2147483648"),
            (0x31, "2147483647"), (0x41, "-1"), (0x51, "70000"),
        ] {
            expected[offset] = text.len() as u8;
            expected[offset + 1..offset + 1 + text.len()].copy_from_slice(text.as_bytes());
        }
        for (offset, values) in [
            (0x70, [0u32, u32::MAX, 42, 65536, 1]),
            (0x90, [i32::MIN as u32, i32::MAX as u32, u32::MAX, 0, 70000]),
        ] {
            for (index, value) in values.into_iter().enumerate() {
                expected[offset + index * 4..offset + index * 4 + 4]
                    .copy_from_slice(&value.to_le_bytes());
            }
        }
        expected[0xB0..0xB4].copy_from_slice(&1u32.to_le_bytes());
        expected[0xFF] = 0xA5;
        for (mode, runtime) in [CompileMode::Compatibility, CompileMode::Optimized, CompileMode::Mir6502].into_iter().flat_map(|mode| atari_test::runtimes!(Runtime).into_iter().map(move |runtime| (mode, runtime))) {
            let max_steps = 1_000_000;
            let outcome = run_runtime_fixture_with_setup(
                "long_integer_conversions.act", mode, runtime, true, max_steps,
                |vm| {
                    for address in 0x600..=0x6FF { vm.bus_mut().ram_mut().write(address, 0xCC); }
                },
            );
            assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
            assert_eq!(
                (0x600..=0x6FF).map(|address| outcome.memory().read(address)).collect::<Vec<_>>(),
                expected, "{runtime:?}: {:?}", outcome.report
            );
        }
    }

    #[atari_test::case]
    fn resident_formatted_hex_output_preserves_the_caller_word() {
        for runtime in atari_test::runtimes!(Runtime) {
            let max_steps = 10_000;
            let outcome = run_runtime_fixture_with_setup(
                "resident_formatted_hex.act", CompileMode::Mir6502, runtime, true, max_steps, |_| {},
            );
            assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
            assert_eq!(outcome.memory().read(0x0600), 0xef);
            assert_eq!(outcome.memory().read(0x0601), 0xbe);
            assert_eq!(outcome.vm.bus().cio_channel0_output(), b"$12AB | $CDEF % \x9B", "{runtime:?}");
        }
    }

    #[atari_test::case]
    fn resident_native_numeric_io_preserves_the_caller_word() {
        let max_steps = 100_000;
        for runtime in atari_test::runtimes!(Runtime) {
            let outcome = run_runtime_fixture_with_setup(
                "resident_native_numeric_io.act", CompileMode::Mir6502, runtime, true, max_steps,
                |vm| vm.bus_mut().queue_scripted_cio_input_bytes(b"4294967295\x9B2.5\x9B"),
            );
            assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
            assert_eq!(outcome.memory().read(0x0600), 0xef, "{runtime:?}");
            assert_eq!(outcome.memory().read(0x0601), 0xbe, "{runtime:?}");
            for address in 0x0610..0x0614 {
                assert_eq!(outcome.memory().read(address), 0xff, "{runtime:?}");
            }
            assert_eq!(outcome.vm.bus().cio_channel0_output(), b"1234561.25\x9B", "{runtime:?}");
            assert_eq!(outcome.memory().read(0x0620), 0x40, "{runtime:?}");
            assert_eq!(outcome.memory().read(0x0621), 2, "{runtime:?}");
            assert_eq!(outcome.memory().read(0x0622), 0x50, "{runtime:?}");
        }
    }

    #[atari_test::case]
    fn long_integer_output_uses_console_and_explicit_devices_without_narrowing() {
        for (mode, runtime) in [CompileMode::Compatibility, CompileMode::Optimized, CompileMode::Mir6502].into_iter().flat_map(|mode| atari_test::runtimes!(Runtime).into_iter().map(move |runtime| (mode, runtime))) {
            let max_steps = 500_000;
            let outcome = run_runtime_fixture_with_setup(
                "long_integer_output.act", mode, runtime, true, max_steps,
                |vm| { vm.bus_mut().add_host_output("LONGS.TXT"); },
            );
            assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
            assert_eq!(outcome.memory().read(0x6FF), 0xA5, "{runtime:?}: {:?}", outcome.report);
            assert_eq!(outcome.vm.bus().cio_channel0_output(),
                b"0|4294967295\x9B-2147483648|2147483647\x9B4464\x9B-4464\x9B", "{runtime:?}");
            assert_eq!(outcome.vm.bus().host_file_bytes("LONGS.TXT"),
                Some(&b"65536|2971215073\x9B-70000|-1\x9B42\x9B-42\x9B"[..]), "{runtime:?}");
        }
    }

    #[atari_test::case]
    fn long_integer_output_routes_eol_after_a_returning_cio_error() {
        use actionc_vm::CIO_COMMAND_PUTCHR;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [
                CompileMode::Compatibility,
                CompileMode::Optimized,
                CompileMode::Mir6502,
            ] {
                check_formatted_output_errors(
                    "long_integer_output_error.act",
                    mode,
                    runtime,
                    &[
                        (b"4294967295", 2, CIO_COMMAND_PUTCHR, Some(4)), // PrintLCE
                        (b"-2147483648", 2, CIO_COMMAND_PUTCHR, Some(4)), // PrintLIE
                        (b"4294967295", 3, CIO_COMMAND_PUTCHR, Some(3)), // PrintLCDE
                        (b"-2147483648", 3, CIO_COMMAND_PUTCHR, Some(3)), // PrintLIDE
                    ],
                );
            }
        }
    }

    #[atari_test::case]
    fn real_output_routes_eol_after_a_returning_cio_error() {
        use actionc_vm::{CIO_COMMAND_PUTCHR, CIO_COMMAND_PUTREC};
        for runtime in atari_test::runtimes!(Runtime) {
            let default = match runtime {
                // Cartridge Prt branches past the separate EOL on the nonzero CIO status.
                Runtime::ActionCart => (b"1.25".as_slice(), 2, CIO_COMMAND_PUTREC, None),
                Runtime::Standalone => (b"1.25".as_slice(), 0, CIO_COMMAND_PUTCHR, Some(0)),
            };
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                check_formatted_output_errors(
                    "real_output_error.act",
                    mode,
                    runtime,
                    &[default, (b"-2.5", 3, CIO_COMMAND_PUTCHR, Some(3))],
                );
            }
        }
    }

    #[atari_test::case]
    fn signed_integer_output_continues_after_a_failed_minus_sign() {
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [
                CompileMode::Compatibility,
                CompileMode::Optimized,
                CompileMode::Mir6502,
            ] {
                let fixture =
                    output_error_fixture("signed_integer_output_error.act", mode, runtime);
                for (choice, sign_channel, eol_channel) in [(0, 2, 4), (1, 3, 3)] {
                    // Both wrappers save the channel for the magnitude before writing the sign.
                    check_output_after_error(
                        fixture.clone(),
                        mode,
                        runtime,
                        choice,
                        sign_channel,
                        FailedCioRequest::CharacterWrite(b'-'),
                        &[(sign_channel, 5, b"32768"), (eol_channel, 0, b"\x9b")],
                    );
                }
            }
        }
    }

    const OUTPUT_FILES: [(u8, &str); 3] =
        [(2, "CURRENT.TXT"), (3, "EXPLICIT.TXT"), (4, "AFTER.TXT")];

    fn output_error_fixture(name: &str, mode: CompileMode, runtime: Runtime) -> CompilerVm {
        let mut fixture = load_runtime_fixture(name, mode, runtime, true);
        for (_, name) in OUTPUT_FILES {
            fixture.bus_mut().add_host_output(name);
        }
        fixture
    }

    fn check_formatted_output_errors(
        fixture_name: &str,
        mode: CompileMode,
        runtime: Runtime,
        cases: &[(&'static [u8], u8, u8, Option<u8>)],
    ) {
        let fixture = output_error_fixture(fixture_name, mode, runtime);
        for (choice, &(bytes, channel, command, eol_channel)) in cases.iter().enumerate() {
            let eol = eol_channel.map(|ch| (ch, 0, b"\x9b".as_slice()));
            check_output_after_error(
                fixture.clone(),
                mode,
                runtime,
                choice as u8,
                channel,
                FailedCioRequest::BufferedWrite { command, bytes },
                eol.as_slice(),
            );
        }
    }

    fn check_output_after_error(
        mut vm: CompilerVm,
        mode: CompileMode,
        runtime: Runtime,
        choice: u8,
        channel: u8,
        request: FailedCioRequest,
        expected_writes: &[(u8, u16, &[u8])],
    ) {
        use actionc_vm::{CIO_COMMAND_PUTCHR, CIO_COMMAND_PUTREC};
        let redirect = [0xa9, 4, 0x85, 0xb7, 0x60]; // LDA #4 / STA DEVICE / RTS
        vm.bus_mut().ram_mut().write(0x0600, choice);
        let outcome = run_failed_cio(vm, mode, runtime, channel, request, &redirect, &[0x82]);
        let context = format!("{runtime:?}/{mode:?}, choice {choice}, failed channel {channel}");
        assert_eq!(
            outcome.memory().read(0x0601),
            4,
            "{context}: DEVICE after return"
        );
        assert_eq!(
            outcome.memory().read(0x0602),
            0xa5,
            "{context}: fixture completion"
        );

        // The rejected request was intercepted. Check each later write in order and its destination bytes.
        let bus = outcome.vm.bus();
        let writes: Vec<_> = bus
            .cio_observations()
            .iter()
            .filter(|call| matches!(call.command, CIO_COMMAND_PUTCHR | CIO_COMMAND_PUTREC))
            .map(|call| (call.channel, call.command, call.length, call.bytes_written))
            .collect();
        let expected: Vec<_> = expected_writes
            .iter()
            .map(|&(ch, length, bytes)| {
                (
                    Some(ch),
                    CIO_COMMAND_PUTCHR,
                    length,
                    Some(bytes.len() as u16),
                )
            })
            .collect();
        assert_eq!(writes, expected, "{context}");
        let output = |channel| -> Vec<u8> {
            expected_writes
                .iter()
                .filter(|(ch, _, _)| *ch == channel)
                .flat_map(|(_, _, bytes)| bytes.iter().copied())
                .collect()
        };
        assert_eq!(bus.cio_channel0_output(), output(0), "{context}: console");
        for (ch, name) in OUTPUT_FILES {
            assert_eq!(
                bus.host_file_bytes(name),
                Some(output(ch).as_slice()),
                "{context}: {name}"
            );
        }
    }

    #[atari_test::case]
    fn long_integer_input_returns_wide_values_from_console_and_explicit_devices() {
        let input = b"4294967295\x9B-2147483648\x9B +65536 \x9B2147483647\x9B42\x9B-42\x9B";
        for (mode, runtime) in [CompileMode::Compatibility, CompileMode::Optimized, CompileMode::Mir6502].into_iter().flat_map(|mode| atari_test::runtimes!(Runtime).into_iter().map(move |runtime| (mode, runtime))) {
            let max_steps = 500_000;
            let outcome = run_runtime_fixture_with_setup(
                "long_integer_input.act", mode, runtime, true, max_steps,
                |vm| vm.bus_mut().queue_scripted_cio_input_bytes(input),
            );
            assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
            assert_eq!(outcome.memory().read(0x6FF), 0xA5, "{runtime:?}: {:?}", outcome.report);
            for (address, expected) in [(0x600, u32::MAX), (0x604, 65536), (0x608, 42),
                (0x610, i32::MIN as u32), (0x614, i32::MAX as u32), (0x618, (-42i32) as u32)] {
                assert_eq!(
                    (address..address + 4).map(|a| outcome.memory().read(a)).collect::<Vec<_>>(),
                    expected.to_le_bytes(), "{runtime:?} at ${address:04x}"
                );
            }
            assert_eq!(outcome.vm.bus().cio_summary().reads, 6);
            assert_eq!(outcome.vm.bus().cio_summary().bytes_read, input.len() as u64);
        }
    }

    #[atari_test::case]
    fn long_integer_input_checks_eol_after_a_returning_cio_error() {
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [
                CompileMode::Compatibility,
                CompileMode::Optimized,
                CompileMode::Mir6502,
            ] {
                let fixture =
                    load_runtime_fixture("long_integer_input_error.act", mode, runtime, true);
                for (choice, channel, offset, terminated, value) in [
                    (0, 2, 0, b"3000000001\x9b".as_slice(), 3_000_000_001u32),
                    (1, 2, 4, b"-70001\x9b".as_slice(), (-70_001i32) as u32),
                    (2, 3, 0, b"3000000001\x9b".as_slice(), 3_000_000_001u32),
                    (3, 3, 4, b"-70001\x9b".as_slice(), (-70_001i32) as u32),
                ] {
                    for has_eol in [false, true] {
                        let mut vm = fixture.clone();
                        vm.bus_mut().ram_mut().write(0x0600, choice);
                        vm.bus_mut().ram_mut().map(0x0604, &[0xcc; 8]).unwrap();
                        let bytes = if has_eol {
                            terminated
                        } else {
                            &terminated[..terminated.len() - 1]
                        };
                        let record = FailedCioRequest::PartialRead {
                            expected_buffer: None,
                            capacity: 255,
                            bytes,
                        };
                        let errors: &[u8] = if has_eol { &[0x82] } else { &[0x82, 104] };
                        let outcome =
                            run_failed_cio(vm, mode, runtime, channel, record, CLOBBER_ZP, errors);
                        let context =
                            format!("{runtime:?}/{mode:?}, choice {choice}, EOL {has_eol}");
                        // The injected GET RECORD is the fixture's only read.
                        assert_eq!(outcome.vm.bus().cio_summary().reads, 0, "{context}");
                        let mut expected = [0xcc; 8];
                        if has_eol {
                            expected[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
                        }
                        let stored: Vec<_> =
                            (0x0604..0x060c).map(|a| outcome.memory().read(a)).collect();
                        assert_eq!(stored, expected, "{context}");
                        assert_eq!(
                            outcome.memory().read(0x0601),
                            if has_eol { 2 } else { 1 },
                            "{context}"
                        );
                    }
                }
            }
        }
    }

    #[atari_test::case]
    fn resident_numeric_strings_match_under_both_runtimes_and_backends() {
        let max_steps = 100_000;
        let expected: &[(u16, &[u8], u16)] = &[
            (0x0600, b"\x010", 4),
            (0x0610, b"\x03255", 4),
            (0x0620, b"\x010", 6),
            (0x0630, b"\x041234", 6),
            (0x0640, b"\x0565535", 6),
            (0x0650, b"\x06-32768", 7),
            (0x0660, b"\x02-1", 7),
            (0x0670, b"\x0532767", 7),
        ];
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture(
                    "resident_numeric_strings.act",
                    mode,
                    runtime,
                    true,
                    max_steps,
                );
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected VM stop for {runtime:?}/{mode:?}: {:?}",
                    outcome.report
                );
                for &(start, bytes, bound) in expected {
                    assert_eq!(
                        (0..bytes.len())
                            .map(|offset| outcome.memory().read(start + offset as u16))
                            .collect::<Vec<_>>(),
                        bytes,
                        "string at ${start:04X} with {runtime:?}/{mode:?}"
                    );
                    assert_eq!(
                        outcome.memory().read(start + bound),
                        0xa5,
                        "write past the destination bound at ${start:04X} with {runtime:?}/{mode:?}"
                    );
                }
            }
        }
    }

    #[atari_test::case]
    fn resident_signed_formatter_keeps_its_backward_branch_target() {
        let max_steps = 10_000;
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            let outcome = run_runtime_fixture(
                "resident_stri_only.act", mode, Runtime::Standalone, true, max_steps,
            );
            assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
            assert_eq!(
                (0x0600..=0x0602).map(|address| outcome.memory().read(address)).collect::<Vec<_>>(),
                b"\x0242", "standalone StrI with {mode:?}"
            );
        }
    }

    #[atari_test::case]
    fn integer_card_output_matches_rom_at_decimal_boundaries() {
        let values = [
            0u16, 1, 9, 10, 11, 99, 100, 101, 255, 256, 999, 1000, 1001, 9999, 10000, 10001, 10010,
            32767, 32768, 60000, 65535,
        ];
        let mut expected = Vec::new();
        for (index, value) in values.into_iter().enumerate() {
            expected.extend(value.to_string().bytes());
            expected.push(if index % 2 == 0 { b'|' } else { 0x9b });
        }
        let fixture = runtime_fixture("card_output_boundaries.act");
        for runtime in atari_test::runtimes!(Runtime) {
            for integer_formatter in [false, true] {
                let image = compile_file(
                    &fixture,
                    &CompileOptions::for_mode(CompileMode::Mir6502)
                        .with_runtime(runtime)
                        .with_integer_card_output(integer_formatter),
                )
                .unwrap();
                let mut vm = load_runtime_object(image.object_bytes(), runtime, true);
                let start = vm.cpu().cycles();
                for _ in 0..150_000 {
                    if integer_formatter {
                        assert!(![0xd9aa, 0xd8e6].contains(&vm.cpu().registers().pc));
                    }
                    vm.step_cpu().unwrap();
                    if vm.bus().ram().read(0x06ff) == 1 {
                        break;
                    }
                }
                assert_eq!(
                    vm.bus().ram().read(0x06ff),
                    1,
                    "{runtime:?} {integer_formatter}"
                );
                assert_eq!(
                    vm.bus().cio_channel0_output(),
                    expected,
                    "{runtime:?} {integer_formatter}"
                );
                println!(
                    "{runtime:?} integer formatter {integer_formatter}, {} XEX bytes, {} CPU cycles",
                    image.object_bytes().len(),
                    vm.cpu().cycles() - start,
                );
            }
        }
    }

    #[atari_test::case]
    fn resident_numeric_output_matches_under_both_runtimes_and_backends() {
        let max_steps = 150_000;
        let integer_output = [
            &b"0|255\x9B"[..],
            &b"42|7\x9B"[..],
            &b"0|65535\x9B"[..],
            &b"1234|42\x9B"[..],
            &b"-1|32767\x9B"[..],
            &b"-1234|-32768\x9B"[..],
        ]
        .concat();
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture_with_setup(
                    "resident_numeric_output.act",
                    mode,
                    runtime,
                    true,
                    max_steps,
                    |vm| {
                        vm.bus_mut().add_host_output("CURRENT.TXT");
                        vm.bus_mut().add_host_output("EXPLICIT.TXT");
                    },
                );
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected VM stop for {runtime:?}/{mode:?}: {:?}",
                    outcome.report
                );
                let (real_console, real_current): (&[u8], &[u8]) = match runtime {
                    Runtime::ActionCart => (b"", b"1.25|1.25\x9B"),
                    Runtime::Standalone => (b"1.251.25\x9B", b"|"),
                };
                let bus = outcome.vm.bus();
                assert_eq!(bus.host_file_bytes("CURRENT.TXT"), Some(real_current), "{runtime:?}/{mode:?}");
                assert_eq!(bus.host_file_bytes("EXPLICIT.TXT"), Some(&b"-2.5|-2.5\x9B"[..]), "{runtime:?}/{mode:?}");
                assert_eq!(
                    bus.cio_channel0_output(),
                    [integer_output.as_slice(), real_console].concat(),
                    "numeric CIO output with {runtime:?}/{mode:?}"
                );
                let integer_lengths = [
                    1, 0, 3, 0, 2, 0, 1, 0, // BYTE digits, separators and line endings
                    1, 0, 5, 0, 4, 0, 2, 0, // CARD digits, separators and line endings
                    0, 1, 0, 5, 0, 0, 4, 0, 0, 5, 0, // INT, including separate minus signs
                ];
                let calls = outcome.vm.bus().cio_observations();
                assert!(calls.len() >= integer_lengths.len(), "missing CIO calls with {runtime:?}/{mode:?}");
                for (call, length) in calls.iter().zip(integer_lengths) {
                    assert_eq!(
                        (call.channel, call.command, call.length), (Some(0), 0x0b, length),
                        "numeric CIO dispatch with {runtime:?}/{mode:?}"
                    );
                    if length != 0 {
                        assert_eq!(call.buffer, 0x0551);
                    }
                }
                let real_calls: Vec<_> = calls.iter().skip(integer_lengths.len())
                    .filter(|call| matches!(call.command, 0x09 | 0x0b))
                    .map(|call| (call.channel.unwrap(), call.command, call.length))
                    .collect();
                let mut expected_real = match runtime {
                    // The host file handler completes PUT RECORD with its own EOL.
                    Runtime::ActionCart => vec![(2, 0x0b, 4), (2, 0x0b, 0), (2, 0x09, 4)],
                    Runtime::Standalone => vec![(0, 0x0b, 4), (2, 0x0b, 0), (0, 0x0b, 4), (0, 0x0b, 0)],
                };
                expected_real.extend([(3, 0x0b, 4), (3, 0x0b, 0), (3, 0x0b, 4), (3, 0x0b, 0)]);
                assert_eq!(real_calls, expected_real, "{runtime:?}/{mode:?}");
            }
        }
    }

    #[atari_test::case]
    fn resident_console_input_matches_under_both_runtimes_and_backends() {
        let max_steps = 200_000;
        let input = b"42\x9B255\x9B1234\x9B65535\x9B-1234\x9B-32768\x9B1.25\x9B-2.5\x9BZABC\x9BDEFG\x9BWXYZ\x9BLAST\x9B";
        let expected: &[(u16, &[u8])] = &[
            (0x0600, &[42, 255, b'Z']),
            (0x0610, &[0xD2, 0x04, 0xFF, 0xFF]),
            (0x0620, &[0x2E, 0xFB, 0x00, 0x80]),
            (0x0640, b"\x03ABC"),
            (0x0650, b"\x04DEFG"),
            (0x0660, b"\x04WXYZ"),
            (0x0670, b"\x04LAST"),
            (0x0680, &[0x40, 0x01, 0x25, 0, 0, 0]),
            (0x0686, &[0xC0, 0x02, 0x50, 0, 0, 0]),
            (0x0690, &[0, 0xa5]),
        ];
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture_with_setup(
                    "resident_console_input.act",
                    mode,
                    runtime,
                    true,
                    max_steps,
                    |vm| vm.bus_mut().queue_scripted_cio_input_bytes(input),
                );
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected VM stop for {runtime:?}/{mode:?}: {:?}",
                    outcome.report
                );
                for &(start, bytes) in expected {
                    assert_eq!(
                        (0..bytes.len())
                            .map(|offset| outcome.memory().read(start + offset as u16))
                            .collect::<Vec<_>>(),
                        bytes,
                        "input result at ${start:04X} with {runtime:?}/{mode:?}"
                    );
                }
                assert_eq!(outcome.vm.bus().cio_summary().opens, 1);
                assert_eq!(outcome.vm.bus().cio_summary().closes, 1);
                assert_eq!(outcome.vm.bus().cio_summary().reads, 13);
                let numeric_reads = outcome.vm.bus().cio_observations().iter()
                    .filter(|call| call.command == 5 && call.buffer == 0x0551)
                    .map(|call| (call.channel, call.length))
                    .collect::<Vec<_>>();
                assert_eq!(numeric_reads, [(Some(0), 19); 6], "{runtime:?}/{mode:?}");
                let record_reads = outcome.vm.bus().cio_observations().iter()
                    .filter(|call| call.command == 5 && (0x0641..=0x0691).contains(&call.buffer))
                    .map(|call| (call.channel, call.buffer, call.length, call.bytes_read))
                    .collect::<Vec<_>>();
                assert_eq!(record_reads, [
                    (Some(0), 0x0641, 255, Some(4)),
                    (Some(0), 0x0651, 255, Some(5)),
                    (Some(0), 0x0661, 5, Some(5)),
                    (Some(0), 0x0671, 7, Some(5)),
                ], "{runtime:?}/{mode:?}");
                assert_eq!(
                    outcome.vm.bus().cio_summary().bytes_read,
                    input.len() as u64
                );
            }
        }
    }

    #[atari_test::case]
    fn resident_cio_character_and_string_output_matches_both_runtimes_and_backends() {
        let max_steps = 100_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture_with_setup(
                    "resident_cio_contracts.act", mode, runtime, true, max_steps, |vm| {
                        vm.bus_mut().add_host_file("INPUT.TXT", b"ABC".to_vec());
                        vm.bus_mut().add_host_output("OUTPUT.TXT");
                    },
                );
                assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
                assert_eq!(outcome.memory().read(0x0600), b'A', "{runtime:?}/{mode:?}");
                assert_eq!(
                    outcome.vm.bus().host_file_bytes("OUTPUT.TXT"),
                    Some(&b"QR\x9BCD\x9B\x9BEF\x9B\x9B\x9B"[..]),
                    "{runtime:?}/{mode:?}",
                );
                let calls = outcome.vm.bus().cio_observations();
                assert!(calls.iter().any(|call| call.channel == Some(1)
                    && call.command == 0x07 && call.length == 0 && call.handled),
                    "{runtime:?}/{mode:?} {calls:?}");
                let writes = calls.iter().filter(|call| matches!(call.command, 0x09 | 0x0b))
                    .map(|call| (call.channel, call.command, call.length, call.handled))
                    .collect::<Vec<_>>();
                assert_eq!(writes, [
                    (Some(2), 0x0b, 0, true), (Some(2), 0x0b, 0, true), (Some(2), 0x0b, 0, true),
                    (Some(2), 0x0b, 1, true), (Some(2), 0x09, 1, true), (Some(2), 0x0b, 0, true),
                    (Some(2), 0x0b, 1, true), (Some(2), 0x09, 1, true), (Some(2), 0x0b, 0, true),
                    (Some(2), 0x0b, 0, true),
                ], "{runtime:?}/{mode:?}");
                let opens = calls.iter().filter(|call| call.command == 3).collect::<Vec<_>>();
                assert_eq!(opens.iter().map(|call| (call.channel, call.aux1, call.aux2)).collect::<Vec<_>>(),
                    [(Some(1), 4, 0), (Some(2), 8, 0)]);
                let filename_buffer = match runtime {
                    Runtime::ActionCart => outcome.vm.bus().ram().read_word(0x009b).wrapping_add(1),
                    Runtime::Standalone => 0x0501,
                };
                assert!(opens.iter().all(|call| call.buffer == filename_buffer), "{runtime:?}/{mode:?}");
                assert!(calls.iter().any(|call| call.command == 13 && call.channel == Some(1) && call.handled));
                assert!(calls.iter().all(|call| call.command != 0x7e), "{runtime:?}/{mode:?}");
            }
        }
    }

    #[atari_test::case]
    fn resident_device_io_matches_under_both_runtimes_and_backends() {
        let max_steps = 150_000;
        let expected: &[(u16, &[u8])] = &[
            (0x0600, b"\x05FIRST"),
            (0x0610, b"\x06SECOND"),
            (0x0620, b"\x06SECOND"),
            (0x0630, &[0x00, 0x00, 0x06]),
            (0x0634, &[0xa5, 0x23, 0x01, 0x56, 0x5a]),
        ];
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture_with_setup(
                    "resident_device_io.act",
                    mode,
                    runtime,
                    true,
                    max_steps,
                    |vm| {
                        let mut input = b"FIRST\nSECOND\n".to_vec();
                        input.resize(0x12356, 0);
                        vm.bus_mut().add_host_file("INPUT.TXT", input);
                        vm.bus_mut().add_host_output("OUTPUT.TXT");
                    },
                );
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected VM stop for {runtime:?}/{mode:?}: {:?}",
                    outcome.report
                );
                for &(start, bytes) in expected {
                    assert_eq!(
                        (0..bytes.len())
                            .map(|offset| outcome.memory().read(start + offset as u16))
                            .collect::<Vec<_>>(),
                        bytes,
                        "device-I/O result at ${start:04X} with {runtime:?}/{mode:?}"
                    );
                }
                assert_eq!(
                    outcome.vm.bus().host_file_bytes("OUTPUT.TXT"),
                    Some(&b"OUT\x9B"[..]),
                    "host output with {runtime:?}/{mode:?}"
                );
                let summary = outcome.vm.bus().cio_summary();
                assert_eq!(summary.opens, 2);
                assert_eq!(summary.closes, 2);
                assert_eq!(summary.statuses, 1);
                assert_eq!(summary.reads, 3);
                assert_eq!(summary.writes, 2);
                assert_eq!(summary.bytes_read, 20);
                assert_eq!(summary.bytes_written, 4);
                let seeks = outcome.vm.bus().cio_observations().iter()
                    .filter(|call| matches!(call.command, 0x25 | 0x26))
                    .map(|call| (call.channel, call.command, call.handled))
                    .collect::<Vec<_>>();
                assert_eq!(seeks, [(Some(1), 0x26, true), (Some(1), 0x25, true),
                    (Some(1), 0x25, true), (Some(1), 0x26, true)], "{runtime:?}/{mode:?}");
            }
        }
    }

    #[atari_test::case]
    fn resident_graphics_io_matches_under_both_runtimes_and_backends() {
        let max_steps = 100_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome =
                    run_runtime_fixture("resident_graphics_io.act", mode, runtime, true, max_steps);
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected VM stop for {runtime:?}/{mode:?}: {:?}",
                    outcome.report
                );
                assert_eq!(
                    (0..5)
                        .map(|offset| outcome.memory().read(0x0600 + offset))
                        .collect::<Vec<_>>(),
                    [3, 5, 7, 0xA6, 5],
                    "graphics results with {runtime:?}/{mode:?}"
                );
                assert_eq!(outcome.vm.bus().graphics_mode(), Some(0x1C));
                assert_eq!(outcome.vm.bus().graphics_pixel(10, 20), 5);
                assert_eq!(outcome.vm.bus().graphics_pixel(11, 21), 5);
                assert_eq!(outcome.vm.bus().graphics_pixel(12, 22), 7);
                assert_eq!(outcome.vm.bus().graphics_pixel(13, 23), 7);
                assert_eq!(outcome.vm.bus().graphics_pixel(14, 24), 7);
                let summary = outcome.vm.bus().cio_summary();
                assert_eq!(summary.opens, 2);
                assert_eq!(summary.closes, 2);
                assert_eq!(summary.reads, 4);
                assert_eq!(summary.writes, 1);
                for command in [0x11, 0x12] {
                    assert!(
                        outcome
                            .vm
                            .bus()
                            .cio_observations()
                            .iter()
                            .any(|observation| {
                                observation.command == command
                                    && observation.channel == Some(6)
                                    && observation.aux1 == 0x1c
                                    && observation.aux2 == 8
                                    && observation.handled
                            }),
                        "graphics command ${command:02X} must be handled for {runtime:?}/{mode:?}"
                    );
                }
            }
        }
    }

    enum FailedCioRequest {
        Command(u8),
        Break(u8),
        CharacterWrite(u8),
        PartialRead {
            expected_buffer: Option<u16>,
            capacity: u16,
            bytes: &'static [u8],
        },
        BufferedWrite {
            command: u8,
            bytes: &'static [u8],
        },
    }

    impl FailedCioRequest {
        fn command(&self) -> u8 {
            match self {
                Self::Command(command) | Self::Break(command) | Self::BufferedWrite { command, .. } => *command,
                Self::PartialRead { .. } => actionc_vm::CIO_COMMAND_GETREC,
                Self::CharacterWrite(_) => actionc_vm::CIO_COMMAND_PUTCHR,
            }
        }
    }

    struct FailedCio {
        channel: u8,
        request: FailedCioRequest,
        injected: bool,
        error_codes: Vec<u8>,
    }

    impl actionc_vm::VmRunHooks for FailedCio {
        type Error = std::convert::Infallible;

        fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), Self::Error> {
            let registers = vm.cpu().registers();
            if registers.pc == 0x0770 {
                self.error_codes.push(registers.a);
            }
            let iocb = u16::from(registers.x);
            if !self.injected
                && registers.pc == actionc_vm::CIOV
                && registers.x == self.channel << 4
                && vm.bus().ram().read(actionc_vm::IOCB_COMMAND_BASE + iocb)
                    == self.request.command()
            {
                let ram = vm.bus_mut().ram_mut();
                let buffer = ram.read_word(actionc_vm::IOCB_BUFFER_BASE + iocb);
                let length = actionc_vm::IOCB_LENGTH_BASE + iocb;
                match &self.request {
                    FailedCioRequest::Command(_) | FailedCioRequest::Break(_) => {}
                    FailedCioRequest::CharacterWrite(byte) => {
                        assert_eq!(ram.read_word(length), 0, "single-character CIO write");
                        assert_eq!(registers.a, *byte, "character rejected by CIO");
                    }
                    FailedCioRequest::PartialRead {
                        expected_buffer,
                        capacity,
                        bytes,
                    } => {
                        if let Some(expected) = expected_buffer {
                            assert_eq!(buffer, *expected);
                        }
                        assert_eq!(ram.read_word(length), *capacity);
                        assert!(bytes.len() <= usize::from(*capacity));
                        ram.map(buffer, bytes).unwrap();
                        ram.write_word(length, bytes.len() as u16);
                    }
                    FailedCioRequest::BufferedWrite { bytes: expected, .. } => {
                        let count = ram.read_word(length);
                        assert_eq!(usize::from(count), expected.len());
                        let bytes: Vec<_> = (0..count).map(|i| ram.read(buffer + i)).collect();
                        assert_eq!(bytes, *expected, "payload of failed formatted write");
                        ram.write_word(length, 0); // The device accepted no bytes.
                    }
                }
                vm.set_pc(0x0760);
                self.injected = true;
            }
            Ok(())
        }
    }

    #[atari_test::case]
    fn resident_graphics_locate_can_reach_a_returning_error_handler() {
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let vm = load_runtime_fixture("resident_graphics_io.act", mode, runtime, true);
                let outcome = run_failed_cio(vm, mode, runtime, 6, FailedCioRequest::Command(7), CLOBBER_ZP, &[0x82]);
                assert_eq!(outcome.memory().read(0x0601), 5, "{runtime:?}/{mode:?}");
            }
        }
    }

    #[atari_test::case]
    fn resident_numeric_input_parses_a_partial_record_after_a_returning_cio_error() {
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let vm = load_runtime_fixture("resident_numeric_input_error.act", mode, runtime, true);
                let record = FailedCioRequest::PartialRead { expected_buffer: Some(0x0551), capacity: 19, bytes: b"-7\x9b" };
                let outcome = run_failed_cio(vm, mode, runtime, 1, record, CLOBBER_ZP, &[0x82]);
                let number = u16::from_le_bytes([outcome.memory().read(0x0600), outcome.memory().read(0x0601)]);
                assert_eq!(number as i16, -7, "{runtime:?}/{mode:?}");
            }
        }
    }

    #[atari_test::case]
    fn resident_graphics_modes_use_the_reviewed_open_close_sequence() {
        let max_steps = 100_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let fixture = "resident_graphics_modes.act";
                let outcome = run_runtime_fixture(fixture, mode, runtime, true, max_steps);
                assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
                let calls = outcome.vm.bus().cio_observations().iter()
                    .map(|observation| (observation.channel, observation.command))
                    .collect::<Vec<_>>();
                assert_eq!(calls, [(Some(0), 12), (Some(0), 3), (Some(6), 12), (Some(6), 3)].repeat(3),
                    "{runtime:?}/{mode:?}");
                let editor_open = outcome.vm.bus().cio_observations().iter()
                    .find(|observation| observation.channel == Some(0) && observation.command == 3).unwrap();
                assert_eq!(editor_open.aux2, 0x53, "{runtime:?}/{mode:?}");
                let screen_opens = outcome.vm.bus().cio_observations().iter()
                    .filter(|observation| observation.channel == Some(6) && observation.command == 3)
                    .map(|observation| (observation.aux1, observation.aux2))
                    .collect::<Vec<_>>();
                assert_eq!(screen_opens, [(0x1c, 0), (0x0c, 0x18), (0x0c, 17)], "{runtime:?}/{mode:?}");

                let vm = load_runtime_fixture(fixture, mode, runtime, true);
                let failure = run_failed_cio(vm, mode, runtime, 6, FailedCioRequest::Command(3), CLOBBER_ZP, &[0x82]);
                assert_eq!(failure.vm.bus().graphics_mode(), Some(0x0c), "{runtime:?}/{mode:?}");
                for result in [&outcome, &failure] {
                    let ram = result.memory();
                    assert_eq!([ram.read(0x0602), ram.read(0x0603)], [0x35, 0x12], "{runtime:?}/{mode:?}");
                    assert_eq!([ram.read(0x0604), ram.read(0x0605)], [0x37, 0x12], "{runtime:?}/{mode:?}");
                }
            }
        }
    }

    const CLOBBER_ZP: &[u8] = &[0xe6, 0xec, 0x60]; // INC $EC / RTS

    #[atari_test::case]
    fn cio_break_dispatches_once_and_resumes_through_a_returning_handler() {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            for runtime in atari_test::runtimes!(Runtime) {
                let mut vm = load_runtime_fixture("resident_close_homes.act", mode, runtime, true);
                vm.bus_mut().add_host_output("OUTPUT.TXT");
                vm.bus_mut().ram_mut().write(0x11, 0x7e);
                let outcome = run_failed_cio(vm, mode, runtime, 7, FailedCioRequest::Break(0x0c),
                    CLOBBER_ZP, &[0x80]);
                assert_eq!(outcome.memory().read(0x11), 1, "{mode:?}/{runtime:?}");
                assert_eq!(outcome.memory().read(0xec), 0x3a, "{mode:?}/{runtime:?}");
                assert_eq!(outcome.memory().read_word(0x0604), 0x1235);
            }
        }
    }

    #[atari_test::case]
    fn cio_homes_survive_success_and_a_returning_error_handler() {
        let mode = CompileMode::Mir6502;
        for (fixture, command) in [("resident_close_homes.act", 0x0c), ("resident_cio_homes.act", 0x03)] {
            for runtime in atari_test::runtimes!(Runtime) {
                let open_file = |vm: &mut CompilerVm| { vm.bus_mut().add_host_output("OUTPUT.TXT"); };
                let success = run_runtime_fixture_with_setup(fixture, mode, runtime, true, 100_000, open_file);
                assert!(success.vm.bus().cio_observations().iter().any(|c|
                    c.channel == Some(7) && c.command == command && c.result_y == Some(1)), "{runtime:?}");
                let mut vm = load_runtime_fixture(fixture, mode, runtime, true);
                open_file(&mut vm);
                let failure = run_failed_cio(vm, mode, runtime, 7, FailedCioRequest::Command(command), CLOBBER_ZP, &[0x82]);
                for outcome in [&success, &failure] {
                    assert_eq!(outcome.memory().read_word(0x0604), 0x1235, "{runtime:?}");
                    assert_eq!(outcome.memory().read_word(0x0606), 0x1237, "{runtime:?}");
                }
            }
        }
    }

    fn run_failed_cio(
        mut vm: CompilerVm,
        mode: CompileMode,
        runtime: Runtime,
        channel: u8,
        request: FailedCioRequest,
        handler: &[u8],
        expected_errors: &[u8],
    ) -> RunOutcome {
        let max_steps = 100_000;
        let ram = vm.bus_mut().ram_mut();
        // Return the injected CIO failure in A and Y.
        let status = if matches!(request, FailedCioRequest::Break(_)) { 0x80 } else { 0x82 };
        ram.map(0x0760, &[0xa9, 0x31, 0xa0, status, 0x60]).unwrap();
        if runtime == Runtime::ActionCart {
            ram.map(0x04cb, &[0x4c, 0x70, 0x07]).unwrap(); // JMP $0770
        } else {
            ram.write_word(0x000a, 0x0770);
        }
        ram.map(0x0770, handler).unwrap();
        ram.write(0x00ec, 0x39);
        let command = request.command();
        let mut hook = FailedCio {
            channel,
            request,
            injected: false,
            error_codes: Vec::new(),
        };
        let outcome = VmRunner::new(vm)
            .run_with_hooks(
                RunRequest {
                    max_steps,
                    history_len: 8,
                    ..RunRequest::default()
                },
                &mut hook,
            )
            .unwrap();
        assert!(
            hook.injected,
            "{runtime:?}/{mode:?}: expected CIO command {command} on channel {channel}"
        );
        assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
        assert_eq!(
            hook.error_codes, expected_errors,
            "{runtime:?}/{mode:?}: error codes at handler entry"
        );
        outcome
    }

    #[atari_test::case]
    fn resident_formatted_output_matches_under_both_runtimes_and_backends() {
        let max_steps = 100_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture(
                    "resident_formatted_output.act",
                    mode,
                    runtime,
                    true,
                    max_steps,
                );
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected VM stop for {runtime:?}/{mode:?}: {:?}",
                    outcome.report
                );
                assert_eq!(
                    outcome.vm.bus().cio_channel0_output(),
                    b"ABC\x9BD\x9B%|TXT|1234|-1|$BEEF\x9B",
                    "formatted output with {runtime:?}/{mode:?}"
                );
            }
        }
    }

    #[atari_test::case]
    fn resident_memory_and_string_helpers_match_under_both_runtimes_and_backends() {
        let max_steps = 50_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture_with_setup(
                    "resident_memory_strings.act",
                    mode,
                    runtime,
                    false,
                    max_steps,
                    |vm| {
                        vm.bus_mut().write(0xd202, 0xaa);
                        vm.bus_mut().write(0xd203, 0xbb);
                        vm.bus_mut().add_watchpoint(0xd202);
                        vm.bus_mut().add_watchpoint(0xd203);
                    },
                );
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected VM stop for {runtime:?}/{mode:?}: {:?}",
                    outcome.report
                );
                assert_eq!(
                    (0..6)
                        .map(|offset| outcome.memory().read(0x0600 + offset))
                        .collect::<Vec<_>>(),
                    b"\x05AxyDE",
                    "SAssign result with {runtime:?}/{mode:?}"
                );
                for (address, expected) in [
                    (0x0640, b"\x03DDDDE".as_slice()),
                    (0x0650, b"\x05AABCE".as_slice()),
                    (0x0660, b"\x02xy\x03Axy".as_slice()),
                    (0x0668, b"\x0E\0".as_slice()),
                ] {
                    let data = (0..expected.len() as u16)
                        .map(|offset| outcome.memory().read(address + offset))
                        .collect::<Vec<_>>();
                    assert_eq!(data, expected, "string bytes at ${address:04X} with {runtime:?}/{mode:?}");
                }
                assert_eq!(
                    (0..6)
                        .map(|offset| outcome.memory().read(0x0620 + offset))
                        .collect::<Vec<_>>(),
                    [0x34, 0xEF, 0xBE, 0xAA, 0x6F, 0x73],
                    "Peek/Poke result with {runtime:?}/{mode:?}"
                );
                let hardware_reads = outcome.vm.bus().events().iter().filter_map(|event|
                    (event.access == actionc_vm::BusAccess::Read).then_some(event.address)
                ).collect::<Vec<_>>();
                assert_eq!(hardware_reads, [0xd202, 0xd203], "{runtime:?}/{mode:?}");
            }
        }
    }

    #[atari_test::case]
    fn resident_hardware_helpers_match_under_both_runtimes_and_backends() {
        let max_steps = 50_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let outcome = run_runtime_fixture_with_setup(
                    "resident_hardware_helpers.act",
                    mode,
                    runtime,
                    false,
                    max_steps,
                    |vm| {
                        vm.bus_mut().write(0xD20A, 0x80);
                        vm.bus_mut().ram_mut().write(0x0272, 0x66);
                        vm.bus_mut().write(0xD300, 0xA5);
                        vm.bus_mut().write(0xD012, 0x7F);
                        vm.bus_mut().add_watchpoint(0xD20A);
                        vm.bus_mut().add_watchpoint(0x0272);
                    },
                );
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected VM stop for {runtime:?}/{mode:?}: {:?}",
                    outcome.report
                );
                assert_eq!(
                    (0..12)
                        .map(|offset| outcome.memory().read(0x0600 + offset))
                        .collect::<Vec<_>>(),
                    [5, 0x66, 4, 0, 5, 10, 0x7F, 0x34, 0xA7, 0, 0, 0x80],
                    "hardware helper results with {runtime:?}/{mode:?}"
                );
                for (address, count) in [(0xd20a, 2), (0x0272, 1)] {
                    assert_eq!(outcome.vm.bus().events().iter().filter(|event|
                        event.address == address && event.access == actionc_vm::BusAccess::Read
                    ).count(), count, "{runtime:?}/{mode:?} ${address:04X}");
                }
            }
        }
    }

    fn run_exception_fixture(
        fixture: &str,
        mode: CompileMode,
        runtime: Runtime,
        max_steps: u64,
    ) -> RunOutcome {
        run_runtime_fixture_with_setup(fixture, mode, runtime, false, max_steps, |vm| {
            vm.bus_mut().ram_mut().write(0x0604, 107);
            let spin = ERROR_TRAP + 14;
            let [spin_low, spin_high] = spin.to_le_bytes();
            vm.bus_mut()
                .ram_mut()
                .map(
                    ERROR_TRAP,
                    &[
                        0x8D, 0x00, 0x06, // STA $0600
                        0x8E, 0x01, 0x06, // STX $0601
                        0x8C, 0x02, 0x06, // STY $0602
                        0xA9, 0xA5, // LDA #$A5
                        0x8D, 0x03, 0x06, // STA $0603
                        0x4C, spin_low, spin_high, // JMP spin
                    ],
                )
                .expect("install error-vector trap");
            match runtime {
                Runtime::ActionCart => vm
                    .bus_mut()
                    .ram_mut()
                    .map(0x04CB, &[0x4C, 0x00, 0x07])
                    .expect("redirect cartridge Error entry"),
                Runtime::Standalone => vm.bus_mut().ram_mut().write_word(0x000A, ERROR_TRAP),
            }
        })
    }

    #[atari_test::case]
    fn resident_exception_entries_match_under_both_runtimes_and_backends() {
        let max_steps = 2_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let error = run_exception_fixture("resident_error.act", mode, runtime, max_steps);
                assert_eq!(
                    error.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected Error stop for {runtime:?}/{mode:?}: {:?}",
                    error.report
                );
                assert_eq!(
                    (0..4)
                        .map(|offset| error.memory().read(0x0600 + offset))
                        .collect::<Vec<_>>(),
                    [0x11, 0x22, 0x33, 0xA5],
                    "Error context with {runtime:?}/{mode:?}"
                );

                let break_call =
                    run_exception_fixture("resident_break.act", mode, runtime, max_steps);
                assert_eq!(
                    break_call.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected Break stop for {runtime:?}/{mode:?}: {:?}",
                    break_call.report
                );
                assert_eq!(
                    break_call.memory().read(0x0600),
                    0x80,
                    "Break error code with {runtime:?}/{mode:?}"
                );
                assert_eq!(
                    break_call.memory().read(0x0602),
                    0x80,
                    "Break Y context with {runtime:?}/{mode:?}"
                );
                assert_eq!(
                    break_call.memory().read(0x0603),
                    0xA5,
                    "Break trap marker with {runtime:?}/{mode:?}"
                );

                let check =
                    run_exception_fixture("resident_check_break.act", mode, runtime, max_steps);
                assert_eq!(check.stop_reason(), StopReason::StepLimit { max_steps });
                assert_eq!(check.memory().read(0x11), 1);
                assert_eq!(check.memory().read(0x0600), 0x80);
                assert_eq!(check.memory().read(0x0602), 0x80);
                assert_eq!(check.memory().read(0x0603), 0xA5);
                assert_eq!(check.memory().read(0x0604), 0x42);

                let panic = run_exception_fixture("panic.act", mode, runtime, max_steps);
                assert_eq!(panic.stop_reason(), StopReason::StepLimit { max_steps });
                assert_eq!(
                    (0..4)
                        .map(|offset| panic.memory().read(0x0600 + offset))
                        .collect::<Vec<_>>(),
                    [107, 0, 107, 0xA5],
                    "Panic context with {runtime:?}/{mode:?}"
                );
                assert_eq!(panic.memory().read(0x0605), 41);
            }
        }
    }

    #[test]
    fn kalscope_backend_contracts_execute_through_the_vm_library() {
        assert_both_backends(
            "KALSCOPE backend contracts",
            "kalscope_backend_contracts.act",
            120,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &[0x12, 0x34, 0x82, 0x84],
            }],
        );
    }

    #[test]
    fn direct_word_compares_execute_through_the_vm_library() {
        assert_both_backends(
            "direct word compares",
            "direct_word_compare_runtime.act",
            2_000,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &[
                    0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x01, 0x01, 0x01, 0x00, 0x01, 0x00,
                ],
            }],
        );
    }

    #[test]
    fn direct_byte_array_indexes_execute_through_the_vm_library() {
        let expected = hex_bytes("a5 a4 da 25 5a d1 d2 e1 e2 a5 00 00 01 00 ff ff 00 00");
        assert_both_backends(
            "direct BYTE array indexes",
            "direct_byte_array_indexes.act",
            800_000,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }

    #[test]
    fn nested_indexed_lookup_assignments_preserve_the_destination_address() {
        let expected = hex_bytes("0a 14 1e 28 a5");
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Mir6502,
            CompileMode::Optimized,
        ] {
            assert_runtime_case(
                "nested indexed lookup assignment",
                "nested_indexed_lookup_assignment.act",
                mode,
                10_000,
                &[MemoryExpectation {
                    start: RESULT_START,
                    bytes: &expected,
                }],
            );
        }
    }

    #[test]
    fn multi_indexed_xor_expressions_keep_all_operands_live() {
        let expected = hex_bytes("0f f0 a5");
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ] {
            assert_runtime_case(
                "multi-indexed XOR expression",
                "multi_indexed_xor_expression.act",
                mode,
                10_000,
                &[MemoryExpectation {
                    start: RESULT_START,
                    bytes: &expected,
                }],
            );
        }
    }

    #[test]
    fn parameter_pointers_copy_to_locals_after_all_parameters_are_captured() {
        let expected = hex_bytes("11 22 44 55 a5");
        for mode in [CompileMode::Mir6502, CompileMode::Optimized] {
            assert_runtime_case(
                "parameter pointer to local copy",
                "parameter_pointer_local_copy.act",
                mode,
                10_000,
                &[MemoryExpectation {
                    start: RESULT_START,
                    bytes: &expected,
                }],
            );
        }
    }

    #[test]
    fn call_clobbered_arguments_are_reloaded_for_the_following_call() {
        let expected = hex_bytes("29 11 a5");
        for mode in [CompileMode::Mir6502, CompileMode::Optimized] {
            assert_runtime_case(
                "call-clobbered following argument",
                "call_clobbered_following_argument.act",
                mode,
                10_000,
                &[MemoryExpectation {
                    start: RESULT_START,
                    bytes: &expected,
                }],
            );
        }
    }

    #[test]
    fn scaled_card_indexes_execute_through_the_vm_library() {
        let expected = hex_bytes(
            "00 11 01 22 7f 33 80 44 ff 55 80 44 7f 33 ff 55 7f a1 80 66 ff 77 7f 88 \
             80 99 80 aa 01 6a 7f ff ef be",
        );
        assert_runtime_case(
            "scaled CARD indexes",
            "scaled_card_indexes.act",
            CompileMode::Optimized,
            1_600,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }

    #[test]
    fn ordered_absolute_sub_executes_through_the_vm_library() {
        let expected = hex_bytes("a9 4e 0f");
        assert_runtime_case(
            "ordered absolute subtraction",
            "ordered_absolute_sub_runtime.act",
            CompileMode::Mir6502,
            1_000,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }

    #[test]
    fn paired_word_arithmetic_compare_executes_through_the_vm_library() {
        let expected = hex_bytes("01 01 00 00 00 01 01 00 01 00 a5");
        assert_both_backends(
            "paired word arithmetic compare",
            "paired_word_arithmetic_compare.act",
            5_000,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }

    #[test]
    fn direct_action_word_arithmetic_args_execute_through_the_vm_library() {
        let expected = hex_bytes(
            "34 12 00 01 45 23 ff 00 56 34 00 00 00 01 67 45 ff 00 78 56 00 01 89 67 \
             9a 78 00 01 a5",
        );
        assert_both_cartridge_backends(
            "direct Action word arithmetic arguments",
            "direct_action_word_arithmetic_args.act",
            5_000,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }

    #[test]
    fn indexed_byte_fixed_action_args_execute_through_the_vm_library() {
        let expected = hex_bytes("34 12 55 00 cd ab 11 00 22 00 33 00 44 00 55 00 a5");
        assert_both_cartridge_backends(
            "indexed BYTE fixed Action arguments",
            "indexed_byte_fixed_action_args.act",
            12_000,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }

    #[test]
    fn dual_indexed_word_compares_execute_through_the_vm_library() {
        let expected = hex_bytes("01 01 01 01 00 00 00 00 01 a5");
        assert_both_cartridge_backends(
            "dual indexed word compares",
            "dual_indexed_word_compares.act",
            2_500,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }

    #[test]
    fn indirect_call_fields_execute_through_the_vm_library() {
        let expected = hex_bytes("c8 02 11 11 fe 70 34 12 cd ab 22 22 a3 00 78 56 bc 9a");
        assert_cartridge_runtime_case(
            "indirect call fields",
            "indirect_call_fields.act",
            CompileMode::Mir6502,
            3_000,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }

    #[test]
    fn dual_pointer_word_transfers_execute_through_the_vm_library() {
        let shared =
            hex_bytes("34 12 78 56 ef be fe ca 57 13 68 24 00 01 68 24 03 05 03 05 00 80 00 00");
        assert_cartridge_runtime_case(
            "dual-pointer word transfers",
            "dual_pointer_word_transfers.act",
            CompileMode::Optimized,
            2_200,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &shared,
            }],
        );

        let mir6502 = hex_bytes(
            "34 12 78 56 ef be fe ca 57 13 68 24 00 01 68 24 03 05 03 05 00 80 00 00 \
             34 12 01 02 01 02",
        );
        assert_cartridge_runtime_case(
            "dual-pointer word transfers",
            "dual_pointer_word_transfers.act",
            CompileMode::Mir6502,
            2_200,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &mir6502,
            }],
        );
    }

    #[atari_test::case]
    fn kalscope_codegen_patterns_execute_through_the_vm_library() {
        let results = hex_bytes("11 22 33 44 af 45 af 45 82 84 1f 44 5f");
        if !atari_test::standalone_only!() {
            assert_both_cartridge_backends(
                "KALSCOPE codegen patterns",
                "kalscope_codegen_patterns.act",
                40_000,
                &[
                    MemoryExpectation {
                        start: RESULT_START,
                        bytes: &results,
                    },
                    MemoryExpectation {
                        start: 0x0610,
                        bytes: &[0xA5],
                    },
                ],
            );
        }
        let max_steps = 40_000;
        let standalone = run_standalone_fixture(
            "kalscope_codegen_patterns.act",
            CompileMode::Mir6502,
            max_steps,
        );
        assert_eq!(standalone.stop_reason(), StopReason::StepLimit { max_steps });
        for (offset, byte) in results.into_iter().enumerate() {
            assert_eq!(standalone.memory().read(RESULT_START + offset as u16), byte);
        }
        assert_eq!(standalone.memory().read(0x0610), 0xA5);
    }

    #[test]
    fn turtle_word_placement_executes_through_the_vm_library() {
        let expected = hex_bytes("58 1b 01 00 40 1f 34 08 01 01 a5 7d 00 04");
        assert_both_cartridge_backends(
            "TURTLE word placement",
            "turtle_word_placement.act",
            10_000,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }

    #[atari_test::case]
    fn allocate_executes_through_the_vm_library() {
        let expected = hex_bytes(
            "a1 09 00 00 00 70 00 00 10 71 10 00 38 74 30 74 08 00 80 75 08 00 30 76 \
             30 00 00 00 10 78 20 00 00 00 30 79 00 79 00 00 00 7a 00 01 00 00",
        );
        let expectations = [MemoryExpectation { start: RESULT_START, bytes: &expected }];
        if !atari_test::standalone_only!() {
            assert_both_cartridge_backends("ALLOCATE", "allocate_runtime.act", 6_000, &expectations);
        }
        assert_runtime_case(
            "standalone ALLOCATE", "allocate_runtime.act", CompileMode::Mir6502, 6_000, &expectations,
        );
    }

    #[atari_test::case]
    fn allocator_init_preserves_program_end_and_zero_page_heap_layouts() {
        let max_steps = 1_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for (fixture, fixed_heap) in [
                ("allocate_init_program_end.act", None),
                ("allocate_init_zp_alias.act", Some(0x009E)),
            ] {
                let outcome = run_runtime_fixture(fixture, CompileMode::Mir6502, runtime, false, max_steps);
                assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
                let read = |address| outcome.memory().read(address);
                let word = |address| u16::from_le_bytes([read(address), read(address + 1)]);
                assert_eq!(read(0x0600), 0xA5, "{runtime:?} {fixture}");
                let heap = word(0x6002);
                assert!(heap < 0x7800, "{runtime:?} {fixture}: {heap:04X}");
                if let Some(address) = fixed_heap {
                    assert_eq!(heap, address, "{runtime:?} {fixture}");
                } else {
                    assert!(heap >= 0x3000, "{runtime:?} {fixture}: {heap:04X}");
                }
                assert_eq!(word(heap), 0x7800 - heap, "{runtime:?} {fixture}");
                assert_eq!(word(heap + 2), 0, "{runtime:?} {fixture}");
            }
        }
    }

    #[atari_test::case]
    fn compound_pointee_aliases_preserve_explicit_zero_page_addresses() {
        let max_steps = 6_000;
        for runtime in atari_test::runtimes!(Runtime) {
            for write_case in [false, true] {
                let outcome = run_runtime_fixture_with_setup(
                    "indirect_word_compound_home_alias.act", CompileMode::Mir6502, runtime, true, max_steps,
                    |vm| {
                        let ram = vm.bus_mut().ram_mut();
                        ram.write_word(0x00e6, 0x5555);
                        ram.write_word(0x7000, 7);
                        ram.write_word(0x7100, 0x0200);
                        ram.write(0x0610, u8::from(write_case));
                    },
                );
                assert_eq!(outcome.stop_reason(), StopReason::StepLimit { max_steps });
                let memory = outcome.memory();
                let word = |address| u16::from_le_bytes([memory.read(address), memory.read(address + 1)]);
                assert_eq!(word(0x0600), 0x1235, "{runtime:?}/{write_case}");
                assert_eq!(word(0x7000), if write_case { 7 } else { 0x555c }, "{runtime:?}/{write_case}");
                assert_eq!(word(0x00e6), if write_case { 0x5755 } else { 0x5555 }, "{runtime:?}/{write_case}");
            }
        }
    }

    #[test]
    fn sort_executes_through_the_vm_library() {
        let expected = hex_bytes(
            "a5 0b d1 d2 c2 c1 c4 c3 d2 d1 d4 d3 e2 e1 e4 e3 \
             80 00 ff \
             00 00 01 7f 80 80 ff \
             ff 80 80 7f 01 00 00 \
             00 00 01 7f 80 80 ff \
             00 00 ff 00 ff 00 00 01 ff 7f 00 80 ff ff \
             ff ff 00 80 ff 7f 00 01 ff 00 ff 00 00 00 \
             00 80 ff ff ff ff 00 00 01 00 ff 7f \
             ff 7f 01 00 00 00 ff ff ff ff 00 80 \
             01 41 02 41 02 41 03 41 01 42 \
             01 42 03 41 02 41 02 41 01 41",
        );
        assert_both_cartridge_backends(
            "SORT",
            "sort_runtime.act",
            200_000,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }

    #[test]
    fn signed_return_word_zero_compares_execute_through_the_vm_library() {
        let expected = hex_bytes(
            "01 01 00 00 00 00 01 01 01 01 00 00 00 00 01 01 00 01 00 01 00 01 00 01 \
             00 00 01 01 01 01 00 00 00 00 01 01 01 01 00 00 a5",
        );
        assert_cartridge_runtime_case(
            "signed return-word zero compares",
            "signed_return_word_zero_compares.act",
            CompileMode::Mir6502,
            5_000,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }

    #[test]
    fn signed_word_relation_matrix_executes_through_the_vm_library() {
        let expected = hex_bytes(
            "00 01 00 01 01 01 00 00 01 01 00 00 01 01 00 00 01 01 00 00 \
             00 00 01 01 00 01 00 01 01 01 00 00 01 01 00 00 01 01 00 00 \
             00 00 01 01 00 00 01 01 00 01 00 01 01 01 00 00 01 01 00 00 \
             00 00 01 01 00 00 01 01 00 00 01 01 00 01 00 01 01 01 00 00 \
             00 00 01 01 00 00 01 01 00 00 01 01 00 00 01 01 00 01 00 01 a5",
        );
        assert_cartridge_runtime_case(
            "signed word relation matrix",
            "signed_word_relation_matrix.act",
            CompileMode::Mir6502,
            12_000,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }

    #[test]
    fn circle_int_math_executes_through_the_vm_library() {
        // Signed order is mathematical even when subtracting the operands
        // overflows. ABS(-32768) wraps to -32768, so it remains less than 32767.
        // The previous classic-only oracle encoded the old N-without-V bug.
        let expected = hex_bytes(
            "40 9c ff 7f 00 00 80 7f 00 02 80 05 80 01 01 00 00 00 00 01 01 01 00 01 \
             00 01 00 01 00 a5",
        );
        assert_both_cartridge_backends(
            "CIRCLE INT arithmetic",
            "circle_int_math.act",
            20_000,
            &[MemoryExpectation {
                start: RESULT_START,
                bytes: &expected,
            }],
        );
    }
}
