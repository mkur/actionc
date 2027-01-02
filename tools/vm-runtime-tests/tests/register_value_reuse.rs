use actionc::compiler::Runtime;
use actionc::mir6502::{self, Mir6502Config};

const SOURCE: &str = include_str!("../../../fixtures/runtime/register_value_reuse.act");

fn compile(
    source: &str,
    runtime: Runtime,
    config: &Mir6502Config,
) -> actionc::codegen::CodegenOutput {
    let source = source.replace("\r\n", "\n");
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(&source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap();
    mir6502::generate_output_with_config_and_runtime(&nir, 0x3000, config, runtime).unwrap()
}

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

#[atari_test::case]
fn swap_and_marking_preserve_memory_and_stack() {
    for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
        for enabled in [false, true] {
            let config = Mir6502Config {
                enable_register_value_reuse: enabled,
                ..Mir6502Config::optimized()
            };
            let output = compile(SOURCE, runtime, &config);
            let entry = output
                .routine_addresses
                .iter()
                .find(|r| r.name == "Main")
                .unwrap()
                .address;
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(
                profile,
                &actionc::codegen::format_load_file(&output),
            )
            .unwrap();
            for (first, b, w) in [
                (512u16, 1u8, 1u16),
                (511, 1, 1),
                (255, 255, 257),
                (5, 7, 33),
            ] {
                let ram = vm.bus_mut().ram_mut();
                ram.map(0x680, &[0x20, entry as u8, (entry >> 8) as u8, 0xea])
                    .unwrap();
                ram.write(0x600, b);
                ram.write_word(0x602, first);
                ram.write_word(0x604, w);
                let mut expected = [0xcc; 1026];
                for i in 0..255 {
                    expected[1 + i] = (i * 73) as u8;
                }
                ram.map(0x7fff, &expected).unwrap();
                for i in 1..255 {
                    if expected[i] > expected[i + 1] {
                        expected.swap(i, i + 1);
                    }
                }
                let mut k = first;
                for step in [u16::from(b), w] {
                    k = first;
                    while k < 512 {
                        expected[513 + usize::from(k)] = 0;
                        k += step;
                    }
                }
                let sp = vm.cpu().registers().sp;
                let start = vm.cpu().cycles();
                vm.set_pc(0x680);
                while vm.cpu().registers().pc != 0x683 {
                    assert!(vm.cpu().cycles() - start < 100000);
                    vm.step_cpu().unwrap();
                }
                assert_eq!(vm.cpu().registers().sp, sp);
                let ram = vm.bus().ram();
                assert_eq!(ram.read_word(0xe2), k);
                for (i, v) in expected.iter().enumerate() {
                    assert_eq!(ram.read(0x7fff + i as u16), *v, "offset {i}");
                }
            }
        }
    }
}

#[atari_test::case]
fn indirect_write_to_the_index_changes_the_following_addition() {
    // At k=$80, marks(k) aliases k.low. Reusing the old Y would give $281.
    let source = "
    BYTE ARRAY marks(512)=$8000
    CARD k=$8080,stepW=$0604
    PROC Main()
      k=128
      WHILE k<=511 DO
        marks(k)=0
        k==+stepW
      OD
    RETURN";
    for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
        let config = Mir6502Config {
            enable_register_value_reuse: true,
            ..Mir6502Config::optimized()
        };
        let output = compile(source, runtime, &config);
        let entry = output
            .routine_addresses
            .iter()
            .find(|r| r.name == "Main")
            .unwrap()
            .address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output))
            .unwrap();
        let ram = vm.bus_mut().ram_mut();
        ram.map(0x680, &[0x20, entry as u8, (entry >> 8) as u8, 0xea])
            .unwrap();
        ram.write_word(0x604, 513);
        vm.set_pc(0x680);
        while vm.cpu().registers().pc != 0x683 {
            assert!(vm.cpu().cycles() < 100000);
            vm.step_cpu().unwrap();
        }
        assert_eq!(vm.bus().ram().read_word(0x8080), 513);
    }
}

#[atari_test::case]
fn compound_update_preserves_flags_and_the_conditional_high_write() {
    // Execute the selected update in isolation to cover wrap and zero
    // addends which the loop would exclude or run indefinitely.
    let tail = [0x18, 0x6d, 0, 6, 0x85, 0xe2, 0x90, 2, 0xe6, 0xe3];
    for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
        let run = |enabled| {
            let config = Mir6502Config {
                enable_register_value_reuse: enabled,
                ..Mir6502Config::optimized()
            };
            let output = compile(SOURCE, runtime, &config);
            let low: &[u8] = if enabled { &[0x98] } else { &[0xa5, 0xe2] };
            let update = [low, &tail].concat();
            assert!(output.bytes.windows(update.len()).any(|w| w == update));
            let (mut vm, _) = support::vm_for(runtime);
            let mut observed = Vec::new();
            for index in [0u16, 127, 255, 0x7fff, 0xffff] {
                for add in [0u8, 1, 255] {
                    let ram = vm.bus_mut().ram_mut();
                    ram.map(0x680, &[0xa4, 0xe2]).unwrap(); // Y = low
                    ram.map(0x682, &update).unwrap();
                    ram.write_word(0xe2, index);
                    ram.write(0x600, add);
                    vm.set_pc(0x680);
                    let end = 0x682 + update.len() as u16;
                    let mut increment = false;
                    for _ in 0..8 {
                        let pc = vm.cpu().registers().pc;
                        if pc == end {
                            break;
                        }
                        increment |= pc == end - 2;
                        vm.step_cpu().unwrap();
                    }
                    let r = vm.cpu().registers();
                    assert_eq!(r.pc, end);
                    assert_eq!(increment, (index & 255) + u16::from(add) > 255);
                    assert_eq!(
                        vm.bus().ram().read_word(0xe2),
                        index.wrapping_add(u16::from(add))
                    );
                    observed.push((r.a, r.y, r.status & 0xc3));
                }
            }
            observed
        };
        assert_eq!(run(false), run(true));
    }
}

#[atari_test::case]
fn displaced_byte_index_wraps_before_base_addition() {
    let config = Mir6502Config {
        optimization_goal: actionc::compiler::OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    };
    for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
        for (expr, delta, mut code, home) in [
            ("i+1", 1u8, vec![0xac, 0, 6, 0xc8], Some(0x600)),
            ("i-1", 255, vec![0xac, 0, 6, 0x88], Some(0x600)),
            ("i+3", 3, vec![0xa4, 0xe0, 0xc8, 0xc8, 0xc8], Some(0xe0)),
            ("i-3", 253, vec![0xa4, 0xe0, 0x88, 0x88, 0x88], Some(0xe0)),
            ("i+2", 2, vec![0xa8, 0xc8, 0xc8], None),
            ("i-2", 254, vec![0xa8, 0x88, 0x88], None),
        ] {
            let source = if let Some(address) = home {
                format!(
                    "BYTE i=${address:X}, result=$601 BYTE ARRAY tab=$70FF PROC Main() result=tab({expr}) RETURN"
                )
            } else {
                format!(
                    "BYTE n=$602, result=$601 BYTE ARRAY tab=$70FF PROC Fetch=*(BYTE i) result=tab({expr}) RETURN PROC Main() Fetch(n) RETURN"
                )
            };
            let out = compile(&source, runtime, &config);
            code.extend([0xb9, 0xff, 0x70]);
            let start = out
                .bytes
                .windows(code.len())
                .position(|w| w == code)
                .unwrap_or_else(|| panic!("missing Y adjustment for {expr} at {home:?}"));
            let mut vm = actionc_vm::CompilerVm::default();
            vm.bus_mut().ram_mut().map(0x3000, &out.bytes).unwrap();
            for i in 0..=u8::MAX {
                let y = i.wrapping_add(delta);
                let ram = vm.bus_mut().ram_mut();
                ram.write(0x70ff + u16::from(y), i ^ 0xaa);
                if let Some(address) = home {
                    ram.write(address, i);
                } else {
                    ram.map(0x680, &[0xa9, i]).unwrap();
                    vm.set_pc(0x680);
                    vm.step_cpu().unwrap();
                }
                vm.set_pc(0x3000 + start as u16);
                vm.step_cpu().unwrap();
                for _ in 0..(delta as i8).unsigned_abs() {
                    vm.step_cpu().unwrap();
                }
                let regs = vm.cpu().registers();
                assert_eq!(regs.y, y);
                assert_eq!(regs.status & 0x82, (y & 0x80) | (u8::from(y == 0) << 1));
                assert_eq!(vm.step_cpu().unwrap().registers_after.a, i ^ 0xaa);
                vm.step_cpu().unwrap();
                assert_eq!(vm.bus().ram().read(0x601), i ^ 0xaa);
            }
        }
    }
}
