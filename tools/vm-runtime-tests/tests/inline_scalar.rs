use actionc::compiler::Runtime;
use actionc::mir6502::{self, Mir6502Config};
use actionc_vm::{RunRequest, StopReason, VmRunner};
#[path = "support/fixed_point.rs"]
#[allow(dead_code)]
mod support;

fn compile(source: &str, inline: bool, runtime: Runtime) -> Vec<u8> {
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let sem = actionc::semantic::ir::lower_program(&ast, &model);
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap();
    let mut config = Mir6502Config::optimized();
    config.enable_small_leaf_inlining = inline;
    let output =
        mir6502::generate_output_with_config_and_runtime(&nir, 0x3000, &config, runtime).unwrap();
    actionc::codegen::format_load_file(&output)
}

#[atari_test::case]
fn complete_long_calls_preserve_both_results_across_repeated_calls_in_both_runtimes() {
    for (ty, operator) in [("LONGCARD", "+"), ("LONGINT", "-")] {
        let source = format!(
            "{ty} a=$600,b=$604,output=$610 BYTE done=$620 INLINE {ty} FUNC Combine({ty} left,right) RETURN(left{operator}right) PROC Main() output=Combine(a,b)+Combine(b,a) done=$A5 RETURN"
        );
        for runtime in atari_test::runtimes!(Runtime) {
            for inline in [false, true] {
                let image = compile(&source, inline, runtime);
                for a in [0u32, 1, 65535, 65536, 0x7fff_ffff, 0x8000_0000, u32::MAX] {
                    for b in [0u32, 1, 0x8000_0001, u32::MAX] {
                        let (mut vm, profile) = support::vm_for(runtime);
                        vm.load_atari_object_for_execution(profile, &image).unwrap();
                        vm.bus_mut().ram_mut().map(0x600, &a.to_le_bytes()).unwrap();
                        vm.bus_mut().ram_mut().map(0x604, &b.to_le_bytes()).unwrap();
                        let outcome = VmRunner::new(vm).run(RunRequest {
                            max_steps: 30_000,
                            history_len: 8,
                            ..Default::default()
                        });
                        assert_eq!(
                            outcome.stop_reason(),
                            StopReason::StepLimit { max_steps: 30_000 }
                        );
                        assert_eq!(
                            outcome.memory().read(0x620),
                            0xA5,
                            "{runtime:?}, inline={inline}: {:?}",
                            outcome.report
                        );
                        let result = u32::from_le_bytes(std::array::from_fn(|i| {
                            outcome.memory().read(0x610 + i as u16)
                        }));
                        let expected = if operator == "+" {
                            a.wrapping_add(b).wrapping_mul(2)
                        } else {
                            0
                        };
                        assert_eq!(
                            result, expected,
                            "{runtime:?}, inline={inline}, {operator}: {a},{b}"
                        );
                    }
                }
            }
        }
    }
}

#[atari_test::case]
fn retained_wide_helpers_preserve_results_order_and_nonreturning_faults() {
    use actionc::compiler::CompileMode;
    for (expression, kind) in [
        ("LONGINT(left)*LONGINT(right)", 0),
        ("LONGINT(left)/LONGINT(right)", 1),
        ("LONGINT(left) MOD LONGINT(right)", 2),
        (
            "(LONGINT(left)*LONGINT(right))+(LONGINT(right)*LONGINT(left+1))",
            3,
        ),
    ] {
        let source = format!(
            "INT a=$6E0,b=$6E2 LONGINT output=$600 BYTE done=$6DF INLINE LONGINT FUNC Map(INT left,right) RETURN({expression}) PROC Main() output=Map(a,b) done=$A5 RETURN"
        );
        for runtime in atari_test::runtimes!(Runtime) {
            for inline in [false, true] {
                let image = compile(&source, inline, runtime);
                for a in [i16::MIN, -4097, -1, 0, 1, 4095, i16::MAX] {
                    for b in [i16::MIN, -4095, -1, 0, 1, 4096, i16::MAX] {
                        let fault = (kind == 1 || kind == 2) && b == 0;
                        support::execute(
                            &image,
                            CompileMode::Mir6502,
                            runtime,
                            (a, b),
                            fault,
                            |page| {
                                if fault {
                                    return;
                                }
                                let (left, right) = (i32::from(a), i32::from(b));
                                let value = match kind {
                                    0 => left.wrapping_mul(right),
                                    1 => left.wrapping_div(right),
                                    2 => left.wrapping_rem(right),
                                    _ => left.wrapping_mul(right).wrapping_add(
                                        right.wrapping_mul(i32::from(a.wrapping_add(1))),
                                    ),
                                };
                                page[..4].copy_from_slice(&value.to_le_bytes());
                            },
                        );
                    }
                }
            }
        }
    }
}

fn leaf_goal_run(
    source: &str,
    runtime: Runtime,
    goal: actionc::compiler::OptimizationGoal,
) -> (usize, Vec<(u8, u8)>, u64) {
    run_bytes(source, runtime, goal, true, 0x3000)
}

fn run_bytes(
    source: &str,
    runtime: Runtime,
    goal: actionc::compiler::OptimizationGoal,
    inline: bool,
    origin: u16,
) -> (usize, Vec<(u8, u8)>, u64) {
    let config = Mir6502Config {
        optimization_goal: goal,
        enable_small_leaf_inlining: inline,
        ..Mir6502Config::optimized()
    };
    run_config(source, runtime, &config, origin)
}

fn run_config(
    source: &str,
    runtime: Runtime,
    config: &Mir6502Config,
    origin: u16,
) -> (usize, Vec<(u8, u8)>, u64) {
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let sem = actionc::semantic::ir::lower_program(&ast, &model);
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap();
    let output =
        mir6502::generate_output_with_config_and_runtime(&nir, origin, config, runtime).unwrap();
    let image = actionc::codegen::format_load_file(&output);
    let (mut vm, profile) = support::vm_for(runtime);
    vm.load_atari_object_for_execution(profile, &image).unwrap();
    let entry = output.run_address;
    let mut results = Vec::new();
    let start = vm.cpu().cycles();
    for x in 0..=255 {
        let ram = vm.bus_mut().ram_mut();
        ram.map(0x680, &[0x20, entry as u8, (entry >> 8) as u8, 0xea]).unwrap();
        ram.write(0x600, x);
        ram.write(0x601, 0xcc);
        let sp = vm.cpu().registers().sp;
        vm.set_pc(0x680);
        while vm.cpu().registers().pc != 0x683 {
            assert!(vm.cpu().cycles() - start < 1_000_000);
            vm.step_cpu().unwrap();
        }
        assert_eq!(sp, vm.cpu().registers().sp);
        let ram = vm.bus().ram();
        results.push((ram.read(0x601), ram.read(0xa0)));
    }
    (image.len(), results, vm.cpu().cycles() - start)
}

#[atari_test::case]
fn size_preserves_the_public_result_without_growing_for_an_inline_request() {
    use actionc::compiler::OptimizationGoal::{Balanced, Size};
    let src = "BYTE input=$600,output=$601 INLINE BYTE FUNC Map(BYTE value)
        IF (value AND $80)#0 THEN RETURN((value LSH 1) XOR $1B) FI RETURN(value LSH 1)
        PROC Main() output=Map(input) RETURN";
    for runtime in atari_test::runtimes!(Runtime) {
        let a = leaf_goal_run(src, runtime, Balanced);
        let b = leaf_goal_run(src, runtime, Size);
        // Both default goals can keep the call. The linked balanced inliner
        // accepts the growing expansion, so keep that strict size comparison.
        let linked_size = if runtime == Runtime::Standalone {
            let config = Mir6502Config {
                enable_placement_consolidation: false,
                ..Mir6502Config::optimized()
            };
            let linked = run_config(src, runtime, &config, 0x3000);
            assert_eq!(a.1, linked.1);
            assert!(b.0 <= a.0, "{runtime:?}: {} vs {}", b.0, a.0);
            linked.0
        } else {
            a.0
        };
        assert!(b.0 < linked_size, "{runtime:?}: {} vs {linked_size}", b.0);
        assert_eq!(a.1, b.1);
        for (x, &(out, _)) in b.1.iter().enumerate() {
            assert_eq!(out, ((x as u8) << 1) ^ if x >= 128 { 0x1b } else { 0 });
        }
    }
}

#[atari_test::case]
fn speed_spends_bytes_only_for_a_measured_cycle_win() {
    use actionc::compiler::OptimizationGoal::{Balanced, Speed};
    let src = "BYTE input=$600,output=$601 BYTE FUNC ShiftMix(BYTE x) RETURN((((((((((x LSH 5) XOR 1) RSH 5) XOR 2) LSH 5) XOR 3) RSH 5) XOR 4) LSH 5) XOR 5) PROC Main() output=ShiftMix(input) RETURN";
    for runtime in atari_test::runtimes!(Runtime) {
        let a = leaf_goal_run(src, runtime, Balanced);
        let b = leaf_goal_run(src, runtime, Speed);
        assert_eq!(a.1, b.1);
        assert!(b.0 > a.0 && b.2 < a.2, "{runtime:?}: {} {} bytes, {} {} cycles", a.0,b.0,a.2,b.2);
    }
}

#[atari_test::case]
fn boolean_actual_is_evaluated_once_and_the_caller_and_public_slot_agree() {
    use actionc::compiler::OptimizationGoal::Speed;
    for requested in ["", "INLINE "] {
        let source = format!("BYTE input=$600,output=$601,count=$602
            BYTE FUNC ReadOnce() count==+1 RETURN(input)
            {requested}BYTE FUNC Either(BYTE x) RETURN(x=3 OR x=9)
            PROC Main()
              count=0
              output=Either(ReadOnce())
              IF count#1 THEN output=99 FI
            RETURN");
        for runtime in atari_test::runtimes!(Runtime) {
            let (_, results, _) = leaf_goal_run(&source, runtime, Speed);
            for (x, pair) in results.into_iter().enumerate() {
                let expected = u8::from(matches!(x, 3 | 9));
                assert_eq!(pair, (expected, expected), "{runtime:?} {requested}x={x}");
            }
        }
    }
}

#[atari_test::case]
fn branch_on_known_results_preserves_exact_bytes_and_argument_effects() {
    use actionc::compiler::OptimizationGoal::Balanced;
    let probes = [
        (
            "BYTE FUNC Pick(BYTE x) IF x=3 THEN RETURN(3) FI RETURN(9)",
            "=3",
        ),
        (
            "Color FUNC Pick(BYTE x) IF x=3 THEN RETURN(Color.Red) FI RETURN(Color.Blue)",
            "=Color.Red",
        ),
        ("BYTE FUNC Pick(BYTE x) RETURN(x<128)", "#0"),
        (
            "BYTE FUNC Pick(BYTE x) RETURN((x=3 OR x=9) AND x<128)",
            "=0",
        ),
        (
            "BYTE FUNC Pick(BYTE x) IF x=3 THEN RETURN(3) FI IF x=9 THEN RETURN(9) FI RETURN(255)",
            "<10",
        ),
    ];
    for (i, (body, test)) in probes.into_iter().enumerate() {
        for request in ["", "INLINE "] {
            let input = if i == 3 { "ReadOnce()" } else { "raw" };
            let source = format!(
                "TYPE Color=ENUM [Red=3 Blue=9]
                BYTE raw=$600,result=$601,count=$602,slot=$A0
                BYTE FUNC ReadOnce() count==+1 RETURN(raw)
                {request}{body}
                PROC Main()
                  count=0
                  IF Pick({input}){test} THEN result=slot FI
                  IF count#{} THEN result=77 FI
                RETURN",
                u8::from(i == 3)
            );
            for runtime in atari_test::runtimes!(Runtime) {
                let origin = if i == 2 { 0x30eb } else { 0x3000 };
                let run = |inline| run_bytes(&source, runtime, Balanced, inline, origin);
                let control = run(false);
                let selected = run(true);
                assert_eq!(selected.1, control.1, "{runtime:?} {source}");
                for (x, (result, slot)) in selected.1.into_iter().enumerate() {
                    let matched = matches!(x, 3 | 9);
                    let (byte, taken) = match i {
                        0 | 1 => (if x == 3 { 3 } else { 9 }, x == 3),
                        2 => (u8::from(x < 128), x < 128),
                        3 => (u8::from(matched), !matched),
                        _ => (if matched { x as u8 } else { 255 }, matched),
                    };
                    assert_eq!(
                        (result, slot),
                        (if taken { byte } else { 0xcc }, byte),
                        "{source} x={x}"
                    );
                }
            }
        }
    }
}

#[atari_test::case]
fn branch_overwrites_keep_the_other_arms_public_result() {
    use actionc::compiler::OptimizationGoal::Balanced;
    for runtime in atari_test::runtimes!(Runtime) {
        for (body,test) in [
            ("IF x=3 THEN RETURN(3) FI RETURN(9)", "=3"),
            ("RETURN(x=3 OR x=9)", "=1"),
            ("IF x=3 THEN RETURN(3) FI IF x=9 THEN RETURN(9) FI RETURN(255)", "<10"),
        ] {
            for arm in ["result=slot", "slot=10 result=slot"] {
                let source = format!("BYTE raw=$600,result=$601,slot=$A0
                    INLINE BYTE FUNC Pick(BYTE x) {body}
                    PROC Main()
                      IF Pick(raw){test} THEN {arm} ELSE slot=8 FI
                    RETURN");
                let run = |inline| run_bytes(&source, runtime, Balanced, inline, 0x3000);
                assert_eq!(run(true).1, run(false).1, "{runtime:?} {source}");
            }
        }
    }
}

#[test]
fn direct_two_captures_keep_argument_order_across_distant_edges() {
    check_direct_two_captures_keep_argument_order_across_distant_edges(&[Runtime::ActionCart], true);
}

#[atari_test::case]
fn direct_two_captures_keep_argument_order_across_distant_edges_standalone() {
    check_direct_two_captures_keep_argument_order_across_distant_edges(&[Runtime::Standalone], true);
}

#[atari_test::case]
fn standalone_semantics_direct_two_captures_keep_argument_order_across_distant_edges() {
    check_direct_two_captures_keep_argument_order_across_distant_edges(&[Runtime::Standalone], false);
}

fn check_direct_two_captures_keep_argument_order_across_distant_edges(runtimes: &[Runtime], check_quality: bool) {
    use actionc::compiler::OptimizationGoal::Balanced;
    // Force a successor beyond relative branch reach even after local folding.
    let body = "result==+1 ".repeat(64);
    let source = format!(
        "BYTE raw=$600,result=$601,visits=$602
        BYTE FUNC ReadOnce() visits==+1 RETURN(visits)
        INLINE BYTE FUNC Pick(BYTE a,b) IF a<b THEN RETURN(3) FI RETURN(9)
        PROC Main()
          result=0 visits=raw
          IF Pick(ReadOnce(),ReadOnce())=3 THEN {body} FI
        RETURN"
    );
    for &runtime in runtimes {
        for origin in [0x3000, 0x30d0] {
            let run = |inline| run_bytes(&source, runtime, Balanced, inline, origin);
            let selected = run(true);
            let control = run(false);
            assert_eq!(selected.1, control.1);
            if check_quality {
                assert!(selected.2 < control.2, "{runtime:?} at ${origin:04x}");
            }
            assert!(selected.0 > 128);
            for (x, pair) in selected.1.into_iter().enumerate() {
                assert_eq!(
                    pair,
                    if x == 254 { (0, 9) } else { (64, 3) },
                    "{runtime:?} x={x}"
                );
            }
        }
    }
}
