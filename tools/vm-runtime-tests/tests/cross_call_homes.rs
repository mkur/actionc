//! Independent call-input, ordered read, scalar and repeated-invocation oracles.
use actionc::{
    compiler::Runtime,
    mir6502::{self, Mir6502Config},
};
use actionc_vm::{BusAccess, CompilerVm, VmRunHooks};
fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
#[allow(dead_code)]
#[path = "support/tn_machine.rs"]
mod machine;
#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

struct Observe {
    advance: u16,
    arguments: Vec<u16>,
}

struct PrintObserve {
    entry: u16,
    divisor: u16,
    output: Vec<u8>,
}
impl VmRunHooks for PrintObserve {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let r = vm.cpu().registers();
        if r.pc == self.entry {
            self.output.push(r.a);
            // The divisor dies at this call. Overwriting it must preserve b.
            vm.bus_mut().ram_mut().write(self.divisor, 0xee);
        }
        Ok(())
    }
}

struct NativeEntryObserve {
    entry: u16,
    arguments: Vec<(u16, u8)>,
}
impl VmRunHooks for NativeEntryObserve {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let r = vm.cpu().registers();
        if r.pc == self.entry {
            self.arguments.push((u16::from_le_bytes([r.a, r.x]), r.y));
        }
        Ok(())
    }
}

struct AcyclicObserve {
    entries: [(u16, &'static str); 3],
    arguments: Vec<(&'static str, u8)>,
}
impl VmRunHooks for AcyclicObserve {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let r = vm.cpu().registers();
        if let Some((_, name)) = self.entries.iter().find(|(entry, _)| *entry == r.pc) {
            self.arguments.push((*name, r.a));
        }
        Ok(())
    }
}

#[atari_test::case]
fn acyclic_call_homes_preserve_nested_arguments_values_and_stack() {
    let lf = include_str!("../../../fixtures/runtime/acyclic_call_homes.act").replace("\r\n", "\n");
    let optimized = |enabled| Mir6502Config { enable_small_leaf_inlining: false,
        enable_acyclic_call_homes: enabled, ..Mir6502Config::optimized() };
    for (observable, runtime, config) in [
        (false, Runtime::ActionCart, Mir6502Config::default()),
        (false, Runtime::ActionCart, optimized(false)),
        (false, Runtime::ActionCart, optimized(true)),
        (false, Runtime::Standalone, optimized(true)),
        (true, Runtime::ActionCart, optimized(true)),
    ] {
        if atari_test::standalone_only!() && runtime != Runtime::Standalone {
            continue;
        }
        let lf = if observable { lf.replace("FUNC Middle(", "FUNC Middle=*(") } else { lf.clone() };
        let mut expected_image = None;
        for source in [lf.clone(), lf.replace('\n', "\r\n")] {
            let file = support::Source::new(&source);
            let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
            let model = actionc::semantic::analyze_with_options(&loaded.program,
                actionc::semantic::SemanticOptions::modern()).unwrap();
            let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
                &actionc::semantic::ir::lower_program(&loaded.program, &model))).unwrap();
            let output = mir6502::generate_output_with_config_and_runtime(&nir, 0x3000, &config, runtime).unwrap();
            let image = actionc::codegen::format_load_file(&output);
            if let Some(previous) = &expected_image { assert_eq!(previous, &image); }
            else { expected_image = Some(image.clone()); }
            let entry = |name| output.routine_addresses.iter().find(|r| r.name == name).unwrap().address;
            for name in ["keep", "n", "work"] {
                let home = output.map.storage_symbols.iter().find(|s|
                    s.scope == actionc::codegen::CodegenSymbolScope::Routine("Hold".into()) && s.name == name).unwrap();
                assert_eq!(home.address < 256, config.enable_acyclic_call_homes, "{runtime:?} {name}");
            }
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &image).unwrap();
            if observable { assert_ne!(vm.bus().ram().read(entry("Middle")), 0x4c); }
            let mut hooks = AcyclicObserve {
                entries: [(entry("Middle"), "Middle"), (entry("Sibling"), "Sibling"), (entry("Touch"), "Touch")],
                arguments: vec![],
            };
            for (keep, n) in [(0u16, 0u8), (0xfe, 1), (0xff, 255), (0x12ff, 128),
                (0x7fff, 255), (0xffff, 255), (0, 0)] {
                hooks.arguments.clear();
                vm.bus_mut().ram_mut().write(0x67f, 0x5a);
                vm.bus_mut().ram_mut().write(0x682, 0xa5);
                vm = machine::call(vm, &mut hooks, entry("Hold"), &[keep as u8, (keep >> 8) as u8, n]);
                let seen = n.wrapping_mul(2).wrapping_add(4);
                let result = keep.wrapping_add(keep.wrapping_add(257)).wrapping_add(u16::from(seen));
                assert_eq!(machine::bytes(&vm, 0xa0, 2), result.to_le_bytes(), "{runtime:?} {observable} {keep} {n}");
                assert_eq!(hooks.arguments, [("Middle", n), ("Touch", n.wrapping_add(1)),
                    ("Sibling", n.wrapping_add(1)), ("Touch", n.wrapping_add(3))]);
                assert_eq!(machine::bytes(&vm, 0x680, 2), [n.wrapping_add(3), seen]);
                assert_eq!(machine::bytes(&vm, 0x67f, 1), [0x5a]);
                assert_eq!(machine::bytes(&vm, 0x682, 1), [0xa5]);
            }
        }
    }
}

#[atari_test::case]
fn native_current_location_callees_preserve_values_arguments_and_direct_entry() {
    let lf = include_str!("../../../fixtures/runtime/native_current_location_homes.act").replace("\r\n", "\n");
    for runtime in atari_test::runtimes!(Runtime) {
        for enabled in [false, true] {
            let mut expected_image = None;
            for source in [lf.clone(), lf.replace('\n', "\r\n")] {
                let file = support::Source::new(&source);
                let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
                let model = actionc::semantic::analyze_with_options(&loaded.program,
                    actionc::semantic::SemanticOptions::modern()).unwrap();
                let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
                    &actionc::semantic::ir::lower_program(&loaded.program, &model))).unwrap();
                let output = mir6502::generate_output_with_config_and_runtime(&nir, 0x3000,
                    &Mir6502Config { enable_small_leaf_inlining: false,
                        enable_cross_call_home_selection: enabled, ..Mir6502Config::optimized() }, runtime).unwrap();
                let image = actionc::codegen::format_load_file(&output);
                if let Some(previous) = &expected_image { assert_eq!(previous, &image); }
                else { expected_image = Some(image.clone()); }
                let entry = |name| output.routine_addresses.iter().find(|r| r.name == name).unwrap().address;
                for name in ["keep", "n", "work"] {
                    let home = output.map.storage_symbols.iter().find(|s|
                        s.scope == actionc::codegen::CodegenSymbolScope::Routine("Hold".into()) && s.name == name).unwrap();
                    assert_eq!(home.address < 256, enabled, "{runtime:?} {name}");
                }
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, &image).unwrap();
                assert_ne!(vm.bus().ram().read(entry("Touch")), 0x4c, "direct entry gained a JMP trampoline");
                let mut hooks = NativeEntryObserve { entry: entry("Touch"), arguments: vec![] };
                for (keep, n) in [(0u16, 0u8), (0xfe, 1), (0xff, 255), (0x12ff, 128),
                    (0x7fff, 255), (0xffff, 255), (0, 0)] {
                    hooks.arguments.clear();
                    vm.bus_mut().ram_mut().write(0x67f, 0x5a);
                    vm.bus_mut().ram_mut().write(0x683, 0xa5);
                    vm = machine::call(vm, &mut hooks, entry("Hold"), &[keep as u8, (keep >> 8) as u8, n]);
                    let work = keep.wrapping_add(257);
                    let result = keep.wrapping_add(work).wrapping_add(u16::from(n));
                    assert_eq!(machine::bytes(&vm, 0xa0, 2), result.to_le_bytes(), "{runtime:?} {enabled} {keep} {n}");
                    assert_eq!(hooks.arguments, [(keep, n), (work, n.wrapping_add(1))]);
                    assert_eq!(machine::bytes(&vm, 0x680, 2), work.to_le_bytes());
                    assert_eq!(machine::bytes(&vm, 0x682, 1), [n.wrapping_add(1)]);
                    assert_eq!(machine::bytes(&vm, 0x67f, 1), [0x5a]);
                    assert_eq!(machine::bytes(&vm, 0x683, 1), [0xa5]);
                }
            }
        }
    }
}

#[atari_test::case]
fn recursive_call_boundaries_require_no_surviving_resident_value() {
    let file = support::Source::new("CARD FUNC Dead(CARD x) IF x THEN x=Dead(x-1) FI RETURN(x+1) CARD FUNC Live(CARD x) IF x THEN RETURN(Live(x-1)+x+1) FI RETURN(1) PROC Main() RETURN");
    let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
    let model = actionc::semantic::analyze_with_options(&loaded.program,
        actionc::semantic::SemanticOptions::modern()).unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&loaded.program, &model))).unwrap();
    for runtime in atari_test::runtimes!(Runtime) {
        for enabled in [false, true] {
            let output = mir6502::generate_output_with_config_and_runtime(&nir, 0x3000,
                &Mir6502Config { enable_zp_home_lifetimes: enabled,
                    enable_small_leaf_inlining: false, ..Mir6502Config::optimized() }, runtime).unwrap();
            let home = |name: &str| output.map.storage_symbols.iter().find(|s|
                s.scope == actionc::codegen::CodegenSymbolScope::Routine(name.into()) && s.name == "x").unwrap().address;
            assert_eq!(home("Dead") < 256, enabled);
            assert!(home("Live") >= 256);
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
            let mut hooks = Observe { advance: 0, arguments: vec![] };
            for depth in [0u16, 1, 7, 32, 1] {
                for name in ["Dead", "Live"] {
                    let entry = output.routine_addresses.iter().find(|r| r.name == name).unwrap().address;
                    vm = machine::call(vm, &mut hooks, entry, &depth.to_le_bytes());
                    // Action locals/params have static homes. Live.x becomes
                    // zero in the deepest activation; placement cannot invent
                    // automatic preservation of the outer invocation's x.
                    assert_eq!(machine::bytes(&vm, 0xa0, 2), (depth + 1).to_le_bytes(), "{name} {enabled}");
                }
            }
        }
    }
}

#[atari_test::case]
fn tn_print_digit_preserves_result_when_dead_divisor_is_clobbered() {
    let loaded = actionc::includes::load_program_with_expanded_source(root().join("samples/tn/modern/TN.ACT")).unwrap();
    let model = actionc::semantic::analyze_with_options(&loaded.program,
        actionc::semantic::SemanticOptions::modern()).unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&loaded.program, &model))).unwrap();
    for runtime in atari_test::runtimes!(Runtime) {
        let output = mir6502::generate_output_with_config_and_runtime(&nir, 0x3000,
            &Mir6502Config::optimized(), runtime).unwrap();
        let entry = |name| output.routine_addresses.iter().find(|r| r.name == name).unwrap().address;
        let home = |name| output.map.storage_symbols.iter().find(|s|
            s.scope == actionc::codegen::CodegenSymbolScope::Routine("PrintNonzeroDigit".into()) && s.name == name).unwrap().address;
        assert!(home("b") < 256 && home("divisor") < 256);
        assert_ne!(home("b"), home("divisor"));
        for (name, width) in [("s", 2), ("i", 1)] {
            let symbol = output.map.storage_symbols.iter().find(|s|
                s.scope == actionc::codegen::CodegenSymbolScope::Routine("Print".into()) && s.name == name).unwrap();
            assert!(symbol.address + width <= 0x100, "{runtime:?} {symbol:?}");
        }
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        vm = machine::call(vm, &mut NoHooks, entry("Init"), &[]);
        vm = machine::check_print(vm, &mut NoHooks, entry("Print"));
        // Isolate the compiled digit routine from screen/hardware setup. The
        // hook observes its real output argument and clobbers the dead home.
        vm.bus_mut().ram_mut().write(entry("Putchar"), 0x60);
        let mut hooks = PrintObserve { entry: entry("Putchar"), divisor: home("divisor"), output: vec![] };
        for divisor in [10u8, 100] {
            for b in [0u8, 1, 9, 10, 99, 100, 109, 199, 200, 255] {
                hooks.output.clear();
                vm = machine::call(vm, &mut hooks, entry("PrintNonzeroDigit"), &[b, divisor]);
                assert_eq!(machine::bytes(&vm, 0xa0, 1), [b % divisor]);
                let expected = if b < divisor { vec![] } else { vec![b'0' | (b / divisor)] };
                assert_eq!(hooks.output, expected, "{runtime:?} {b}/{divisor}");
            }
        }
    }
}

#[atari_test::case]
fn live_call_homes_preserve_values_between_alternating_subtrees_standalone() {
    check_live_call_homes_preserve_values_between_alternating_subtrees(&[Runtime::Standalone]);
}

#[test]
fn live_call_homes_preserve_values_between_alternating_subtrees_cartridge() {
    check_live_call_homes_preserve_values_between_alternating_subtrees(&[Runtime::ActionCart]);
}

fn check_live_call_homes_preserve_values_between_alternating_subtrees(runtimes: &[Runtime]) {
    let lf = include_str!("../../../fixtures/runtime/live_call_homes.act").replace("\r\n", "\n");
    for &runtime in runtimes {
        for enabled in [false, true] {
            let mut expected_image = None;
            for source in [lf.clone(), lf.replace('\n', "\r\n")] {
                let file = support::Source::new(&source);
                let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
                let model = actionc::semantic::analyze_with_options(&loaded.program,
                    actionc::semantic::SemanticOptions::modern()).unwrap();
                let nir = actionc::nir::lower_program(&actionc::semantic::ir::lower_program(&loaded.program, &model));
                let output = mir6502::generate_output_with_config_and_runtime(&nir, 0x3000,
                    &Mir6502Config { enable_small_leaf_inlining: false,
                        enable_zp_home_lifetimes: enabled, ..Mir6502Config::optimized() }, runtime).unwrap();
                let image = actionc::codegen::format_load_file(&output);
                if let Some(previous) = &expected_image { assert_eq!(previous, &image); } else { expected_image = Some(image.clone()); }
                let entry = |name| output.routine_addresses.iter().find(|r| r.name == name).unwrap().address;
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, &image).unwrap();
                let mut hooks = Observe { advance: entry("First"), arguments: vec![] };
                for keep in [0u16, 0x12ff, 0x7fff, 65535, 1] {
                    for (name, result, out, arguments) in [
                        ("Short", keep.wrapping_add(3), keep.wrapping_add(2), vec![7, keep.wrapping_add(1)]),
                        ("Gone", 0, keep.wrapping_add(2), vec![keep.wrapping_add(1)]),
                        ("Sibling", keep.wrapping_add(5), keep.wrapping_add(3), vec![keep.wrapping_add(2)]),
                    ] {
                        hooks.arguments.clear();
                        vm.bus_mut().ram_mut().write(0x8ff, 0x5a);
                        vm.bus_mut().ram_mut().write(0x902, 0xa5);
                        vm = machine::call(vm, &mut hooks, entry(name), &keep.to_le_bytes());
                        assert_eq!(machine::bytes(&vm, 0xa0, 2), result.to_le_bytes(), "{runtime:?} {enabled} {name}");
                        assert_eq!(machine::bytes(&vm, 0x900, 2), out.to_le_bytes());
                        assert_eq!(hooks.arguments, arguments);
                        assert_eq!(machine::bytes(&vm, 0x8ff, 1), [0x5a]);
                        assert_eq!(machine::bytes(&vm, 0x902, 1), [0xa5]);
                    }
                }
            }
        }
    }
}

#[atari_test::case]
fn mixed_zp_homes_preserve_exposed_arguments_and_retained_locals() {
    let lf = include_str!("../../../fixtures/runtime/mixed_zp_homes.act").replace("\r\n", "\n");
    for runtime in atari_test::runtimes!(Runtime) {
        for enabled in [false, true] {
            let mut expected_image = None;
            for source in [lf.clone(), lf.replace('\n', "\r\n")] {
                let file = support::Source::new(&source);
                let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
                let model = actionc::semantic::analyze_with_options(&loaded.program,
                    actionc::semantic::SemanticOptions::modern()).unwrap();
                let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
                    &actionc::semantic::ir::lower_program(&loaded.program, &model))).unwrap();
                let output = mir6502::generate_output_with_config_and_runtime(&nir, 0x3000,
                    &Mir6502Config { enable_small_leaf_inlining: false,
                        enable_zp_home_lifetimes: enabled, ..Mir6502Config::optimized() }, runtime).unwrap();
                let image = actionc::codegen::format_load_file(&output);
                if let Some(previous) = &expected_image { assert_eq!(previous, &image); } else { expected_image = Some(image.clone()); }
                let entry = |name| output.routine_addresses.iter().find(|r| r.name == name).unwrap().address;
                let symbols: Vec<_> = output.map.storage_symbols.iter().filter(|s|
                    s.scope == actionc::codegen::CodegenSymbolScope::Routine("Mixed".into())).collect();
                let c_home = symbols.iter().find(|s| s.name == "c").unwrap().address;
                assert!(c_home >= 256);
                assert!(symbols.iter().find(|s| s.name == "prior").unwrap().address >= 256);
                if enabled { assert!(symbols.iter().any(|s| s.address < 256), "{symbols:?}"); }
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, &image).unwrap();
                let mut hooks = Observe { advance: entry("TouchByte"), arguments: vec![] };
                for (invocation, (c, keep, tail)) in [(0u8, 0u16, 0u8), (255, 65535, 127), (127, 0x12ff, 255)].into_iter().enumerate() {
                    vm.bus_mut().ram_mut().write(0x8ff, 0x5a);
                    vm.bus_mut().ram_mut().write(0x906, 0xa5);
                    hooks.arguments.clear();
                    vm = machine::call(vm, &mut hooks, entry("Mixed"), &[c, keep as u8, (keep >> 8) as u8, tail]);
                    assert_eq!(machine::bytes(&vm, 0xa0, 2), keep.wrapping_add(3).to_le_bytes());
                    assert_eq!(machine::bytes(&vm, 0x900, 2), [c.wrapping_add(1), tail.wrapping_add(1)]);
                    assert_eq!(machine::bytes(&vm, 0x902, 2), ((invocation + 1) as u16).to_le_bytes());
                    assert_eq!(machine::bytes(&vm, 0x904, 2), c_home.to_le_bytes());
                    assert_eq!(machine::bytes(&vm, c_home, 1), [c.wrapping_add(1)]);
                    assert_eq!(hooks.arguments.iter().map(|v| *v as u8).collect::<Vec<_>>(), [c]);
                    assert_eq!(machine::bytes(&vm, 0x8ff, 1), [0x5a]);
                    assert_eq!(machine::bytes(&vm, 0x906, 1), [0xa5]);
                }
            }
        }
    }
}

#[test]
fn loop_carried_spills_survive_leaf_calls_and_repeated_invocations() {
    check_loop_carried_spills_survive_leaf_calls_and_repeated_invocations(Runtime::ActionCart, 0x3000);
}

#[atari_test::case]
fn standalone_loop_carried_spills_survive_leaf_calls_and_repeated_invocations() {
    check_loop_carried_spills_survive_leaf_calls_and_repeated_invocations(Runtime::Standalone, 0x41c7);
}

fn check_loop_carried_spills_survive_leaf_calls_and_repeated_invocations(runtime: Runtime, origin: u16) {
    let lf = include_str!("../../../fixtures/runtime/cross_call_spills.act").replace("\r\n", "\n");
    let mut expected_image = None;
    for source in [lf.clone(), lf.replace('\n', "\r\n")] {
        let file = support::Source::new(&source);
        let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
        let model = actionc::semantic::analyze_with_options(&loaded.program,
            actionc::semantic::SemanticOptions::modern()).unwrap();
        let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
            &actionc::semantic::ir::lower_program(&loaded.program, &model))).unwrap();
        let output = mir6502::generate_output_with_config_and_runtime(&nir, origin,
            &Mir6502Config { enable_small_leaf_inlining: false, ..Mir6502Config::optimized() }, runtime).unwrap();
        let image = actionc::codegen::format_load_file(&output);
        if let Some(previous) = &expected_image { assert_eq!(previous, &image); } else { expected_image = Some(image.clone()); }
        let entry = |name| output.routine_addresses.iter().find(|r| r.name == name).unwrap().address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &image).unwrap();
        let mut observe = Observe { advance: entry("TouchByte"), arguments: vec![] };
        for start in [0u8, 1, 2, 3, 0x7f, 0x80, 0xff, 0] {
            vm.bus_mut().ram_mut().write(0x900, start);
            let mut gap = start;
            let mut total = 0u8;
            let mut arguments = Vec::new();
            while gap != 0 {
                arguments.push(gap);
                total = total.wrapping_add(gap).wrapping_add(gap ^ 0x5a) ^ gap;
                if gap & 1 != 0 { total = total.wrapping_add(gap); }
                gap >>= 1;
            }
            observe.arguments.clear();
            vm = machine::call(vm, &mut observe, entry("Hold"), &[]);
            assert_eq!(machine::bytes(&vm, 0x901, 1), [total], "{runtime:?} start={start}");
            assert_eq!(observe.arguments.iter().map(|x| *x as u8).collect::<Vec<_>>(), arguments);
        }
    }
}
impl VmRunHooks for Observe {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let r = vm.cpu().registers();
        if r.pc == self.advance {
            self.arguments.push(u16::from_le_bytes([r.a, r.x]));
        }
        Ok(())
    }
}

#[atari_test::case]
fn standalone_generic_sargs_copies_complete_frame_and_resumes_after_descriptor() {
    for (reserved, fits) in [("", true), ("BYTE r0=$E4,r1=$E9,r2=$EE", false)] {
        // The observable scratch read keeps the generic helper with the
        // normal optimized settings, including inlining and specialization.
        let source = format!(
            "{reserved}
             BYTE scratch=$82,seen=$906
             BYTE out0=$900 CARD out1=$901 BYTE out2=$903,out3=$904
             PROC Capture(BYTE a CARD word BYTE c,d)
               out0=a out1=word out2=c out3=d RETURN
             PROC Main() Capture(1,$2345,6,7) seen=scratch RETURN"
        );
        let ast = actionc::parser::parse(&actionc::lexer::tokenize(&source).unwrap()).unwrap();
        let model = actionc::semantic::analyze_with_options(
            &ast, actionc::semantic::SemanticOptions::modern(),
        ).unwrap();
        let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
            &actionc::semantic::ir::lower_program(&ast, &model),
        )).unwrap();
        let output = mir6502::generate_output_with_config_and_runtime(
            &nir, 0x3000, &Mir6502Config::optimized(), Runtime::Standalone,
        ).unwrap();
        let capture = output.routine_addresses.iter().find(|r| r.name == "Capture").unwrap().address;
        let offset = usize::from(capture - output.origin);
        let entry = &output.bytes[offset..offset + 6];
        assert_eq!(entry[0], 0x20);
        assert_eq!(entry[5], 4);
        let frame = u16::from_le_bytes([entry[3], entry[4]]);
        assert_eq!((0xe0..=0xeb).contains(&frame), fits, "{reserved} frame=${frame:04X}");
        let (mut vm, profile) = support::vm_for(Runtime::Standalone);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        vm.bus_mut().ram_mut().write(0x8ff, 0x5a);
        vm.bus_mut().ram_mut().write(0x905, 0xa5);
        for args in [[0x91, 0xfe, 0x7f, 0x37, 0x82], [1, 0, 0x80, 0xff, 0]] {
            vm = machine::call(vm, &mut NoHooks, capture, &args);
            assert_eq!(machine::bytes(&vm, frame, 5), args);
            assert_eq!(machine::bytes(&vm, 0x900, 5), args);
            assert_eq!(machine::bytes(&vm, 0x8ff, 1), [0x5a]);
            assert_eq!(machine::bytes(&vm, 0x905, 1), [0xa5]);
        }
    }
}

#[atari_test::case]
fn sargs_capture_executes_all_lanes_and_returns_past_descriptor() {
    let source = "BYTE out0=$900 CARD out1=$901 BYTE out2=$903,out3=$904
PROC Capture(BYTE a CARD word BYTE c,d)
 out0=a out1=word out2=c out3=d RETURN
CARD FUNC Hold(CARD keep) Capture(1,$2345,6,7) RETURN(keep)
PROC Main() Capture(1,$2345,6,7) RETURN";
    let file = support::Source::new(source);
    let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
    let model = actionc::semantic::analyze(&loaded.program).unwrap();
    let nir = actionc::nir::lower_program(&actionc::semantic::ir::lower_program(&loaded.program, &model));
    for runtime in atari_test::runtimes!(Runtime) {
        let output = mir6502::generate_output_with_config_and_runtime(&nir, 0x3000,
            &Mir6502Config { enable_small_leaf_inlining: false, ..Mir6502Config::optimized() }, runtime).unwrap();
        let hold = output.routine_addresses.iter().find(|r| r.name == "Hold").unwrap().address;
        assert!(output.map.storage_symbols.iter().any(|s|
            s.scope == actionc::codegen::CodegenSymbolScope::Routine("Hold".into())
                && s.address < 256), "caller home should survive SArgs: {runtime:?}");
        let capture = output.routine_addresses.iter().find(|r| r.name == "Capture").unwrap().address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        let mut hooks = Observe { advance: 0, arguments: vec![] };
        vm.bus_mut().ram_mut().write(0x8ff, 0x5a);
        vm.bus_mut().ram_mut().write(0x905, 0xa5);
        for arguments in [[0x91, 0xfe, 0x7f, 0x37, 0x82], [1, 0, 0x80, 0xff, 0]] {
            vm = machine::call(vm, &mut hooks, capture, &arguments);
            assert_eq!(machine::bytes(&vm, 0x900, 5), arguments, "{runtime:?}");
            assert_eq!(machine::bytes(&vm, 0x8ff, 1), [0x5a]);
            assert_eq!(machine::bytes(&vm, 0x905, 1), [0xa5]);
        }
        for keep in [0x1234u16, 0x80ff] {
            vm = machine::call(vm, &mut hooks, hold, &keep.to_le_bytes());
            assert_eq!(machine::bytes(&vm, 0xa0, 2), keep.to_le_bytes());
            assert_eq!(machine::bytes(&vm, 0x900, 5), [1, 0x45, 0x23, 6, 7]);
        }
    }
}

#[atari_test::case]
fn object_storage_native_swaps_preserve_calls_pages_and_stack() {
    let source = include_str!("../../../fixtures/runtime/object_storage.act").replace("\r\n", "\n");
    let file = support::Source::new(&source);
    let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
    let model = actionc::semantic::analyze_with_options(&loaded.program,
        actionc::semantic::SemanticOptions::modern()).unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&loaded.program, &model))).unwrap();
    for runtime in atari_test::runtimes!(Runtime) {
        for enabled in [false, true] {
            let output = mir6502::generate_output_with_config_and_runtime(&nir, 0x3000,
                &Mir6502Config { enable_small_leaf_inlining: false,
                    enable_parameter_home_selection: enabled,
                    enable_cross_call_home_selection: enabled,
                    ..Mir6502Config::optimized() }, runtime).unwrap();
            for name in ["SwapWords", "SwapBytes"] {
                assert_eq!(output.map.storage_symbols.iter().any(|s|
                    s.scope == actionc::codegen::CodegenSymbolScope::Routine(name.into())
                    && s.kind == actionc::codegen::CodegenSymbolKind::Local && s.address < 256), enabled, "{name}");
            }
            let entry = |name| output.routine_addresses.iter().find(|r| r.name == name).unwrap().address;
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
            let mut observe = Observe { advance: entry("Touch"), arguments: vec![] };
            vm.bus_mut().ram_mut().write(0xe4, 0x5a);
            let storage = |name: &str| output.map.storage_symbols.iter()
                .find(|s| s.name.eq_ignore_ascii_case(name)).unwrap_or_else(|| panic!("missing storage {name}")).address;
            let vector = storage("vector");
            let target = entry("JumpTarget").to_le_bytes();
            assert_ne!(vector & 0xff, 0xff, "the independent wrap boundary is covered by unit controls");
            vm.bus_mut().ram_mut().map(vector, &target).unwrap();
            vm.bus_mut().ram_mut().map(storage("targets"), &[0x5a; 256]).unwrap();
            vm.bus_mut().ram_mut().map(storage("targets"), &target).unwrap();
            for name in ["indexedBefore", "indexedAfter", "targetsBefore", "targetsAfter", "bufBefore", "bufAfter"] {
                vm.bus_mut().ram_mut().write(storage(name), 0xc7);
            }
            for value in [0x39, 0xa6] {
                vm.bus_mut().ram_mut().write(storage("indexed"), value);
                vm.bus_mut().ram_mut().map(storage("buf"), &[0x6c; 256]).unwrap();
                vm = machine::call(vm, &mut observe, entry("CopyIndexed"), &[]);
                assert_eq!(machine::bytes(&vm, storage("buf"), 1), [value]);
                assert_eq!(machine::bytes(&vm, storage("buf") + 1, 255), [0x6c; 255]);
                assert_eq!(machine::bytes(&vm, storage("observedValue"), 1), [value]);
                vm = machine::call(vm, &mut observe, entry("JumpSymbolic"), &[]);
                assert_eq!(machine::bytes(&vm, storage("observedValue"), 1), [value + 1]);
                vm = machine::call(vm, &mut observe, entry("DispatchIndexed"), &[]);
                assert_eq!(machine::bytes(&vm, storage("observedValue"), 1), [value + 2]);
                assert_eq!(machine::bytes(&vm, vector, 2), target);
                assert_eq!(machine::bytes(&vm, storage("targets"), 2), target);
                assert_eq!(machine::bytes(&vm, storage("targets") + 2, 254), [0x5a; 254]);
                for name in ["indexedBefore", "indexedAfter", "targetsBefore", "targetsAfter", "bufBefore", "bufAfter"] {
                    assert_eq!(machine::bytes(&vm, storage(name), 1), [0xc7], "{name}");
                }
            }
            let pointer = storage("observed");
            let before_pointer = storage("observedBefore");
            let after_pointer = storage("observedAfter");
            assert_eq!((pointer, before_pointer, after_pointer), (0xe6, 0xe5, 0xe8));
            vm.bus_mut().ram_mut().write(before_pointer, 0x6c);
            vm.bus_mut().ram_mut().write(after_pointer, 0xc6);
            for (address, value) in [(0x7100u16, 0x39), (0x72ff, 0xa7)] {
                let bytes = address.to_le_bytes();
                vm.bus_mut().ram_mut().map(pointer, &bytes).unwrap();
                vm.bus_mut().ram_mut().write(address, value);
                vm = machine::call(vm, &mut observe, entry("ReadFixed"), &[]);
                assert_eq!(machine::bytes(&vm, storage("observedValue"), 1), [value]);
                assert_eq!(machine::bytes(&vm, pointer, 2), bytes);
                assert_eq!(machine::bytes(&vm, before_pointer, 1), [0x6c]);
                assert_eq!(machine::bytes(&vm, after_pointer, 1), [0xc6]);
            }
            let menu = output.map.storage_symbols.iter().find(|s| s.name == "menu").unwrap();
            let [lo, hi] = menu.address.to_le_bytes();
            let [next_lo, next_hi] = (menu.address+8).to_le_bytes();
            let payload = [3, b'Y', b'e', b's', lo, hi, b'Y', 0x9A, 5, b'A', b'b', b'o', b'r', b't', next_lo, next_hi, b'A', 0x9A, 0];
            assert_eq!(menu.size as usize, payload.len());
            assert_eq!(machine::bytes(&vm, menu.address, payload.len()), payload);
            let before = machine::bytes(&vm, menu.address-1, 1);
            let after = machine::bytes(&vm, menu.address+menu.size, 1);
            for (index, key) in [(0, b'Y'), (1, b'A')] {
                vm = machine::call(vm, &mut observe, entry("MenuKey"), &[index]);
                assert_eq!(machine::bytes(&vm, 0xa0, 1), [key]);
            }
            vm.bus_mut().ram_mut().write(menu.address+6, b'Z');
            vm = machine::call(vm, &mut observe, entry("MenuKey"), &[0]);
            assert_eq!(machine::bytes(&vm, 0xa0, 1), [b'Z']);
            assert_eq!(machine::bytes(&vm, menu.address-1, 1), before);
            assert_eq!(machine::bytes(&vm, menu.address+menu.size, 1), after);
            for (name, word) in [("SwapWords", true), ("SwapBytes", false)] {
                for base in [0x7000u16, 0x70fd] {
                    for index in [2u8, 4] {
                        let mut values = vec![0x12abu16, 0x00ff, 0xff00, 0xa571, 0x8123, 0x0042];
                        if !word { values.iter_mut().for_each(|v| *v &= 255); }
                        let bytes = |values: &[u16]| values.iter().flat_map(|v|
                            if word { v.to_le_bytes().to_vec() } else { vec![*v as u8] }).collect::<Vec<_>>();
                        let initial = bytes(&values);
                        vm.bus_mut().ram_mut().write(base-1, 0xc3);
                        vm.bus_mut().ram_mut().write(base+initial.len() as u16, 0x3c);
                        for (i, byte) in initial.iter().enumerate() { vm.bus_mut().ram_mut().write(base+i as u16, *byte); }
                        for _ in 0..2 {
                            let other = usize::from(index / 2);
                            let saved = values[other];
                            values.swap(other, other+1);
                            observe.arguments.clear();
                            let [lo, hi] = base.to_le_bytes();
                            vm = machine::call(vm, &mut observe, entry(name), &[lo, hi, index]);
                            assert_eq!(observe.arguments.iter().map(|v| *v as u8).collect::<Vec<_>>(), vec![index]);
                            assert_eq!(machine::bytes(&vm, base, initial.len()), bytes(&values), "{runtime:?}, {enabled}, {name}, {base:04x}");
                            let expected = if word { saved.to_le_bytes().to_vec() } else { vec![(saved as u8) ^ (index+1)] };
                            assert_eq!(machine::bytes(&vm, 0xa0, expected.len()), expected);
                            assert_eq!(machine::bytes(&vm, base-1, 1), vec![0xc3]);
                            assert_eq!(machine::bytes(&vm, base+initial.len() as u16, 1), vec![0x3c]);
                            assert_eq!(machine::bytes(&vm, 0xe4, 1), vec![0x5a]);
                            assert_eq!(machine::bytes(&vm, before_pointer, 1), [0x6c]);
                            assert_eq!(machine::bytes(&vm, after_pointer, 1), [0xc6]);
                            assert_eq!(machine::bytes(&vm, pointer, 2), 0x72ffu16.to_le_bytes());
                        }
                    }
                }
            }
            for x in [0u8, 0x80, 0xff] {
                for (name, expected) in [("ShiftZero", x ^ 0x65), ("ShiftEight", 0x65)] {
                    vm = machine::call(vm, &mut observe, entry(name), &[x, 0x65]);
                    assert_eq!(machine::bytes(&vm, 0xa0, 1), vec![expected]);
                }
            }
        }
    }
}

#[atari_test::case]
fn ordinary_calls_preserve_arguments_results_reads_and_persistent_locals() {
    let lf = include_str!("../../../fixtures/runtime/cross_call_homes.act").replace("\r\n", "\n");
    for optimize_nir in [false, true] {
        for enabled in [false, true] {
            for (runtime, origin) in [(Runtime::ActionCart, 0x3000), (Runtime::Standalone, 0x41c7)]
            {
                if atari_test::standalone_only!() && runtime != Runtime::Standalone {
                    continue;
                }
                let mut reference = None;
                for source in [lf.clone(), lf.replace('\n', "\r\n")] {
                    let file = support::Source::new(&source);
                    let loaded =
                        actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
                    let model = actionc::semantic::analyze_with_options(
                        &loaded.program,
                        actionc::semantic::SemanticOptions::modern(),
                    )
                    .unwrap();
                    let nir = actionc::nir::lower_program(&actionc::semantic::ir::lower_program(
                        &loaded.program,
                        &model,
                    ));
                    let nir = if optimize_nir {
                        actionc::nir::optimize_program(&nir).unwrap()
                    } else {
                        nir
                    };
                    let output = mir6502::generate_output_with_config_and_runtime(
                        &nir,
                        origin,
                        &Mir6502Config {
                            enable_small_leaf_inlining: false,
                            enable_cross_call_home_selection: enabled,
                            ..Mir6502Config::optimized()
                        },
                        runtime,
                    )
                    .unwrap();
                    let image = actionc::codegen::format_load_file(&output);
                    if let Some(old) = &reference {
                        assert_eq!(old, &image);
                    } else {
                        reference = Some(image.clone());
                    }
                    let entry = |name| {
                        output
                            .routine_addresses
                            .iter()
                            .find(|r| r.name == name)
                            .unwrap()
                            .address
                    };
                    let (mut vm, profile) = support::vm_for(runtime);
                    vm.load_atari_object_for_execution(profile, &image).unwrap();
                    let mut observe = Observe {
                        advance: entry("AdvanceRecord"),
                        arguments: vec![],
                    };
                    for base in [0x7000u16, 0x70fe] {
                        let mut records = vec![base];
                        for length in [1u8, 254, 2] {
                            let p = *records.last().unwrap();
                            vm.bus_mut().ram_mut().write(p, length);
                            records.push(p.wrapping_add(u16::from(length) + 3));
                        }
                        vm.bus_mut().ram_mut().write(records[3], 0);
                        for &p in &records {
                            vm.bus_mut().add_watchpoint(p);
                        }
                        for start in [0usize, 3] {
                            for stop in start..=3 {
                                for name in ["FindRecord", "CountRecords"] {
                                    let end = if name == "CountRecords" { 3 } else { stop };
                                    let mut args = records[start].to_le_bytes().to_vec();
                                    args.extend(records[stop].to_le_bytes());
                                    observe.arguments.clear();
                                    let first = vm.bus().events().len();
                                    vm = machine::call(vm, &mut observe, entry(name), &args);
                                    assert_eq!(
                                        machine::bytes(&vm, 0xa0, 1),
                                        vec![(end - start) as u8],
                                        "{name}"
                                    );
                                    assert_eq!(observe.arguments, records[start..end]);
                                    let reads: Vec<_> = vm.bus().events()[first..]
                                        .iter()
                                        .filter(|e| {
                                            records.contains(&e.address)
                                                && e.access == BusAccess::Read
                                        })
                                        .map(|e| e.address)
                                        .collect();
                                    let expected: Vec<_> = records[start..end]
                                        .iter()
                                        .flat_map(|p| [*p, *p])
                                        .chain([records[end]])
                                        .collect();
                                    assert_eq!(reads, expected, "{name}");
                                }
                            }
                        }
                    }
                    for value in [0u16, 0x00ff, 0x1234, 0xffff] {
                        let keep = 0xa357u16;
                        let args: Vec<_> = value
                            .to_le_bytes()
                            .into_iter()
                            .chain(keep.to_le_bytes())
                            .collect();
                        vm = machine::call(vm, &mut observe, entry("KeepWord"), &args);
                        assert_eq!(
                            machine::bytes(&vm, 0xa0, 2),
                            value.wrapping_add(1).wrapping_add(keep).to_le_bytes()
                        );
                        for enabled in [0u8, 1] {
                            vm = machine::call(
                                vm,
                                &mut observe,
                                entry("Conditional"),
                                &[value as u8, enabled],
                            );
                            assert_eq!(
                                machine::bytes(&vm, 0xa0, 1),
                                vec![(value as u8).wrapping_add(enabled)]
                            );
                        }
                    }
                    let saved = output
                        .map
                        .storage_symbols
                        .iter()
                        .find(|s| {
                            s.name == "saved"
                                && s.scope
                                    == actionc::codegen::CodegenSymbolScope::Routine(
                                        "Persistent".into(),
                                    )
                        })
                        .unwrap()
                        .address;
                    vm.bus_mut().ram_mut().write(saved, 31);
                    for expected in [32, 33, 34] {
                        vm = machine::call(vm, &mut observe, entry("Persistent"), &[0]);
                        assert_eq!(machine::bytes(&vm, 0xa0, 1), vec![expected]);
                    }
                }
            }
        }
    }
}

struct LocalObserve {
    byte_step: u16,
    word_step: u16,
    hop: u16,
    arguments: Vec<(&'static str, u16)>,
}
impl VmRunHooks for LocalObserve {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let r = vm.cpu().registers();
        if r.pc == self.byte_step {
            self.arguments.push(("byte", u16::from(r.a)));
        } else if r.pc == self.word_step {
            self.arguments
                .push(("word", u16::from_le_bytes([r.a, r.x])));
        } else if r.pc == self.hop {
            self.arguments.push(("hop", u16::from_le_bytes([r.a, r.x])));
        }
        Ok(())
    }
}

#[atari_test::case]
fn initialized_word_and_pointer_locals_and_entry_values_execute_independently() {
    let lf = include_str!("../../../fixtures/runtime/cross_call_locals.act").replace("\r\n", "\n");
    for (runtime, origin) in [(Runtime::ActionCart, 0x3000), (Runtime::Standalone, 0x41c7)] {
        if atari_test::standalone_only!() && runtime != Runtime::Standalone {
            continue;
        }
        for optimize_nir in [false, true] {
            for enabled in [false, true] {
                let mut reference = None;
                for source in [lf.clone(), lf.replace('\n', "\r\n")] {
                    let file = support::Source::new(&source);
                    let loaded =
                        actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
                    let model = actionc::semantic::analyze_with_options(
                        &loaded.program,
                        actionc::semantic::SemanticOptions::modern(),
                    )
                    .unwrap();
                    let nir = actionc::nir::lower_program(&actionc::semantic::ir::lower_program(
                        &loaded.program,
                        &model,
                    ));
                    let nir = if optimize_nir {
                        actionc::nir::optimize_program(&nir).unwrap()
                    } else {
                        nir
                    };
                    let output = mir6502::generate_output_with_config_and_runtime(
                        &nir,
                        origin,
                        &Mir6502Config {
                            enable_small_leaf_inlining: false,
                            enable_cross_call_home_selection: enabled,
                            ..Mir6502Config::optimized()
                        },
                        runtime,
                    )
                    .unwrap();
                    let image = actionc::codegen::format_load_file(&output);
                    if let Some(old) = &reference {
                        assert_eq!(old, &image);
                    } else {
                        reference = Some(image.clone());
                    }
                    let entry = |name| {
                        output
                            .routine_addresses
                            .iter()
                            .find(|r| r.name == name)
                            .unwrap()
                            .address
                    };
                    let local = |routine: &str, name: &str| {
                        output
                            .map
                            .storage_symbols
                            .iter()
                            .find(|s| {
                                s.name == name
                                    && s.scope
                                        == actionc::codegen::CodegenSymbolScope::Routine(
                                            routine.into(),
                                        )
                            })
                            .unwrap()
                            .address
                    };
                    let (mut vm, profile) = support::vm_for(runtime);
                    vm.load_atari_object_for_execution(profile, &image).unwrap();
                    let mut observe = LocalObserve {
                        byte_step: entry("ByteStep"),
                        word_step: entry("WordStep"),
                        hop: entry("Hop"),
                        arguments: vec![],
                    };
                    for value in [0u16, 0x00ff, 0x1234, 0xffff] {
                        observe.arguments.clear();
                        vm = machine::call(
                            vm,
                            &mut observe,
                            entry("KeptLocal"),
                            &value.to_le_bytes(),
                        );
                        assert_eq!(
                            machine::bytes(&vm, 0xa0, 2),
                            value.wrapping_mul(2).wrapping_add(1).to_le_bytes()
                        );
                        assert_eq!(observe.arguments, vec![("word", value)]);
                    }
                    for count in [0u8, 1, 2, 17, 255] {
                        observe.arguments.clear();
                        vm = machine::call(vm, &mut observe, entry("SumSteps"), &[count]);
                        let expected = (1..=u16::from(count)).fold(0x1234u16, |sum, x| {
                            sum.wrapping_add(u16::from((x as u8).wrapping_add(1)))
                        });
                        assert_eq!(machine::bytes(&vm, 0xa0, 2), expected.to_le_bytes());
                        assert_eq!(
                            observe.arguments,
                            (1..=u16::from(count))
                                .rev()
                                .map(|x| ("byte", x))
                                .collect::<Vec<_>>()
                        );
                    }
                    let base = 0x70feu16;
                    for offset in 0..32u16 {
                        vm.bus_mut()
                            .ram_mut()
                            .write(base + offset, (offset as u8).wrapping_mul(13));
                        vm.bus_mut().add_watchpoint(base + offset);
                    }
                    for count in [0u8, 1, 17] {
                        observe.arguments.clear();
                        let first = vm.bus().events().len();
                        vm = machine::call(
                            vm,
                            &mut observe,
                            entry("WalkLocal"),
                            &[base as u8, (base >> 8) as u8, count],
                        );
                        assert_eq!(machine::bytes(&vm, 0xa0, 1), vec![count.wrapping_mul(13)]);
                        assert_eq!(
                            observe.arguments,
                            (0..u16::from(count))
                                .map(|i| ("hop", base + i))
                                .collect::<Vec<_>>()
                        );
                        let reads: Vec<_> = vm.bus().events()[first..]
                            .iter()
                            .filter(|e| {
                                e.access == BusAccess::Read
                                    && (base..base + 32).contains(&e.address)
                            })
                            .map(|e| e.address)
                            .collect();
                        assert_eq!(reads, vec![base + u16::from(count)]);
                    }
                    for value in [0u8, 71, 255] {
                        vm.bus_mut().ram_mut().write(0x7100, value);
                        vm = machine::call(vm, &mut observe, entry("NoArgs"), &[]);
                        assert_eq!(
                            machine::bytes(&vm, 0xa0, 1),
                            vec![value.wrapping_mul(2).wrapping_add(1)]
                        );
                    }
                    let saved = local("EntryLocal", "saved");
                    let cell = local("AddressLocal", "cell");
                    assert!(saved >= 256 && cell >= 256);
                    vm.bus_mut().ram_mut().write(saved, 0x97);
                    for value in [0u8, 17, 255] {
                        vm = machine::call(vm, &mut observe, entry("EntryLocal"), &[value]);
                        assert_eq!(
                            machine::bytes(&vm, 0xa0, 1),
                            vec![value.wrapping_add(1).wrapping_add(0x97)]
                        );
                        assert_eq!(machine::bytes(&vm, saved, 1), vec![0x97]);
                        vm = machine::call(vm, &mut observe, entry("AddressLocal"), &[value]);
                        assert_eq!(machine::bytes(&vm, 0xa0, 2), cell.to_le_bytes());
                        assert_eq!(machine::bytes(&vm, cell, 1), vec![value]);
                    }
                }
            }
        }
    }
}

struct StorageObserve {
    advance: u16,
    observe: u16,
    calls: Vec<u16>,
    arguments: Vec<[u8; 3]>,
}
impl VmRunHooks for StorageObserve {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let r = vm.cpu().registers();
        if r.pc == self.advance { self.calls.push(u16::from_le_bytes([r.a, r.x])); }
        if r.pc == self.observe { self.arguments.push([r.a, r.x, r.y]); }
        Ok(())
    }
}

#[atari_test::case]
fn storage_observation_preserves_invocations_arguments_and_owned_memory() {
    let lf = include_str!("../../../fixtures/runtime/storage_observation.act").replace("\r\n", "\n");
    let protected = lf.replace("BYTE reserved0=$E0,reserved1=$E1,sourceOwned=$E6", "BYTE ARRAY ownedPool(16)=$E0");
    let mut reference = None;
    for (runtime, enabled, source) in [
        (Runtime::ActionCart, false, lf.clone()),
        (Runtime::ActionCart, true, lf.clone()),
        (Runtime::ActionCart, true, lf.replace('\n', "\r\n")),
        (Runtime::Standalone, true, lf),
        (Runtime::ActionCart, true, protected),
    ] {
        if atari_test::standalone_only!() && runtime != Runtime::Standalone {
            continue;
        }
        let file = support::Source::new(&source);
        let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
        let model = actionc::semantic::analyze_with_options(&loaded.program,
            actionc::semantic::SemanticOptions::modern()).unwrap();
        let n = actionc::nir::optimize_program(&actionc::nir::lower_program(
            &actionc::semantic::ir::lower_program(&loaded.program, &model))).unwrap();
        let output = mir6502::generate_output_with_config_and_runtime(&n, 0x3000,
            &Mir6502Config { enable_small_leaf_inlining: false,
                enable_scoped_storage_observation: enabled, ..Mir6502Config::optimized() }, runtime).unwrap();
        if runtime == Runtime::ActionCart && enabled && !source.contains("ownedPool") {
            // Source spans count the original newline bytes; compare executable
            // artifacts and storage placement, not LF/CRLF debug offsets.
            let artifact = (output.bytes.clone(), output.relocations.clone(),
                output.map.storage_symbols.clone(), output.map.routine_ranges.clone());
            if let Some(old) = &reference { assert_eq!(old, &artifact); }
            else { reference = Some(artifact); }
        }
        let entry = |name: &str| output.routine_addresses.iter().find(|r| r.name == name).unwrap().address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        let mut hook = StorageObserve { advance: entry("AdvanceRecord"), observe: entry("Observe"), calls: vec![], arguments: vec![] };
        let records = [0x70feu16, 0x7103, 0x710a, 0x710e];
        let lengths = [2u8, 4, 1, 0];
        for (&p, &len) in records.iter().zip(&lengths) { vm.bus_mut().ram_mut().write(p, len); }
        let sentinels: Vec<_> = if source.contains("ownedPool") { (0xe0..=0xef).collect() } else { vec![0xe0, 0xe1, 0xe6] };
        for &address in &sentinels { vm.bus_mut().ram_mut().write(address, address as u8 ^ 0x53); }
        for _ in 0..2 {
            for count in [0usize, 1, 3] {
                hook.calls.clear(); hook.arguments.clear();
                let args: Vec<_> = records[0].to_le_bytes().into_iter().chain(records[count].to_le_bytes()).collect();
                vm = machine::call(vm, &mut hook, entry("FindRecord"), &args);
                assert_eq!(machine::bytes(&vm, 0xa0, 1), vec![count as u8]);
                assert_eq!(hook.calls, records[..count]);
                hook.calls.clear();
                let args = [records[0] as u8, (records[0] >> 8) as u8, count as u8];
                vm = machine::call(vm, &mut hook, entry("Walk"), &args);
                assert_eq!(machine::bytes(&vm, 0xa0, 2), records[count].to_le_bytes());
                assert_eq!(hook.calls, records[..count]);
                let sum = lengths[..count].iter().fold(0u8, |a, b| a.wrapping_add(b+1));
                assert_eq!(hook.arguments, vec![[sum, 0, 0], [128, lengths[count].wrapping_sub(1), 0]]);
                assert_eq!(machine::bytes(&vm, 0x7200, 3), vec![128, lengths[count].wrapping_sub(1), 0]);
                for &address in &sentinels { assert_eq!(machine::bytes(&vm, address, 1), vec![address as u8 ^ 0x53]); }
            }
        }
    }
}

struct MultipleLeafObserve {
    bump: u16,
    hop: u16,
    step: u16,
    calls: Vec<(&'static str, u16)>,
}
impl VmRunHooks for MultipleLeafObserve {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let r = vm.cpu().registers();
        let kind = if r.pc == self.bump { Some("bump") }
            else if r.pc == self.hop { Some("hop") }
            else if r.pc == self.step { Some("step") }
            else { None };
        if let Some(kind) = kind {
            self.calls.push((kind, if kind == "bump" { u16::from(r.a) }
                else { u16::from_le_bytes([r.a, r.x]) }));
        }
        Ok(())
    }
}

#[atari_test::case]
fn multiple_leaf_calls_preserve_arguments_state_and_source_memory() {
    let lf = include_str!("../../../fixtures/runtime/multiple_leaf_calls.act").replace("\r\n", "\n");
    let mut reference = None;
    for (runtime, enabled, source) in [
        (Runtime::ActionCart, false, lf.clone()),
        (Runtime::ActionCart, true, lf.clone()),
        (Runtime::ActionCart, true, lf.replace('\n', "\r\n")),
        (Runtime::Standalone, true, lf),
    ] {
        if atari_test::standalone_only!() && runtime != Runtime::Standalone {
            continue;
        }
        let file = support::Source::new(&source);
        let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
        let model = actionc::semantic::analyze_with_options(&loaded.program,
            actionc::semantic::SemanticOptions::modern()).unwrap();
        let n = actionc::nir::optimize_program(&actionc::nir::lower_program(
            &actionc::semantic::ir::lower_program(&loaded.program, &model))).unwrap();
        let output = mir6502::generate_output_with_config_and_runtime(&n, 0x3000,
            &Mir6502Config { enable_small_leaf_inlining: false,
                enable_multiple_leaf_call_homes: enabled, ..Mir6502Config::optimized() }, runtime).unwrap();
        if runtime == Runtime::ActionCart && enabled {
            let artifact = (output.bytes.clone(), output.relocations.clone(),
                output.map.storage_symbols.clone(), output.map.routine_ranges.clone());
            if let Some(old) = &reference { assert_eq!(old, &artifact); }
            else { reference = Some(artifact); }
        }
        let entry = |name: &str| output.routine_addresses.iter().find(|r| r.name == name).unwrap().address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        let mut hook = MultipleLeafObserve { bump: entry("Bump"), hop: entry("Hop"),
            step: entry("AddOne"), calls: vec![] };
        let base = 0x70feu16;
        let values = [7u8, 0, 250, 4];
        vm.bus_mut().ram_mut().map(base, &values).unwrap();
        for (address, value) in [(0xe6, 0x93), (base-1, 0x55), (base+4, 0xa5)] {
            vm.bus_mut().ram_mut().write(address, value);
        }
        for _ in 0..2 {
            for count in [0u8, 1, 4] {
                hook.calls.clear();
                vm = machine::call(vm, &mut hook, entry("SumWalk"), &[base as u8, (base>>8) as u8, count]);
                let sum = values[..usize::from(count)].iter().filter(|&&v| v != 0)
                    .fold(0u8, |a, v| a.wrapping_add(v.wrapping_add(1)));
                assert_eq!(machine::bytes(&vm, 0xa0, 1), vec![sum]);
                let mut expected = Vec::new();
                for i in 0..usize::from(count) {
                    let p = base+i as u16;
                    if values[i] != 0 { expected.push(("bump", u16::from(values[i]))); }
                    expected.push(("hop", p));
                }
                assert_eq!(hook.calls, expected);
                assert_eq!(machine::bytes(&vm, base, 4), values);
                for (address, value) in [(0xe6, 0x93), (base-1, 0x55), (base+4, 0xa5)] {
                    assert_eq!(machine::bytes(&vm, address, 1), vec![value]);
                }
            }
            for value in [0u16, 255, 65535] {
                for (name, steps) in [("Twice", 2u16), ("Once", 1)] {
                    hook.calls.clear();
                    vm = machine::call(vm, &mut hook, entry(name), &value.to_le_bytes());
                    assert_eq!(machine::bytes(&vm, 0xa0, 2), value.wrapping_add(steps).to_le_bytes());
                    assert_eq!(hook.calls, (0..steps).map(|i| ("step", value.wrapping_add(i))).collect::<Vec<_>>());
                    assert_eq!(machine::bytes(&vm, 0xe6, 1), vec![0x93]);
                }
            }
        }
    }
}

#[atari_test::case]
fn returning_division_preserves_a_live_caller_home() {
    let file = support::Source::new("CARD result=$906
CARD FUNC Quotient(CARD left,right) RETURN(left/right)
BYTE FUNC Hold(BYTE keep) result=Quotient(99,7) RETURN(keep)
PROC Main() RETURN");
    let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
    let model = actionc::semantic::analyze_with_options(&loaded.program,
        actionc::semantic::SemanticOptions::modern()).unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&loaded.program, &model))).unwrap();
    for runtime in atari_test::runtimes!(Runtime) {
        let mut trace = mir6502::trace::Mir6502Trace::new(mir6502::trace::TraceOptions::default());
        let output = mir6502::generate_output_with_trace(&nir, 0x3000,
            &Mir6502Config { enable_small_leaf_inlining: false, ..Mir6502Config::optimized() }, runtime, &mut trace).unwrap();
        let hold = output.routine_addresses.iter().find(|r| r.name == "Hold").unwrap().address;
        assert!(output.map.storage_symbols.iter().any(|s|
            s.scope == actionc::codegen::CodegenSymbolScope::Routine("Hold".into()) && s.address < 256), "{runtime:?}: {:?}", trace.events().into_iter()
                .filter(|e| e.kind.starts_with("cross-call")).collect::<Vec<_>>());
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        let mut hooks = Observe { advance: 0, arguments: vec![] };
        for keep in [0x34u8, 0x80] {
            vm = machine::call(vm, &mut hooks, hold, &[keep]);
            assert_eq!(machine::bytes(&vm, 0xa0, 1), [keep]);
            assert_eq!(machine::bytes(&vm, 0x906, 2), [14, 0]);
        }
    }
}

struct NoHooks;
impl VmRunHooks for NoHooks { type Error = String; }

fn arithmetic_output(source: &str, runtime: Runtime) -> actionc::codegen::CodegenOutput {
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model = actionc::semantic::analyze_with_options(&ast,
        actionc::semantic::SemanticOptions::modern()).unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&ast, &model))).unwrap();
    mir6502::generate_output_with_config_and_runtime(&nir, 0x3000,
        &Mir6502Config { enable_small_leaf_inlining: false, ..Mir6502Config::optimized() }, runtime).unwrap()
}

#[atari_test::case]
fn scalar_helper_calls_preserve_a_live_word_and_compute_the_result() {
    let source = "CARD w=$700,out=$704 BYTE a=$710,b=$711
        CARD FUNC Product(CARD keep) out=a*b RETURN(keep+1)
        CARD FUNC Quotient(CARD keep) out=w/b RETURN(keep+1)
        CARD FUNC Shift(CARD keep) out=w RSH b RETURN(keep+1)
        PROC Main() RETURN";
    for runtime in atari_test::runtimes!(Runtime) {
        let output = arithmetic_output(source, runtime);
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        for (keep, word, a, b) in [(0xfeffu16, 0x8123u16, 243u8, 7u8), (0xffff, 0xbabe, 255, 16)] {
            for (offset, value) in word.to_le_bytes().into_iter().enumerate() {
                vm.bus_mut().ram_mut().write(0x700 + offset as u16, value);
            }
            vm.bus_mut().ram_mut().write(0x710, a);
            vm.bus_mut().ram_mut().write(0x711, b);
            for (name, expected) in [("Product", u16::from(a)*u16::from(b)),
                ("Quotient", word/u16::from(b)), ("Shift", word.checked_shr(u32::from(b)).unwrap_or(0))] {
                let home = output.map.storage_symbols.iter().find(|s|
                    s.scope == actionc::codegen::CodegenSymbolScope::Routine(name.into()) && s.name == "keep").unwrap();
                assert!(home.address < 256, "{runtime:?} {name}");
                let entry = output.routine_addresses.iter().find(|r| r.name == name).unwrap().address;
                vm = machine::call(vm, &mut NoHooks, entry, &keep.to_le_bytes());
                assert_eq!(machine::bytes(&vm, 0x704, 2), expected.to_le_bytes(), "{runtime:?} {name}");
                assert_eq!(machine::bytes(&vm, 0xa0, 2), keep.wrapping_add(1).to_le_bytes());
            }
        }
    }
}

#[atari_test::case]
fn inline_arithmetic_preserves_a_live_home_across_native_expansions() {
    let source = "CARD w=$700,p=$702,q=$704,r=$706,l=$708,h=$70a,z=$70c
        INT signed=$710,negated=$712 BYTE b=$714,bout=$715
        PROC Touch() b==+1 RETURN
        CARD FUNC Native(CARD keep) Touch() p=w*8 q=w/8 r=w MOD 8
          l=w LSH 9 h=w RSH 9 z=w LSH 16 bout=b RSH 9 negated=-signed RETURN(keep+1)
        PROC Main() RETURN";
    for runtime in atari_test::runtimes!(Runtime) {
        let output = arithmetic_output(source, runtime);
        let home = output.map.storage_symbols.iter().find(|s| s.name == "keep").unwrap();
        assert!(home.address < 256, "{runtime:?} {home:?}");
        let entry = output.routine_addresses.iter().find(|r| r.name == "Native").unwrap().address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        for w in [0x8041u16, 0xffff] {
            for address in [0x700, 0x710] {
                for (i, lane) in w.to_le_bytes().into_iter().enumerate() {
                    vm.bus_mut().ram_mut().write(address+i as u16, lane);
                }
            }
            vm = machine::call(vm, &mut NoHooks, entry, &0x5affu16.to_le_bytes());
            for (address,value) in [(0x702, w.wrapping_mul(8)), (0x704, w/8), (0x706, w%8),
                (0x708, w<<9), (0x70a, w>>9), (0x70c, 0), (0x712, w.wrapping_neg()), (0xa0, 0x5b00)] {
                assert_eq!(machine::bytes(&vm, address, 2), value.to_le_bytes(), "{runtime:?} {address:x}");
            }
            assert_eq!(machine::bytes(&vm, 0x715, 1), [0]);
        }
    }
}

#[atari_test::case]
fn fpp_products_preserve_homes_outside_the_package_workspace() {
    let source = "REAL a=$700,b=$706,out=$70c
        CARD FUNC Product(CARD keep) out=a*b RETURN(keep+1) PROC Main() RETURN";
    for runtime in atari_test::runtimes!(Runtime) {
        let output = arithmetic_output(source, runtime);
        let home = output.map.storage_symbols.iter().find(|s| s.name == "keep").unwrap();
        assert!(home.address + 1 < 0xd4, "{runtime:?} {home:?}");
        let entry = output.routine_addresses.iter().find(|r| r.name == "Product").unwrap().address;
        let (mut vm, profile) = support::vm_for(runtime);
        if runtime == Runtime::Standalone {
            vm.load_image_bytes(actionc_vm::ImageKind::Rom, "altirraos-xl.rom", actionc_vm::OS_ROM_BASE,
                std::fs::read(root().join("roms/altirraos-xl.rom")).unwrap()).unwrap();
        }
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        for (address, value) in [(0x700, 2), (0x706, 3)] {
            for (offset, byte) in [0x40, value, 0, 0, 0, 0].into_iter().enumerate() {
                vm.bus_mut().ram_mut().write(address + offset as u16, byte);
            }
        }
        vm = machine::call(vm, &mut NoHooks, entry, &0x91ffu16.to_le_bytes());
        assert_eq!(machine::bytes(&vm, 0x70c, 6), [0x40, 6, 0, 0, 0, 0]);
        assert_eq!(machine::bytes(&vm, 0xa0, 2), [0, 0x92]);
    }
}

#[atari_test::case]
fn standalone_sargs_keeps_reviewed_copy_buffers_observable() {
    let lf =
        std::fs::read_to_string(root().join("fixtures/runtime/bounded_call_pointer_retention.act"))
            .unwrap()
            .replace("\r\n", "\n");
    let crlf = lf.replace('\n', "\r\n");
    for (fixture, src, generic) in [
        (&lf, "$720", false),
        (&crlf, "$720", false),
        (&lf, "$81", true),
        (&lf, "$1FE", true),
        (&lf, "srcAddr", true),
    ] {
        let fixture = fixture.replace("\r\n", "\n");
        let (copy, _) = fixture.split_once("PROC ReadAcrossCopy").unwrap();
        let source = format!(
            "{copy}
             BYTE left=$720,right=$721 CARD srcAddr=$730
             PROC Receive(BYTE a,b,c,d,e) left=a right=e RETURN
             PROC Main() Receive(23,2,3,4,91) CopyBytes($740,{src},2) RETURN"
        );
        let runtime = Runtime::Standalone;
        let image = arithmetic_output(&source, runtime);
        assert_eq!(
            image
                .map
                .runtime_bindings
                .iter()
                .any(|b| b.helper == "SArgs"),
            generic,
            "{src}"
        );
        let main = image
            .routine_addresses
            .iter()
            .find(|r| r.name == "Main")
            .unwrap()
            .address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&image))
            .unwrap();
        vm.bus_mut()
            .ram_mut()
            .map(0x730, &0x720u16.to_le_bytes())
            .unwrap();
        vm = machine::call(vm, &mut NoHooks, main, &[]);
        assert_eq!(machine::bytes(&vm, 0x720, 2), [23, 91]);
        if matches!(src, "$720" | "srcAddr") {
            assert_eq!(machine::bytes(&vm, 0x740, 2), [23, 91]);
        }
    }
}

#[atari_test::case]
fn sargs_capture_inlines_and_preserves_all_five_bytes_across_fpp_multiply() {
    let source = "REAL left=$700,right=$706,product=$70C
        CARD first=$720,second=$722 BYTE last=$724
        PROC Receive(CARD a,b BYTE c)
          product=left*right
          first=a second=b last=c
        RETURN
        PROC Main() RETURN";
    for runtime in atari_test::runtimes!(Runtime) {
        let output = arithmetic_output(source, runtime);
        let bindings = &output.map.runtime_bindings;
        assert!(bindings.iter().any(|b| b.helper == "ATARI_FPP_FMULT"));
        assert!(!bindings.iter().any(|b| b.helper == "SArgs"), "{runtime:?}");
        let entry = output
            .routine_addresses
            .iter()
            .find(|r| r.name == "Receive")
            .unwrap()
            .address;
        let (mut vm, profile) = support::vm_for(runtime);
        if runtime == Runtime::Standalone {
            vm.load_bundled_altirra_os().unwrap();
        }
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output))
            .unwrap();
        let ram = vm.bus_mut().ram_mut();
        ram.map(0x700, &[0x40, 2, 0, 0, 0, 0]).unwrap();
        ram.map(0x706, &[0x40, 3, 0, 0, 0, 0]).unwrap();
        let args = [0x12, 0x34, 0x56, 0x78, 0x9a];
        vm = machine::call(vm, &mut NoHooks, entry, &args);
        assert_eq!(machine::bytes(&vm, 0x70c, 6), [0x40, 6, 0, 0, 0, 0]);
        assert_eq!(machine::bytes(&vm, 0x720, 5), args);
    }
}

#[atari_test::case]
fn reviewed_conversion_through_a_native_wrapper_preserves_a_live_home() {
    let ast = actionc::includes::load_program_with_includes(
        root().join("fixtures/runtime/reviewed_conversion_home.act"),
    )
    .unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap();
    let config = Mir6502Config {
        enable_small_leaf_inlining: false,
        ..Mir6502Config::optimized()
    };
    for runtime in atari_test::runtimes!(Runtime) {
        let output =
            mir6502::generate_output_with_config_and_runtime(&nir, 0x3000, &config, runtime)
                .unwrap();
        let home = output
            .map
            .storage_symbols
            .iter()
            .find(|s| {
                s.name == "keep"
                    && s.scope
                        == actionc::codegen::CodegenSymbolScope::Routine("HoldConverted".into())
            })
            .unwrap();
        assert!(
            home.address < 0xff && !(home.address..=home.address + 1).contains(&0xa0),
            "{runtime:?} {home:?}"
        );
        let entry = output
            .routine_addresses
            .iter()
            .find(|r| r.name == "HoldConverted")
            .unwrap()
            .address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output))
            .unwrap();
        for keep in [0x1200u16, 0x3401, 0x567f, 0x7880, 0xffff] {
            let [ch, hi] = keep.to_le_bytes();
            let expected = ch.wrapping_mul(2);
            vm.bus_mut().ram_mut().write(0x680, !expected);
            vm = machine::call(vm, &mut NoHooks, entry, &[ch, hi]);
            assert_eq!(vm.bus().ram().read(0x680), expected);
            assert_eq!(
                machine::bytes(&vm, 0xa0, 2),
                keep.wrapping_add(1).to_le_bytes()
            );
        }
    }
}

#[atari_test::case]
fn native_pointer_wrapper_writes_the_destination_and_preserves_a_caller_word() {
    let source = "BYTE result=$680
        PROC Draw(BYTE POINTER p BYTE n) p^=n RETURN
        PROC Forward(BYTE POINTER p BYTE n) Draw(p,n) RETURN
        PROC Paint(BYTE a,b,c BYTE POINTER dst) dst^=c RETURN
        CARD FUNC Hold(CARD keep)
          Forward($7100,BYTE(keep)) Paint(1,2,BYTE(keep RSH 8),$7101)
        RETURN(keep+1)
        PROC Main() result=Hold(result) RETURN";
    for runtime in atari_test::runtimes!(Runtime) {
        let output = arithmetic_output(source, runtime);
        let keep = output
            .map
            .storage_symbols
            .iter()
            .find(|s| {
                s.scope == actionc::codegen::CodegenSymbolScope::Routine("Hold".into())
                    && s.name == "keep"
            })
            .unwrap();
        assert!(keep.address < 255, "{runtime:?} {keep:?}");
        let entry = output
            .routine_addresses
            .iter()
            .find(|r| r.name == "Hold")
            .unwrap()
            .address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output))
            .unwrap();
        for word in [0x12ffu16, 0x8000, 0xffff] {
            let [lo, hi] = word.to_le_bytes();
            vm.bus_mut()
                .ram_mut()
                .map(0x70ff, &[0xa5, !lo, !hi, 0x5a])
                .unwrap();
            vm = machine::call(vm, &mut NoHooks, entry, &[lo, hi]);
            assert_eq!(machine::bytes(&vm, 0x70ff, 4), [0xa5, lo, hi, 0x5a]);
            assert_eq!(
                machine::bytes(&vm, 0xa0, 2),
                word.wrapping_add(1).to_le_bytes()
            );
        }
    }
}

#[atari_test::case]
fn caller_word_survives_reviewed_row_writes_across_a_loop() {
    let source = concat!(include_str!("../../../fixtures/runtime/reviewed_fixed_store.act"), "
        CARD ARRAY rows(2)=$700
        PROC Row(BYTE i) BYTE value value=i+3 Store(rows(i),value) RETURN
        CARD FUNC Hold(CARD keep)
          BYTE i
          FOR i=0 TO 1 DO Row(i) OD
        RETURN(keep+1)
        PROC Main() Hold(7) RETURN");
    for runtime in atari_test::runtimes!(Runtime) {
        let out = arithmetic_output(source, runtime);
        let keep = out.map.storage_symbols.iter().find(|s|
            s.scope == actionc::codegen::CodegenSymbolScope::Routine("Hold".into())
                && s.name == "keep").unwrap();
        assert!(keep.address < 255 && !(0x9f..=0xa1).contains(&keep.address), "{runtime:?} {keep:?}");
        let entry = out.routine_addresses.iter().find(|r| r.name == "Hold").unwrap().address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&out)).unwrap();
        vm.bus_mut().ram_mut().map(0x700, &[0xff, 0x71, 0x00, 0x72]).unwrap();
        for word in [0x12ffu16, 0xffff] {
            vm.bus_mut().ram_mut().map(0x71fe, &[0x5a; 4]).unwrap();
            vm = machine::call(vm, &mut NoHooks, entry, &word.to_le_bytes());
            assert_eq!(machine::bytes(&vm, 0x71fe, 4), [0x5a,3,4,0x5a]);
            assert_eq!(machine::bytes(&vm, 0xa0, 2), word.wrapping_add(1).to_le_bytes());
        }
    }
}

#[atari_test::case]
fn loop_locals_can_reuse_one_pool_byte_on_both_runtimes() {
    let reserves = (0xa0..=0xa3).chain(0xe0..=0xee)
        .map(|byte| format!("r{byte}=${byte:02X}")).collect::<Vec<_>>().join(",");
    let text = format!("BYTE {reserves} BYTE input=$700,out=$701
        PROC Run() BYTE first,second
          first=input WHILE first DO out==+first first==-1 OD
          second=input WHILE second DO out==+second second==-1 OD
        RETURN PROC Main() Run() RETURN");
    for runtime in atari_test::runtimes!(Runtime) {
        let output = arithmetic_output(&text, runtime);
        let locals: Vec<_> = output.map.storage_symbols.iter().filter(|symbol|
            symbol.scope == actionc::codegen::CodegenSymbolScope::Routine("Run".into())
            && matches!(symbol.name.as_str(), "first" | "second")).collect();
        assert_eq!(locals.len(), 2);
        assert!(locals.iter().all(|s| s.address == 0xef), "{runtime:?} {locals:?}");
        let entry = output.routine_addresses.iter().find(|r| r.name == "Run").unwrap().address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        for input in [1u8, 4, 0, 7] {
            vm.bus_mut().ram_mut().map(0x700, &[input, 0]).unwrap();
            vm = machine::call(vm, &mut NoHooks, entry, &[]);
            assert_eq!(vm.bus().ram().read(0x701), input * (input + 1));
        }
    }
}

#[atari_test::case]
fn dedicated_local_is_initialized_once_and_survives_between_calls() {
    use actionc_vm::{RunRequest, StopReason, VmRunner};
    let worker = format!("BYTE out=$701 PROC Next() BYTE saved=[7] {} RETURN ",
        "saved==+1 out=saved ".repeat(8));
    for runtime in atari_test::runtimes!(Runtime) {
        for (entry, closed) in [("PROC Main() DO Next() OD RETURN", true),
            ("PROC Main() Next() RETURN", false)] {
            let output = arithmetic_output(&format!("{worker}{entry}"), runtime);
            let saved = output.map.storage_symbols.iter().find(|s| s.name == "saved").unwrap().address;
            assert_eq!(saved < 256, closed, "{runtime:?} {saved:04X}");
            if !closed { continue; }
            let next = output.routine_addresses.iter().find(|r| r.name == "Next").unwrap().address;
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
            vm.bus_mut().ram_mut().write(saved, 0xcd);
            vm.set_pc(output.run_address);
            let result = VmRunner::new(vm).run_with_hooks(RunRequest {
                max_steps: 128, stop_after_pc: Some(next), history_len: 8,
            }, &mut NoHooks).unwrap();
            assert_eq!(result.stop_reason(), StopReason::PcReached { pc: next });
            let mut vm = result.into_vm();
            assert_eq!(vm.bus().ram().read(saved), 7);
            for expected in [15, 23, 31] {
                vm = machine::call(vm, &mut NoHooks, next, &[]);
                assert_eq!(vm.bus().ram().read(0x701), expected);
                assert_eq!(vm.bus().ram().read(saved), expected);
            }
        }
    }
}

#[atari_test::case]
fn ordinary_program_entry_local_uses_a_home_through_its_loop() {
    let source = "BYTE count=$700,out=$701 PROC Main() BYTE i
        i=count WHILE i DO out==+i i==-1 OD RETURN";
    for runtime in atari_test::runtimes!(Runtime) {
        let output = arithmetic_output(source, runtime);
        let home = output.map.storage_symbols.iter().find(|s| s.name == "i").unwrap();
        assert!(home.address < 256, "{runtime:?} {home:?}");
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        vm.bus_mut().ram_mut().map(0x700, &[4, 0]).unwrap();
        vm = machine::call(vm, &mut NoHooks, output.run_address, &[]);
        assert_eq!(vm.bus().ram().read(0x701), 10);
    }
}

#[test]
fn block_local_spill_values_survive_a_callee_that_overwrites_the_pool() {
    check_block_local_spill_values_survive_a_callee_that_overwrites_the_pool(Runtime::ActionCart);
}

#[atari_test::case]
fn standalone_direct_wide_call_preserves_the_callers_saved_byte() {
    use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, compile_file};

    // Check captures b and c at $A0/$A1 and receives d at $A3. Keep's
    // saved byte at $A2 must survive loading a different value into Y.
    let source = support::Source::new(
        "BYTE gate=$700,last=$701,observed=$702,result=$703,input=$704
         PROC Check(BYTE a,b,c,d)
           IF gate=0 THEN observed=d ELSE observed=b+c FI
         RETURN
         PROC Keep(BYTE saved) Check(1,2,gate,last) result=saved RETURN
         PROC Main() Keep(input) RETURN",
    );
    for goal in [OptimizationGoal::Size, OptimizationGoal::Balanced] {
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(Runtime::Standalone)
            .with_origin(0x3000)
            .with_optimization_goal(goal);
        let compiled = compile_file(&source.0, &options).unwrap();
        let (mut vm, profile) = support::vm_for(Runtime::Standalone);
        vm.load_atari_object_for_execution(profile, compiled.object_bytes()).unwrap();
        for (gate, saved, expected) in [(0, 0x55, 0x8c), (7, 0xfe, 9), (255, 0x31, 1)] {
            vm.bus_mut().ram_mut().map(0x700, &[gate, 0x8c, 0, 0, saved]).unwrap();
            vm = machine::call(vm, &mut NoHooks, compiled.run_address(), &[]);
            assert_eq!(machine::bytes(&vm, 0x702, 2), [expected, saved]);
        }
    }
}

#[atari_test::case]
fn standalone_local_spills_share_the_fpp_workspace_between_calls() {
    use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, compile_file};
    #[allow(dead_code)]
    #[path = "support/tn_symbols.rs"]
    mod symbols;

    // The first addition can use $E0/$E1. The second shift's result
    // must survive Compute loading the second REAL operand into FR1.
    let source = support::Source::new(
        "REAL left=$700,right=$706,product=$70C
         CARD a=$900,b=$902,first=$904,last=$906
         CARD FUNC Compute() product=left*right RETURN(5)
         PROC Main()
           first=(a RSH 3)+b
           last=(b RSH 3)+Compute()
         RETURN",
    );
    for goal in [OptimizationGoal::Size, OptimizationGoal::Balanced] {
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(Runtime::Standalone)
            .with_origin(0x3000)
            .with_optimization_goal(goal);
        let compiled = compile_file(&source.0, &options).unwrap();
        let entry = symbols::routine_address(&compiled.source_listing(), "Main");
        let (mut vm, profile) = support::vm_for(Runtime::Standalone);
        vm.load_bundled_altirra_os().unwrap();
        vm.load_atari_object_for_execution(profile, compiled.object_bytes()).unwrap();
        for (a, b) in [(0x1289u16, 0x80f7u16), (0xfffe, 0xffff)] {
            let ram = vm.bus_mut().ram_mut();
            ram.map(0x700, &[0x40, 2, 0, 0, 0, 0]).unwrap();
            ram.map(0x706, &[0x40, 3, 0, 0, 0, 0]).unwrap();
            ram.map(0x900, &a.to_le_bytes()).unwrap();
            ram.map(0x902, &b.to_le_bytes()).unwrap();
            vm = machine::call(vm, &mut NoHooks, entry, &[]);
            assert_eq!(machine::bytes(&vm, 0x70c, 6), [0x40, 6, 0, 0, 0, 0]);
            assert_eq!(machine::bytes(&vm, 0x904, 2), (a >> 3).wrapping_add(b).to_le_bytes());
            assert_eq!(machine::bytes(&vm, 0x906, 2), ((b >> 3) + 5).to_le_bytes());
        }
    }
}

#[atari_test::case]
fn standalone_block_local_spill_values_survive_a_callee_that_overwrites_the_pool() {
    check_block_local_spill_values_survive_a_callee_that_overwrites_the_pool(Runtime::Standalone);
}

fn check_block_local_spill_values_survive_a_callee_that_overwrites_the_pool(runtime: Runtime) {
    use actionc::compiler::{CompileMode, CompileOptions, compile_file};
    #[allow(dead_code)]
    #[path = "support/tn_symbols.rs"]
    mod symbols;

    let lf = include_str!("../../../fixtures/runtime/block_local_spill_calls.act")
        .replace("\r\n", "\n");
    let options = CompileOptions::for_mode(CompileMode::Mir6502)
        .with_runtime(runtime)
        .with_origin(0x3000);
    let mut expected_image = None;
    for source in [lf.clone(), lf.replace('\n', "\r\n")] {
        let file = support::Source::new(&source);
        let compiled = compile_file(&file.0, &options).unwrap();
        let image = compiled.object_bytes();
        assert_eq!(expected_image.get_or_insert_with(|| image.to_vec()), image);
        let listing = compiled.source_listing();
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, image).unwrap();
        for name in ["Dead", "Live"] {
            let entry = symbols::routine_address(&listing, name);
            for (a, b) in [(0u16, 0u16), (0x1289, 0x80f7), (0xfffe, 0xffff)] {
                let ram = vm.bus_mut().ram_mut();
                ram.map(0x900, &a.to_le_bytes()).unwrap();
                ram.map(0x902, &b.to_le_bytes()).unwrap();
                ram.map(0x904, &[0xcc; 4]).unwrap();
                vm = machine::call(vm, &mut NoHooks, entry, &[]);
                let first = (a >> 3).wrapping_add(b);
                let last = (b >> 3).wrapping_add(if name == "Dead" { a } else { 5 });
                assert_eq!(machine::bytes(&vm, 0x904, 2), first.to_le_bytes(), "{name}");
                assert_eq!(machine::bytes(&vm, 0x906, 2), last.to_le_bytes(), "{name}");
            }
        }
    }
}

#[atari_test::case]
fn sargs_entry_copies_unused_lanes_without_polling() {
    let source = support::Source::new(
        "BYTE out=$900
PROC Receive(BYTE a CARD b BYTE c,d) out=a+d RETURN
PROC Main() Receive(1,2,3,4) RETURN",
    );
    let loaded = actionc::includes::load_program_with_expanded_source(&source.0).unwrap();
    let model = actionc::semantic::analyze(&loaded.program).unwrap();
    let nir = actionc::nir::lower_program(&actionc::semantic::ir::lower_program(
        &loaded.program,
        &model,
    ));
    for runtime in atari_test::runtimes!(Runtime) {
        for origin in [0x3000, 0x41c7] {
            let mut generic_cycles = None;
            for (enabled, direct, unroll) in [
                (false, false, false),
                (true, false, false),
                (true, true, false),
                (true, false, true),
            ] {
                let config = Mir6502Config {
                    enable_small_leaf_inlining: false,
                    enable_sargs_specialization: enabled,
                    enable_direct_sargs: direct,
                    enable_unrolled_sargs: unroll,
                    initial_error_handler_exits: true,
                    ..Mir6502Config::optimized()
                };
                let output = mir6502::generate_output_with_config_and_runtime(
                    &nir, origin, &config, runtime,
                )
                .unwrap();
                let entry = output
                    .routine_addresses
                    .iter()
                    .find(|r| r.name == "Receive")
                    .unwrap()
                    .address;
                for key in [0, 1, 0xff] {
                    let (mut vm, profile) = support::vm_for(runtime);
                    vm.load_atari_object_for_execution(
                        profile,
                        &actionc::codegen::format_load_file(&output),
                    )
                    .unwrap();
                    let descriptor = machine::bytes(&vm, entry, 6);
                    let generated = enabled;
                    let base = if generated {
                        let code = machine::bytes(&vm, entry, 14);
                        if direct {
                            match code[0] {
                                0x85 => u16::from(code[1]),
                                0x8d => u16::from_le_bytes([code[1], code[2]]),
                                _ => panic!("invalid direct store {code:?}"),
                            }
                        } else if unroll {
                            assert_eq!(&code[6..8], &[0xa5, 0xa4]);
                            match code[8] {
                                0x85 => u16::from(code[9]) - 4,
                                0x8d => u16::from_le_bytes([code[9], code[10]]) - 4,
                                _ => panic!("invalid staged store {code:?}"),
                            }
                        } else {
                            assert_eq!(&code[8..12], &[0xb9, 0xa0, 0, 0x99]);
                            u16::from_le_bytes([code[12], code[13]])
                        }
                    } else {
                        assert_eq!(descriptor[0], 0x20);
                        assert_eq!(descriptor[5], 4);
                        u16::from_le_bytes([descriptor[3], descriptor[4]])
                    };
                    assert_eq!(
                        output
                            .map
                            .runtime_bindings
                            .iter()
                            .any(|b| b.helper == "SArgs"),
                        !generated
                    );
                    let extra = if base < 256 { 0 } else { 5 };
                    let resume = entry
                        + if !generated {
                            6
                        } else if direct {
                            16 + extra
                        } else if unroll {
                            28 + extra
                        } else {
                            17
                        };
                    let ram = vm.bus_mut().ram_mut();
                    ram.map(
                        0x600,
                        &[
                            0xa9,
                            1,
                            0xa2,
                            2,
                            0xa0,
                            3,
                            0x20,
                            entry as u8,
                            (entry >> 8) as u8,
                            0xea,
                        ],
                    )
                    .unwrap();
                    ram.map(0xa3, &[4, 5]).unwrap();
                    ram.map(base, &[0; 5]).unwrap();
                    ram.write(0x11, key);
                    ram.map(0x4cb, &[0x4c, 0x80, 7]).unwrap();
                    ram.map(0xa, &[0x80, 7]).unwrap();
                    vm.set_pc(0x600);
                    let sp = vm.cpu().registers().sp;
                    let mut writes = vec![];
                    let mut frame = vec![0; 5];
                    vm.bus_mut().add_watchpoint(0x11);
                    let end = resume;
                    let mut start = None;
                    for _ in 0..200 {
                        if vm.cpu().registers().pc == entry {
                            start = Some(vm.cpu().cycles());
                        }
                        if vm.cpu().registers().pc == end {
                            break;
                        }
                        vm.step_cpu().unwrap();
                        let now = machine::bytes(&vm, base, 5);
                        writes.extend((0..5).filter(|&i| now[i] != frame[i]));
                        frame = now;
                    }
                    let r = vm.cpu().registers();
                    assert_eq!(r.pc, end, "{runtime:?} key={key}");
                    assert_eq!(
                        writes,
                        if generated && direct {
                            [0, 1, 2, 4, 3]
                        } else {
                            [4, 3, 2, 1, 0]
                        }
                    );
                    assert_eq!(frame, [1, 2, 3, 4, 5]);
                    assert!(vm.bus().events().iter().all(|e| e.address != 0x11));
                    let cycles = vm.cpu().cycles() - start.unwrap();
                    if generated {
                        assert!(cycles < generic_cycles.unwrap());
                        let extra = u64::from(extra);
                        let fastest = if direct {
                            23 + extra
                        } else if unroll {
                            41 + extra
                        } else {
                            80
                        };
                        let page_cost = if direct || unroll { 0 } else { 4 };
                        assert!(
                            (fastest..=fastest + page_cost).contains(&cycles),
                            "{cycles}"
                        );
                    } else {
                        assert_eq!(*generic_cycles.get_or_insert(cycles), cycles);
                        assert!((154..=161).contains(&cycles), "{cycles}");
                    }
                    assert_eq!((r.x, r.y, r.sp), (2, 0xff, sp.wrapping_sub(2)));
                    assert_eq!(r.a, if generated && direct { 4 } else { 1 });
                    assert_eq!(r.status & 0x82, 0x80);
                    for _ in 0..60 {
                        if vm.cpu().registers().pc == 0x609 {
                            break;
                        }
                        vm.step_cpu().unwrap();
                    }
                    assert_eq!(vm.cpu().registers().pc, 0x609);
                    assert_eq!(machine::bytes(&vm, 0x900, 1), [6]);
                    assert_eq!(vm.cpu().registers().sp, sp);
                }
            }
        }
    }
}

#[atari_test::case]
fn sargs_joint_direct_entries_preserve_split_frames_and_the_returning_caller() {
    use mir6502::trace::{Mir6502Trace, TraceOptions};
    for blocked in [false, true] {
        let (declaration, observation) = if blocked {
            ("BYTE staged=$A1", "saved=staged")
        } else {
            ("", "saved=live")
        };
        let source = support::Source::new(&format!(
            "BYTE first=$900,second=$901,saved=$902,after=$903
{declaration}
PROC One(BYTE tag,unused CARD n BYTE last) first=tag+last RETURN
PROC Two(BYTE tag,unused CARD n BYTE last) second=n+last RETURN
BYTE FUNC Value() RETURN (first)
PROC Reader() first=Value()+1 RETURN
PROC Run(BYTE live)
 One(1,2,$0403,5) Two(6,7,$0908,10)
 {observation} Reader() after=live
RETURN
PROC Main() Run(42) RETURN"
        ));
        let loaded = actionc::includes::load_program_with_expanded_source(&source.0).unwrap();
        let model = actionc::semantic::analyze(&loaded.program).unwrap();
        let nir = actionc::nir::lower_program(&actionc::semantic::ir::lower_program(
            &loaded.program,
            &model,
        ));
        for runtime in atari_test::runtimes!(Runtime) {
            for zp in [false, true] {
                let mut staged = None;
                for (enabled, direct) in [(false, false), (true, false), (true, true)] {
                    let config = Mir6502Config {
                        enable_small_leaf_inlining: false,
                        enable_parameter_home_selection: zp,
                        enable_sargs_specialization: enabled,
                        enable_direct_sargs: direct,
                        initial_error_handler_exits: true,
                        ..Mir6502Config::optimized()
                    };
                    let mut trace = Mir6502Trace::new(TraceOptions::default());
                    let image = mir6502::generate_output_with_trace(
                        &nir, 0x3000, &config, runtime, &mut trace,
                    )
                    .unwrap();
                    let object = actionc::codegen::format_load_file(&image);
                    let events = trace.events();
                    let entries: Vec<_> =
                        events.iter().filter(|e| e.kind == "sargs-final").collect();
                    assert_eq!(entries.len(), 2);
                    if direct {
                        let outcome = if blocked { "staged" } else { "joint" };
                        assert!(
                            events
                                .iter()
                                .any(|e| e.kind == "sargs-direct" && e.data["outcome"] == outcome),
                            "{runtime:?} zp={zp} blocked={blocked} {entries:?}"
                        );
                        if blocked {
                            assert_eq!(staged.as_ref(), Some(&object));
                        }
                    } else if enabled {
                        staged = Some(object.clone());
                    }
                    let addr = |name| {
                        image
                            .routine_addresses
                            .iter()
                            .find(|r| r.name == name)
                            .unwrap()
                            .address
                    };
                    let (mut vm, profile) = support::vm_for(runtime);
                    vm.load_atari_object_for_execution(profile, &object)
                        .unwrap();
                    vm.bus_mut().ram_mut().map(0x8ff, &[0x5a; 6]).unwrap();
                    vm.bus_mut().ram_mut().write(0x11, 0);
                    vm.bus_mut().add_watchpoint(0x11);
                    for (name, args) in [("One", [1, 2, 3, 4, 5]), ("Two", [6, 7, 8, 9, 10])] {
                        let entry = addr(name);
                        let capture = entries.iter().find(|e| e.data["name"] == name).unwrap();
                        let form = capture.data["form"].as_str().unwrap();
                        assert_eq!(form == "direct", direct && !blocked);
                        assert_eq!(form == "generic", !enabled);
                        let code = machine::bytes(&vm, entry, 14);
                        let word = |i: usize| u16::from_le_bytes([code[i], code[i + 1]]);
                        let frame = match form {
                            "generic" => word(3),
                            "loop" => word(12),
                            "unrolled" if code[8] == 0x85 => u16::from(code[9]) - 4,
                            "unrolled" => word(9) - 4,
                            "direct" if code[0] == 0x85 => u16::from(code[1]),
                            "direct" => word(1),
                            _ => unreachable!(),
                        };
                        assert_eq!(frame < 256, zp, "{name} {form} {frame:04x}");
                        vm = machine::call(vm, &mut NoHooks, entry, &args);
                        assert_eq!(machine::bytes(&vm, frame, 5), args);
                    }
                    vm = machine::call(vm, &mut NoHooks, addr("Run"), &[42]);
                    assert_eq!(
                        machine::bytes(&vm, 0x8ff, 6),
                        [0x5a, 7, 18, if blocked { 7 } else { 42 }, 42, 0x5a]
                    );
                    assert!(vm.bus().events().iter().all(|e| e.address != 0x11));
                }
            }
        }
    }
}
