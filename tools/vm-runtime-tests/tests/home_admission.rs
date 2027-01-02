//! Source-home admission through existing helper and address contracts.
use actionc::{compiler::Runtime, mir6502::{self, Mir6502Config}};
use actionc_vm::{AddressRange, BusAccess, CompilerVm, VmRunHooks};
fn root() -> std::path::PathBuf { std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..") }
#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
#[allow(dead_code)]
#[path = "support/tn_machine.rs"]
mod machine;
#[path = "home_admission/indexed.rs"]
mod indexed;
struct Observe;
impl VmRunHooks for Observe {
    type Error = String;
    fn before_step(&mut self, _: &mut CompilerVm) -> Result<(), String> { Ok(()) }
}
fn nir(text: &str) -> actionc::nir::NirProgram {
    let source = support::Source::new(text);
    let loaded = actionc::includes::load_compilation(&source.0, &Default::default()).unwrap();
    let model = actionc::semantic::analyze_compilation_with_options(&loaded, actionc::semantic::SemanticOptions::modern()).unwrap();
    actionc::nir::optimize_program(&actionc::nir::lower_program(&actionc::semantic::ir::lower_compilation(&loaded, &model))).unwrap()
}
fn config() -> Mir6502Config { Mir6502Config { enable_small_leaf_inlining:false,..Mir6502Config::optimized() } }
fn assert_zp(output: &actionc::codegen::CodegenOutput, routine: &str, name: &str) -> u16 {
    output.map.storage_symbols.iter().find(|s| matches!(&s.scope,
        actionc::codegen::CodegenSymbolScope::Routine(r) if r==routine) && s.name==name && s.address<256)
        .unwrap_or_else(|| panic!("missing {routine}.{name} ZP home: {:?}", output.map.storage_symbols)).address
}

fn lipsum_test_source(source: &str, stock_display: bool) -> String {
    let source = source.replace("\r\n", "\n");
    let graphics = "  SYS.Graphics(24)\n";
    assert_eq!(source.matches(graphics).count(), 1);
    let (module, end) = source.split_once("ENDMODULE").unwrap();
    assert!(end.trim().is_empty());
    let body = if stock_display {
        std::borrow::Cow::Borrowed(module)
    } else {
        std::borrow::Cow::Owned(module.replace(graphics, ""))
    };
    format!("{body}\nPROC Main()\n  Run()\nRETURN\nENDMODULE\n")
}

const SAVMSC: u16 = 0x0058;
const LIPSUM_TEXT: &[u8; 40] = b"Lorem ipsum dolor sit amet orci aliquam.";

#[derive(Default)]
struct NativeScreenOpen {
    opened: bool,
}

impl VmRunHooks for NativeScreenOpen {
    type Error = String;

    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), Self::Error> {
        let regs = vm.cpu().registers();
        if regs.pc == 0xE456 && regs.x == 0x60 && vm.bus().ram().read(0x03A2) == 3 {
            if self.opened {
                return Err("unexpected second screen open".into());
            }
            // Headless CIO skips screen allocation. Pass the S: OPEN auxiliary
            // bytes to AltirraOS ScreenOpen with JSR CIOV's return address.
            let ram = vm.bus_mut().ram_mut();
            let aux1 = ram.read(0x03AA);
            let aux2 = ram.read(0x03AB);
            ram.write(0x002A, aux1);
            ram.write(0x002B, aux2);
            vm.set_pc(0xF3F6);
            self.opened = true;
        }
        Ok(())
    }
}

fn lipsum_expected(vm: &CompilerVm, screen: u16) -> Vec<(u16, u8)> {
    let mut expected = Vec::new();
    for line in (0..24).rev() {
        for (column, &character) in LIPSUM_TEXT.iter().enumerate().rev() {
            let screen_code = if character < b'a' { character - b' ' } else { character };
            for glyph_row in (0..8).rev() {
                let address = screen + line * 320 + column as u16 + glyph_row * 40;
                let glyph = 0xE000 + u16::from(screen_code) * 8 + glyph_row;
                expected.push((address, vm.bus().os_rom().unwrap().read(glyph).unwrap()));
            }
        }
    }
    expected
}

struct LipsumWrites {
    poke: u16,
    screen_open: Option<NativeScreenOpen>,
    expected: Vec<(u16, u8)>,
    calls: usize,
}

impl VmRunHooks for LipsumWrites {
    type Error = String;

    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), Self::Error> {
        let regs = vm.cpu().registers();
        if let Some(screen_open) = &mut self.screen_open {
            screen_open.before_step(vm)?;
        }
        if regs.pc == self.poke {
            if self.expected.is_empty() {
                let screen = vm.bus().ram().read_word(SAVMSC);
                if self.screen_open.as_ref().is_some_and(|open| !open.opened || screen != 0x8150) {
                    return Err(format!("expected the ROM to allocate Graphics(24) at $8150, got ${screen:04X}"));
                }
                let end = screen.checked_add(7679)
                    .filter(|&end| screen >= 0x0100 && end < 0xd000)
                    .ok_or_else(|| format!("invalid stock screen at ${screen:04X}"))?;
                self.expected = lipsum_expected(vm, screen);
                // Graphics has completed and the first renderer write is next.
                vm.bus_mut().add_watch_range(AddressRange { start: screen, end });
            }
            let address = u16::from_le_bytes([regs.a, regs.x]);
            let index = self.calls + 1;
            let Some(&(expected, _)) = self.expected.get(self.calls) else {
                return Err(format!("extra Lipsum Poke {index} at ${address:04X}"));
            };
            if address != expected {
                return Err(format!(
                    "Lipsum Poke {index} used ${address:04X}, expected ${expected:04X}",
                ));
            }
            if index == self.expected.len() {
                // The last Poke draws the top row of the first letter at SAVMSC.
                let ram = vm.bus().ram();
                let screen = ram.read_word(SAVMSC);
                assert_eq!(ram.read(0xE0), 0); // glyphRow
                assert_eq!(ram.read(0xE1), 1); // textIndex
                assert_eq!(ram.read_word(0xE2), screen); // rowAddress
                assert_eq!(ram.read_word(0xE4), screen - 1); // destination
                assert_eq!(ram.read_word(0xE6), 0xE000 + u16::from(b'L' - b' ') * 8);
            }
            self.calls += 1;
        }
        Ok(())
    }
}

#[atari_test::case]
fn fixed_local_zp_lipsum_renders_all_glyphs_in_order() {
    check_lipsum(false);
}

#[atari_test::case]
fn lipsum_stock_graphics_renders_all_glyphs_in_order() {
    check_lipsum(true);
}

fn check_lipsum(stock_display: bool) {
    let source = include_str!("../../../samples/benchmarks/bench/lipsum.act");
    let isolated = lipsum_test_source(source, stock_display);
    assert_eq!(
        isolated,
        lipsum_test_source(&source.replace("\r\n", "\n").replace('\n', "\r\n"), stock_display),
    );
    let program = nir(&isolated);

    check_lipsum_at_origin(&program, stock_display, 0x3000);
    if stock_display {
        check_lipsum_at_origin(&program, stock_display, 0x41C7);
    }
}

fn check_lipsum_text_reads(
    program: &actionc::nir::NirProgram,
    output: &actionc::codegen::CodegenOutput,
) {
    use actionc::codegen::CodegenSymbolScope;
    let renderer = program.routines.iter()
        .find(|routine| routine.name.contains("WRITEGRAPHICS8")).unwrap();
    let scope = CodegenSymbolScope::Routine(renderer.name.clone());
    let text = &renderer.params[2].name;
    assert!(!output.map.storage_symbols.iter().any(|s| s.scope == scope && &s.name == text),
        "unused text parameter still occupies storage");
    let literal = program.statics.iter()
        .find(|s| s.image.bytes.first() == Some(&40) && s.image.bytes.len() == 41)
        .expect("counted renderer string");
    let address = output.map.storage_symbols.iter()
        .find(|s| s.name == literal.name).expect("relocated string symbol").address;
    let [lo, hi] = address.to_le_bytes();
    let range = output.map.routine_ranges.iter().find(|r| r.name == renderer.name).unwrap();
    let start = usize::from(range.start - output.origin);
    let end = usize::from(range.end - output.origin);
    let code = &output.bytes[start..end];
    assert!(code.windows(3).any(|bytes| bytes == [0xad, lo, hi]), "missing direct length read");
    assert!(code.windows(3).any(|bytes| matches!(bytes[0], 0xb9 | 0xbd) && bytes[1..] == [lo, hi]),
        "missing absolute indexed character read");
}

fn check_lipsum_at_origin(program: &actionc::nir::NirProgram, stock_display: bool, origin: u16) {
    const SCREEN: u16 = 0x6000;
    for runtime in atari_test::runtimes!(Runtime) {
        for enable_parameter_home_selection in [false, true] {
            let config = Mir6502Config {
                enable_parameter_home_selection,
                initial_error_handler_exits: stock_display,
                ..Mir6502Config::optimized()
            };
            let output = mir6502::generate_output_with_config_and_runtime(program, origin, &config, runtime)
                .unwrap_or_else(|errors| panic!("{runtime:?} at ${origin:04X}: {errors:?}"));
            check_lipsum_text_reads(program, &output);
            let poke = match runtime {
                Runtime::ActionCart => 0xA777,
                Runtime::Standalone => output
                    .routine_addresses
                    .iter()
                    .find(|routine| routine.name == "ACTION.RUNTIME.RESIDENT::Poke")
                    .unwrap()
                    .address,
            };
            let (mut vm, profile) = support::vm_for(runtime);
            if stock_display || runtime == Runtime::Standalone {
                vm.load_bundled_altirra_os().unwrap();
            }
            vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output))
                .unwrap();
            if stock_display && runtime == Runtime::ActionCart {
                vm.bus_mut().ram_mut().write_word(0x009b, 0x0500);
            }
            if !stock_display {
                vm.bus_mut().ram_mut().write_word(SAVMSC, SCREEN);
            }
            let mut hooks = LipsumWrites {
                poke,
                screen_open: stock_display.then(NativeScreenOpen::default),
                expected: Vec::new(),
                calls: 0,
            };
            let vm = machine::call(vm, &mut hooks, output.run_address, &[]);
            assert_eq!(hooks.calls, 7680, "{runtime:?}");
            if !stock_display {
                assert_eq!(hooks.expected[8].0, 0x7DFE);
            }
            let writes: Vec<_> = vm.bus().events().iter()
                .filter(|event| event.access == BusAccess::Write)
                .map(|event| (event.address, event.value))
                .collect();
            assert_eq!(writes.len(), hooks.expected.len(), "{runtime:?}");
            for (index, (actual, expected)) in writes.iter().zip(&hooks.expected).enumerate() {
                assert_eq!(actual, expected, "{runtime:?} framebuffer write {}", index + 1);
            }
        }
    }
}

#[atari_test::case]
fn plasma_matches_runtime_setup_and_updates_only_the_selected_display_list() {
    use actionc::codegen::CodegenSymbolScope;

    let program = nir(include_str!("../../../samples/demoscene/plasma.act"));
    let setup = nir(include_str!("../../../fixtures/runtime/plasma_startup.act"));
    let name = |part: &str| format!("M_PLASMA_{part}_");
    let check_homes = |output: &actionc::codegen::CodegenOutput, in_zp: bool| {
        for (part, count) in [("BUILDHUES", 3), ("FILLPAGE", 5), ("BUILDDLIST", 5)] {
            let prefix = name(part);
            let symbols: Vec<_> = output.map.storage_symbols.iter().filter(|s| {
                matches!(&s.scope, CodegenSymbolScope::Routine(r) if r.starts_with(&prefix))
            }).collect();
            assert_eq!(symbols.len(), count, "{part}");
            assert!(symbols.iter().all(|s| (s.address < 256) == in_zp), "{symbols:?}");
        }
    };
    for runtime in atari_test::runtimes!(Runtime) {
        let reference = mir6502::generate_output_with_config_and_runtime(
            &setup,
            0x3000,
            &Mir6502Config::optimized(),
            runtime,
        )
        .unwrap();
        check_homes(&reference, true);
        let (mut original, profile) = support::vm_for(runtime);
        original
            .load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&reference))
            .unwrap();
        let original = machine::call(original, &mut Observe, reference.run_address, &[]);

        let out = mir6502::generate_output_with_config_and_runtime(
            &program,
            0x3000,
            &Mir6502Config::optimized(),
            runtime,
        )
        .unwrap();
        let entry = |part: &str| {
            out.routine_addresses
                .iter()
                .find(|r| r.name.starts_with(&name(part)))
                .unwrap()
                .address
        };
        let inactive = out
            .map
            .storage_symbols
            .iter()
            .find(|symbol| {
                symbol.scope == CodegenSymbolScope::Global
                    && symbol.name.starts_with(&name("INACTIVEDLIST"))
            })
            .unwrap()
            .address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&out))
            .unwrap();
        // All six regions must be ready before the first instruction runs.
        for (base, size) in [
            (0x5000, 487), (0x5400, 487), (0x6000, 256),
            (0x6100, 256), (0x6200, 256), (0x6400, 256),
        ] {
            assert_eq!(
                machine::bytes(&vm, base, size),
                machine::bytes(&original, base, size),
                "{runtime:?} at ${base:04X}"
            );
        }
        let mut vm = machine::call(vm, &mut Observe, entry("INITPLASMA"), &[]);
        let mut flat_list = vec![0x70; 4];
        flat_list.extend((0..160).flat_map(|_| [0x4f, 0, 0x60]));
        for (base, next) in [(0x5000u16, 0x54), (0x5400, 0x50)] {
            assert_eq!(
                machine::bytes(&vm, base, flat_list.len()),
                flat_list,
                "{runtime:?}"
            );
            assert_eq!(
                machine::bytes(&vm, base + 484, 3),
                [0x41, 0, next],
                "{runtime:?}"
            );
        }
        for (page, base, other) in [(0x54, 0x5400, 0x5000), (0x22, 0x5000, 0x5400)] {
            let wave: Vec<u8> = (0..160).map(|row| (row as u8).wrapping_mul(page)).collect();
            let unchanged = machine::bytes(&vm, other, 487);
            let ram = vm.bus_mut().ram_mut();
            ram.write(inactive + 1, page);
            ram.map(0x6301, &wave).unwrap();
            vm = machine::call(vm, &mut Observe, entry("APPLYWAVE"), &[]);
            let mut expected = vec![0x70; 4];
            expected.extend(
                wave.into_iter()
                    .flat_map(|n| [0x4f, n >> 3, 0x60 + ((n >> 2) & 1)]),
            );
            assert_eq!(
                machine::bytes(&vm, base, expected.len()),
                expected,
                "{runtime:?}"
            );
            assert_eq!(
                machine::bytes(&vm, base + 484, 3),
                [0x41, 0, (other >> 8) as u8],
                "{runtime:?}"
            );
            assert_eq!(machine::bytes(&vm, other, 487), unchanged, "{runtime:?}");
        }
    }

    // The reference uses absolute views, so its code can overlap the patched
    // store's destination at $5005. The demo's AT segments forbid this.
    let overlap = mir6502::generate_output_with_config_and_runtime(
        &setup, 0x4f80, &Mir6502Config::optimized(), Runtime::Standalone,
    ).unwrap();
    check_homes(&overlap, false);
}

#[atari_test::case]
fn reviewed_pm_move_keeps_zp_homes_and_rotates_player_and_missile_buffers() {
    use actionc::codegen::CodegenSymbolScope;
    use actionc_vm::BusAccess;

    let mut source =
        std::fs::read_to_string(root().join("samples/toolkit/modern/PMG.ACT")).unwrap();
    source.push_str("\nPROC Main() PMMove(0,0,0) RETURN\n");
    let program = nir(&source);

    for runtime in atari_test::runtimes!(Runtime) {
        let output =
            mir6502::generate_output_with_config_and_runtime(&program, 0x3000, &config(), runtime)
                .unwrap();
        for name in ["n", "x", "y", "deltaY"] {
            assert_zp(&output, "PMMove", name);
        }
        for name in ["PlPtr", "temp", "plLength", "yOffset", "mask1", "mask2"] {
            let storage = output
                .map
                .storage_symbols
                .iter()
                .find(|symbol| {
                    symbol.scope == CodegenSymbolScope::Routine("PMMove".into())
                        && symbol.name.eq_ignore_ascii_case(name)
                })
                .unwrap();
            assert!(storage.address >= 256, "{runtime:?} PMMove.{name}");
        }
        let global = |name: &str| {
            output
                .map
                .storage_symbols
                .iter()
                .find(|symbol| {
                    symbol.scope == CodegenSymbolScope::Global
                        && symbol.name.eq_ignore_ascii_case(name)
                })
                .unwrap()
                .address
        };
        let mode_address = global("PM_Mode");
        let base_address = global("PM_BaseAdr");
        let entry = output
            .routine_addresses
            .iter()
            .find(|routine| routine.name == "PMMove")
            .unwrap()
            .address;

        for (mode, length, waste) in [(1, 256, 768), (2, 128, 384)] {
            for (object, bank, mask) in [(0, 1, 0xff), (5, 0, 0x0c)] {
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(
                    profile,
                    &actionc::codegen::format_load_file(&output),
                )
                .unwrap();
                let base = 0x8000;
                let buffer = base + waste + bank * length;
                let hpos = 0xd000 + u16::from(object);
                let initial: Vec<u8> = (0..length)
                    .map(|row| (row as u8).wrapping_mul(47))
                    .collect();
                let ram = vm.bus_mut().ram_mut();
                ram.write(mode_address, mode);
                ram.write_word(base_address, base);
                ram.map(buffer, &initial).unwrap();
                ram.write(buffer - 1, 0x59);
                ram.write(buffer + length, 0xa6);
                vm.bus_mut().add_watchpoint(hpos);

                for (x, y) in [(27, 5), (55, 2)] {
                    vm = machine::call(vm, &mut Observe, entry, &[object, x, y]);
                    let mut expected = initial.clone();
                    expected.rotate_right(usize::from(y));
                    for (byte, original) in expected.iter_mut().zip(&initial) {
                        *byte = (*byte & mask) | (original & !mask);
                    }
                    assert_eq!(
                        machine::bytes(&vm, buffer, usize::from(length)),
                        expected,
                        "{runtime:?} mode={mode} object={object} y={y}"
                    );
                    assert_eq!(machine::bytes(&vm, buffer - 1, 1), [0x59]);
                    assert_eq!(machine::bytes(&vm, buffer + length, 1), [0xa6]);
                    let write = vm
                        .bus()
                        .events()
                        .iter()
                        .rev()
                        .find(|event| event.address == hpos && event.access == BusAccess::Write)
                        .unwrap();
                    assert_eq!(write.value, x);
                }
            }
        }
    }
}

#[atari_test::case]
fn indexed_pointer_cell_writes_preserve_live_homes_and_reject_overlap() {
    use actionc::codegen::{CodegenOutput, CodegenSymbolScope};

    let source = |base: &str| {
        format!(
            r#"
CARD ARRAY data(300), ptr
BYTE seen=$0900, next=$0901, last=$0902
PROC Write(CARD i)
  ptr(i)=$432A
RETURN
PROC Relay(CARD i)
  Write(i)
RETURN
PROC Runner(BYTE keep)
  ptr={base}
  Relay(128)
  seen=keep next=keep+1 last=keep+2
RETURN
PROC Main() Runner(31) RETURN"#
        )
    };
    for runtime in atari_test::runtimes!(Runtime) {
        let cfg = Mir6502Config {
            enable_parameter_argument_handoff: false,
            ..config()
        };
        let build = |src: &str, cfg: &Mir6502Config| {
            mir6502::generate_output_with_config_and_runtime(&nir(src), 0x3000, cfg, runtime)
                .unwrap()
        };
        let home = |out: &CodegenOutput| {
            out.map
                .storage_symbols
                .iter()
                .find(|s| {
                    s.scope == CodegenSymbolScope::Routine("Runner".into()) && s.name == "keep"
                })
                .unwrap()
                .address
        };
        let check = |output: &CodegenOutput, result: &[u8]| {
            let entry = output
                .routine_addresses
                .iter()
                .find(|r| r.name == "Runner")
                .unwrap()
                .address;
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(
                profile,
                &actionc::codegen::format_load_file(output),
            )
            .unwrap();
            let vm = machine::call(vm, &mut Observe, entry, &[31]);
            assert_eq!(machine::bytes(&vm, 0x0900, 3), result, "{runtime:?}");
            vm
        };

        let ordinary = build(&source("data"), &cfg);
        let resident = assert_zp(&ordinary, "Runner", "keep");
        let data = ordinary
            .map
            .storage_symbols
            .iter()
            .find(|s| s.name == "data")
            .unwrap()
            .address;
        let vm = check(&ordinary, &[31, 32, 33]);
        assert_eq!(machine::bytes(&vm, data + 256, 2), [0x2a, 0x43]);

        // The low lane is disjoint from the original candidate. The high lane
        // must still exclude it from placement.
        let base = resident.wrapping_sub(257);
        let overlap = build(&source(&format!("${base:04X}")), &cfg);
        assert!(
            !(resident - 1..=resident).contains(&home(&overlap)),
            "{runtime:?}"
        );
        let vm = check(&overlap, &[31, 32, 33]);
        assert_eq!(machine::bytes(&vm, resident - 1, 2), [0x2a, 0x43]);

        let wrapped = build(&source("$FEFF"), &cfg);
        let vm = check(&wrapped, &[31, 32, 33]);
        assert_eq!(machine::bytes(&vm, 0, 1), [0x43]);

        let baseline = Mir6502Config {
            enable_cross_call_home_selection: false,
            ..cfg.clone()
        };
        let inline = home(&build(&source("$3000"), &baseline));
        let base = inline.wrapping_sub(257);
        let observed = source(&format!("${base:04X}"));
        let old = build(&observed, &baseline);
        let new = build(&observed, &cfg);
        assert_eq!(home(&old), inline);
        assert_eq!(home(&new), inline, "{runtime:?}");
        check(&new, &[0x43, 0x44, 0x45]);
    }
}

#[atari_test::case]
fn indexed_write_calls_in_distinct_blocks_use_their_own_indices() {
    let source = |base: u16| {
        format!(
            r#"
BYTE ARRAY ptr
BYTE seen=$0900, next=$0901, last=$0902, choose=$0903
PROC Write(CARD i)
  ptr(i)=$2A
RETURN
PROC Runner(BYTE keep)
  ptr=${base:04X}
  IF choose THEN
    Write(3)
  ELSE
    Write(5)
  FI
  seen=keep next=keep+1 last=keep+2
RETURN
PROC Main() Runner(31) RETURN"#
        )
    };
    for runtime in atari_test::runtimes!(Runtime) {
        let cfg = Mir6502Config {
            enable_parameter_argument_handoff: false,
            ..config()
        };
        let build = |base| {
            mir6502::generate_output_with_config_and_runtime(
                &nir(&source(base)),
                0x3000,
                &cfg,
                runtime,
            )
            .unwrap()
        };
        let disjoint = build(0x7000);
        let home = assert_zp(&disjoint, "Runner", "keep");
        let alias_base = home - 5;
        let overlap = build(alias_base);
        assert_ne!(
            overlap
                .map
                .storage_symbols
                .iter()
                .find(|s| s.name == "keep")
                .unwrap()
                .address,
            home,
            "{runtime:?}"
        );
        for (out, base) in [(&disjoint, 0x7000), (&overlap, alias_base)] {
            let code = actionc::codegen::format_load_file(out);
            let entry = out
                .routine_addresses
                .iter()
                .find(|r| r.name == "Runner")
                .unwrap()
                .address;
            for (choose, index) in [(1, 3), (0, 5)] {
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, &code).unwrap();
                vm.bus_mut().ram_mut().write(0x0903, choose);
                let vm = machine::call(vm, &mut Observe, entry, &[31]);
                assert_eq!(machine::bytes(&vm, 0x0900, 3), [31, 32, 33], "{runtime:?}");
                assert_eq!(machine::bytes(&vm, base + index, 1), [0x2a], "{runtime:?}");
            }
        }
    }
}

#[atari_test::case]
fn indexed_pointer_read_protects_the_original_inline_home() {
    use actionc::codegen::CodegenOutput;

    let source = |base: u16| {
        format!(
            r#"
BYTE ARRAY ptr
BYTE observed=$0900, seen=$0901, next=$0902, last=$0903
CARD POINTER savedI=$0904, savedJ=$0906
PROC ReadWrite(CARD i,j)
  savedI=@i savedJ=@j
  observed=ptr(i)
  ptr(j)=$2A
RETURN
PROC Runner(BYTE keep)
  ptr=${base:04X}
  ReadWrite(0,$4000)
  seen=keep next=keep+1 last=keep+2
RETURN
PROC Main() Runner(31) RETURN"#
        )
    };
    for runtime in atari_test::runtimes!(Runtime) {
        let cfg = Mir6502Config {
            enable_parameter_argument_handoff: false,
            ..config()
        };
        let baseline = Mir6502Config {
            enable_cross_call_home_selection: false,
            ..cfg.clone()
        };
        let build = |base, cfg: &Mir6502Config| {
            mir6502::generate_output_with_config_and_runtime(
                &nir(&source(base)),
                0x3000,
                cfg,
                runtime,
            )
            .unwrap()
        };
        let home = |out: &CodegenOutput| {
            out.map
                .storage_symbols
                .iter()
                .find(|s| s.name == "keep")
                .unwrap()
                .address
        };
        assert_zp(&build(0x3000, &cfg), "Runner", "keep");
        let inline = home(&build(0x3000, &baseline));
        assert_eq!(home(&build(inline, &baseline)), inline);
        let selected = build(inline, &cfg);
        assert_eq!(home(&selected), inline, "{runtime:?}");
        let entry = selected
            .routine_addresses
            .iter()
            .find(|r| r.name == "Runner")
            .unwrap()
            .address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&selected))
            .unwrap();
        let vm = machine::call(vm, &mut Observe, entry, &[31]);
        assert_eq!(
            machine::bytes(&vm, 0x0900, 4),
            [31, 31, 32, 33],
            "{runtime:?}"
        );
        assert_eq!(
            machine::bytes(&vm, inline + 0x4000, 1),
            [0x2a],
            "{runtime:?}"
        );
    }
}

#[atari_test::case]
fn indexed_store_reloads_the_pointer_after_an_aliasing_write() {
    let program = nir("BYTE POINTER ptr=$0700
BYTE seen=$0900, next=$0901, last=$0902
PROC Write(CARD i,j)
  ptr(i)=$20
  ptr(j)=$55
RETURN
PROC Runner(BYTE keep)
  ptr=$0700
  Write(0,1)
  seen=keep next=keep+1 last=keep+2
RETURN
PROC Main() Runner(31) RETURN");
    for runtime in atari_test::runtimes!(Runtime) {
        let cfg = Mir6502Config {
            enable_parameter_argument_handoff: false,
            ..config()
        };
        let out = mir6502::generate_output_with_config_and_runtime(&program, 0x3000, &cfg, runtime)
            .unwrap();
        let keep = out
            .map
            .storage_symbols
            .iter()
            .find(|s| s.name == "keep")
            .unwrap();
        assert!(keep.address >= 256, "{runtime:?}");
        let entry = out
            .routine_addresses
            .iter()
            .find(|r| r.name == "Runner")
            .unwrap()
            .address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&out))
            .unwrap();
        let vm = machine::call(vm, &mut Observe, entry, &[31]);
        assert_eq!(machine::bytes(&vm, 0x0700, 2), [0x20, 0x07], "{runtime:?}");
        assert_eq!(machine::bytes(&vm, 0x0721, 1), [0x55], "{runtime:?}");
        assert_eq!(machine::bytes(&vm, 0x0900, 3), [31, 32, 33], "{runtime:?}");
    }
}

#[atari_test::case]
fn caller_keeps_a_live_home_across_reviewed_inline_buffer_writes() {
    let source = "BYTE ticks=$0900, seen=$0901, plusOne=$0902, plusTwo=$0903
CARD input=$0710
PROC Tick() ticks==+1 RETURN
PROC Work()
  BYTE POINTER p
  Tick()
  p=$7000
  ASM OPAQUE
  ;@actionc reviewed-block-6502 c032fc59d9f21fe0 clobbers A Y
  ;@actionc writes-through p[0..15]
    lda.a p
    sta.z $A0
    lda.a p+1
    sta.z $A1
    ldy #15
    lda #42
  loop:
    sta ($A0),y
    dey
    bpl loop
  ENDASM
RETURN
PROC Runner(BYTE keep)
  Work()
  seen=keep
  plusOne=keep+1
  plusTwo=keep+2
RETURN
PROC Main() Runner(31) RETURN";
    for runtime in atari_test::runtimes!(Runtime) {
        let build = |text: &str| {
            mir6502::generate_output_with_config_and_runtime(&nir(text), 0x3000, &config(), runtime)
                .unwrap()
        };
        let disjoint = build(source);
        let resident = assert_zp(&disjoint, "Runner", "keep");
        let overlap = build(&source.replace("$7000", &format!("${resident:04X}")));
        let unknown = build(&source.replace("p=$7000", "p=input"));
        let redirected = build(&source.replace("p=$7000", "p=$009F"));
        let image_alias = build(&source.replace("p=$7000", "p=$3000"));
        let stale = build(&source.replace("lda #42", "lda #43"));
        let keep_address = |output: &actionc::codegen::CodegenOutput| {
            output.map.storage_symbols.iter().find(|s| s.name == "keep").unwrap().address
        };
        assert!(!(resident..resident + 16).contains(&keep_address(&overlap)), "{runtime:?}");
        for output in [&unknown, &redirected, &image_alias, &stale] {
            assert!(keep_address(output) >= 256, "{runtime:?}");
        }
        for (output, buffer, value) in [
            (&disjoint, 0x7000, 42),
            (&overlap, resident, 42),
            (&unknown, 0x7100, 42),
            (&stale, 0x7000, 43),
        ] {
            let entry = output.routine_addresses.iter().find(|r| r.name == "Runner").unwrap().address;
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(output)).unwrap();
            vm.bus_mut().ram_mut().write_word(0x0710, 0x7100);
            let vm = machine::call(vm, &mut Observe, entry, &[31]);
            assert_eq!(machine::bytes(&vm, 0x0900, 4), [1, 31, 32, 33], "{runtime:?}");
            assert_eq!(machine::bytes(&vm, buffer, 16), [value; 16], "{runtime:?}");
        }
    }
}

#[atari_test::case]
fn callers_keep_live_arguments_when_a_word_home_displaces_callee_scratch() {
    let program = nir("BYTE mode=$730 CARD base=$732,answer=$734 BYTE seenLeft=$736,seenRight=$737
        CARD ARRAY bias=[0 768 384],stride=[0 256 128]
        CARD FUNC Lookup(BYTE n)
          CARD address,offset
          n==&7
          IF n>=4 THEN n=0 ELSE n==+1 FI
          address=base+bias(mode)
          offset=n*stride(mode)
          address=address+offset
        RETURN(address)
        PROC Observe(BYTE n,left,right)
          answer=Lookup(n)
          seenLeft=left seenRight=right
        RETURN
        PROC Main() Observe(3,67,201) RETURN");
    for runtime in atari_test::runtimes!(Runtime) {
        let output = mir6502::generate_output_with_config_and_runtime(&program, 0x3000, &config(), runtime).unwrap();
        for (routine, name) in [("Lookup", "address"), ("Lookup", "offset"), ("Observe", "left"), ("Observe", "right")] {
            assert_zp(&output, routine, name);
        }
        let entry = output.routine_addresses.iter().find(|r| r.name == "Observe").unwrap().address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        for (mode, stride) in [(1u8, 256u16), (2, 128)] {
            for (index, base) in [(0u8, 0x12ffu16), (3, 0xff00), (4, 0x8081), (0xff, 0)] {
                vm.bus_mut().ram_mut().write(0x730, mode);
                vm.bus_mut().ram_mut().map(0x732, &base.to_le_bytes()).unwrap();
                let left = index ^ 0xa5;
                let right = index ^ 0x5a;
                vm = machine::call(vm, &mut Observe, entry, &[index, left, right]);
                let bank = if index & 7 < 4 { u16::from(index & 7) + 1 } else { 0 };
                let expected = base.wrapping_add((3 + bank) * stride);
                assert_eq!(machine::bytes(&vm, 0x734, 2), expected.to_le_bytes());
                assert_eq!(machine::bytes(&vm, 0x736, 2), [left, right]);
            }
        }
    }
}

#[atari_test::case]
fn fixed_indexed_color_store_uses_disjoint_leaf_homes_in_both_runtimes() {
    let n = nir("PROC Paint(BYTE n,hue,lum)
        BYTE ARRAY colors(4)=$02C0
        n==&3 colors(n)=(hue LSH 4) % (lum & $0F) RETURN
        PROC Observe() [ $AD $A0 $00 $85 $A1 ] RETURN
        PROC Main() Paint(0,1,2) Observe() RETURN");
    // Exercise leaf selection on its own. The machine routine observes $A0 and $A1.
    let config = Mir6502Config { enable_cross_call_home_selection: false, ..config() };
    for runtime in atari_test::runtimes!(Runtime) {
        let output = mir6502::generate_output_with_config_and_runtime(&n, 0x3000, &config, runtime).unwrap();
        for name in ["n", "hue", "lum"] {
            assert!(![0xa0, 0xa1].contains(&assert_zp(&output, "Paint", name)));
        }
        let entry = output.routine_addresses.iter().find(|r| r.name == "Paint").unwrap().address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        vm.bus_mut().ram_mut().map(0x02bf, &[0x5a; 6]).unwrap();
        for (n, hue, lum) in [(0, 1, 0x12), (5, 5, 4), (0xfe, 9, 6), (0xff, 0xfd, 8)] {
            vm = machine::call(vm, &mut Observe, entry, &[n, hue, lum]);
        }
        assert_eq!(machine::bytes(&vm, 0x02bf, 6), [0x5a, 0x12, 0x54, 0x96, 0xd8, 0x5a]);
    }
}

#[atari_test::case]
fn direct_word_arithmetic_keeps_a_zp_home_alongside_an_indexed_read() {
    let n = nir("CARD delta=$730,result=$740 BYTE POINTER p=$710 BYTE seen=$720
CARD FUNC Calc(CARD n,base) seen=p(1) n==+delta result=base-n RETURN(n)
PROC Main() Calc(0,0) RETURN");
    for runtime in atari_test::runtimes!(Runtime) {
        let output = mir6502::generate_output_with_config_and_runtime(&n, 0x3000, &config(), runtime).unwrap();
        assert_zp(&output, "Calc", "n");
        assert_zp(&output, "Calc", "base");
        let entry = output.routine_addresses.iter().find(|r| r.name == "Calc").unwrap().address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        vm.bus_mut().ram_mut().map(0x710, &0x800u16.to_le_bytes()).unwrap();
        for (input, delta, base, seen) in [(0x00ffu16, 1u16, 0x0100u16, 9u8),
                                           (0xffff, 2, 0x0100, 17),
                                           (0x1200, 0x00ff, 3, 33)] {
            vm.bus_mut().ram_mut().map(0x801, &[seen]).unwrap();
            vm.bus_mut().ram_mut().map(0x730, &delta.to_le_bytes()).unwrap();
            let [n_lo, n_hi] = input.to_le_bytes();
            let [base_lo, base_hi] = base.to_le_bytes();
            vm = machine::call(vm, &mut Observe, entry, &[n_lo, n_hi, base_lo, base_hi]);
            let sum = input.wrapping_add(delta);
            assert_eq!(machine::bytes(&vm, 0xa0, 2), sum.to_le_bytes());
            assert_eq!(machine::bytes(&vm, 0x740, 2), base.wrapping_sub(sum).to_le_bytes());
            assert_eq!(machine::bytes(&vm, 0x720, 1), [seen]);
        }
    }
}

#[atari_test::case]
fn helper_only_routine_keeps_narrow_home_across_wide_shift_in_both_runtimes() {
    let n = nir("CARD reserve=$A0,reserve2=$A2 LONGCARD input=$700,result=$900
CARD FUNC Hold(CARD keep BYTE count) result=input RSH count RETURN(keep+1)
PROC Main() RETURN");
    for runtime in atari_test::runtimes!(Runtime) {
        let output = mir6502::generate_output_with_config_and_runtime(&n,0x3000,&config(),runtime).unwrap();
        assert_zp(&output,"Hold","keep");
        let off = mir6502::generate_output_with_config_and_runtime(&n,0x3000,
            &Mir6502Config { enable_cross_call_home_selection:false,..config() },runtime).unwrap();
        assert!(output.bytes.len()<off.bytes.len());
        let entry=output.routine_addresses.iter().find(|r|r.name=="Hold").unwrap().address;
        let (mut vm,profile)=support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile,&actionc::codegen::format_load_file(&output)).unwrap();
        for value in [0u32,1,0x12345678,0x80000000,0xffffffff] {
            for count in [0u8,1,7,16,31] {
                vm.bus_mut().ram_mut().map(0x700,&value.to_le_bytes()).unwrap();
                vm.bus_mut().ram_mut().map(0x8ff,&[0x5a;6]).unwrap();
                vm=machine::call(vm,&mut Observe,entry,&[0xff,0x7f,count]);
                assert_eq!(machine::bytes(&vm,0xa0,2),[0,0x80]);
                assert_eq!(machine::bytes(&vm,0x900,4),(value>>count).to_le_bytes());
                assert_eq!(machine::bytes(&vm,0x8ff,1),[0x5a]);
                assert_eq!(machine::bytes(&vm,0x904,1),[0x5a]);
            }
        }
        eprintln!("{runtime:?} helper control: {} -> {} bytes",off.bytes.len(),output.bytes.len());
    }
}

#[atari_test::case]
fn global_and_static_addresses_preserve_live_homes_and_relocate_in_both_runtimes() {
    for table in ["BYTE ARRAY table=[5 9 17 33]", "BYTE ARRAY table=$800"] {
        let n=nir(&format!("CARD reserve=$A0,reserve2=$A2 BYTE guard=$E0 {table}
BYTE FUNC Fetch(BYTE POINTER p) RETURN(p(1))
CARD FUNC Hold(CARD keep) BYTE b b=Fetch(table) RETURN(keep+b)
CARD FUNC Literal(CARD keep) BYTE b b=Fetch(\"Hi\") RETURN(keep+b)
PROC Main() RETURN"));
        for runtime in atari_test::runtimes!(Runtime) {
            for origin in [0x3000,0x5000] {
                let output=mir6502::generate_output_with_config_and_runtime(&n,origin,&config(),runtime).unwrap();
                let off=mir6502::generate_output_with_config_and_runtime(&n,origin,
                    &Mir6502Config{enable_cross_call_home_selection:false,..config()},runtime).unwrap();
                assert_zp(&output,"Hold","keep"); assert_zp(&output,"Literal","keep");
                assert!(output.bytes.len()<off.bytes.len());
                let (mut vm,profile)=support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile,&actionc::codegen::format_load_file(&output)).unwrap();
                vm.bus_mut().ram_mut().map(0x800,&[5,9,17,33]).unwrap();
                vm.bus_mut().ram_mut().map(0xe0,&[0x5a]).unwrap();
                for (name,delta) in [("Hold",9u16),("Literal",u16::from(b'H'))] {
                    let entry=output.routine_addresses.iter().find(|r|r.name==name).unwrap().address;
                    for keep in [0u16,255,0x7fff,0xffff] {
                        vm=machine::call(vm,&mut Observe,entry,&keep.to_le_bytes());
                        assert_eq!(machine::bytes(&vm,0xa0,2),keep.wrapping_add(delta).to_le_bytes());
                        assert_eq!(machine::bytes(&vm,0xe0,1),[0x5a]);
                    }
                }
                eprintln!("{runtime:?} address control at {origin:04x} ({table}): {} -> {} bytes",off.bytes.len(),output.bytes.len());
            }
        }
    }
}

#[atari_test::case]
fn bounded_word_shifts_use_resident_homes_with_overlap_and_live_siblings() {
    for (direction, counts) in [("LSH", &[0u32, 1, 4][..]), ("RSH", &[0, 1, 4, 8][..])] {
        for &count in counts {
            let n=nir(&format!("CARD FUNC Shift(CARD x,keep) x=x {direction} {count} RETURN(x+keep) PROC Main() RETURN"));
            for runtime in atari_test::runtimes!(Runtime) {
                let output=mir6502::generate_output_with_config_and_runtime(&n,0x3000,&config(),runtime).unwrap();
                let off=mir6502::generate_output_with_config_and_runtime(&n,0x3000,
                    &Mir6502Config { enable_parameter_home_selection:false,..config() },runtime).unwrap();
                assert_zp(&output,"Shift","x"); assert_zp(&output,"Shift","keep");
                assert!(output.bytes.len()<off.bytes.len());
                let entry=output.routine_addresses.iter().find(|r|r.name=="Shift").unwrap().address;
                let (mut vm,profile)=support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile,&actionc::codegen::format_load_file(&output)).unwrap();
                for x in [0u16,1,0xff,0x0100,0x8001,0xffff] {
                    for keep in [0x50ffu16,0xffff] {
                        let mut args=x.to_le_bytes().to_vec(); args.extend(keep.to_le_bytes());
                        vm=machine::call(vm,&mut Observe,entry,&args);
                        let shifted=if direction=="LSH" {x<<count} else {x>>count};
                        assert_eq!(machine::bytes(&vm,0xa0,2),shifted.wrapping_add(keep).to_le_bytes(),
                            "{runtime:?}: {x:04x} {direction} {count}, keep={keep:04x}");
                    }
                }
                eprintln!("{runtime:?} {direction} {count}: {} -> {} bytes",off.bytes.len(),output.bytes.len());
            }
        }
    }
}

#[atari_test::case]
fn helper_backed_word_shifts_preserve_live_words_and_truncated_results() {
    for (direction, count) in [("RSH", 5u32), ("RSH", 6), ("LSH", 5), ("LSH", 6)] {
        let n = nir(&format!("CARD full=$800 BYTE ARRAY bytes=$810
CARD FUNC Hold(CARD x,keep)
  full=x {direction} {count}
  bytes(1)=x {direction} {count}
  RETURN(x+keep)
PROC Main() RETURN"));
        for runtime in atari_test::runtimes!(Runtime) {
            let output = mir6502::generate_output_with_config_and_runtime(&n, 0x3000, &config(), runtime).unwrap();
            assert_zp(&output, "Hold", "x");
            assert_zp(&output, "Hold", "keep");
            let entry = output.routine_addresses.iter().find(|r| r.name == "Hold").unwrap().address;
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
            for x in [0u16, 0xff, 0x0100, 0x807f, 0xffff] {
                let keep = 0xa53bu16;
                let [lo, hi] = x.to_le_bytes();
                let [klo, khi] = keep.to_le_bytes();
                vm.bus_mut().ram_mut().map(0x810, &[0xcc; 3]).unwrap();
                vm = machine::call(vm, &mut Observe, entry, &[lo, hi, klo, khi]);
                let result = if direction == "RSH" { x >> count } else { x << count };
                assert_eq!(machine::bytes(&vm, 0x800, 2), result.to_le_bytes());
                assert_eq!(machine::bytes(&vm, 0x810, 3), [0xcc, result as u8, 0xcc]);
                assert_eq!(machine::bytes(&vm, 0xa0, 2), x.wrapping_add(keep).to_le_bytes());
            }
        }
    }
}

#[atari_test::case]
fn caller_keeps_a_word_in_zp_while_a_native_leaf_polls_a_volatile_byte() {
    struct Keyboard { entry: u16, polls: usize }
    impl VmRunHooks for Keyboard {
        type Error = String;
        fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
            if vm.cpu().registers().pc == self.entry {
                let value = [0xff, 0x04, 0x80].get(self.polls).ok_or("unexpected extra poll")?;
                vm.bus_mut().write(0xd20f, *value);
                self.polls += 1;
            }
            Ok(())
        }
    }

    let n = nir("PROC Poll=*() VOLATILE BYTE status=$D20F WHILE status&4 DO OD RETURN
CARD FUNC Hold(CARD keep) Poll() RETURN(keep+1)
PROC Main() Hold(0) RETURN");
    for runtime in atari_test::runtimes!(Runtime) {
        let output = mir6502::generate_output_with_config_and_runtime(&n, 0x3000, &config(), runtime).unwrap();
        assert_zp(&output, "Hold", "keep");
        let entry = |name| output.routine_addresses.iter().find(|r| r.name == name).unwrap().address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        vm.bus_mut().add_watchpoint(0xd20f);
        vm.bus_mut().clear_events();
        let mut keyboard = Keyboard { entry: entry("Poll"), polls: 0 };
        vm = machine::call(vm, &mut keyboard, entry("Hold"), &0x12ffu16.to_le_bytes());
        let reads = vm.bus().events().iter()
            .filter(|e| e.address == 0xd20f && e.access == actionc_vm::BusAccess::Read)
            .map(|e| e.value).collect::<Vec<_>>();
        assert_eq!(reads, [0xff, 0x04, 0x80]);
        assert_eq!(machine::bytes(&vm, 0xa0, 2), 0x1300u16.to_le_bytes());
    }
}

#[atari_test::case]
fn caller_keeps_a_word_in_zp_across_an_ordered_ram_store_poll() {
    use actionc_vm::BusAccess;

    struct Interrupt { ready: u16, pending: u16, cleared: bool }
    impl VmRunHooks for Interrupt {
        type Error = String;

        fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
            let count = vm.bus().events().iter()
                .filter(|event| event.address == 0x004d && event.access == BusAccess::Write)
                .count();
            if count > 3 {
                return Err("publication loop kept writing after the interrupt cleared ready".into());
            }
            if count == 3 && !self.cleared {
                assert_eq!(machine::bytes(vm, self.ready, 1), [1]);
                assert_eq!(machine::bytes(vm, self.pending, 1), [7]);
                vm.bus_mut().ram_mut().write(self.ready, 0);
                self.cleared = true;
            }
            Ok(())
        }
    }

    let program = nir(
        "VOLATILE BYTE shadow=$004D
BYTE pending,ready
PROC Publish(BYTE value)
    pending=value
    ready=1
    WHILE ready#0 DO
        shadow=value
    OD
RETURN
CARD FUNC Hold(CARD keep)
    Publish(7)
RETURN(keep+1)
PROC Main() Hold(0) RETURN",
    );
    for runtime in atari_test::runtimes!(Runtime) {
        let output = mir6502::generate_output_with_config_and_runtime(
            &program, 0x3000, &config(), runtime,
        ).unwrap();
        assert_zp(&output, "Hold", "keep");
        let entry = output.routine_addresses.iter().find(|r| r.name == "Hold").unwrap().address;
        let global = |name| output.map.storage_symbols.iter()
            .find(|s| s.name == name && s.scope == actionc::codegen::CodegenSymbolScope::Global)
            .unwrap().address;
        let mut interrupt = Interrupt { ready: global("ready"), pending: global("pending"), cleared: false };
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output)).unwrap();
        vm.bus_mut().add_watchpoint(0x004d);
        vm.bus_mut().add_watchpoint(interrupt.ready);
        vm.bus_mut().clear_events();
        vm = machine::call(vm, &mut interrupt, entry, &0x12ffu16.to_le_bytes());
        assert!(interrupt.cleared);
        let observed = |address, access| vm.bus().events().iter()
            .filter(|event| event.address == address && event.access == access)
            .map(|event| event.value).collect::<Vec<_>>();
        assert_eq!(observed(0x004d, BusAccess::Write), [7, 7, 7], "{runtime:?}");
        assert_eq!(observed(interrupt.ready, BusAccess::Read), [1, 1, 1, 0], "{runtime:?}");
        assert_eq!(machine::bytes(&vm, 0xa0, 2), 0x1300u16.to_le_bytes());
    }
}

#[atari_test::case]
fn mixed_parameter_frames_preserve_the_indirect_store_and_live_caller_word() {
    let program = nir(include_str!("../../../fixtures/runtime/mixed_parameter_frames.act"));
    let masks = [0xc0, 0x30, 0x0c, 0x03];
    let colors = [0, 0x55, 0xaa, 0xff];
    for runtime in atari_test::runtimes!(Runtime) {
        for enabled in [false, true] {
            let config = Mir6502Config {
                enable_parameter_home_selection: enabled,
                ..config()
            };
            let output = mir6502::generate_output_with_config_and_runtime(
                &program, 0x3000, &config, runtime,
            ).unwrap();
            if enabled {
                assert_zp(&output, "Paint", "x");
                assert_zp(&output, "Hold", "keep");
            }
            let entry = output.routine_addresses.iter().find(|r| r.name == "Hold").unwrap().address;
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output))
                .unwrap();
            let mut expected = [0x11; 64];
            vm.bus_mut().ram_mut().map(0x0680, &expected).unwrap();
            for (x, y, ink, keep) in [
                (0u8, 0u8, 3u8, 0x00ffu16),
                (5, 2, 1, 0x12ff),
                (5, 2, 2, 0xffff),
                (10, 1, 2, 0xa511),
                (63, 3, 3, 0x8000),
            ] {
                vm.bus_mut().ram_mut().write(0x06fe, ink);
                let [lo, hi] = keep.to_le_bytes();
                vm = machine::call(vm, &mut Observe, entry, &[lo, hi, x, y]);
                let offset = usize::from(y) * 16 + usize::from(x >> 2);
                expected[offset] |= masks[usize::from(x & 3)] & colors[usize::from(ink)];
                assert_eq!(machine::bytes(&vm, 0x0680, 64), expected, "{runtime:?}, placement={enabled}");
                assert_eq!(machine::bytes(&vm, 0x00a0, 2), keep.wrapping_add(1).to_le_bytes());
            }
        }
    }
}

#[atari_test::case]
fn unused_direct_capture_preserves_argument_positions_and_observers() {
    use actionc::codegen::CodegenSymbolScope;
    let source = "BYTE first=$1200,last=$1201
        PROC Tail(BYTE x,y, CARD unused) first=x last=y RETURN
        PROC Head(CARD unused, BYTE x,y) first=x last=y RETURN
        PROC Middle(BYTE x, CARD unused, BYTE y) first=x last=y RETURN
        PROC Wide(CARD unused, BYTE x,y,z) first=x last=z RETURN
        PROC Main() Tail(1,2,0) Head(0,1,2) Middle(1,0,2) Wide(0,1,2,3) RETURN";
    let p = nir(source);
    // Keep ordinary parameter storage even when the default allocator runs.
    // Otherwise the ZP bindings can independently omit the unused arguments.
    let reserved = "BYTE ARRAY reserved(80)=$A0";
    let inline = nir(&format!("{reserved} {source}"));
    for runtime in atari_test::runtimes!(Runtime) {
        let off = Mir6502Config { enable_parameter_home_selection: false, ..config() };
        let mut cases = vec![(&p, off), (&p, config())];
        if runtime == Runtime::Standalone {
            cases.push((&inline, Mir6502Config::optimized()));
        }
        for (program, config) in cases {
            let output =
                mir6502::generate_output_with_config_and_runtime(program, 0x3000, &config, runtime)
                    .unwrap();
            let (mut vm, profile) = support::vm_for(runtime);
            let image = actionc::codegen::format_load_file(&output);
            vm.load_atari_object_for_execution(profile, &image).unwrap();
            for (name, args, wanted) in [
                ("Tail", &[0x35, 0x47, 0xcd, 0xab][..], [0x35, 0x47]),
                ("Head", &[0xcd, 0xab, 0x52, 0x71][..], [0x52, 0x71]),
                ("Middle", &[0x35, 0xcd, 0xab, 0x71][..], [0x35, 0x71]),
                ("Wide", &[0xcd, 0xab, 0x13, 0x22, 0x31][..], [0x13, 0x31]),
            ] {
                let scope = CodegenSymbolScope::Routine(name.into());
                let has_home = output
                    .map
                    .storage_symbols
                    .iter()
                    .any(|s| s.scope == scope && s.name == "unused");
                assert_eq!(has_home, name == "Wide", "{runtime:?} {name} {config:?}");
                let entry = output
                    .routine_addresses
                    .iter()
                    .find(|r| r.name == name)
                    .unwrap()
                    .address;
                vm = machine::call(vm, &mut Observe, entry, args);
                assert_eq!(
                    [vm.bus().ram().read(0x1200), vm.bus().ram().read(0x1201)],
                    wanted
                );
            }
        }
    }

    // The compiler lays out this first frame at the image origin. A source
    // declaration deliberately reads the high byte of its captured word.
    let observed = "BYTE sink=$1200,observer=$3003
        PROC ObserveWord(BYTE x,y, CARD unused) sink=x+y RETURN
        PROC Main() ObserveWord(1,2,$ABCD) sink=observer RETURN";
    for runtime in atari_test::runtimes!(Runtime) {
        let (p, config) = if runtime == Runtime::Standalone {
            (nir(&format!("{reserved} {observed}")), Mir6502Config::optimized())
        } else {
            (nir(observed), Mir6502Config { enable_parameter_home_selection: false, ..config() })
        };
        let output = mir6502::generate_output_with_config_and_runtime(&p, 0x3000, &config, runtime)
            .unwrap();
        let home = output.map.storage_symbols.iter().find(|s| {
            s.scope == CodegenSymbolScope::Routine("ObserveWord".into()) && s.name == "unused"
        }).unwrap();
        assert_eq!(home.address + 1, 0x3003);
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output))
            .unwrap();
        vm = machine::call(vm, &mut Observe, output.run_address, &[]);
        assert_eq!(vm.bus().ram().read(0x1200), 0xab);
    }
}
