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

#[atari_test::case]
fn shared_address_retains_page_carry_both_lanes_flags_and_stack() {
    let nir = lower(SOURCE);
    for runtime in atari_test::runtimes!(Runtime) {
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

#[atari_test::case]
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
    for runtime in atari_test::runtimes!(Runtime) {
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

#[atari_test::case]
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
        for runtime in atari_test::runtimes!(Runtime) {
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

// Consume is the first call in Read. Its two arguments use different
// helpers before it can reuse the same last pair of free stack bytes.
const MIXED: &str = "CARD POINTER table
    BYTE POINTER p
    BYTE k=$600,u=$601,v=$602 CARD out=$604,other=$606
    PROC Consume=*(CARD x,BYTE y) out=x u=y RETURN
    PROC Read=*() Consume(table(k),p(1)) k==+1 RETURN
    PROC Main() table=$70F1 p=$75FF Read() other=table(k) v=p(2) k=p(3) RETURN";

#[atari_test::case]
fn mixed_helpers_execute_in_order_and_reuse_only_the_original_call_depth() {
    let n = lower(include_str!("../../../tests/fixtures/outline_mixed.act"));
    for runtime in atari_test::runtimes!(Runtime) {
        for origin in [0x2c00, 0x2e00] {
            let run = |enabled| {
                let cfg = Mir6502Config {
                    optimization_goal: OptimizationGoal::Size,
                    enable_address_outlining: enabled,
                    ..Mir6502Config::optimized()
                };
                let out =
                    mir6502::generate_output_with_config_and_runtime(&n, origin, &cfg, runtime)
                        .unwrap();
                let address = |name: &str| {
                    out.routine_addresses
                        .iter()
                        .find(|r| r.name.eq_ignore_ascii_case(name))
                        .map(|r| r.address)
                };
                let indexed = address("ACTIONC.OUTLINE.Scale2");
                let copy = address("ACTIONC.OUTLINE.Copy");
                assert_eq!((indexed.is_some(), copy.is_some()), (enabled, enabled));
                let helper = |kind: &str| {
                    out.routine_addresses
                        .iter()
                        .find(|r| r.name.starts_with(&format!("ACTIONC.OUTLINE.{kind}.")))
                        .map(|r| r.address)
                };
                let leaf = helper("Leaf");
                let call = helper("Call");
                assert_eq!((leaf.is_some(), call.is_some()), (enabled, enabled));
                let sink = address("Sink").unwrap();
                let consume = address("Consume").unwrap();
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(
                    profile,
                    &actionc::codegen::format_load_file(&out),
                )
                .unwrap();
                let [lo, hi] = out.run_address.to_le_bytes();
                // Main calls Read, leaving SP=$01 for the two helpers and Consume.
                vm.bus_mut()
                    .ram_mut()
                    .map(0x680, &[0xa2, 5, 0x9a, 0x20, lo, hi, 0xea])
                    .unwrap();
                let mut results = Vec::new();
                for index in 0u8..=255 {
                    let ram = vm.bus_mut().ram_mut();
                    ram.map(0x100, &[0xcd; 256]).unwrap();
                    ram.write(0x600, index);
                    let addr = |i: u8| 0x70f1 + 2 * u16::from(i);
                    let first = u16::from_le_bytes([index, !index]);
                    let second = first ^ 0xa55a;
                    ram.write_word(addr(index), first);
                    ram.write_word(addr(index.wrapping_add(1)), second);
                    ram.map(0x75ff, &[0x5a, index, 0x7f, !index, 0xa5]).unwrap();
                    vm.set_pc(0x680);
                    let mut hits = Vec::new();
                    let mut consumed = false;
                    let mut leaf_hits = 0;
                    let mut call_hits = 0;
                    let mut sink_hits = 0;
                    let mut peak = 0;
                    for _ in 0..250 {
                        let r = vm.cpu().registers();
                        if r.pc == 0x686 {
                            break;
                        }
                        if r.pc != 0x680 && r.pc != 0x682 {
                            peak = peak.max(5u8.wrapping_sub(r.sp));
                        }
                        if Some(r.pc) == indexed || Some(r.pc) == copy {
                            hits.push((Some(r.pc) == copy, r.sp));
                        }
                        if Some(r.pc) == leaf {
                            assert_eq!(r.sp, 1);
                            leaf_hits += 1;
                        }
                        if Some(r.pc) == call {
                            assert_eq!(r.sp, 1);
                            call_hits += 1;
                        }
                        if r.pc == sink {
                            assert_eq!((r.a, r.x, r.y, r.sp), (1, 2, 3, 1));
                            sink_hits += 1;
                        }
                        if r.pc == consume {
                            assert!(!consumed);
                            assert_eq!(
                                (r.sp, u16::from_le_bytes([r.a, r.x]), r.y),
                                (0xff, first, index)
                            );
                            consumed = true;
                        }
                        vm.step_cpu().unwrap();
                    }
                    assert!(consumed);
                    if enabled {
                        assert_eq!(
                            hits,
                            [
                                (false, 0xff),
                                (true, 0xff),
                                (false, 1),
                                (true, 1),
                                (true, 1)
                            ]
                        );
                    }
                    let r = vm.cpu().registers();
                    assert_eq!((r.pc, r.sp, peak), (0x686, 5, 6));
                    let ram = vm.bus().ram();
                    assert!((0x106..0x200).all(|a| ram.read(a) == 0xcd));
                    assert_eq!(
                        (ram.read_word(0x604), ram.read_word(0x606)),
                        (first, second)
                    );
                    assert_eq!(
                        (ram.read(0x600), ram.read(0x601), ram.read(0x602)),
                        (!index, index, 0x7f)
                    );
                    assert_eq!((ram.read(0x75ff), ram.read(0x7603)), (0x5a, 0xa5));
                    let invoked = (1..=3).contains(&index);
                    assert_eq!(
                        ram.read(0x608),
                        if matches!(index, 1 | 3 | 5 | 7) { 6 } else { 1 }
                    );
                    assert_eq!(ram.read(0x609), if invoked { 20 + index } else { 13 });
                    assert_eq!(leaf_hits, if enabled { 3 } else { 0 });
                    assert_eq!(call_hits, usize::from(enabled && invoked));
                    assert_eq!(sink_hits, usize::from(invoked));
                    results.push((r.a, r.x, r.y, r.status, ram.read_word(0xac)));
                }
                (out.bytes.len(), results)
            };
            let (before, control) = run(false);
            let (after, trial) = run(true);
            assert!(after < before);
            assert_eq!(control, trial);
        }
    }
}

#[atari_test::case]
fn copy_leaf_preserves_registers_flags_and_live_stack_for_every_high_byte() {
    let n = lower(MIXED);
    for runtime in atari_test::runtimes!(Runtime) {
        let cfg = Mir6502Config {
            optimization_goal: OptimizationGoal::Size,
            ..Mir6502Config::optimized()
        };
        let out =
            mir6502::generate_output_with_config_and_runtime(&n, 0x2c00, &cfg, runtime).unwrap();
        let entry = out
            .routine_addresses
            .iter()
            .find(|r| r.name == "ACTIONC.OUTLINE.Copy")
            .unwrap()
            .address;
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&out))
            .unwrap();
        let [lo, hi] = entry.to_le_bytes();
        let source = vm.bus().ram().read_word(entry + 1);
        for high in 0u8..=255 {
            let ram = vm.bus_mut().ram_mut();
            ram.map(0x100, &[0xcd; 256]).unwrap();
            ram.write_word(source, u16::from_le_bytes([!high, high]));
            ram.map(0xab, &[0x5a, 0, 0, 0xa5]).unwrap();
            // LDX #1 / TXS / LDX #$47 / LDY #$D2 / CLD / CLC / LDA / ADC / JSR.
            let operand = if high & 1 == 0 { 0x80 } else { 1 };
            ram.map(
                0x680,
                &[
                    0xa2, 1, 0x9a, 0xa2, 0x47, 0xa0, 0xd2, 0xd8, 0x18, 0xa9, operand, 0x69,
                    operand, 0x20, lo, hi, 0xea,
                ],
            )
            .unwrap();
            vm.set_pc(0x680);
            for _ in 0..8 {
                vm.step_cpu().unwrap();
            }
            let before = vm.cpu().registers().status;
            assert_eq!(vm.cpu().registers().pc, 0x68d);
            for _ in 0..6 {
                vm.step_cpu().unwrap();
            }
            let r = vm.cpu().registers();
            assert_eq!((r.pc, r.sp, r.a, r.x, r.y), (0x690, 1, high, 0x47, 0xd2));
            assert_eq!(
                r.status,
                (before & !0x82) | (high & 0x80) | if high == 0 { 2 } else { 0 }
            );
            let ram = vm.bus().ram();
            assert_eq!(ram.read_word(0xac), u16::from_le_bytes([!high, high]));
            assert_eq!((ram.read(0xab), ram.read(0xae)), (0x5a, 0xa5));
            assert!((0x102..0x200).all(|a| ram.read(a) == 0xcd));
        }
    }
}

#[atari_test::case]
fn arithmetic_callee_receives_original_inputs_and_returns_to_each_caller() {
    let n = lower(include_str!(
        "../../../tests/fixtures/outline_byte_call.act"
    ));
    for runtime in atari_test::runtimes!(Runtime) {
        let run = |enabled| {
            let cfg = Mir6502Config {
                optimization_goal: OptimizationGoal::Size,
                enable_address_outlining: enabled,
                ..Mir6502Config::optimized()
            };
            let out = mir6502::generate_output_with_config_and_runtime(&n, 0x3000, &cfg, runtime)
                .unwrap();
            let entry = out
                .routine_addresses
                .iter()
                .find(|r| r.name.eq_ignore_ascii_case("Shift"))
                .unwrap()
                .address;
            let helper = out
                .routine_addresses
                .iter()
                .find(|r| r.name.starts_with("ACTIONC.OUTLINE.Call."))
                .map(|r| r.address);
            assert_eq!(helper.is_some(), enabled);
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&out))
                .unwrap();
            let [lo, hi] = out.run_address.to_le_bytes();
            vm.bus_mut()
                .ram_mut()
                .map(0x680, &[0xa2, 3, 0x9a, 0x20, lo, hi, 0xea])
                .unwrap();
            let start = vm.cpu().cycles();
            let mut observed = vec![];
            for v in 0u8..=255 {
                let k = 1 + v % 3;
                let ram = vm.bus_mut().ram_mut();
                ram.write(0x600, k);
                ram.write(0x5a, v);
                ram.write(0x5b, !v);
                ram.write(0x1ff, 0xa5);
                vm.set_pc(0x680);
                let mut hit = false;
                let mut called = false;
                for _ in 0..100 {
                    let r = vm.cpu().registers();
                    if r.pc == 0x686 {
                        break;
                    }
                    if Some(r.pc) == helper {
                        assert_eq!(r.sp, 0xff);
                        hit = true;
                    }
                    if r.pc == entry {
                        assert_eq!((r.a, r.x, r.sp), (127, 2, 0xff));
                        observed.push((r.a, r.x, r.y, r.status, r.sp));
                        called = true;
                    }
                    vm.step_cpu().unwrap();
                }
                let r = vm.cpu().registers();
                assert_eq!((r.pc, r.sp, hit, called), (0x686, 3, enabled, true));
                let ram = vm.bus().ram();
                assert_eq!(
                    (ram.read(0x604), ram.read(0x605)),
                    (127u8.wrapping_add(v), 2u8.wrapping_sub(!v))
                );
                assert_eq!((ram.read(0x601), ram.read(0x1ff)), (10 + k, 0xa5));
                observed.push((r.a, r.x, r.y, r.status, r.sp));
            }
            (vm.cpu().cycles() - start, observed)
        };
        let (original, control) = run(false);
        let (outlined, trial) = run(true);
        assert_eq!(trial, control);
        eprintln!("{runtime:?} final call over 256 inputs, {original} -> {outlined} cycles");
    }
}

#[atari_test::case]
fn fixed_lane_leaf_stages_all_five_arguments_at_the_original_depth() {
    let n = lower(include_str!(
        "../../../tests/fixtures/outline_fixed_lanes.act"
    ));
    for runtime in atari_test::runtimes!(Runtime) {
        let cfg = Mir6502Config {
            optimization_goal: OptimizationGoal::Size,
            ..Mir6502Config::optimized()
        };
        let out =
            mir6502::generate_output_with_config_and_runtime(&n, 0x3000, &cfg, runtime).unwrap();
        let store = out
            .routine_addresses
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case("Store"))
            .unwrap()
            .address;
        let leaves: Vec<_> = out
            .routine_addresses
            .iter()
            .filter(|r| r.name.starts_with("ACTIONC.OUTLINE.Leaf."))
            .collect();
        assert_eq!(leaves.len(), 1);
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&out))
            .unwrap();
        let [lo, hi] = out.run_address.to_le_bytes();
        vm.bus_mut()
            .ram_mut()
            .map(0x680, &[0xa2, 3, 0x9a, 0x20, lo, hi, 0xea])
            .unwrap();
        for k in 1..=3 {
            let ram = vm.bus_mut().ram_mut();
            ram.write(0x600, k);
            ram.write(0xa5, 0x9b);
            ram.write(0x1ff, 0x5a);
            vm.set_pc(0x680);
            let mut visits = Vec::new();
            for _ in 0..100 {
                let r = vm.cpu().registers();
                if r.pc == 0x686 {
                    break;
                }
                if r.pc == store || r.pc == leaves[0].address {
                    visits.push((r.pc, r.sp))
                }
                if r.pc == store {
                    let m = vm.bus().ram();
                    assert_eq!(
                        (r.a, r.x, r.y, m.read(0xa3), m.read(0xa4), m.read(0xa5)),
                        (1, 2, 3, 4, 5, 0x9b)
                    );
                }
                vm.step_cpu().unwrap();
            }
            assert_eq!(visits, [(leaves[0].address, 0xff), (store, 0xff)]);
            let r = vm.cpu().registers();
            assert_eq!((r.pc, r.sp), (0x686, 3));
            let m = vm.bus().ram();
            assert_eq!((m.read(0x601), m.read(0x1ff)), (10 + k, 0x5a));
            for i in 0..5 {
                assert_eq!(m.read(0x610 + i), 1 + i as u8)
            }
        }
    }
}

// The call boundary can fall between either pair of word lanes. Exercise
// every low byte with both carry outcomes, and compare the live exit flags.
fn compare_word_helpers(
    source: &str,
    required_in_leaf: &[u8],
    expected: fn(u16, u16) -> (u16, u16),
) {
    let n = lower(source);
    for runtime in atari_test::runtimes!(Runtime) {
        let run = |enabled| {
            let cfg = Mir6502Config {
                optimization_goal: OptimizationGoal::Size,
                enable_address_outlining: enabled,
                ..Mir6502Config::optimized()
            };
            let out = mir6502::generate_output_with_config_and_runtime(&n, 0x30f7, &cfg, runtime)
                .unwrap();
            let leaves: Vec<_> = out
                .routine_addresses
                .iter()
                .filter(|r| r.name.starts_with("ACTIONC.OUTLINE.Leaf."))
                .map(|r| r.address)
                .collect();
            assert_eq!(!leaves.is_empty(), enabled);
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&out))
                .unwrap();
            let [lo, hi] = out.run_address.to_le_bytes();
            vm.bus_mut()
                .ram_mut()
                .map(0x680, &[0xa2, 3, 0x9a, 0x20, lo, hi, 0xea])
                .unwrap();
            let start = vm.cpu().cycles();
            let mut observed = Vec::new();
            for v in 0u8..=255 {
                let k = 1 + v % 3;
                let x = u16::from_le_bytes([v, v.rotate_right(3)]);
                let y = 0x8081;
                let ram = vm.bus_mut().ram_mut();
                ram.write(0x600, k);
                ram.write_word(0x620, x);
                ram.write_word(0x622, y);
                ram.write(0x1ff, 0xa5);
                vm.set_pc(0x680);
                let mut hit = false;
                let mut executed = [false; 256];
                for _ in 0..180 {
                    let r = vm.cpu().registers();
                    if r.pc == 0x686 {
                        break;
                    }
                    if leaves.contains(&r.pc) {
                        assert_eq!(r.sp, 0xff);
                        hit = true;
                    }
                    // Only count instruction starts inside a leaf. The caller
                    // and the initial Inputs call cannot satisfy this check.
                    if hit && r.sp == 0xff {
                        executed[usize::from(vm.bus().ram().read(r.pc))] = true;
                    }
                    vm.step_cpu().unwrap();
                }
                let r = vm.cpu().registers();
                assert_eq!((r.pc, r.sp, hit), (0x686, 3, enabled));
                if enabled {
                    for &opcode in required_in_leaf {
                        assert!(executed[usize::from(opcode)], "missing opcode {opcode:02x}");
                    }
                }
                let m = vm.bus().ram();
                assert_eq!((m.read(0x601), m.read(0x1ff)), (10 + k, 0xa5));
                assert_eq!((m.read_word(0x610), m.read_word(0x612)), expected(x, y));
                observed.push((r.a, r.x, r.y, r.status));
            }
            (out.bytes.len(), vm.cpu().cycles() - start, observed)
        };
        let (original, before, control) = run(false);
        let (small, after, trial) = run(true);
        assert!(small < original);
        assert_eq!(trial, control);
        eprintln!(
            "{runtime:?} {original} -> {small} bytes, {before} -> {after} cycles over 256 inputs"
        );
    }
}

#[atari_test::case]
fn arithmetic_helpers_preserve_carry_borrow_and_overflow() {
    compare_word_helpers(
        include_str!("../../../tests/fixtures/outline_words.act"),
        &[],
        |x, y| (x.wrapping_add(y), x.wrapping_sub(y)),
    );
}

#[atari_test::case]
fn arithmetic_helpers_use_the_selected_word_homes() {
    compare_word_helpers(
        include_str!("../../../tests/fixtures/outline_zp_homes.act"),
        &[],
        |x, y| (x.wrapping_add(y), x.wrapping_sub(y)),
    );
}

#[atari_test::case]
fn shared_and_and_accumulator_shifts_keep_flags_and_results() {
    compare_word_helpers(
        include_str!("../../../tests/fixtures/outline_shifts.act"),
        &[0x29, 0x0a, 0x4a], // AND immediate, ASL A, LSR A
        |x, _| (u16::from(((x as u8) & 127) << 2), (x >> 10) & 31),
    );
}

#[atari_test::case]
fn shared_word_shifts_propagate_carry_between_bytes() {
    compare_word_helpers(
        include_str!("../../../tests/fixtures/outline_rotate.act"),
        &[0x0a, 0x4a, 0x6a], // ASL A, LSR A, ROR A
        |x, _| ((x << 1) >> 8, (x >> 1) & 0xff),
    );
}
