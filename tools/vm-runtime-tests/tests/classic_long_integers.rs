use actionc::codegen::{
    CodegenProfile, format_load_file, generate_semir_profile_at_origin_with_runtime,
};
use actionc::compiler::Runtime;
use actionc_vm::{
    CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind, OS_ROM_BASE, RunRequest,
    StopReason, VmRunner,
};
use std::path::Path;

fn check(source: &str, inputs: &[(u32, u32)], expected: impl Fn(u32, u32, &mut [u8])) {
    check_profiles(
        source,
        &[CodegenProfile::Compat, CodegenProfile::Modern],
        inputs,
        expected,
    );
}

fn check_profiles(
    source: &str,
    profiles: &[CodegenProfile],
    inputs: &[(u32, u32)],
    expected: impl Fn(u32, u32, &mut [u8]),
) {
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let semir = actionc::semantic::ir::lower_program(&ast, &model);
    for &profile in profiles {
        for runtime in atari_test::runtimes!(Runtime) {
            let output =
                generate_semir_profile_at_origin_with_runtime(&semir, 0x3000, profile, runtime)
                    .unwrap_or_else(|errors| panic!("{profile:?}/{runtime:?}: {errors:?}"));
            let image = format_load_file(&output);
            for &(a, b) in inputs {
                let mut vm = CompilerVm::default();
                let execution = if runtime == Runtime::ActionCart {
                    for (kind, name, base) in [
                        (ImageKind::Cartridge, "action.rom", DEFAULT_CART_BASE),
                        (ImageKind::Rom, "altirraos-xl.rom", OS_ROM_BASE),
                    ] {
                        vm.load_image_bytes(
                            kind,
                            name,
                            base,
                            std::fs::read(
                                Path::new(env!("CARGO_MANIFEST_DIR"))
                                    .join("../../roms")
                                    .join(name),
                            )
                            .unwrap(),
                        )
                        .unwrap();
                    }
                    ExecutionProfile::CartridgeObject
                } else {
                    ExecutionProfile::StandaloneObject
                };
                let load = vm
                    .load_atari_object_for_execution(execution, &image)
                    .unwrap();
                assert!(
                    load.segments
                        .iter()
                        .all(|segment| segment.end < 0x600 || segment.start > 0x6FF)
                );
                let mut page = vec![0xCC; 256];
                word(&mut page, 0xE0, a);
                word(&mut page, 0xE4, b);
                for (offset, &value) in page.iter().enumerate() {
                    vm.bus_mut().ram_mut().write(0x600 + offset as u16, value);
                }
                expected(a, b, &mut page);
                page[255] = 0xA5;
                let outcome = VmRunner::new(vm).run(RunRequest {
                    max_steps: 100_000,
                    history_len: 16,
                    ..Default::default()
                });
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps: 100_000 }
                );
                let actual: Vec<_> = (0x600..=0x6FF)
                    .map(|address| outcome.memory().read(address))
                    .collect();
                assert_eq!(
                    actual, page,
                    "{profile:?}/{runtime:?} a={a:08X} b={b:08X}; {:?}",
                    outcome.report
                );
            }
        }
    }
}

fn word(page: &mut [u8], offset: usize, value: u32) {
    page[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

#[atari_test::case]
fn classic_long_arithmetic_casts_and_comparisons_keep_all_bytes() {
    let source = r#"
LONGCARD a=$6E0,b=$6E4
LONGCARD ARRAY out(16)=$601
BYTE ARRAY flags(12)=$650
BYTE done=$6FF
PROC Main()
 BYTE i
 out(0)=a+b out(1)=a-b out(2)=a&b out(3)=a% b out(4)=a XOR b
 out(5)=-LONGINT(a) out(6)=LONGCARD(INT(a))
 out(7)=LONGCARD(CARD(a)*CARD(b)) out(8)=LONGCARD(CARD(a))*CARD(b)
 out(9)=a LSH b out(10)=a RSH b out(11)=a*b
 out(12)=0 out(13)=0 out(14)=0 out(15)=0
 IF b#0 THEN out(12)=a/b out(13)=a MOD b out(14)=LONGINT(a)/LONGINT(b) out(15)=LONGINT(a) MOD LONGINT(b) FI
 FOR i=0 TO 11 DO flags(i)=0 OD
 IF a=b THEN flags(0)=1 FI
 IF a#b THEN flags(1)=1 FI
 IF a<b THEN flags(2)=1 FI
 IF a<=b THEN flags(3)=1 FI
 IF a>b THEN flags(4)=1 FI
 IF a>=b THEN flags(5)=1 FI
 IF LONGINT(a)=LONGINT(b) THEN flags(6)=1 FI
 IF LONGINT(a)#LONGINT(b) THEN flags(7)=1 FI
 IF LONGINT(a)<LONGINT(b) THEN flags(8)=1 FI
 IF LONGINT(a)<=LONGINT(b) THEN flags(9)=1 FI
 IF LONGINT(a)>LONGINT(b) THEN flags(10)=1 FI
 IF LONGINT(a)>=LONGINT(b) THEN flags(11)=1 FI
 done=$A5 DO OD
RETURN
"#;
    let values = [
        0u32, 1, 7, 31, 32, 255, 65535, 65536, 0x12345678, 0x7FFFFFFF, 0x80000000, 0xFFFFFFFF,
    ];
    let inputs: Vec<_> = values
        .into_iter()
        .flat_map(|a| values.into_iter().map(move |b| (a, b)))
        .collect();
    check(source, &inputs, |a, b, page| {
        let (sa, sb) = (a as i32, b as i32);
        let expected = [
            a.wrapping_add(b),
            a.wrapping_sub(b),
            a & b,
            a | b,
            a ^ b,
            a.wrapping_neg(),
            a as i16 as i32 as u32,
            (a as u16).wrapping_mul(b as u16) as i16 as i32 as u32,
            u32::from(a as u16) * u32::from(b as u16),
            if b < 32 { a << b } else { 0 },
            if b < 32 { a >> b } else { 0 },
            a.wrapping_mul(b),
            if b == 0 { 0 } else { a / b },
            if b == 0 { 0 } else { a % b },
            if sb == 0 {
                0
            } else {
                sa.wrapping_div(sb) as u32
            },
            if sb == 0 {
                0
            } else {
                sa.wrapping_rem(sb) as u32
            },
        ];
        for (index, value) in expected.into_iter().enumerate() {
            word(page, 1 + 4 * index, value);
        }
        page[0x50..0x5C].copy_from_slice(
            &[
                a == b,
                a != b,
                a < b,
                a <= b,
                a > b,
                a >= b,
                sa == sb,
                sa != sb,
                sa < sb,
                sa <= sb,
                sa > sb,
                sa >= sb,
            ]
            .map(u8::from),
        );
    });
}

#[atari_test::case]
fn classic_long_calls_stage_all_bytes_and_preserve_nested_results() {
    let source = |body: &str| {
        format!(
            r#"
LONGCARD a=$6E0,b=$6E4,result=$601,repeated=$605
BYTE calls=$609,done=$6FF
LONGCARD FUNC Echo(LONGCARD value)
 calls==+1
RETURN(value)
LONGCARD FUNC Combine(LONGCARD left,right BYTE bias)
RETURN(left+right+LONGCARD(bias))
LONGCARD FUNC POINTER callback(LONGCARD value)
PROC Main()
 LONGCARD first,second
 calls=0 callback=@Echo
 {body}
 done=$A5 DO OD
RETURN
"#
        )
    };
    let nested =
        source("result=Combine(callback(a),Echo(b),7) repeated=Combine(Echo(b),callback(a),9)");
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(&nested).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let semir = actionc::semantic::ir::lower_program(&ast, &model);
    for runtime in atari_test::runtimes!(Runtime) {
        let errors = generate_semir_profile_at_origin_with_runtime(
            &semir,
            0x3000,
            CodegenProfile::Compat,
            runtime,
        )
        .expect_err("compat must reject nested routine-call arguments");
        assert_eq!(errors.len(), 2, "{runtime:?}: {errors:?}");
        assert!(
            errors.iter().all(|error| error.message
                == "compat profile rejects function calls as routine call arguments"),
            "{runtime:?}: {errors:?}"
        );
    }
    // Explicit source temporaries preserve full-width call coverage in both
    // classic profiles; nested arguments remain a modern-only source shape.
    let staged = source(
        "first=callback(a) second=Echo(b) result=Combine(first,second,7) \
         first=Echo(b) second=callback(a) repeated=Combine(first,second,9)",
    );
    let inputs = [
        (0, 0),
        (0x12345678, 0x87654321),
        (0xFFFFFFFF, 1),
        (0x7FFFFFFF, 0x10002),
    ];
    let expected = |a: u32, b: u32, page: &mut [u8]| {
        word(page, 1, a.wrapping_add(b).wrapping_add(7));
        word(page, 5, a.wrapping_add(b).wrapping_add(9));
        page[9] = 4;
    };
    check(&staged, &inputs, expected);
    check_profiles(&nested, &[CodegenProfile::Modern], &inputs, expected);
}

#[atari_test::case]
fn classic_long_compounds_capture_places_and_read_after_rhs_effects() {
    check(
        r#"
LONGCARD a=$6E0,b=$6E4
LONGCARD ARRAY data(2)=$601
LONGCARD captured=$609
LONGCARD POINTER ptr
CARD narrow=$641
BYTE calls=$645,done=$6FF
LONGCARD FUNC Change()
 calls==+1 ptr=$620 data(0)=a narrow=7
RETURN(b)
PROC Main()
 calls=0 ptr=@data data(0)=0 narrow=0
 ptr(0)==+Change()
 captured=data(0)
 narrow==+Change()
 done=$A5 DO OD
RETURN
"#,
        &[
            (0xFFFF0001, 0x12345678),
            (0xFFFFFFFF, 1),
            (0x80000000, 0x80000000),
        ],
        |a, b, page| {
            // The second Change deliberately resets data(0) after the first compound.
            word(page, 1, a);
            word(page, 9, a.wrapping_add(b));
            page[0x41..0x43].copy_from_slice(&(7u16.wrapping_add(b as u16)).to_le_bytes());
            page[0x45] = 2;
        },
    );
}

#[atari_test::case]
fn classic_long_case_guards_and_indirect_targets_preserve_call_order() {
    check(
        r#"
LONGCARD a=$6E0,b=$6E4,result=$601,selected=$605
LONGCARD FUNC POINTER callback(LONGCARD n)
BYTE guards=$609,done=$6FF
LONGCARD FUNC First(LONGCARD n)
RETURN(n+$10000)
LONGCARD FUNC Second(LONGCARD n)
RETURN(n+$20000)
LONGCARD FUNC Switch()
 callback=@Second
RETURN(a)
BYTE FUNC Guard()
 guards==+1
RETURN(1)
PROC Main()
 callback=@First guards=0 result=callback(Switch())
 selected=CASE b OF
 WHEN $10001 IF Guard() THEN
 a
 WHEN $20001 IF Guard() THEN
 a+1
 ELSE
 LONGCARD(7)
 ESAC
 done=$A5 DO OD
RETURN
"#,
        &[
            (0x12345678, 0x10001),
            (0xFFFFFFFF, 0x20001),
            (0x80000001, 1),
        ],
        |a, b, page| {
            word(page, 1, a.wrapping_add(0x10000));
            word(
                page,
                5,
                match b {
                    0x10001 => a,
                    0x20001 => a.wrapping_add(1),
                    _ => 7,
                },
            );
            page[9] = u8::from(matches!(b, 0x10001 | 0x20001));
        },
    );
}

#[atari_test::case]
fn classic_long_for_preserves_unsigned_high_bit_step_direction() {
    check(
        r#"
LONGCARD i
LONGINT j
BYTE up=$601,down=$602,signedUp=$603,done=$6FF
PROC Main()
 up=0 down=0 signedUp=0
 FOR i=0 TO $FFFFFFFF STEP $80000000 DO up==+1 OD
 FOR i=$FFFFFFFF TO 0 STEP -LONGINT($40000000) DO down==+1 OD
 FOR j=LONGINT($80000000) TO 0 STEP $80000000 DO signedUp==+1 OD
 done=$A5 DO OD
RETURN
"#,
        &[(0, 0)],
        |_, _, page| {
            page[1..4].copy_from_slice(&[2, 4, 2]);
        },
    );
}

#[atari_test::case]
fn classic_long_nested_calls_extend_narrow_values_after_scratch_reuse() {
    let source = r#"
LONGCARD a=$6E0,b=$6E4
LONGINT literal=$601,dynamic=$605
BYTE calls=$609,done=$6FF
LONGINT FUNC Echo(LONGINT value)
 calls==+1
RETURN(value)
PROC Main()
 calls=0
 literal=10*Echo(LONGINT(2000)*3141*BYTE(a))
 dynamic=10*Echo(LONGINT(INT(b))*3141*BYTE(a))
 done=$A5 DO OD
RETURN
"#;
    check(
        source,
        &[(1, 2000), (2, 32767), (255, 0xFFFF8000), (128, 0xFFFFF830)],
        |a, b, page| {
            let index = i32::from(a as u8);
            word(
                page,
                1,
                2000i32
                    .wrapping_mul(3141)
                    .wrapping_mul(index)
                    .wrapping_mul(10) as u32,
            );
            word(
                page,
                5,
                (b as i16 as i32)
                    .wrapping_mul(3141)
                    .wrapping_mul(index)
                    .wrapping_mul(10) as u32,
            );
            page[9] = 2;
        },
    );
}
