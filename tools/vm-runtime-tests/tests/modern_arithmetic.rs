use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{
    CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind, OS_ROM_BASE, RunRequest,
    StopReason, VmRunner,
};

static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Source(PathBuf);
impl Source {
    fn new(source: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "actionc-arithmetic-{}-{}.act",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, source).unwrap();
        Self(path)
    }
}
impl Drop for Source {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn run(image: &[u8], runtime: Runtime, a: u16, b: u16) -> Vec<u8> {
    run_with_observer(image, runtime, a, b, false)
}

fn run_with_observer(image: &[u8], runtime: Runtime, a: u16, b: u16, observe: bool) -> Vec<u8> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut vm = CompilerVm::default();
    let profile = match runtime {
        Runtime::Standalone => ExecutionProfile::StandaloneObject,
        Runtime::ActionCart => {
            for (kind, name, base) in [
                (ImageKind::Cartridge, "action.rom", DEFAULT_CART_BASE),
                (ImageKind::Rom, "altirraos-xl.rom", OS_ROM_BASE),
            ] {
                vm.load_image_bytes(
                    kind,
                    name,
                    base,
                    std::fs::read(root.join("roms").join(name)).unwrap(),
                )
                .unwrap();
            }
            ExecutionProfile::CartridgeObject
        }
    };
    let load = vm.load_atari_object_for_execution(profile, image).unwrap();
    assert!(
        load.segments
            .iter()
            .all(|s| s.end < 0x600 || s.start > 0x6FF)
    );
    for address in 0x600..=0x6FF {
        vm.bus_mut().ram_mut().write(address, 0xCC);
    }
    for (address, value) in [(0x6E0, a), (0x6E2, b)] {
        for (i, byte) in value.to_le_bytes().into_iter().enumerate() {
            vm.bus_mut().ram_mut().write(address + i as u16, byte);
        }
    }
    // The synthetic object profiles do not boot the cartridge or DOS. Install
    // a returning handler and verify both dispatch and the non-return guard.
    // Keep captures outside the application's guarded result/input page.
    assert!(
        load.segments
            .iter()
            .all(|s| s.end < 0x700 || s.start > 0x743)
    );
    let mut handler = vec![
        0x8D, 0x20, 0x07, // STA $0720
        0x8E, 0x21, 0x07, // STX $0721
        0x8C, 0x22, 0x07, // STY $0722
        0xEE, 0x23, 0x07, // INC $0723: number of calls
    ];
    if observe {
        handler.extend_from_slice(&[
            0xAD, 0xE4, 0x06, 0x85, 0x80, // pointer from $06E4
            0xAD, 0xE5, 0x06, 0x85, 0x81, 0xA0, 0, 0xB1, 0x80, 0x8D, 0x40, 0x07, 0xC8, 0xB1, 0x80,
            0x8D, 0x41, 0x07,
        ]);
    }
    // Locate the handler away from its capture bytes, with no loaded overlap.
    assert!(
        load.segments
            .iter()
            .all(|s| s.end < 0x780 || s.start > 0x7C0)
    );
    handler.extend_from_slice(&[0xF8, 0x60]); // SED; RTS: exercise fallback
    vm.bus_mut().ram_mut().map(0x780, &handler).unwrap();
    vm.bus_mut().ram_mut().write(0x723, 0);
    match runtime {
        Runtime::ActionCart => vm
            .bus_mut()
            .ram_mut()
            .map(0x04CB, &[0x4C, 0x80, 7])
            .unwrap(),
        Runtime::Standalone => vm.bus_mut().ram_mut().write_word(0x000A, 0x0780),
    }
    let result = VmRunner::new(vm).run(RunRequest {
        max_steps: 15_000,
        history_len: 4,
        ..Default::default()
    });
    if result.memory().read(0x6FF) == 0xCC {
        assert_eq!(
            result.report.registers.a, 101,
            "noncompletion must be the arithmetic fault"
        );
        assert_eq!(
            (0x720..=0x723)
                .map(|a| result.memory().read(a))
                .collect::<Vec<_>>(),
            [101, 0, 101, 1]
        );
        assert_eq!(result.report.registers.status & 8, 0);
        let pc = result.report.registers.pc;
        assert_eq!(
            (
                result.memory().read(pc),
                result.memory().read(pc.wrapping_add(1))
            ),
            (0xB0, 0xFE)
        );
    } else {
        assert_eq!(
            result.memory().read(0x723),
            0,
            "successful arithmetic must not call Error"
        );
    }
    let mut bytes: Vec<_> = (0x600..=0x6FF)
        .map(|address| result.memory().read(address))
        .collect();
    if observe {
        bytes.extend((0x740..=0x741).map(|address| result.memory().read(address)));
    }
    bytes
}

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

#[atari_test::case]
fn widened_byte_arithmetic_wraps_before_storing_both_bytes() {
    let source = Source::new(
        "BYTE input=$6E0 CARD difference,sum,first=$602,second=$604,third=$606 \
         PROC Main() difference=100-input sum=13+input \
         first=difference second=sum difference=7-BYTE(difference) third=difference DO OD RETURN",
    );
    for runtime in atari_test::runtimes!(Runtime) {
        let compiled = compile_file(
            &source.0,
            &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime),
        )
        .unwrap();
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, compiled.object_bytes())
            .unwrap();
        vm.bus_mut().add_watchpoint(0x6E0);
        for input in 0..=u8::MAX {
            let mut case = vm.clone();
            case.bus_mut().ram_mut().write(0x6E0, input);
            case.bus_mut().ram_mut().map(0x601, &[0xCC; 8]).unwrap();
            let result = VmRunner::new(case).run(RunRequest {
                max_steps: 200,
                ..Default::default()
            });
            let bytes = (0x601..=0x608)
                .map(|address| result.memory().read(address))
                .collect::<Vec<_>>();
            assert_eq!(
                bytes,
                [
                    0xCC,
                    100u8.wrapping_sub(input),
                    0,
                    13u8.wrapping_add(input),
                    0,
                    7u8.wrapping_sub(100u8.wrapping_sub(input)),
                    0,
                    0xCC
                ],
                "{runtime:?} input {input}"
            );
            let case = result.into_vm();
            let reads = case
                .bus()
                .events()
                .iter()
                .filter(|e| e.address == 0x6E0 && e.access == actionc_vm::BusAccess::Read)
                .count();
            assert_eq!(reads, 2);
        }
    }
}

#[atari_test::case]
fn error_handler_observes_state_before_the_failed_operation() {
    for operation in ["/", "MOD", "==/", "==MOD"] {
        let expression = if operation.starts_with("==") {
            format!("q=a q {operation} b")
        } else {
            format!("q=a {operation} b")
        };
        let source = Source::new(&format!(
            "CARD a=$6E0,b=$6E2,observer=$6E4,state,q BYTE done=$6FF \
             PROC Main() observer=@state state=41 {expression} state=42 done=$A5 RETURN"
        ));
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ] {
            for runtime in atari_test::runtimes!(Runtime) {
                let compiled = compile_file(
                    &source.0,
                    &CompileOptions::for_mode(mode).with_runtime(runtime),
                )
                .unwrap();
                let bytes = run_with_observer(compiled.object_bytes(), runtime, 7, 0, true);
                assert_eq!(word(&bytes, 256), 41, "{operation}/{mode:?}/{runtime:?}");
                assert_eq!(bytes[255], 0xCC);
            }
        }
    }
}

#[test]
fn division_fault_uses_the_unmodified_cartridge_error_handler() {
    let source =
        Source::new("CARD a=$6E0,b=$6E2,q=$600 BYTE done=$6FF PROC Main() q=a/b done=$A5 RETURN");
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        let options = CompileOptions::for_mode(mode).with_runtime(Runtime::ActionCart);
        let compiled = compile_file(&source.0, &options).unwrap();
        let mut vm = CompilerVm::default();
        vm.prepare_execution_profile(ExecutionProfile::OriginalCompiler)
            .unwrap();
        vm.reset_cpu();
        for _ in 0..1_000_000 {
            vm.step_cpu().unwrap();
        }
        vm.load_atari_object(compiled.object_bytes()).unwrap();
        vm.bus_mut().ram_mut().write_word(0x6E0, 7);
        vm.bus_mut().ram_mut().write_word(0x6E2, 0);
        vm.bus_mut().ram_mut().write(0x6FF, 0xCC);
        vm.set_pc(compiled.run_address());
        let outcome = VmRunner::new(vm).run(RunRequest {
            max_steps: 300_000,
            stop_after_pc: Some(0xB889),
            history_len: 8,
        });
        assert_eq!(
            outcome.stop_reason(),
            StopReason::PcReached { pc: 0xB889 },
            "{mode:?}: Error must enter the monitor"
        );
        // The original SysErr formatted Y into numbuf: "101".
        assert_eq!(
            (0x550..0x554)
                .map(|a| outcome.memory().read(a))
                .collect::<Vec<_>>(),
            [3, b'1', b'0', b'1'],
            "{mode:?}"
        );
        assert_eq!(outcome.memory().read(0x6FF), 0xCC);
    }
}

#[atari_test::case]
fn byte_sums_and_differences_wrap_before_word_conversion() {
    let source = Source::new(
        "VOLATILE BYTE a=$6E0,b=$6E2 \
         CARD sum=$600,literal=$602,wide=$604,localSum=$606 \
         INT difference=$608,localDiff=$60A \
         BYTE narrow=$60C,converted=$60D,done=$6FF \
         PROC Main() BYTE x,y \
           sum=a+b difference=b-a wide=CARD(a)+b literal=200+100 \
           x=200 y=100 localSum=x+y localDiff=y-x narrow=x+y converted=BYTE(x+y) \
           done=$A5 RETURN",
    );
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        for runtime in atari_test::runtimes!(Runtime) {
            let compiled = compile_file(
                &source.0,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap();
            for (a, b) in [(200u8, 100u8), (255, 1), (0, 255), (128, 127)] {
                let bytes = run(compiled.object_bytes(), runtime, a.into(), b.into());
                assert_eq!(
                    [0, 2, 4, 6, 8, 10].map(|offset| word(&bytes, offset)),
                    [
                        a.wrapping_add(b).into(),
                        300,
                        u16::from(a) + u16::from(b),
                        44,
                        b.wrapping_sub(a).into(),
                        156,
                    ],
                    "{mode:?}/{runtime:?}/{a}/{b}",
                );
                assert_eq!(&bytes[12..14], &[44, 44]);
                assert_eq!(bytes[255], 0xA5);
            }
        }
    }
}

fn word(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}
fn byte_type(ty: &str) -> bool {
    matches!(ty, "BYTE" | "CHAR")
}

#[atari_test::case]
fn typed_literals_constants_and_static_images_share_division_semantics() {
    let source = Source::new(
        "CONST INT sq=INT(-513)/INT(256) \
         CONST INT sr=INT(-513) MOD INT(256) \
         CONST INT nq=INT(7)/INT(-3) \
         CONST INT nr=INT(7) MOD INT(-3) \
         CONST CARD uq=CARD(65535)/CARD(2) \
         CONST CARD ur=CARD(65535) MOD CARD(2) \
         CONST INT oq=INT($8000)/INT($FFFF) \
         CONST INT ore=INT($8000) MOD INT($FFFF) \
         INT ARRAY initial(8)=[sq sr nq nr uq ur oq ore] \
         CARD ARRAY output(16)=$600 BYTE done=$6FF \
         PROC Main() BYTE i \
           FOR i=0 TO 7 DO output(i)=initial(i) OD \
           output(8)=INT(-513)/INT(256) output(9)=INT(-513) MOD INT(256) \
           output(10)=INT(7)/INT(-3) output(11)=INT(7) MOD INT(-3) \
           output(12)=CARD(65535)/CARD(2) output(13)=CARD(65535) MOD CARD(2) \
           output(14)=INT($8000)/INT($FFFF) output(15)=INT($8000) MOD INT($FFFF) \
           done=$A5 RETURN",
    );
    let expected = [65534, 65535, 65534, 1, 32767, 1, 32768, 0];
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        for runtime in atari_test::runtimes!(Runtime) {
            let compiled = compile_file(
                &source.0,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap();
            let bytes = run(compiled.object_bytes(), runtime, 0, 1);
            for index in 0..16 {
                assert_eq!(
                    word(&bytes, index * 2),
                    expected[index % 8],
                    "{mode:?}/{runtime:?}/{index}"
                );
            }
            assert!(bytes[32..0xE0].iter().all(|byte| *byte == 0xCC));
            assert_eq!(bytes[255], 0xA5);
        }
    }
}

#[atari_test::case]
fn separate_divmod_keeps_fresh_source_captures() {
    for ty in ["INT", "CARD"] {
        let source = Source::new(&format!(
            "{ty} a=$6E0,b=$6E2 CARD qout=$600,rout=$602 BYTE done=$6FF \
             PROC Pair({ty} x,y) {ty} q,r q=x/y r=x MOD y qout=q rout=r RETURN \
             PROC Main() Pair(a,b) done=$A5 RETURN"
        ));
        for runtime in atari_test::runtimes!(Runtime) {
            let compiled = compile_file(
                &source.0,
                &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime),
            )
            .unwrap();
            // Source parameters are reloaded around the intervening local
            // store. Adjacent captured-MIR fusion must not equate those loads.
            assert!(!compiled.source_listing().contains("::DivMod"));
            for (a, b) in [
                (65535, 2),
                (32768, 65535),
                (65529, 3),
                (7, 65533),
                (65529, 65533),
                (50000, 40000),
                (513, 256),
                (1, 0),
            ] {
                let bytes = run(compiled.object_bytes(), runtime, a, b);
                if b == 0 {
                    assert_eq!(bytes[255], 0xCC);
                    continue;
                }
                let (a, b) = if ty == "INT" {
                    (i64::from(a as i16), i64::from(b as i16))
                } else {
                    (i64::from(a), i64::from(b))
                };
                let q = a.abs() / b.abs() * if (a < 0) != (b < 0) { -1 } else { 1 };
                let r = a - q * b;
                assert_eq!(
                    (word(&bytes, 0), word(&bytes, 2)),
                    (q as u16, r as u16),
                    "{ty}/{runtime:?}/{a}/{b}"
                );
                assert_eq!(bytes[255], 0xA5);
            }
        }
    }
}

#[atari_test::case]
fn narrow_helpers_keep_asymmetric_inputs_and_wide_divisors() {
    for (left_ty, right_ty, expected) in [
        ("BYTE", "BYTE", "DivU8"),
        ("CARD", "BYTE", "DivU16U8"),
        ("BYTE", "CARD", "DivU16"),
    ] {
        let source = Source::new(&format!(
            "{left_ty} a=$6E0 {right_ty} b=$6E2 CARD q=$600,r=$602 BYTE done=$6FF \
             PROC Main() q=a/b r=a MOD b done=$A5 RETURN"
        ));
        for runtime in atari_test::runtimes!(Runtime) {
            let compiled = compile_file(
                &source.0,
                &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime),
            )
            .unwrap();
            assert!(
                compiled.source_listing().contains(expected),
                "{left_ty}/{right_ty}/{runtime:?}: expected {expected}"
            );
            for (a, b) in [(65535u16, 2u16), (255, 256), (513, 7), (32768, 255), (1, 0)] {
                let bytes = run(compiled.object_bytes(), runtime, a, b);
                let a = if left_ty == "BYTE" { a & 255 } else { a };
                let b = if right_ty == "BYTE" { b & 255 } else { b };
                if b == 0 {
                    assert_eq!(bytes[255], 0xCC);
                    continue;
                }
                assert_eq!((word(&bytes, 0), word(&bytes, 2)), (a / b, a % b));
            }
        }
    }
}

#[atari_test::case]
fn modern_divmod_all_input_types_profiles_and_link_modes() {
    let cases = [
        (0, 1),
        (1, 0),
        (65535, 1),
        (65535, 2),
        (32768, 2),
        (32768, 65535),
        (65535, 32768),
        (65023, 256),
        (65023, 65280),
        (513, 65280),
        (65529, 3),
        (7, 65533),
        (65529, 65533),
        (32767, 256),
        (65535, 65535),
        (256, 0),
        (1, 256),
        (255, 2),
        (0, 0),
        (32768, 0),
        (100, 7),
        (128, 129),
        (255, 255),
        (50000, 40000),
        (513, 3),
        (1000, 7),
        (32767, 3),
        (256, 3),
    ];
    for lt in ["BYTE", "CHAR", "INT", "CARD"] {
        for rt in ["BYTE", "CHAR", "INT", "CARD"] {
            let source = Source::new(&format!(
                "{lt} a=$06E0,cq=$0604,cr=$0606 {rt} b=$06E2 \
                 CARD q=$0600,r=$0602 BYTE done=$06FF \
                 PROC Main() q=a/b r=a MOD b cq=a cq==/b cr=a cr==MOD b done=$A5 RETURN"
            ));
            for mode in [
                CompileMode::Compatibility,
                CompileMode::Optimized,
                CompileMode::Mir6502,
            ] {
                for runtime in atari_test::runtimes!(Runtime) {
                    let compiled = compile_file(
                        &source.0,
                        &CompileOptions::for_mode(mode).with_runtime(runtime),
                    )
                    .unwrap_or_else(|error| panic!("{lt}/{rt}/{mode:?}/{runtime:?}: {error}"));
                    for (a, b) in cases {
                        let label = format!("{lt}/{rt}/{mode:?}/{runtime:?}/{a}/{b}");
                        let bytes = run(compiled.object_bytes(), runtime, a, b);
                        assert_eq!(word(&bytes, 0xE0), a, "{label}: input a");
                        assert_eq!(word(&bytes, 0xE2), b, "{label}: input b");
                        assert!(
                            bytes[8..0xE0]
                                .iter()
                                .chain(bytes[0xE4..0xFF].iter())
                                .all(|v| *v == 0xCC),
                            "{label}: guards"
                        );
                        let left = if byte_type(lt) { a & 255 } else { a };
                        let right = if byte_type(rt) { b & 255 } else { b };
                        if right == 0 {
                            assert_eq!(bytes[255], 0xCC, "{label}: fault must not return");
                            assert!(
                                bytes[..8].iter().all(|v| *v == 0xCC),
                                "{label}: fault wrote a result"
                            );
                            continue;
                        }
                        let signed = lt != "CARD" && rt != "CARD" && (lt == "INT" || rt == "INT");
                        let (left, right) = if signed {
                            (i64::from(left as i16), i64::from(right as i16))
                        } else {
                            (i64::from(left), i64::from(right))
                        };
                        // Independent magnitude/sign oracle, including wrapped INT_MIN/-1.
                        let magnitude = left.abs() / right.abs();
                        let quotient = if (left < 0) != (right < 0) {
                            -magnitude
                        } else {
                            magnitude
                        };
                        let remainder = left - quotient * right;
                        let mask = if byte_type(lt) { 255 } else { 65535 };
                        let actual = [
                            word(&bytes, 0),
                            word(&bytes, 2),
                            word(&bytes, 4) & mask,
                            word(&bytes, 6) & mask,
                        ];
                        assert_eq!(
                            actual,
                            [
                                quotient as u16,
                                remainder as u16,
                                quotient as u16 & mask,
                                remainder as u16 & mask
                            ],
                            "{label}"
                        );
                        if byte_type(lt) {
                            assert_eq!(
                                (bytes[5], bytes[7]),
                                (0xCC, 0xCC),
                                "{label}: narrow guards"
                            );
                        }
                        assert_eq!(bytes[255], 0xA5, "{label}: completion");
                    }
                }
            }
        }
    }
}

#[atari_test::case]
fn a_second_byte_load_preserves_word_results_across_consumers() {
    use actionc::compiler::OptimizationGoal::{Balanced, Size};

    let source = Source::new(
        "BYTE a=$6E0,b=$6E2,positive=$6FE,done=$6FF CARD p=$600,q=$602,r=$604,s=$606,t=$608 \
         PROC Save(CARD n) t=n RETURN \
         PROC Main() p=CARD(a)*b q=CARD(a)*a r=CARD(a+1)*b s=CARD(b)*a+513 \
         Save(CARD(a)*b) IF CARD(a)*b>255 THEN positive=1 ELSE positive=0 FI \
         IF CARD(CARD(a)*b)>CARD(255) THEN done=1 ELSE done=0 FI RETURN",
    );
    // The standalone scheduler uses the ordinary integer product here.
    // Exercise the same consumers with the widened byte product under -Os.
    for (runtime, goal, helper) in [
        (Runtime::ActionCart, Balanced, "MultB"),
        (Runtime::Standalone, Balanced, "MultI"),
        (Runtime::Standalone, Size, "MultB"),
    ] {
        if atari_test::standalone_only!() && runtime != Runtime::Standalone {
            continue;
        }
        let options = CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(runtime)
            .with_optimization_goal(goal);
        let compiled = compile_file(&source.0, &options).unwrap();
        assert!(
            compiled.source_listing().contains(&format!("Runtime binding: {helper} ->")),
            "{runtime:?}/{goal:?}: expected {helper}"
        );
        for (a, b) in [(0, 255), (1, 255), (2, 128), (37, 11), (255, 255)] {
            let bytes = run(compiled.object_bytes(), runtime, a, b);
            assert_eq!(
                std::array::from_fn(|i| word(&bytes, i * 2)),
                [a * b, a * a, ((a + 1) & 255) * b, (b * a).wrapping_add(513), a * b],
            );
            // The product has INT type until explicitly converted to CARD.
            assert_eq!(bytes[254], u8::from((a * b) as i16 > 255));
            assert_eq!(bytes[255], u8::from(a * b > 255));
        }
    }
}

#[atari_test::case]
fn shared_shift_add_returns_both_lanes_for_different_counts_in_either_order() {
    let source = Source::new(
        "BYTE a=$6E0,b=$6E2,done=$6FF CARD p=$600,q=$602,r=$604,s=$606 \
         PROC Main() p=CARD(a)*40 q=24*CARD(b) r=CARD(a)*24 s=40*CARD(b) done=$A5 RETURN",
    );
    for runtime in atari_test::runtimes!(Runtime) {
        let compiled = compile_file(
            &source.0,
            &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime),
        )
        .unwrap();
        assert!(compiled.source_listing().contains("Runtime binding: MultBShift3"), "{runtime:?}");
        for (a, b) in [(0, 1), (255, 0), (127, 128), (1, 255), (255, 255)] {
            let bytes = run(compiled.object_bytes(), runtime, a, b);
            assert_eq!(bytes[255], 0xA5);
            assert_eq!(
                std::array::from_fn(|i| word(&bytes, i * 2)),
                [a * 40, b * 24, a * 24, b * 40]
            );
        }
    }
}

#[atari_test::case]
fn standalone_size_widened_products_preserve_both_lanes_and_the_live_parameter() {
    let source = Source::new(
        "BYTE a=$6E0,b=$6E2,done=$6FF CARD p=$600,q=$602,answer=$604
         CARD FUNC Hold(CARD keep)
           p=CARD(a)*CARD(b)
           q=CARD(a+1)*40
         RETURN(keep+1)
         PROC Main() answer=Hold($12FF) done=$A5 RETURN",
    );
    let options = CompileOptions::for_mode(CompileMode::Mir6502)
        .with_runtime(Runtime::Standalone)
        .with_optimization_goal(actionc::compiler::OptimizationGoal::Size);
    let compiled = compile_file(&source.0, &options).unwrap();
    let listing = compiled.source_listing();
    assert!(listing.contains("Runtime binding: MultB"));
    assert!(!listing.contains("Runtime binding: MultI"));
    for (a, b) in [(0, 0), (1, 255), (127, 128), (254, 255), (255, 255)] {
        let bytes = run(compiled.object_bytes(), Runtime::Standalone, a, b);
        assert_eq!(bytes[255], 0xA5);
        assert_eq!(word(&bytes, 0), a * b);
        assert_eq!(word(&bytes, 2), ((a + 1) & 255) * 40);
        assert_eq!(word(&bytes, 4), 0x1300);
    }
}

#[atari_test::case]
fn widened_bytes_keep_both_product_lanes_and_wrap_before_multiplication() {
    let source = Source::new(
        "BYTE a=$6E0,b=$6E2,done=$6FF CARD w=$6E0 INT s=$6E2 \
         CARD p=$600,q=$602,r=$604,t=$606,u=$608,v=$60A,wide=$60C INT signedProduct=$60E \
         PROC Main() \
         p=CARD(a)*CARD(b) q=255*CARD(a) r=CARD(b)*40 \
         t=CARD(a+1)*40 u=40*CARD(b-1) v=CARD(a)*255+513 \
         wide=w*40 signedProduct=s*40 done=$A5 RETURN",
    );
    for runtime in atari_test::runtimes!(Runtime) {
        let compiled = compile_file(
            &source.0,
            &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime),
        )
        .unwrap();
        let listing = compiled.source_listing();
        assert!(listing.contains("Runtime binding: MultB"), "{runtime:?}");
        assert!(listing.contains("Runtime binding: MultI"), "{runtime:?}");
        for (w, s) in [
            (0u16, 0u16),
            (1, 255),
            (255, 255),
            (256, 1),
            (0x807F, 0x8000),
            (0xFE80, 0xFFFF),
            (0xFFFF, 0xFE80),
        ] {
            let bytes = run(compiled.object_bytes(), runtime, w, s);
            let (a, b) = (w & 255, s & 255);
            assert_eq!(bytes[255], 0xA5);
            assert_eq!(
                std::array::from_fn(|i| word(&bytes, i * 2)),
                [
                    a * b,
                    255 * a,
                    b * 40,
                    ((a + 1) & 255) * 40,
                    ((b + 255) & 255) * 40,
                    (a * 255).wrapping_add(513),
                    w.wrapping_mul(40),
                    s.wrapping_mul(40)
                ],
                "{runtime:?} w={w} s={s}",
            );
        }
    }
}

#[atari_test::case]
fn modern_multiply_composition_constant_and_runtime_agree() {
    for constant in [false, true] {
        let operands = if constant {
            "BYTE(255)*BYTE(255)"
        } else {
            "a*b"
        };
        let source = Source::new(&format!(
            "BYTE a=$6E0,b=$6E2,done=$6FF INT q=$600,r=$602 CARD uq=$604,ur=$606 \
             PROC Main() q=({operands})/2 r=({operands}) MOD 2 \
             uq=CARD({operands})/CARD(2) ur=CARD({operands}) MOD CARD(2) done=$A5 RETURN"
        ));
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ] {
            for runtime in atari_test::runtimes!(Runtime) {
                let compiled = compile_file(
                    &source.0,
                    &CompileOptions::for_mode(mode).with_runtime(runtime),
                )
                .unwrap();
                let bytes = run(compiled.object_bytes(), runtime, 255, 255);
                assert_eq!(
                    [
                        word(&bytes, 0),
                        word(&bytes, 2),
                        word(&bytes, 4),
                        word(&bytes, 6)
                    ],
                    [(-255i16) as u16, 65535, 32512, 1],
                    "{mode:?}/{runtime:?}/constant={constant}"
                );
                assert_eq!(bytes[255], 0xA5);
            }
        }
    }
}

#[atari_test::case]
fn modern_fault_survives_dead_result_elimination_but_not_unexecuted_branch() {
    for operation in ["/", "MOD"] {
        for body in [
            format!("q=a {operation} b q=0"),
            format!("IF a THEN q=a {operation} b FI q=0"),
            format!("q=0*(a {operation} b)"),
            format!("q=(a {operation} b)*0"),
        ] {
            let conditional = body.starts_with("IF");
            let source = Source::new(&format!(
                "CARD a=$6E0,b=$6E2,q BYTE done=$6FF PROC Main() {body} done=$A5 RETURN"
            ));
            for mode in [
                CompileMode::Compatibility,
                CompileMode::Optimized,
                CompileMode::Mir6502,
            ] {
                for runtime in atari_test::runtimes!(Runtime) {
                    let compiled = compile_file(
                        &source.0,
                        &CompileOptions::for_mode(mode).with_runtime(runtime),
                    )
                    .unwrap();
                    for a in [0, 1] {
                        let bytes = run(compiled.object_bytes(), runtime, a, 0);
                        assert_eq!(
                            bytes[255],
                            if conditional && a == 0 { 0xA5 } else { 0xCC },
                            "{mode:?}/{runtime:?}/{body}/a={a}"
                        );
                    }
                }
            }
        }
    }
}

#[atari_test::case]
fn direct_word_results_keep_both_bytes_and_neighboring_storage() {
    let source = Source::new(
        "CARD left=$6E0,right=$6E2
         CARD x,y,total,diff,either,both,changed,twice
         CARD o0=$602,o1=$604,o2=$606,o3=$608,o4=$60A,o5=$60C
         BYTE flags=$60E,done=$6FF
         PROC Main()
           x=left y=right
           total=BYTE(x)+y diff=BYTE(x)-y
           either=x%y both=x&y changed=x!y twice=x+x
           o0=total o1=diff o2=either o3=both o4=changed o5=twice
           flags=0
           IF total<y THEN flags=1 FI
           IF x<y THEN flags==+2 FI
           IF changed=0 THEN flags==+4 FI
           done=1
         RETURN",
    );
    for runtime in atari_test::runtimes!(Runtime) {
        let compiled = compile_file(
            &source.0,
            &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime),
        )
        .unwrap();
        // Both stores should immediately follow their byte operations.
        let listing = compiled.source_listing();
        let instructions: Vec<_> = listing
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let op = fields.next()?.split('.').next()?;
                (op.len() == 3 && op.bytes().all(|c| c.is_ascii_uppercase()))
                    .then(|| (op, fields.next().unwrap_or("")))
            })
            .collect();
        for (op, name) in [
            ("ADC", "total"),
            ("SBC", "diff"),
            ("ORA", "either"),
            ("AND", "both"),
            ("EOR", "changed"),
            ("ADC", "twice"),
        ] {
            for suffix in ["", "+1"] {
                let dst = format!("global_{name}{suffix}");
                assert!(
                    instructions
                        .windows(2)
                        .any(|w| w[0].0 == op && w[1] == ("STA", dst.as_str())),
                    "{runtime:?} missing {op} followed by a store to {dst}"
                );
            }
        }
        for (x, y) in [
            (0u16, 0u16),
            (0, 1),
            (255, 1),
            (0x80, 0x7fff),
            (0x8000, 0x8000),
            (0xabcd, 0x12ef),
            (0xffff, 0xffff),
            (1, 0xffff),
        ] {
            let bytes = run(compiled.object_bytes(), runtime, x, y);
            let low = x & 255;
            let sum = low.wrapping_add(y);
            let words = [
                sum,
                low.wrapping_sub(y),
                x | y,
                x & y,
                x ^ y,
                x.wrapping_add(x),
            ];
            let flags = u8::from(sum < y) | (u8::from(x < y) << 1) | (u8::from(x == y) << 2);
            let mut expected = vec![0xcc];
            expected.extend(words.into_iter().flat_map(u16::to_le_bytes));
            expected.extend([flags, 0xcc]);
            assert_eq!(bytes[0xff], 1);
            assert_eq!(&bytes[1..16], expected, "{runtime:?} x={x} y={y}");
        }
    }
}
