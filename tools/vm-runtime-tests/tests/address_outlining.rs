use actionc::compiler::{OptimizationGoal, Runtime};
use actionc::mir6502::{self, Mir6502Config};
#[path = "support/fixed_point.rs"]
#[allow(dead_code)]
mod support;

const SOURCE: &str = "CARD POINTER table
    BYTE k=$600 CARD out=$604, other=$606
    PROC Touch() k==+1 RETURN
    PROC Read() Touch() out=table(k) RETURN
    PROC Main() table=$70F1 Read() other=table(k) table(k)=out+1 RETURN";

fn lower(source: &str) -> actionc::nir::NirProgram {
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let sem = actionc::semantic::ir::lower_program(&ast, &model);
    actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap()
}

#[test]
fn shared_address_retains_page_carry_both_lanes_flags_and_stack() {
    let nir = lower(SOURCE);
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for origin in [0x3000, 0x30f7] {
            let run = |outline| {
                let cfg = Mir6502Config {
                    optimization_goal: OptimizationGoal::Size,
                    enable_address_outlining: outline,
                    ..Mir6502Config::optimized()
                };
                let out =
                    mir6502::generate_output_with_config_and_runtime(&nir, origin, &cfg, runtime)
                        .unwrap();
                let image = actionc::codegen::format_load_file(&out);
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, &image).unwrap();
                let [lo, hi] = out.run_address.to_le_bytes();
                vm.bus_mut()
                    .ram_mut()
                    .map(0x680, &[0x20, lo, hi, 0xea])
                    .unwrap();
                let mut results = vec![];
                let start = vm.cpu().cycles();
                for index in 0u8..=255 {
                    let sp = vm.cpu().registers().sp;
                    let addr = 0x70f1 + u16::from(index) * 2;
                    let value = u16::from_be_bytes([index, 0xff]);
                    let ram = vm.bus_mut().ram_mut();
                    ram.write(0x600, index.wrapping_sub(1));
                    ram.write_word(addr, value);
                    ram.write(addr - 1, 0x55);
                    ram.write(addr + 2, 0xaa);
                    vm.set_pc(0x680);
                    while vm.cpu().registers().pc != 0x683 {
                        assert!(vm.cpu().cycles() - start < 1_000_000);
                        vm.step_cpu().unwrap();
                    }
                    let reg = vm.cpu().registers();
                    let ram = vm.bus().ram();
                    assert_eq!(sp, reg.sp);
                    assert_eq!(ram.read(0x600), index);
                    assert_eq!(ram.read_word(0x604), value);
                    assert_eq!(ram.read_word(0x606), value);
                    assert_eq!(ram.read_word(addr), value.wrapping_add(1));
                    assert_eq!(ram.read(addr - 1), 0x55);
                    assert_eq!(ram.read(addr + 2), 0xaa);
                    results.push((reg.a, reg.x, reg.y, reg.status, ram.read_word(0xac)));
                }
                (image.len(), vm.cpu().cycles() - start, results)
            };
            let control = run(false);
            let trial = run(true);
            assert_eq!(control.0, trial.0 + 18);
            assert_eq!(control.1 + 256 * 3 * 12, trial.1);
            assert_eq!(control.2, trial.2);
        }
    }
}

#[test]
fn callable_table_follows_moved_command_entry() {
    let source = "CARD POINTER table
        BYTE k=$600 CARD out=$604, other=$606
        PROC Touch() k==+1 RETURN
        PROC Prepare=*() Touch() other=table(k) RETURN
        PROC Read=*() Touch() out=table(k) RETURN
        BYTE ARRAY commands(2)=[ <@Read >@Read ]
        PROC Dispatch=*()
        ASM
            lda commands
            sta $A0
            lda commands+1
            sta $A1
            jmp ($A0)
        ENDASM
        PROC Main() table=$70F1 Prepare() Dispatch() RETURN";
    let nir = lower(source);
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for origin in [0x2c00, 0x2e00] {
            let run = |enabled| {
                let cfg = Mir6502Config {
                    optimization_goal: OptimizationGoal::Size,
                    enable_address_outlining: enabled,
                    ..Mir6502Config::optimized()
                };
                let out =
                    mir6502::generate_output_with_config_and_runtime(&nir, origin, &cfg, runtime)
                        .unwrap();
                let entry = out
                    .routine_addresses
                    .iter()
                    .find(|r| r.name.eq_ignore_ascii_case("Read"))
                    .unwrap()
                    .address;
                let image = actionc::codegen::format_load_file(&out);
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, &image).unwrap();
                let [lo, hi] = out.run_address.to_le_bytes();
                let sp = vm.cpu().registers().sp;
                let ram = vm.bus_mut().ram_mut();
                ram.map(0x680, &[0x20, lo, hi, 0xea]).unwrap();
                ram.write(0x600, 126);
                ram.write_word(0x71ef, 0x6842);
                ram.write_word(0x71f1, 0x7359);
                vm.set_pc(0x680);
                for _ in 0..500 {
                    if vm.cpu().registers().pc == 0x683 {
                        break;
                    }
                    vm.step_cpu().unwrap();
                }
                assert_eq!(vm.cpu().registers().pc, 0x683);
                assert_eq!(vm.cpu().registers().sp, sp);
                let ram = vm.bus().ram();
                assert_eq!(ram.read_word(0xa0), entry);
                assert_eq!(ram.read_word(0x606), 0x6842);
                assert_eq!(ram.read_word(0x604), 0x7359);
                (entry, image.len())
            };
            let old = run(false);
            let new = run(true);
            assert_eq!(new.0 + 11, old.0);
            assert_eq!(new.1 + 7, old.1);
        }
    }
}
