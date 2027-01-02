//! Independent result oracles for shared callee facts.
use actionc::{compiler::Runtime, mir6502::{self, Mir6502Config}};
use actionc_vm::{CompilerVm, VmRunHooks};
fn root() -> std::path::PathBuf { std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..") }
#[allow(dead_code)]
#[path = "support/tn_machine.rs"] mod machine;
#[allow(dead_code)]
#[path = "support/fixed_point.rs"] mod support;
struct Observe;
impl VmRunHooks for Observe { type Error = String; }

fn compile(source: &str, config: &Mir6502Config, runtime: Runtime) -> actionc::codegen::CodegenOutput {
    let file = support::Source::new(source);
    let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
    let model = actionc::semantic::analyze_with_options(&loaded.program, actionc::semantic::SemanticOptions::modern()).unwrap();
    let n = actionc::nir::optimize_program(&actionc::nir::lower_program(&actionc::semantic::ir::lower_program(&loaded.program, &model))).unwrap();
    mir6502::generate_output_with_config_and_runtime(&n, 0x3000, config, runtime).unwrap()
}
fn load(out: &actionc::codegen::CodegenOutput, runtime: Runtime) -> CompilerVm {
    let (mut vm, profile) = support::vm_for(runtime);
    vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(out)).unwrap();
    vm
}
fn entry(out: &actionc::codegen::CodegenOutput, name: &str) -> u16 {
    out.routine_addresses.iter().find(|r| r.name == name).unwrap().address
}

#[atari_test::case]
fn certified_assembly_leaf_homes_preserve_caller_values_and_observations() {
    let source = include_str!("../../../fixtures/runtime/certified_assembly_leaf_homes.act")
        .replace("\r\n", "\n");
    let optimized = Mir6502Config { enable_small_leaf_inlining: false, ..Mir6502Config::optimized() };
    let off = Mir6502Config { enable_acyclic_call_homes: false, ..optimized.clone() };
    for runtime in atari_test::runtimes!(Runtime) {
        let baseline = compile(&source, &off, runtime);
        let mut lf_image = None;
        for (config, crlf) in [(Mir6502Config::default(), false), (off.clone(), false),
            (optimized.clone(), false), (optimized.clone(), true)] {
            let text = if crlf { source.replace('\n', "\r\n") } else { source.clone() };
            let out = if config == off { baseline.clone() } else { compile(&text, &config, runtime) };
            if config == optimized {
                let image = actionc::codegen::format_load_file(&out);
                assert!(image.len() < actionc::codegen::format_load_file(&baseline).len());
                assert!(out.map.storage_symbols.iter().any(|s|
                    s.scope == actionc::codegen::CodegenSymbolScope::Routine("Hold".into())
                        && s.name == "keep" && s.address < 256 && s.size == 2));
                if crlf { assert_eq!(lf_image.as_ref(), Some(&image)); }
                else { lf_image = Some(image); }
            }
            let mut vm = load(&out, runtime);
            for keep in [0u16, 0x00ff, 0xff00, 0xffff] {
                for tag in [0u8, 1, 0x80, 0xff] {
                    vm.bus_mut().ram_mut().map(0x700, &[0xa5, 0x5a]).unwrap();
                    let mut args = keep.to_le_bytes().to_vec();
                    args.push(tag);
                    // The shared call helper asserts stack balance on return.
                    vm = machine::call(vm, &mut Observe, entry(&out, "Hold"), &args);
                    assert_eq!(machine::bytes(&vm, 0xa0, 2), keep.wrapping_add(u16::from(tag)).to_le_bytes(),
                        "{runtime:?} keep={keep:04x} tag={tag:02x} optimized={} CRLF={crlf}", config == optimized);
                    assert_eq!(machine::bytes(&vm, 0x680, 2), [7, tag]);
                    assert_eq!(machine::bytes(&vm, 0xac, 2), [7, 0x5a]);
                    assert_eq!(machine::bytes(&vm, 0x700, 2), [0xa5, 0x5a]);
                }
            }
        }
    }
}

#[atari_test::case]
fn callee_facts_pointer_parameters_return_bytes_and_words_without_losing_caller_state() {
    let source = "BYTE observedByte=$0680
        CARD observedWord=$0681
        BYTE FUNC FetchByte(BYTE POINTER p) RETURN(p^)
        CARD FUNC FetchWord(CARD POINTER p) RETURN(p^)
        CARD FUNC Hold(CARD keep BYTE POINTER p)
          BYTE b
          CARD w
          b=FetchByte(p)
          w=FetchWord(CARD POINTER(p))
          observedByte=b
          observedWord=w
        RETURN(keep+b+w)
        PROC Main() RETURN".replace("\r\n", "\n");
    let optimized = Mir6502Config {
        enable_small_leaf_inlining: false,
        ..Mir6502Config::optimized()
    };
    for runtime in atari_test::runtimes!(Runtime) {
        let mut lf_image = None;
        for (config, crlf) in [
            (Mir6502Config::default(), false),
            (optimized.clone(), false),
            (optimized.clone(), true),
        ] {
            let text = if crlf { source.replace('\n', "\r\n") } else { source.clone() };
            let out = compile(&text, &config, runtime);
            if config == optimized {
                let image = actionc::codegen::format_load_file(&out);
                if crlf { assert_eq!(lf_image.as_ref(), Some(&image)); }
                else { lf_image = Some(image); }
            }
            let mut vm = load(&out, runtime);
            for address in [0x0700u16, 0x07ff] {
                for value in [0u16, 0x00ff, 0x0100, 0xffff] {
                    for keep in [0u16, 0x00ff, 0xff00, 0xffff] {
                        for (i, byte) in value.to_le_bytes().into_iter().enumerate() {
                            vm.bus_mut().ram_mut().write(address + i as u16, byte);
                        }
                        let mut args = keep.to_le_bytes().to_vec();
                        args.extend(address.to_le_bytes());
                        vm = machine::call(vm, &mut Observe, entry(&out, "Hold"), &args);
                        let expected = keep.wrapping_add(value & 0xff).wrapping_add(value);
                        assert_eq!(machine::bytes(&vm, 0xa0, 2), expected.to_le_bytes(),
                            "{runtime:?} p={address:04x} value={value:04x} keep={keep:04x} optimized={} CRLF={crlf}",
                            config == optimized);
                        assert_eq!(machine::bytes(&vm, 0x680, 1), [value as u8]);
                        assert_eq!(machine::bytes(&vm, 0x681, 2), value.to_le_bytes());
                        assert_eq!(machine::bytes(&vm, address, 2), value.to_le_bytes());
                    }
                }
            }
        }
    }
}


#[atari_test::case]
fn callee_facts_global_state_reads_preserve_state_and_live_caller_values() {
    let optimized = Mir6502Config {
        enable_small_leaf_inlining: false,
        ..Mir6502Config::optimized()
    };
    // The VM call trampoline occupies $0600; keep the RAM control outside it.
    for address in [0xe8u16, 0x700] {
        let source = format!(
            "BYTE state=${address:04X}
             BYTE observed=$0680
             BYTE FUNC ReadState() RETURN(state)
             CARD FUNC Hold(CARD keep)
               BYTE value
               value=ReadState()
               observed=value
             RETURN(keep+value)
             PROC Main() RETURN"
        ).replace("\r\n", "\n");
        for runtime in atari_test::runtimes!(Runtime) {
            let mut lf_image = None;
            for (config, crlf) in [
                (Mir6502Config::default(), false),
                (optimized.clone(), false),
                (optimized.clone(), true),
            ] {
                let text = if crlf { source.replace('\n', "\r\n") } else { source.clone() };
                let out = compile(&text, &config, runtime);
                if config == optimized {
                    let image = actionc::codegen::format_load_file(&out);
                    if crlf { assert_eq!(lf_image.as_ref(), Some(&image)); }
                    else { lf_image = Some(image); }
                }
                let mut vm = load(&out, runtime);
                for state in [0u8, 0x81, 0xff] {
                    for keep in [0u16, 0x1234, 0xffff] {
                        vm.bus_mut().ram_mut().write(address, state);
                        vm = machine::call(vm, &mut Observe, entry(&out, "Hold"), &keep.to_le_bytes());
                        assert_eq!(machine::bytes(&vm, 0xa0, 2),
                            keep.wrapping_add(u16::from(state)).to_le_bytes(),
                            "{runtime:?} state@{address:04x}={state} keep={keep} optimized={} CRLF={crlf}",
                            config == optimized);
                        assert_eq!(machine::bytes(&vm, 0x680, 1), [state]);
                        assert_eq!(machine::bytes(&vm, address, 1), [state]);
                    }
                }
            }
        }
    }
}

#[test]
fn callee_facts_flags_store_only_entry_and_produced_result() {
    let lf = include_str!("../../../fixtures/runtime/callee_facts_flags.act").replace("\r\n", "\n");
    let mut optimized = None;
    for (config, source) in [(Mir6502Config::default(), lf.clone()),
        (Mir6502Config::optimized(), lf.clone()), (Mir6502Config::optimized(), lf.replace('\n', "\r\n"))] {
        let out = compile(&source, &config, Runtime::ActionCart);
        if config == Mir6502Config::optimized() {
            if let Some(old) = &optimized { assert_eq!(&out.bytes, old); } else { optimized = Some(out.bytes.clone()); }
        }
        let mut vm = load(&out, Runtime::ActionCart);
        vm = machine::call(vm, &mut Observe, entry(&out, "Check"), &[]);
        assert_eq!(machine::bytes(&vm, 0xa0, 1), [1]);
        assert_eq!(machine::bytes(&vm, 0xfe, 2), [128, 0]);
        for v in [0u8, 128, 1, 255] {
            vm = machine::call(vm, &mut Observe, entry(&out, "CheckProduced"), &[v]);
            assert_eq!(machine::bytes(&vm, 0xa0, 1), [u8::from(v & 127 == 0)]);
        }
    }
}

#[test]
fn callee_facts_machine_memory_keeps_indexed_reads_and_offset_stores() {
    let source = include_str!("../../../fixtures/runtime/callee_facts_memory.act");
    let out = compile(source, &Mir6502Config::optimized(), Runtime::ActionCart);
    let mut vm = load(&out, Runtime::ActionCart);
    vm.bus_mut().ram_mut().write(0x7080, 0x55);
    vm.bus_mut().ram_mut().write(0x7082, 0xaa);
    for (name, result) in [("CheckOffset", 42), ("CheckIndexed", 90)] {
        vm = machine::call(vm, &mut Observe, entry(&out, name), &[]);
        assert_eq!(machine::bytes(&vm, 0xa0, 1), [result]);
    }
    assert_eq!(machine::bytes(&vm, 0x7080, 3), [0x55, 42, 0xaa]);
    vm = machine::call(vm, &mut Observe, entry(&out, "Boundary"), &[]);
    assert_eq!(machine::bytes(&vm, 0xa0, 2), [0, 0x71]);
}

#[atari_test::case]
fn callee_facts_directional_reader_preserves_caller_and_pointee() {
    let optimized = Mir6502Config { enable_small_leaf_inlining: false, ..Mir6502Config::optimized() };
    for runtime in atari_test::runtimes!(Runtime) {
        for config in [Mir6502Config::default(), optimized.clone()] {
            let out = compile(include_str!("../../../fixtures/runtime/callee_facts_readers.act"), &config, runtime);
            let mut vm = load(&out, runtime);
            for base in [0x7000u16, 0x70ff] {
                vm.bus_mut().ram_mut().map(base, &[0x55, 0x81, 0xaa]).unwrap();
                for keep in [0u16, 0x1234, 0xffff] {
                    let args: Vec<_> = base.to_le_bytes().into_iter().chain(keep.to_le_bytes()).collect();
                    vm = machine::call(vm, &mut Observe, entry(&out, "KeepReader"), &args);
                    assert_eq!(machine::bytes(&vm, 0xa0, 2), keep.wrapping_add(0x81).to_le_bytes());
                    assert_eq!(machine::bytes(&vm, base, 3), [0x55, 0x81, 0xaa]);
                }
                vm = machine::call(vm, &mut Observe, entry(&out, "KeepWriter"), &[base as u8, (base >> 8) as u8, 0x34, 0x12]);
                assert_eq!(machine::bytes(&vm, 0xa0, 2), [0x34, 0x12]);
                assert_eq!(machine::bytes(&vm, base, 3), [0x55, 37, 0xaa]);
            }
            if config == optimized {
                for routine in ["KeepReader", "KeepWriter"] {
                    for parameter in ["p", "keep"] {
                        let scope = actionc::codegen::CodegenSymbolScope::Routine(routine.into());
                        let home = out.map.storage_symbols.iter().find(|s| {
                            s.scope == scope
                                && s.kind == actionc::codegen::CodegenSymbolKind::Parameter
                                && s.name == parameter
                        }).unwrap();
                        // Only keep is live across the call that writes through p.
                        assert_eq!(home.size, 2);
                        if routine == "KeepReader" || parameter == "p" {
                            assert!(home.address < 0xff, "{runtime:?}/{routine}/{parameter}");
                        } else {
                            assert!(home.address > 0xff, "{runtime:?}/{routine}/{parameter}");
                        }
                    }
                }
            }
        }
    }
}

#[atari_test::case]
fn callee_facts_compare_entry_ignores_incoming_flags_and_preserves_caller() {
    for runtime in atari_test::runtimes!(Runtime) {
        for config in [Mir6502Config::default(), Mir6502Config {
            enable_small_leaf_inlining: false, ..Mir6502Config::optimized()
        }] {
            let out = compile(include_str!("../../../fixtures/runtime/callee_facts_compare.act"), &config, runtime);
            let mut vm = load(&out, runtime);
            for (left, right) in [(0u8, 0u8), (1, 255), (255, 1), (128, 127)] {
                let expected = if left == right { 0 } else if left > right { 1 } else { 2 };
                vm.bus_mut().ram_mut().map(0x70ff, &[7, left, 0xa5]).unwrap();
                vm.bus_mut().ram_mut().map(0x72ff, &[9, right, 0x5a]).unwrap();
                vm = machine::call(vm, &mut Observe, entry(&out, "KeepCompare"), &[0xff, 0x70, 0xff, 0x72]);
                assert_eq!(machine::bytes(&vm, 0xa0, 2), (1007u16 + expected).to_le_bytes());
                let callee = entry(&out, "CompareHead");
                for mask in 0..16u8 {
                    let status = 0x20 | (mask & 3) | ((mask & 4) << 5) | ((mask & 8) << 3);
                    // Establish flags after A/X/Y, immediately before the call.
                    vm.bus_mut().ram_mut().map(0x740, &[
                        0xa9, status, 0x48, 0xa9, 0xff, 0xa2, 0x70, 0xa0, 0xff,
                        0x28, 0x20, callee as u8, (callee >> 8) as u8, 0x60,
                    ]).unwrap();
                    vm.bus_mut().ram_mut().write(0xa3, 0x72);
                    vm = machine::call(vm, &mut Observe, 0x740, &[]);
                    assert_eq!(machine::bytes(&vm, 0xa0, 1), [expected as u8]);
                }
                assert_eq!(machine::bytes(&vm, 0x70ff, 3), [7, left, 0xa5]);
                assert_eq!(machine::bytes(&vm, 0x72ff, 3), [9, right, 0x5a]);
            }
        }
    }
}

#[atari_test::case]
fn callee_facts_array_pointer_entry_preserves_caller_across_search() {
    for runtime in atari_test::runtimes!(Runtime) {
        for config in [Mir6502Config::default(), Mir6502Config {
            enable_small_leaf_inlining: false, ..Mir6502Config::optimized()
        }] {
            let out = compile(include_str!("../../../fixtures/runtime/callee_facts_array_entry.act"), &config, runtime);
            let mut vm = load(&out, runtime);
            for (buffer, needle, result) in [
                (vec![0, 0xa5, 0x5a, 0xcc], 42u8, 0u16),
                (vec![3, 17, 42, 99], 42, 2),
                (vec![3, 17, 42, 99], 128, 0),
                (vec![3, 17, 42, 99], 99, 3),
            ] {
                vm.bus_mut().ram_mut().map(0x70ff, &buffer).unwrap();
                vm.bus_mut().ram_mut().write(0x70fe, 0x55);
                vm.bus_mut().ram_mut().write(0x7103, 0xaa);
                vm = machine::call(vm, &mut Observe, entry(&out, "KeepLocate"), &[0xff, 0x70, needle]);
                assert_eq!(machine::bytes(&vm, 0xa0, 2), (1000 + u16::from(buffer[0]) + result).to_le_bytes());
                assert_eq!(machine::bytes(&vm, 0x70ff, buffer.len()), buffer);
                assert_eq!(machine::bytes(&vm, 0x70fe, 1), [0x55]);
                assert_eq!(machine::bytes(&vm, 0x7103, 1), [0xaa]);
            }
        }
    }
}

#[atari_test::case]
fn callee_facts_guaranteed_compare_definitions_match_emitted_carry_behavior() {
    let source = "BYTE input=$0680\nBYTE FUNC Rel()\nIF input>=40 THEN RETURN(1) FI RETURN(0)\nBYTE FUNC Zero()\nIF input=0 THEN RETURN(1) FI RETURN(0)\nPROC Main() RETURN\n";
    let optimized = Mir6502Config { enable_small_leaf_inlining: false, ..Mir6502Config::optimized() };
    for runtime in atari_test::runtimes!(Runtime) {
        let mut lf_image = None;
        for (config, crlf) in [(Mir6502Config::default(), false), (optimized.clone(), false), (optimized.clone(), true)] {
            // Both newline forms go through the real source loader.
            let out = compile(&if crlf { source.replace('\n', "\r\n") } else { source.to_owned() }, &config, runtime);
            if config == optimized {
                let image = actionc::codegen::format_load_file(&out);
                if crlf { assert_eq!(lf_image.as_ref(), Some(&image)); } else { lf_image = Some(image); }
            }
            let mut vm = load(&out, runtime);
            for name in ["Rel", "Zero"] {
                let range = out.map.routine_ranges.iter().find(|r| r.name == name).unwrap();
                let code = &out.bytes[usize::from(range.start - out.origin)..usize::from(range.end - out.origin)];
                let mut cursor = 0;
                let mut comparisons = vec![];
                loop {
                    // Bound the probe to the expected straight-line load/store
                    // and immediate-CMP recipe; reject unfamiliar instructions.
                    let len = match code[cursor] {
                        0x90 | 0xb0 | 0xf0 | 0xd0 | 0x30 | 0x10 | 0x70 | 0x50 => break,
                        0xad | 0x8d => 3, // LDA/STA absolute
                        0xa5 | 0x85 | 0xa9 => 2, // LDA/STA ZP; LDA immediate
                        0xc9 => { comparisons.push(code[cursor..cursor + 2].to_vec()); 2 }
                        opcode => panic!("unexpected comparison prefix opcode {opcode:02x}"),
                    };
                    cursor += len;
                }
                if name == "Rel" { assert_eq!(comparisons, vec![vec![0xc9, 40]]); }
                else { assert!(comparisons.is_empty(), "zero comparison should reuse LDA flags: {comparisons:?}"); }
                // Execute the exact generated prefix, then observe C using ADC.
                // No instruction in this appended observation initializes C.
                let mut prefix = code[..cursor].to_vec();
                prefix.extend([0xa9, 0, 0x69, 0, 0x8d, 0x81, 0x06, 0x60]);
                vm.bus_mut().ram_mut().map(0x780, &prefix).unwrap();
                for value in [0u8, 1, 39, 40, 41, 127, 128, 255] {
                    vm.bus_mut().ram_mut().write(0x680, value);
                    for mask in 0..16u8 {
                        let status = 0x20 | (mask & 3) | ((mask & 4) << 5) | ((mask & 8) << 3);
                        for target in [entry(&out, name), 0x780] {
                            vm.bus_mut().ram_mut().map(0x740, &[
                                0xa9, status, 0x48, 0x28, 0x20, target as u8, (target >> 8) as u8, 0x60,
                            ]).unwrap();
                            vm = machine::call(vm, &mut Observe, 0x740, &[]);
                            if target == 0x780 {
                                let carry = if name == "Rel" { u8::from(value >= 40) } else { mask & 1 };
                                assert_eq!(machine::bytes(&vm, 0x681, 1), [carry], "{name} value={value} flags={mask}");
                            } else {
                                let expected = if name == "Rel" { value >= 40 } else { value == 0 };
                                assert_eq!(machine::bytes(&vm, 0xa0, 1), [u8::from(expected)]);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[atari_test::case]
fn callee_facts_fixed_backing_writes_preserve_live_values_and_source_reservations() {
    let optimized = Mir6502Config { enable_small_leaf_inlining: false, ..Mir6502Config::optimized() };
    // $0600 holds the VM trampoline; use $0700 for the RAM control.
    for address in [0x700u16, 0xe8] {
        let source = format!("CARD state=${address:04X}
            CARD alias=state
            PROC Touch(CARD value) alias=value RETURN
            CARD FUNC Hold(CARD keep,newValue)
              CARD before
              before=state
              Touch(newValue)
            RETURN(keep+before+state)
            PROC Main() RETURN").replace("\r\n", "\n");
        for runtime in atari_test::runtimes!(Runtime) {
            let mut lf_image = None;
            for (config, crlf) in [(Mir6502Config::default(), false),
                (optimized.clone(), false), (optimized.clone(), true)] {
                let text = if crlf { source.replace('\n', "\r\n") } else { source.clone() };
                let out = compile(&text, &config, runtime);
                if config == optimized {
                    let image = actionc::codegen::format_load_file(&out);
                    if crlf { assert_eq!(lf_image.as_ref(), Some(&image)); }
                    else { lf_image = Some(image); }
                }
                for symbol in out.map.storage_symbols.iter().filter(|s| matches!(s.scope, actionc::codegen::CodegenSymbolScope::Routine(_))) {
                    assert!((0..symbol.size).all(|i| ![address, address + 1].contains(&(symbol.address + i))),
                        "source reservation overlapped by {symbol:?}");
                }
                let mut vm = load(&out, runtime);
                for before in [0u16, 0x80ff, 0xffff] {
                    for value in [0u16, 0x1234, 0xffff] {
                        for keep in [0u16, 0x55aa, 0xffff] {
                            for (i, byte) in before.to_le_bytes().into_iter().enumerate() {
                                vm.bus_mut().ram_mut().write(address + i as u16, byte);
                            }
                            let mut args = keep.to_le_bytes().to_vec();
                            args.extend(value.to_le_bytes());
                            vm = machine::call(vm, &mut Observe, entry(&out, "Hold"), &args);
                            assert_eq!(machine::bytes(&vm, 0xa0, 2), keep.wrapping_add(before).wrapping_add(value).to_le_bytes(),
                                "{runtime:?} state@{address:04x} before={before:04x} value={value:04x} keep={keep:04x} CRLF={crlf}");
                            assert_eq!(machine::bytes(&vm, address, 2), value.to_le_bytes());
                        }
                    }
                }
            }
        }
    }
}

#[atari_test::case]
fn callee_facts_directional_stores_keep_state_and_handle_aliasing() {
    let source = "CARD source=$0680
        PROC WriteByte(BYTE POINTER p BYTE value) p^=value RETURN
        PROC AddByte(BYTE POINTER p BYTE value) p^=p^+value RETURN
        PROC WriteSaved(CARD POINTER p) p^=source RETURN
        PROC Difference(CARD POINTER p CARD value) p^=source-value RETURN
        CARD FUNC Hold(CARD keep BYTE POINTER p BYTE value)
          WriteByte(p,value)
          AddByte(p,1)
        RETURN(keep)
        PROC Main() RETURN".replace("\r\n", "\n");
    let optimized = Mir6502Config { enable_small_leaf_inlining: false, ..Mir6502Config::optimized() };
    for runtime in atari_test::runtimes!(Runtime) {
        let mut lf_image = None;
        for (config, crlf) in [(Mir6502Config::default(), false), (optimized.clone(), false), (optimized.clone(), true)] {
            let text = if crlf { source.replace('\n', "\r\n") } else { source.clone() };
            let out = compile(&text, &config, runtime);
            if config == optimized {
                let image = actionc::codegen::format_load_file(&out);
                if crlf { assert_eq!(lf_image.as_ref(), Some(&image)); } else { lf_image = Some(image); }
            }
            let mut vm = load(&out, runtime);
            for address in [0x700u16, 0x7ff] {
                for value in [0u8, 1, 0x80, 0xff] {
                    for keep in [0u16, 0x80ff, 0xffff] {
                        vm.bus_mut().ram_mut().map(address - 1, &[0x55, 0xa5, 0xaa]).unwrap();
                        let mut args = keep.to_le_bytes().to_vec();
                        args.extend(address.to_le_bytes());
                        args.push(value);
                        vm = machine::call(vm, &mut Observe, entry(&out, "Hold"), &args);
                        assert_eq!(machine::bytes(&vm, 0xa0, 2), keep.to_le_bytes(),
                            "{runtime:?} value={value} keep={keep} CRLF={crlf}");
                        assert_eq!(machine::bytes(&vm, address - 1, 3), [0x55, value.wrapping_add(1), 0xaa]);
                    }
                }
            }
            // Include overlap with the direct source, in both lane positions.
            for address in [0x700u16, 0x7ff, 0x680, 0x681] {
                for value in [0u16, 0x80ff, 0xffff] {
                    vm.bus_mut().ram_mut().map(0x680, &value.to_le_bytes()).unwrap();
                    vm = machine::call(vm, &mut Observe, entry(&out, "WriteSaved"), &address.to_le_bytes());
                    assert_eq!(machine::bytes(&vm, address, 2), value.to_le_bytes(),
                        "{runtime:?} copy address={address:04x} value={value:04x} CRLF={crlf}");
                    for rhs in [0u16, 1, 0xff, 0xffff] {
                        vm.bus_mut().ram_mut().map(0x680, &value.to_le_bytes()).unwrap();
                        let args: Vec<_> = address.to_le_bytes().into_iter().chain(rhs.to_le_bytes()).collect();
                        vm = machine::call(vm, &mut Observe, entry(&out, "Difference"), &args);
                        assert_eq!(machine::bytes(&vm, address, 2), value.wrapping_sub(rhs).to_le_bytes(),
                            "{runtime:?} subtract address={address:04x} value={value:04x} rhs={rhs:04x} CRLF={crlf}");
                    }
                }
            }
        }
    }
}

#[atari_test::case]
fn leaf_loop_callers_recover_indices_and_keep_independent_result_reuse_standalone() {
    check_leaf_loop_callers_recover_indices_and_keep_independent_result_reuse(&[Runtime::Standalone]);
}

#[test]
fn leaf_loop_callers_recover_indices_and_keep_independent_result_reuse_cartridge() {
    check_leaf_loop_callers_recover_indices_and_keep_independent_result_reuse(&[Runtime::ActionCart]);
}

fn check_leaf_loop_callers_recover_indices_and_keep_independent_result_reuse(runtimes: &[Runtime]) {
    let source =
        include_str!("../../../fixtures/runtime/leaf_loop_callers.act").replace("\r\n", "\n");
    let values: Vec<_> = (0u8..=255).map(|i| i.wrapping_mul(17) ^ 0xa5).collect();
    for &runtime in runtimes {
        for zp in [false, true] {
            let config = Mir6502Config {
                enable_small_leaf_inlining: false,
                enable_parameter_home_selection: zp,
                enable_cross_call_home_selection: zp,
                ..Mir6502Config::optimized()
            };
            let out = compile(&source, &config, runtime);
            let code = |name: &str| {
                let r = out
                    .map
                    .routine_ranges
                    .iter()
                    .find(|r| r.name == name)
                    .unwrap();
                &out.bytes[usize::from(r.start - out.origin)..usize::from(r.end - out.origin)]
            };
            let after_call = |caller: &str, callee: &str| {
                let body = code(caller);
                let [lo, hi] = entry(&out, callee).to_le_bytes();
                let call = body
                    .windows(3)
                    .position(|w| w == [0x20, lo, hi])
                    .unwrap_or_else(|| panic!("{caller} missing JSR {callee}: {body:02x?}"));
                &body[call + 3..]
            };
            assert!(
                code("Copy8").windows(3).any(|w| w == [0xe8, 0xe0, 8]),
                "{:02x?}",
                code("Copy8")
            );
            assert!(
                code("CopyPage").windows(2).any(|w| w == [0xc8, 0xd0]),
                "{:02x?}",
                code("CopyPage")
            );
            // The independent function already returns its result in A.
            assert!(
                after_call("Saved", "Keep").starts_with(&[0x8d, 0x81, 0x06]),
                "{:02x?}",
                code("Saved")
            );
            for (wrapper, leaf) in [("Wrap8", "Copy8"), ("WrapPage", "CopyPage")] {
                let [lo, hi] = entry(&out, leaf).to_le_bytes();
                assert!(
                    code(wrapper)
                        .windows(3)
                        .any(|w| matches!(w[0], 0x20 | 0x4c) && w[1..] == [lo, hi])
                );
            }
            let mut vm = load(&out, runtime);
            vm.bus_mut().ram_mut().map(0x7000, &values).unwrap();
            vm.bus_mut().ram_mut().map(0x7200, &values).unwrap();
            for (caller, callee, copied, last) in [
                ("Direct8", "Copy8", 2..10, 8),
                ("Via8", "Wrap8", 2..10, 8),
                ("DirectPage", "CopyPage", 0..256, 255),
                ("ViaPage", "WrapPage", 0..256, 255),
                ("Saved", "Keep", 0..0, 4),
            ] {
                if caller != "Saved" {
                    assert!(
                        matches!(after_call(caller, callee)[0], 0xa4 | 0xac),
                        "{caller}: {:02x?}",
                        code(caller)
                    );
                }
                let mut expected = [0x5a; 256];
                expected[copied.clone()].copy_from_slice(&values[copied]);
                for index in [1u8, 37, 0x84, 0xfe] {
                    vm.bus_mut().ram_mut().map(0x7100, &[0x5a; 256]).unwrap();
                    vm = machine::call(vm, &mut Observe, entry(&out, caller), &[index]);
                    assert_eq!(
                        machine::bytes(&vm, 0x680, 2),
                        [values[index as usize].wrapping_mul(2), last],
                        "{caller}"
                    );
                    assert_eq!(machine::bytes(&vm, 0x7100, 256), expected);
                    assert_eq!(machine::bytes(&vm, 0x70ff, 1), [values[255]]);
                    assert_eq!(machine::bytes(&vm, 0x7200, 1), [values[0]]);
                }
            }
        }
    }
}

#[atari_test::case]
fn inline_public_byte_survives_caller_returns_and_callee_entry_reads() {
    for runtime in atari_test::runtimes!(Runtime) {
        for (next, expected) in [
            ("Tail() result=slot", None),
            ("Tail() Pass() result=slot", None),
            ("Tail() raw=ReadFirst()", None),
            ("Tail() Pass() slot=99 result=slot", Some(99)),
            ("IF raw=3 THEN Tail() ELSE Check() FI result=slot", None),
        ] {
            let source = format!(
                "BYTE raw=$600,result=$601,slot=$A0,other=$602
                BYTE FUNC Pick(BYTE x) IF x=3 THEN RETURN(3) FI RETURN(9)
                PROC Pass() other=2 RETURN
                BYTE FUNC ReadFirst() result=slot RETURN(5)
                PROC Check() IF Pick(raw)=3 THEN other=4 FI RETURN
                PROC Tail() Check() RETURN
                PROC Main() {next} RETURN"
            );
            for inline in [true, false] {
                let config = Mir6502Config {
                    enable_small_leaf_inlining: inline,
                    ..Mir6502Config::optimized()
                };
                let out = compile(&source, &config, runtime);
                let mut vm = load(&out, runtime);
                let start = entry(&out, "Main");
                vm.bus_mut()
                    .ram_mut()
                    .map(0x680, &[0x20, start as u8, (start >> 8) as u8, 0xea])
                    .unwrap();
                for x in 0..=u8::MAX {
                    vm.bus_mut().ram_mut().write(0x600, x);
                    vm.bus_mut().ram_mut().write(0x601, 0xcc);
                    vm.bus_mut().ram_mut().write(0xa0, 0xaa);
                    let sp = vm.cpu().registers().sp;
                    vm.set_pc(0x680);
                    for _ in 0..1000 {
                        if vm.cpu().registers().pc == 0x683 {
                            break;
                        }
                        vm.step_cpu().unwrap();
                    }
                    assert_eq!(vm.cpu().registers().pc, 0x683);
                    assert_eq!(vm.cpu().registers().sp, sp);
                    assert_eq!(
                        vm.bus().ram().read(0x601),
                        expected.unwrap_or(if x == 3 { 3 } else { 9 }),
                        "{runtime:?} inline={inline} {next} x={x}"
                    );
                }
            }
        }
    }
}
