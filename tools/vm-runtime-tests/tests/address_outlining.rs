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

#[test]
fn argument_setups_reuse_the_last_free_stack_pair_only_before_a_real_call() {
    // Main transfers to Read with a JMP. A returning Consume can reuse
    // $0101/$0100. A tail transfer has no spare pair at all.
    for tail in [false, true] {
        let after = if tail { "" } else { "k==+1" };
        let nir = lower(&format!(
            "CARD POINTER table
            BYTE k=$600 CARD out=$604, other=$606
            PROC Consume=*(CARD x,y) out=x other=y RETURN
            PROC Read=*() Consume(table(k),table(k+1)) {after} RETURN
            PROC Main() table=$70FF Read() RETURN"
        ));
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            for origin in [0x2c00, 0x2e00] {
                let run = |enabled| {
                    let cfg = Mir6502Config {
                        optimization_goal: OptimizationGoal::Size,
                        enable_address_outlining: enabled,
                        ..Mir6502Config::optimized()
                    };
                    let out = mir6502::generate_output_with_config_and_runtime(
                        &nir, origin, &cfg, runtime,
                    )
                    .unwrap();
                    let entry = |name: &str| {
                        out.routine_addresses
                            .iter()
                            .find(|r| r.name.eq_ignore_ascii_case(name))
                            .map(|r| r.address)
                    };
                    let helper = entry("ACTIONC.OUTLINE.Scale2");
                    assert_eq!(helper.is_some(), enabled && !tail);
                    let consume = entry("Consume").unwrap();
                    let image = actionc::codegen::format_load_file(&out);
                    let (mut vm, profile) = support::vm_for(runtime);
                    vm.load_atari_object_for_execution(profile, &image).unwrap();
                    let [lo, hi] = out.run_address.to_le_bytes();
                    let sp = if tail { 1u8 } else { 3 };
                    vm.bus_mut()
                        .ram_mut()
                        .map(0x680, &[0xa2, sp, 0x9a, 0x20, lo, hi, 0xea])
                        .unwrap();
                    let mut results = Vec::new();
                    for k in 0u8..=255 {
                        let address = |i: u8| 0x70ff + u16::from(i) * 2;
                        let first = address(k);
                        let last = address(k.wrapping_add(1));
                        let x = u16::from_le_bytes([k, 0xf3]);
                        let y = u16::from_le_bytes([0x45, !k]);
                        let ram = vm.bus_mut().ram_mut();
                        ram.map(0x100, &[0xcd; 256]).unwrap();
                        ram.write(0x600, k);
                        ram.write(first.min(last) - 1, 0x5a);
                        ram.write(last.max(first) + 2, 0xa5);
                        ram.write_word(first, x);
                        ram.write_word(last, y);
                        let (mut hits, mut peak, mut consumed) = (0, 0, false);
                        vm.set_pc(0x680);
                        for _ in 0..250 {
                            let reg = vm.cpu().registers();
                            if reg.pc == 0x686 {
                                break;
                            }
                            if reg.pc != 0x680 && reg.pc != 0x682 {
                                peak = peak.max(sp.wrapping_sub(reg.sp));
                            }
                            if Some(reg.pc) == helper {
                                assert_eq!(reg.sp, 0xff);
                                hits += 1;
                            }
                            if reg.pc == consume {
                                assert!(!consumed);
                                consumed = true;
                                assert_eq!(reg.sp, 0xff);
                                assert_eq!(u16::from_le_bytes([reg.a, reg.x]), x);
                                assert_eq!(
                                    u16::from_le_bytes([reg.y, vm.bus().ram().read(0xa3)]),
                                    y
                                );
                            }
                            vm.step_cpu().unwrap();
                        }
                        let reg = vm.cpu().registers();
                        let ram = vm.bus().ram();
                        assert!(consumed);
                        assert_eq!((reg.pc, reg.sp, peak), (0x686, sp, sp + 1));
                        assert_eq!(hits, if helper.is_some() { 2 } else { 0 });
                        assert!((0x101 + u16::from(sp)..0x200).all(|a| ram.read(a) == 0xcd));
                        assert_eq!(ram.read(0x600), k.wrapping_add(u8::from(!tail)));
                        assert_eq!(ram.read_word(0x604), x);
                        assert_eq!(ram.read_word(0x606), y);
                        assert_eq!(ram.read_word(first), x);
                        assert_eq!(ram.read_word(last), y);
                        assert_eq!(ram.read(first.min(last) - 1), 0x5a);
                        assert_eq!(ram.read(last.max(first) + 2), 0xa5);
                        results.push((
                            reg.a,
                            reg.x,
                            reg.y,
                            reg.status,
                            ram.read_word(0xac),
                            ram.read(0xa3),
                        ));
                    }
                    (image.len(), results)
                };
                let (size, control) = run(false);
                let (new_size, trial) = run(true);
                assert_eq!(size - new_size, if tail { 0 } else { 7 });
                assert_eq!(control, trial);
            }
        }
    }
}
