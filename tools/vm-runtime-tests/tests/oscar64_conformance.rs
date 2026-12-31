//! Behavioral ports of selected Oscar64 autotests.
//! Oracles are computed here, independently of the Action! code under test.
use std::path::{Path, PathBuf};

use actionc::compiler::{CompileMode, CompileOptions, CompilerPhase, Runtime, compile_file};
use actionc_vm::{
    CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind, OS_ROM_BASE, RunRequest,
    StopReason, VmRunner,
};

const SIGNATURE: u16 = 0x06FF;
const POISON: u8 = 0xCC;
const ALL_MODES: &[CompileMode] = &[
    CompileMode::Compatibility,
    CompileMode::Optimized,
    CompileMode::Mir6502,
];
const CLASSIC_MODES: &[CompileMode] = &[CompileMode::Compatibility, CompileMode::Optimized];
const MIR_MODE: &[CompileMode] = &[CompileMode::Mir6502];
const MODERN_MODES: &[CompileMode] = &[CompileMode::Optimized, CompileMode::Mir6502];

#[derive(Default)]
struct Case {
    label: String,
    setup: Vec<(u16, Vec<u8>)>,
    expected: Vec<(u16, Vec<u8>)>,
    max_steps: Option<u64>,
}

impl Case {
    fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            ..Self::default()
        }
    }

    fn input(&mut self, address: u16, value: u16) {
        self.setup.push((address, value.to_le_bytes().to_vec()));
    }

    fn word(&mut self, address: u16, value: u16) {
        self.expected.push((address, value.to_le_bytes().to_vec()));
    }

    fn read_only_words(&mut self, address: u16, values: &[u16]) {
        let bytes: Vec<u8> = values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        self.setup.push((address, bytes.clone()));
        self.expected.push((address, bytes));
    }
}

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run_cases(name: &str, max_steps: u64, cases: &[Case]) {
    run_cases_in_modes(name, max_steps, cases, ALL_MODES);
}

fn run_cases_in_modes(name: &str, max_steps: u64, cases: &[Case], modes: &[CompileMode]) {
    let root = repository_root();
    let mut failures = Vec::new();
    for &mode in modes {
        for runtime in atari_test::runtimes!(Runtime) {
            let compiled = match compile_file(
                root.join("fixtures/runtime/oscar64")
                    .join(format!("{name}.act")),
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            ) {
                Ok(compiled) => compiled,
                Err(error) => {
                    failures.push(format!(
                        "compile {name}/{mode:?}/{runtime:?}: {error}; {} host cases not executed",
                        cases.len()
                    ));
                    continue;
                }
            };
            for case in cases {
                let max_steps = case.max_steps.unwrap_or(max_steps);
                let label = format!("{name}/{mode:?}/{runtime:?}/{}", case.label);
                let mut vm = CompilerVm::default();
                let profile = match runtime {
                    Runtime::Standalone => ExecutionProfile::StandaloneObject,
                    Runtime::ActionCart => {
                        for (kind, file, base) in [
                            (ImageKind::Cartridge, "action.rom", DEFAULT_CART_BASE),
                            (ImageKind::Rom, "altirraos-xl.rom", OS_ROM_BASE),
                        ] {
                            vm.load_image_bytes(
                                kind,
                                file,
                                base,
                                std::fs::read(root.join("roms").join(file)).expect("read ROM"),
                            )
                            .expect("load ROM");
                        }
                        ExecutionProfile::CartridgeObject
                    }
                };
                let loaded = vm
                    .load_atari_object_for_execution(profile, compiled.object_bytes())
                    .unwrap_or_else(|error| panic!("load {label}: {error}"));
                // Host-owned result/configuration and guarded test buffers
                // must never overwrite generated code, data, or helpers.
                for (start, len) in std::iter::once((0x0600, 0x100)).chain(
                    case.setup
                        .iter()
                        .map(|(start, bytes)| (*start, bytes.len())),
                ) {
                    let end = usize::from(start) + len;
                    assert!(end <= 0x10000, "host buffer wraps for {label}");
                    for segment in &loaded.segments {
                        assert!(
                            end <= usize::from(segment.start) || start > segment.end,
                            "host buffer overlaps loaded segment {segment:?} for {label}"
                        );
                    }
                }
                // Unwritten result bytes, including the completion marker,
                // must not accidentally equal an expected zero.
                for address in 0x0600..=SIGNATURE {
                    vm.bus_mut().ram_mut().write(address, POISON);
                }
                for (start, bytes) in &case.setup {
                    for (offset, value) in bytes.iter().enumerate() {
                        vm.bus_mut().ram_mut().write(start + offset as u16, *value);
                    }
                }
                let outcome = VmRunner::new(vm).run(RunRequest {
                    max_steps,
                    history_len: 16,
                    ..RunRequest::default()
                });
                assert_eq!(
                    outcome.stop_reason(),
                    StopReason::StepLimit { max_steps },
                    "unexpected stop for {label}: {:?}",
                    outcome.report
                );
                assert_eq!(
                    outcome.memory().read(SIGNATURE),
                    0xA5,
                    "{label} did not complete within {max_steps} steps: {:?}",
                    outcome.report
                );
                'oracle: for (start, bytes) in &case.expected {
                    for (offset, expected) in bytes.iter().enumerate() {
                        let address = start + offset as u16;
                        let actual = outcome.memory().read(address);
                        if actual != *expected {
                            let result = u16::from_le_bytes([
                                outcome.memory().read(0x0600),
                                outcome.memory().read(0x0601),
                            ]);
                            failures.push(format!(
                                "{label}: memory ${address:04X}: expected ${expected:02X}, \
                                 got ${actual:02X}; result word $0600=${result:04X}"
                            ));
                            break 'oracle;
                        }
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn write_word(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

#[atari_test::case]
fn oscar64_rotate_byte_and_word_preserve_every_cycle_value() {
    let mut words = vec![
        0u16, 0xFFFF, 0x1234, 0x4321, 0x5555, 0xAAAA, 0x00FF, 0x0101, 0xFF00, 0x7FFF, 0x8001,
    ];
    for bit in 0..16 {
        words.extend([1u16 << bit, !(1u16 << bit)]);
    }
    words.sort_unstable();
    words.dedup();
    assert_eq!(words.len(), 42);

    let inputs = std::iter::once((0x12u8, 0x1234u16))
        .chain((0..=255u8).map(|byte| (byte, words[usize::from(byte) % words.len()])));
    let cases: Vec<_> = inputs
        .map(|(byte, word)| {
            let mut case = Case::new(format!("byte={byte:02X},word={word:04X}"));
            case.setup.push((0x06E0, vec![byte]));
            case.input(0x06E3, word);
            let mut expected = vec![POISON; 0x100];
            write_word(&mut expected, 0, 0);
            // Check each direction independently, rather than only their inverse.
            for count in 0..=8 {
                expected[0x11 + count] = byte.rotate_right(count as u32);
                expected[0x21 + count] = byte.rotate_left(count as u32);
            }
            for count in 0..=16 {
                write_word(
                    &mut expected,
                    0x31 + 2 * count,
                    word.rotate_right(count as u32),
                );
                write_word(
                    &mut expected,
                    0x61 + 2 * count,
                    word.rotate_left(count as u32),
                );
            }
            expected[0xA1] = byte;
            expected[0xA3] = byte.rotate_left(1);
            write_word(&mut expected, 0xA5, word);
            write_word(&mut expected, 0xA9, word.rotate_left(1));
            expected[0xE0] = byte;
            write_word(&mut expected, 0xE3, word);
            expected[0xFF] = 0xA5;
            case.expected.push((0x0600, expected));
            case
        })
        .collect();
    assert_eq!(cases.len(), 257);
    run_cases("rolrortest", 12_000, &cases);
}

#[atari_test::case]
fn oscar64_rotate_long_word_preserves_every_cycle_value() {
    let mut inputs = vec![
        0u32, 0xFFFFFFFF, 0x12345678, 0x87654321, 0x55555555, 0xAAAAAAAA, 0x0000FFFF, 0x00010001,
        0x00FFFFFF, 0x01000001, 0xFFFF0000, 0x7FFFFFFF, 0x80000001,
    ];
    for bit in 0..32 {
        inputs.extend([1u32 << bit, !(1u32 << bit)]);
    }
    inputs.sort_unstable();
    inputs.dedup();
    assert_eq!(inputs.len(), 76);
    let cases: Vec<_> = inputs
        .into_iter()
        .map(|value| {
            let mut case = Case::new(format!("long word={value:08X}"));
            case.setup.push((0x06E1, value.to_le_bytes().to_vec()));
            let mut expected = vec![POISON; 0x100];
            write_word(&mut expected, 0, 0);
            expected[0x11..0x15].copy_from_slice(&value.to_le_bytes());
            expected[0x17..0x1B].copy_from_slice(&value.rotate_left(1).to_le_bytes());
            expected[0xE1..0xE5].copy_from_slice(&value.to_le_bytes());
            expected[0xFF] = 0xA5;
            case.expected.push((0x0600, expected));
            let mut tables = vec![POISON; 0x200];
            case.setup.push((0x5000, tables.clone()));
            for count in 0..=32 {
                let right = 1 + 4 * count;
                let left = 0x103 + 4 * count;
                tables[right..right + 4]
                    .copy_from_slice(&value.rotate_right(count as u32).to_le_bytes());
                tables[left..left + 4]
                    .copy_from_slice(&value.rotate_left(count as u32).to_le_bytes());
            }
            case.expected.push((0x5000, tables));
            case
        })
        .collect();
    run_cases_in_modes("rolrortest_wide", 100_000, &cases, ALL_MODES);
}

#[atari_test::case]
fn oscar64_enum_switch_statement_and_expression_preserve_default_dispatch() {
    for runtime in atari_test::runtimes!(Runtime) {
        let error = compile_file(
            repository_root().join("fixtures/runtime/oscar64/enumswitch.act"),
            &CompileOptions::for_mode(CompileMode::Compatibility).with_runtime(runtime),
        )
        .expect_err("enum CASE dispatch requires the modern profile");
        assert!(
            error.diagnostics().iter().any(|d| {
                d.phase == CompilerPhase::Semantic
                    && d.message.contains("ENUM requires the modern profile")
            }),
            "{error}"
        );
    }

    let expected_result =
        |tag: u8| -> u16 { [10, 20, 30].get(usize::from(tag)).copied().unwrap_or(100) };
    let cases: Vec<_> = (0..=255u8)
        .map(|tag| {
            let mut case = Case::new(format!("tag={tag},repeated={}", 255 - tag));
            case.setup.push((0x06F0, vec![tag]));
            let mut expected = vec![POISON; 0x100];
            // Both original four-call sums minus 160 must be zero.
            write_word(&mut expected, 0, 0);
            write_word(&mut expected, 2, 0);
            // Each CASE form is checked against the host oracle independently.
            for offset in [4, 6] {
                write_word(&mut expected, offset, expected_result(tag));
            }
            for offset in [8, 10] {
                write_word(&mut expected, offset, expected_result(255 - tag));
            }
            expected[0xF0] = tag;
            expected[0xFF] = 0xA5;
            case.expected.push((0x0600, expected));
            case
        })
        .collect();
    assert_eq!(cases.len(), 256);
    run_cases_in_modes("enumswitch", 8_000, &cases, MODERN_MODES);
}

#[atari_test::case]
fn oscar64_mixed_width_ternary_preserves_clamping_and_outer_narrowing() {
    for runtime in atari_test::runtimes!(Runtime) {
        let error = compile_file(
            repository_root().join("fixtures/runtime/oscar64/mixedwidthternary.act"),
            &CompileOptions::for_mode(CompileMode::Compatibility).with_runtime(runtime),
        )
        .expect_err("selection expressions require the modern profile");
        assert!(
            error
                .diagnostics()
                .iter()
                .any(|d| d.phase == CompilerPhase::Semantic
                    && d.message
                        .contains("IF expressions require the modern profile")),
            "{error}"
        );
    }
    let mut cases = Vec::new();
    for health in [0u8, 1, 2, 3, 4, 16, 17, 18, 50, 51, 127, 128, 254, 255] {
        for maximum in [0u8, 4, 5, 17, 127, 128, 254, 255] {
            for severity in [0u8, 1, 255] {
                let amount = [0, 1, 255, 256, 257, 32767, 32768, 65535][cases.len() % 8];
                let ware = (cases.len() % 2) as u8;
                let intended = u16::from(maximum) / 5 * if severity == 0 { 1 } else { 2 };
                let damage = u16::from(health).min(intended) as u8;
                let remaining = health - damage;
                let repeated = u16::from(remaining).min(intended) as u8;
                let final_health = remaining - repeated;
                let mut case = Case::new(format!(
                    "health={health},max={maximum},severity={severity},amount={amount}"
                ));
                case.setup
                    .push((0x06E0, vec![health, maximum, severity, ware]));
                case.input(0x06E4, amount);
                let mut expected = vec![POISON; 0x100];
                expected[..10].copy_from_slice(&[
                    3,
                    14,
                    0,
                    damage,
                    remaining,
                    repeated,
                    final_health,
                    ware,
                    0,
                    u16::from(health).min(amount) as u8,
                ]);
                expected[0x10..0x16].copy_from_slice(&[14, 17, final_health, maximum, 0, 0]);
                expected[0xE0..0xE4].copy_from_slice(&[health, maximum, severity, ware]);
                write_word(&mut expected, 0xE4, amount);
                expected[0xFF] = 0xA5;
                case.expected.push((0x0600, expected));
                cases.push(case);
            }
        }
    }
    assert_eq!(cases.len(), 336);
    run_cases_in_modes("mixedwidthternary", 8_000, &cases, MODERN_MODES);
}

#[atari_test::case]
fn oscar64_signed_division_literal_and_runtime_coefficients() {
    let mut inputs: Vec<i16> = (-1024..=1024).step_by(64).collect();
    inputs.extend([-1023, -513, -1, 1, 513, 1023]);
    inputs.sort_unstable();
    inputs.dedup();
    let cases: Vec<_> = inputs.into_iter().map(|m| {
        let mut case = Case::new(format!("m={m}"));
        case.read_only_words(0x06F0, &[m as u16]);
        case.word(0x0600, 0);
        for start in [0x5000, 0x5100] {
            let mut expected = vec![POISON; 0x80];
            case.setup.push((start, expected.clone()));
            for coefficient in -16..16i32 {
                if coefficient == 0 { continue; }
                let magnitude = i32::from(m).abs() / coefficient.abs();
                let q = if (m < 0) != (coefficient < 0) { -magnitude } else { magnitude };
                write_word(&mut expected, 1 + (coefficient + 16) as usize * 2, q as u16);
            }
            case.expected.push((start, expected));
        }
        let mut page = vec![POISON; 0x100];
        write_word(&mut page, 0, 0);
        write_word(&mut page, 0xF0, m as u16);
        page[0xFF] = 0xA5;
        case.expected.push((0x0600, page));
        case
    }).collect();
    run_cases("testsigned16div", 80_000, &cases);
}

#[atari_test::case]
fn oscar64_unsigned_divmod_original_outer_grids() {
    let mut cases = Vec::new();
    for (phase, limit, stride) in [(0u8, 256u32, 11usize), (1, 7000, 11), (1, 64000, 121)] {
        for i in (0..limit).step_by(stride) {
            let mut case = Case::new(format!("phase={phase}/limit={limit}/i={i}"));
            let mut page = vec![POISON; 0x100];
            write_word(&mut page, 0xF0, i as u16);
            page[0xF2] = phase;
            case.setup.push((0x0600, page.clone()));
            let mut rows = vec![POISON; 0x800];
            case.setup.push((0x5000, rows.clone()));
            let mut j = 1u16;
            let mut count = 0usize;
            while if phase == 0 { j < 256 } else { u32::from(j) < i } {
                assert!(count < 255, "bounded original C inner loop");
                let q = i / u32::from(j);
                let r = i - q * u32::from(j);
                assert!(r < u32::from(j));
                for (column, value) in [i as u16, j, q as u16, r as u16].into_iter().enumerate() {
                    write_word(&mut rows, 1 + count * 8 + column * 2, value);
                }
                count += 1;
                j = if phase == 0 { j + 1 } else { j.wrapping_mul(3) };
            }
            write_word(&mut page, 0, count as u16);
            write_word(&mut page, 2, 0);
            page[0xFF] = 0xA5;
            case.expected.push((0x0600, page));
            case.expected.push((0x5000, rows));
            case.max_steps = Some(20_000 + count as u64 * 2500);
            cases.push(case);
        }
    }
    run_cases("divmodtest", 900_000, &cases);
}

#[atari_test::case]
fn oscar64_record_array_copies_follow_conditional_calls() {
    let mut cases = Vec::new();
    for (source, destination) in [(0x5000u16, 0x6000u16), (0x5001, 0x6003), (0x50FF, 0x60FD)] {
        for count in [0u16, 1, 2, 8, 100, 127, 128, 129, 255, 256, 257] {
            let mut case = Case::new(format!(
                "source={source:04X}, destination={destination:04X}, count={count}"
            ));
            case.read_only_words(0x06F0, &[source, destination, count]);
            let mut original = vec![POISON; 0x300];
            case.setup.push((0x7000, original.clone()));
            let mut residual = 144i32;
            for i in 0..8 {
                let (x, y) = ((i + 1) * 3, (i + 1) * 7);
                for offset in [1 + 4 * i, 0x103 + 4 * i] {
                    write_word(&mut original, offset, x as u16);
                    write_word(&mut original, offset + 2, y as u16);
                }
                residual += x as i32 - y as i32;
            }
            assert_eq!(residual, 0);
            case.expected.push((0x7000, original));

            // Seven-byte records contain mixed widths and distinctive lanes.
            // Initialize all 257 records even for short/empty transfers, so the
            // unused records and both buffers' guards are checked as well.
            let mut initial = vec![0xA5; 0x1D00];
            let src = usize::from(source - 0x4F00);
            let dst = usize::from(destination - 0x4F00);
            let words = [0u16, 0xFFFF, 0x7FFF, 0x8000, 0x00FF, 0xFF00, 0x1234];
            for i in 0..257 {
                let offset = src + i * 7;
                initial[offset] = (i * 37 + 11) as u8;
                write_word(&mut initial, offset + 1, words[i % words.len()]);
                write_word(&mut initial, offset + 3, (i as u16).wrapping_mul(113));
                write_word(&mut initial, offset + 5, words[(i + 3) % words.len()]);
                // Every destination byte initially differs from its source.
                for lane in 0..7 {
                    initial[dst + i * 7 + lane] = !initial[offset + lane];
                }
            }
            let mut expected = initial.clone();
            let extent = usize::from(count) * 7;
            expected[dst..dst + extent].copy_from_slice(&initial[src..src + extent]);
            case.setup.push((0x4F00, initial));
            case.expected.push((0x4F00, expected));

            let count_calls = |n: u16| -> u16 {
                (0..n)
                    .map(|i| [1, 2, 4].into_iter().filter(|mask| i & mask == 0).count() as u16)
                    .sum()
            };
            assert_eq!(count_calls(8), 12);
            let mut page = host_page_after_setup(&case);
            write_word(&mut page, 0, residual as u16);
            write_word(&mut page, 2, count_calls(8));
            write_word(&mut page, 4, 2 * count_calls(count));
            case.expected.push((0x0600, page));
            cases.push(case);
        }
    }
    assert_eq!(cases.len(), 33);
    run_cases("structarraycopy", 400_000, &cases);
}

#[atari_test::case]
fn oscar64_record_members_preserve_inline_arrays_and_neighboring_fields() {
    // This is a language extension, not six-mode execution coverage. Verify
    // Compatibility's rejection explicitly instead of silently skipping it.
    for runtime in atari_test::runtimes!(Runtime) {
        let error = compile_file(
            repository_root().join("fixtures/runtime/oscar64/structmembertest.act"),
            &CompileOptions::for_mode(CompileMode::Compatibility).with_runtime(runtime),
        )
        .expect_err("embedded array fields must remain modern-only");
        assert!(
            error.diagnostics().iter().all(|diagnostic| {
                diagnostic.phase == CompilerPhase::Semantic
            }),
            "{runtime:?}: {error}"
        );
        assert!(
            error.diagnostics().iter().any(|diagnostic| {
                diagnostic.message.contains("record fields must be fundamental variables")
            }),
            "{runtime:?}: {error}"
        );
    }
    let mut cases = Vec::new();
    for (arrays, vectors) in [(0x5000u16, 0x6000u16), (0x5001, 0x6003), (0x50FF, 0x60FD)] {
        for count in [0u16, 1, 2, 100, 127, 128, 129, 255, 256, 257] {
            let mut case = Case::new(format!(
                "arrays={arrays:04X}, vectors={vectors:04X}, count={count}"
            ));
            case.read_only_words(0x06F0, &[arrays, vectors, count]);

            // Keep the original 400-byte inline-array record and the 100
            // six-byte vectors. The original leaves z untouched: give it a
            // nonuniform host value and check it, instead of relying on zero.
            let mut original = (0..0x900)
                .map(|i| (i * 29 + 0x93) as u8)
                .collect::<Vec<_>>();
            case.setup.push((0x7000, original.clone()));
            for i in 0..100 {
                for offset in [1 + i * 2, 201 + i * 2, 0x403 + i * 6, 0x405 + i * 6] {
                    write_word(&mut original, offset, i as u16);
                }
            }
            case.expected.push((0x7000, original));

            let mut initial = vec![0xA5; 0x1D00];
            let a = usize::from(arrays - 0x4F00);
            let v = usize::from(vectors - 0x4F00);
            let words = [0u16, 0xFFFF, 0x7FFF, 0x8000, 0x00FF, 0xFF00, 0x1234];
            for i in 0..257 {
                let value = words[i % words.len()];
                write_word(&mut initial, a + i * 2, !value);
                write_word(&mut initial, a + 514 + i * 2, value);
                initial[v + i * 7] = (i * 37 + 11) as u8;
                let value = words[(i + 3) % words.len()];
                write_word(&mut initial, v + i * 7 + 1, !value);
                write_word(&mut initial, v + i * 7 + 3, value);
                write_word(&mut initial, v + i * 7 + 5, (i as u16).wrapping_mul(113));
            }
            let mut expected = initial.clone();
            for i in 0..usize::from(count) {
                // Derive values from the host pattern, not from another
                // compiled loop's output or the fixture's failure counter.
                write_word(&mut expected, a + i * 2, words[i % words.len()]);
                write_word(&mut expected, v + i * 7 + 1, words[(i + 3) % words.len()]);
            }
            case.setup.push((0x4F00, initial));
            case.expected.push((0x4F00, expected));
            let mut page = host_page_after_setup(&case);
            write_word(&mut page, 0, 0);
            case.expected.push((0x0600, page));
            cases.push(case);
        }
    }
    assert_eq!(cases.len(), 30);
    run_cases_in_modes("structmembertest", 400_000, &cases, MODERN_MODES);
}

#[atari_test::case]
fn oscar64_byte_indexes_cover_inline_fixed_and_descriptor_storage() {
    let cases = [0u16, 1, 20, 127, 128, 255, 256, 257].map(|count| {
        let mut case = Case::new(format!("count={count}"));
        case.input(0x06F0, count);
        let mut expected = vec![0xA5; 0x300];
        case.setup.push((0x4F00, expected.clone()));
        for i in 0..usize::from(count) {
            expected[0x101 + i] = i as u8;
        }
        case.expected.push((0x4F00, expected));
        case.expected.push((0x0600, vec![190]));
        let sum = (0..count).map(|i| u16::from(i as u8)).sum();
        case.word(0x0602, sum);
        case.word(0x0604, sum);
        case
    });
    run_cases("byteindextest", 100_000, &cases);
}

#[atari_test::case]
fn oscar64_word_indexes_survive_get_put_calls() {
    let cases = [0u16, 1, 127, 128, 255, 256].map(|index| {
        let mut case = Case::new(format!("index={index}"));
        let value = 0xFFF3u16.wrapping_add(index * 113);
        case.input(0x06F0, index);
        case.input(0x06F2, value);
        let mut expected = vec![0xA5; 0x500];
        case.setup.push((0x4F00, expected.clone()));
        write_word(&mut expected, 0x101 + usize::from(index) * 2, value);
        case.expected.push((0x4F00, expected));
        case.word(0x0600, 0);
        case.word(0x0602, value);
        case
    });
    run_cases("arrayindexintrangecheck", 50_000, &cases);
}

fn offset_cases(indexes: &[u16]) -> Vec<Case> {
    let mut cases = Vec::new();
    for base in [0x5000u16, 0x50F1] {
        for &index in indexes {
            let mut case = Case::new(format!("base={base:04X}, index={index}"));
            case.input(0x06F0, base);
            case.input(0x06F2, index);
            let mut expected = vec![0xA5; 0x500];
            case.setup.push((0x4F00, expected.clone()));
            for i in 0..4 {
                let offset = usize::from(base - 0x4F00) + (usize::from(index) + 3 + i) * 2;
                write_word(&mut expected, offset, (i + 1) as u16);
            }
            case.expected.push((0x4F00, expected));
            case.word(0x0600, 0);
            case.word(0x0602, 10);
            cases.push(case);
        }
    }
    cases
}

#[atari_test::case]
fn oscar64_offsets_compose_with_word_pointer_indexing() {
    run_cases("arrayoffsetindex", 50_000, &offset_cases(&[4]));
}

#[atari_test::case]
fn oscar64_mir_word_pointer_offsets_cross_index_128() {
    run_cases_in_modes(
        "arrayoffsetindex",
        50_000,
        &offset_cases(&[123, 124, 252]),
        MIR_MODE,
    );
}

#[atari_test::case]
fn oscar64_classic_word_pointer_offsets_cross_index_128() {
    run_cases_in_modes(
        "arrayoffsetindex",
        50_000,
        &offset_cases(&[123, 124, 252]),
        CLASSIC_MODES,
    );
}

fn vector_cases(copy: bool, counts: &[u16]) -> Vec<Case> {
    counts
        .iter()
        .copied()
        .map(|count| {
            let mut case = Case::new(format!("count={count}"));
            let mut initial = vec![0xA5; 0x900];
            let mut expected = initial.clone();
            let words = [0u16, 0xFF, 0xFFFF, 0x7FFF, 0x8000, 0xFFF3, 0x1234];
            for i in 0..usize::from(count) {
                let value = words[i % words.len()];
                let source = 0x101 + i * 2;
                write_word(&mut initial, source, value);
                write_word(
                    &mut expected,
                    source,
                    if copy { value } else { value.wrapping_add(1) },
                );
                if copy {
                    write_word(&mut expected, 0x503 + i * 2, value);
                }
            }
            case.setup.push((0x4F00, initial));
            case.expected.push((0x4F00, expected));
            case.input(0x06F0, 0x5001);
            if copy {
                case.input(0x06F2, 0x5403);
                case.input(0x06F4, count);
            } else {
                case.input(0x06F2, count);
            }
            case.word(0x0600, 0);
            case
        })
        .collect()
}

#[atari_test::case]
fn oscar64_word_vector_copy_preserves_source_and_guards() {
    run_cases_in_modes(
        "copyintvec",
        200_000,
        &vector_cases(true, &[0, 1, 100, 127, 128]),
        CLASSIC_MODES,
    );
}

#[atari_test::case]
fn oscar64_word_vector_increment_preserves_carry_and_guards() {
    run_cases_in_modes(
        "incvector",
        200_000,
        &vector_cases(false, &[0, 1, 100, 127, 128]),
        CLASSIC_MODES,
    );
}

#[atari_test::case]
fn oscar64_classic_word_vector_copy_crosses_index_128() {
    run_cases_in_modes(
        "copyintvec",
        200_000,
        &vector_cases(true, &[129, 255, 256, 257]),
        CLASSIC_MODES,
    );
}

#[atari_test::case]
fn oscar64_classic_word_vector_increment_crosses_index_128() {
    run_cases_in_modes(
        "incvector",
        200_000,
        &vector_cases(false, &[129, 255, 256, 257]),
        CLASSIC_MODES,
    );
}

#[atari_test::case]
fn oscar64_mir_word_vector_copy_preserves_source_and_guards() {
    run_cases_in_modes(
        "copyintvec",
        200_000,
        &vector_cases(true, &[0, 1, 100, 127, 128, 129, 255, 256, 257]),
        MIR_MODE,
    );
}

#[atari_test::case]
fn oscar64_mir_word_vector_increment_preserves_carry_and_guards() {
    run_cases_in_modes(
        "incvector",
        200_000,
        &vector_cases(false, &[0, 1, 100, 127, 128, 129, 255, 256, 257]),
        MIR_MODE,
    );
}

#[atari_test::case]
fn oscar64_loop_bounds_exclude_sentinel_elements() {
    let mut case = Case::new("strict/inclusive ascending/descending, INT/CARD sums");
    let mut results = Vec::new();
    for count in [50u16, 100] {
        let sum: u16 = (0..count).map(|i| (i & 15) + 3).sum();
        for _ in 0..8 {
            results.extend(sum.to_le_bytes());
        }
    }
    case.expected.push((0x0600, results));
    let mut table = vec![0xA5; 0x300];
    case.setup.push((0x4F00, table.clone()));
    for i in 0..100usize {
        write_word(&mut table, 0x101 + 2 * i, (i as u16 & 15) + 3);
    }
    write_word(&mut table, 0x101 + 200, 1000);
    case.expected.push((0x4F00, table));
    run_cases("loopboundtest", 300_000, &[case]);
}

#[atari_test::case]
fn oscar64_range_comparisons_retain_exact_counts() {
    let mut case = Case::new("six predicates, five thresholds, signed/unsigned induction");
    let mut expected = Vec::new();
    for _ in 0..2 {
        for op in 0..6 {
            for threshold in [4, 5, 10, 14, 15] {
                let count = (5..15)
                    .filter(|i| match op {
                        0 => *i < threshold,
                        1 => *i <= threshold,
                        2 => *i > threshold,
                        3 => *i >= threshold,
                        4 => *i == threshold,
                        _ => *i != threshold,
                    })
                    .count() as u16;
                expected.extend(count.to_le_bytes());
            }
        }
    }
    case.expected.push((0x0600, expected));
    run_cases("cmprangeshortcuttest", 100_000, &[case]);
}

#[atari_test::case]
fn oscar64_constant_masks_cover_every_byte_and_bit() {
    let mut case = Case::new("256 byte inputs, eight literal masks, four predicates");
    let mut expected = vec![0xA5; 8194];
    case.setup.push((0x4FFF, expected.clone()));
    for value in 0..256usize {
        for bit in 0..8 {
            let set = value & (1 << bit) != 0;
            for (group, answer) in [set, !set, !set, set].into_iter().enumerate() {
                expected[1 + value * 32 + group * 8 + bit] = u8::from(answer);
            }
        }
    }
    case.expected.push((0x4FFF, expected));
    run_cases("maskcheck", 1_000_000, &[case]);
}

#[atari_test::case]
fn oscar64_shift_add_sub_composition_matches_word_oracle() {
    let amounts = [15u16, 16, 111, 4096, 13421, 15, 16, 4096];
    let counts: Vec<u16> = (0..16).collect();
    let cases: Vec<Case> = (0u16..=255)
        .map(|value| {
            let start = [0u16, 1, 127][usize::from(value) % 3];
            let mut case = Case::new(format!("byte={value}, first index={start}"));
            case.read_only_words(0x06F0, &[value]);
            case.read_only_words(0x06F4, &[start]);
            case.read_only_words(0x06B0, &counts);
            case.read_only_words(0x06D0, &amounts);
            let mut expected = vec![0xA5; 0x1100];
            case.setup.push((0x6F00, expected.clone()));
            // All four literal/runtime combinations have independent expected
            // words. Rust widens the mathematical calculation before masking;
            // it does not emulate either compiler's shift/add lowering.
            for (group, &amount) in amounts.iter().enumerate() {
                for shift in 0..16 {
                    let shifted = u32::from(value) * (1u32 << shift);
                    let answer = if group < 5 {
                        shifted + u32::from(amount)
                    } else {
                        shifted + 65536 - u32::from(amount)
                    } as u16;
                    let index = usize::from(start) + group * 16 + shift;
                    for base in [0x7001u16, 0x7403, 0x7805, 0x7C07] {
                        write_word(
                            &mut expected,
                            usize::from(base - 0x6F00) + 2 * index,
                            answer,
                        );
                    }
                }
            }
            case.expected.push((0x6F00, expected));
            case
        })
        .collect();
    run_cases("shiftbyteaddconst", 100_000, &cases);
}

#[atari_test::case]
fn oscar64_signed_multiply_literal_and_runtime_operands_match() {
    // A bounded representative grid, not the original 2049-value outer
    // sweep. Every coefficient -16..15 is tested for each input, with both
    // operand orders. All mathematical products are representable as INT.
    let inputs = [
        -1024i16, -1023, -513, -512, -511, -257, -256, -255, -129, -128, -127, -17, -16, -15, -2,
        -1, 0, 1, 2, 15, 16, 17, 127, 128, 129, 255, 256, 257, 511, 512, 513, 1023, 1024,
    ];
    let cases: Vec<Case> = inputs
        .iter()
        .enumerate()
        .map(|(ordinal, &value)| {
            let start = [0u16, 1, 127, 224][ordinal % 4];
            let mut case = Case::new(format!("m={value}, first index={start}"));
            case.read_only_words(0x06F0, &[value as u16]);
            case.read_only_words(0x06F4, &[start]);
            let mut expected = vec![0xA5; 0x1100];
            case.setup.push((0x5F00, expected.clone()));
            for coefficient in -16i32..16 {
                let product = i32::from(value) * coefficient;
                let answer = i16::try_from(product).expect("representable signed product") as u16;
                let index = usize::from(start) + (coefficient + 16) as usize;
                for base in [0x6001u16, 0x6403, 0x6805, 0x6C07] {
                    write_word(
                        &mut expected,
                        usize::from(base - 0x5F00) + 2 * index,
                        answer,
                    );
                }
            }
            case.expected.push((0x5F00, expected));
            case
        })
        .collect();
    run_cases("testsigned16mul", 60_000, &cases);
}

fn reverse_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for bases in [
        [0x5000u16, 0x5400, 0x5800, 0x5C00, 0x6000],
        [0x5001u16, 0x5403, 0x5805, 0x5C07, 0x6009],
        [0x50F1u16, 0x54FD, 0x58FF, 0x5CF9, 0x60FB],
    ] {
        for count in [0u16, 1, 2, 100, 127, 128, 129, 255, 256, 257] {
            let mut case = Case::new(format!("bases={bases:04X?}, count={count}"));
            case.read_only_words(0x06F0, &bases);
            case.read_only_words(0x06FA, &[count]);
            let mut initial = vec![0xA5; 0x1600];
            let edge_words = [0u16, 0x00FF, 0x0100, 0x7FFF, 0x8000, 0xFFFF, 0x1234];
            let source: Vec<u16> = (0..usize::from(count))
                .map(|i| {
                    if i < edge_words.len() {
                        edge_words[i]
                    } else {
                        (i as u16).wrapping_mul(257).wrapping_add(0x3157)
                    }
                })
                .collect();
            if count >= 2 {
                assert_ne!(
                    source,
                    source.iter().rev().copied().collect::<Vec<_>>(),
                    "oracle input must distinguish reverse from forward copy"
                );
            }
            for (i, &value) in source.iter().enumerate() {
                write_word(&mut initial, usize::from(bases[0] - 0x4F00) + 2 * i, value);
            }
            let mut expected = initial.clone();
            for (i, &value) in source.iter().enumerate() {
                for destination in 1..5 {
                    if destination >= 3 && count > 255 {
                        continue;
                    }
                    let answer = if destination % 2 == 0 {
                        source[source.len() - i - 1]
                    } else {
                        value
                    };
                    write_word(
                        &mut expected,
                        usize::from(bases[destination] - 0x4F00) + 2 * i,
                        answer,
                    );
                }
            }
            case.setup.push((0x4F00, initial));
            case.expected.push((0x4F00, expected));

            // Preserve the original six sum checks, but also inspect all
            // three original buffers: sums alone cannot prove reversal.
            let mut original = vec![0xA5; 0xB00];
            case.setup.push((0x6F00, original.clone()));
            for i in 0..100usize {
                write_word(&mut original, 0x101 + 2 * i, (i % 10) as u16);
                write_word(&mut original, 0x503 + 2 * i, (i % 10) as u16);
                write_word(&mut original, 0x905 + 2 * i, ((99 - i) % 10) as u16);
            }
            case.expected.push((0x6F00, original));
            for i in 0..6 {
                case.word(0x0600 + 2 * i, 450);
            }
            cases.push(case);
        }
    }
    cases
}

#[atari_test::case]
fn oscar64_classic_reverse_and_copy_check_every_word_and_guard() {
    // Regression: nested subtraction formerly overwrote the source
    // address while classic codegen prepared s(n-i-1). Do not replace that
    // expression with a precomputed scalar index or weaken its memory oracle.
    run_cases_in_modes("arraytest", 250_000, &reverse_cases(), CLASSIC_MODES);
}

#[atari_test::case]
fn oscar64_mir_reverse_and_copy_check_every_word_and_guard() {
    run_cases_in_modes("arraytest", 250_000, &reverse_cases(), MIR_MODE);
}

#[atari_test::case]
fn oscar64_nested_calls_preserve_arguments_and_evaluate_each_once() {
    for runtime in atari_test::runtimes!(Runtime) {
        let error = compile_file(
            repository_root().join("fixtures/runtime/oscar64/fastcalltest.act"),
            &CompileOptions::for_mode(CompileMode::Compatibility).with_runtime(runtime),
        )
        .expect_err("compat must reject nested routine-call arguments");
        assert!(!error.diagnostics().is_empty());
        assert!(
            error
                .diagnostics()
                .iter()
                .all(|diagnostic| diagnostic.phase == CompilerPhase::Codegen
                    && diagnostic.message
                        == "compat profile rejects function calls as routine call arguments"),
            "{runtime:?}: {error}"
        );
    }
    // Keep every mathematical word result representable as INT. These
    // triples exercise signs, carry and nonzero high bytes; byte inputs
    // cover all 256 values, but this is not an exhaustive word-input grid.
    let word_inputs: [[i16; 3]; 16] = [
        [5, 2, 4],
        [0, 0, 0],
        [0x1234, 257, 17],
        [-1000, -257, 17],
        [1234, 257, -17],
        [-1234, -257, -17],
        [255, 1, 1],
        [256, 127, 127],
        [-256, -128, 127],
        [0, 255, 127],
        [0, -256, 127],
        [1, 256, 127],
        [32766, 0, -1],
        [-32768, 0, 1],
        [0, 181, 181],
        [-1, -181, 181],
    ];
    let cases: Vec<Case> = (0u16..=255)
        .map(|value| {
            let [addend, left, right] = word_inputs[usize::from(value) % word_inputs.len()];
            let [a, b, c] = [value as u8, (255 - value) as u8, (value * 73 + 19) as u8];
            let mut case = Case::new(format!(
                "word=({addend},{left},{right}), byte=({a},{b},{c})"
            ));
            case.read_only_words(0x06E0, &[addend as u16, left as u16, right as u16]);
            for (address, value) in [(0x06F0, a), (0x06F2, b), (0x06F4, c)] {
                case.read_only_words(address, &[u16::from(value)]);
            }
            // Check the entire host page: outputs, inputs, counters and
            // every poisoned gap/guard. Identical wrong backends cannot
            // pass by agreeing with one another.
            let mut expected = vec![POISON; 0x100];
            for (address, bytes) in &case.setup {
                let offset = usize::from(*address - 0x0600);
                expected[offset..offset + bytes.len()].copy_from_slice(bytes);
            }
            let product = i32::from(left) * i32::from(right);
            i16::try_from(product).expect("representable signed product");
            let answer = i32::from(addend) + product;
            write_word(&mut expected, 0, 0); // Original source residual.
            for offset in [2, 6] {
                write_word(
                    &mut expected,
                    offset,
                    i16::try_from(answer).expect("representable signed sum") as u16,
                );
            }
            write_word(
                &mut expected,
                4,
                i16::try_from(answer + 1).expect("representable repeated sum") as u16,
            );
            let byte_answer = |a: u8, b: u8, c: u8| a.wrapping_add(b.wrapping_shl(1) ^ c);
            expected[8] = byte_answer(a, b, c);
            expected[9] = byte_answer(a.wrapping_add(1), b.wrapping_add(3), c.wrapping_add(5));
            // Require exactly one evaluation of each tagged argument;
            // intentionally do not impose a C argument-evaluation order.
            expected[0x10..0x13].fill(1);
            expected[0xFF] = 0xA5;
            case.expected.push((0x0600, expected));
            case
        })
        .collect();
    run_cases_in_modes("fastcalltest", 25_000, &cases, MODERN_MODES);
}

fn host_page_after_setup(case: &Case) -> Vec<u8> {
    let mut expected = vec![POISON; 0x100];
    for (address, bytes) in &case.setup {
        if (0x0600..0x0700).contains(address) {
            let offset = usize::from(*address - 0x0600);
            expected[offset..offset + bytes.len()].copy_from_slice(bytes);
        }
    }
    expected[0xFF] = 0xA5;
    expected
}

#[atari_test::case]
fn oscar64_signed_intervals_preserve_endpoints_and_predicate_order() {
    run_cases("testinterval", 300_000, &signed_interval_cases(false));
}

#[atari_test::case]
fn oscar64_signed_intervals_materialize_values_in_modern() {
    run_cases_in_modes(
        "testinterval_values",
        20_000,
        &signed_interval_cases(true),
        MODERN_MODES,
    );
}

fn signed_interval_cases(values: bool) -> Vec<Case> {
    let mut original = Case::new("original -1000..1000 sweep");
    original.read_only_words(0x06FC, &[1]);
    let mut page = host_page_after_setup(&original);
    for i in 0..4 {
        write_word(&mut page, i * 2, 500);
    }
    original.expected.push((0x0600, page));
    let mut cases = if values { Vec::new() } else { vec![original] };
    for [first, finish, lo, hi] in [
        [-4i16, 5, -2, 3],
        [-260, 261, 0, 256],
        [-260, 261, -129, 128],
        [-32768, -32760, -32768, -32764],
        [32760, 32767, 32762, 32767],
        [-2, 3, 0, 0],
        [-2, 3, 1, -1],
        [0, 0, -1, 1],
        [-1000, 1000, -500, 500],
    ] {
        let mut probes: Vec<i16> = [
            i32::from(lo) - 1,
            i32::from(lo),
            i32::from(hi) - 1,
            i32::from(hi),
            i32::from(hi) + 1,
        ]
        .into_iter()
        .filter_map(|value| i16::try_from(value).ok())
        .collect();
        probes.sort_unstable();
        probes.dedup();
        for probe in probes {
            let mut case = Case::new(format!(
                "range=[{first},{finish}), bounds=({lo},{hi}), probe={probe}"
            ));
            case.read_only_words(
                0x06E0,
                &[
                    first as u16,
                    finish as u16,
                    lo as u16,
                    hi as u16,
                    probe as u16,
                ],
            );
            case.read_only_words(0x06FC, &[0]);
            let mut page = host_page_after_setup(&case);
            // Count the intersection arithmetically in i32, independently
            // of the compiled loop; inclusive INT endpoints cannot overflow.
            for (group, (strict_low, inclusive_high)) in
                [(false, false), (false, true), (true, false), (true, true)]
                    .into_iter()
                    .enumerate()
            {
                let lower = i32::from(lo) + i32::from(strict_low);
                let upper = i32::from(hi) + i32::from(inclusive_high);
                let count =
                    (i32::from(finish).min(upper) - i32::from(first).max(lower)).max(0) as u16;
                let truth = u8::from(i32::from(probe) >= lower && i32::from(probe) < upper);
                for order in 0..2 {
                    if !values {
                        write_word(&mut page, 0x10 + 2 * (group * 2 + order), count);
                    }
                    page[0x40 + group * 2 + order] = truth;
                }
            }
            case.expected.push((0x0600, page));
            cases.push(case);
        }
    }
    cases
}

#[atari_test::case]
fn oscar64_mixed_signed_comparison_original_counts_match() {
    let mut case = Case::new("original four INT/BYTE sweeps");
    case.read_only_words(0x06FC, &[1]);
    let mut counts = [0u16; 8];
    for i in (-1000i32..2000).step_by(37) {
        for j in 0..255 {
            for (predicate, truth) in [i < j, i <= j, i >= j, i > j].into_iter().enumerate() {
                counts[2 * predicate + usize::from(!truth)] += 1;
            }
        }
    }
    assert_eq!(counts, [7893, 13017, 7899, 13011, 13017, 7893, 13011, 7899]);
    let mut page = host_page_after_setup(&case);
    for (i, count) in counts.into_iter().enumerate() {
        write_word(&mut page, i * 2, count);
    }
    case.expected.push((0x0600, page));
    let untouched = vec![0xA5; 0x1E00];
    case.setup.push((0x4F00, untouched.clone()));
    case.expected.push((0x4F00, untouched));
    run_cases("mixsigncmptest", 12_000_000, &[case]);
}

#[atari_test::case]
fn oscar64_mixed_signed_comparison_grid_checks_branches() {
    run_cases("mixsigncmptest", 200_000, &mixed_comparison_cases(false));
}

#[atari_test::case]
fn oscar64_mixed_signed_comparison_grid_materializes_values_in_modern() {
    run_cases_in_modes(
        "mixsigncmptest_values",
        200_000,
        &mixed_comparison_cases(true),
        MODERN_MODES,
    );
}

fn mixed_comparison_cases(values: bool) -> Vec<Case> {
    [
        -32768i16, -32767, -1001, -1000, -513, -256, -255, -129, -128, -1, 0, 1, 126, 127, 128,
        129, 254, 255, 256, 257, 511, 1000, 1997, 2000, 32766, 32767,
    ]
    .into_iter()
    .map(|word| {
        let mut case = Case::new(format!("INT={word}, BYTE=0..255"));
        case.read_only_words(0x06F0, &[word as u16]);
        case.read_only_words(0x06FC, &[0]);
        case.expected.push((0x0600, host_page_after_setup(&case)));
        let mut expected = vec![0xA5; 0x1E00];
        // Neither branch outcome nor a Boolean value may match an unwritten
        // result; keep the surrounding guards distinct from table poison.
        expected[0x101..0xD01].fill(POISON);
        expected[0x1103..0x1D03].fill(POISON);
        case.setup.push((0x4F00, expected.clone()));
        for byte in 0u16..=255 {
            let (i, j) = (i32::from(word), i32::from(byte));
            for (predicate, truth) in [
                i < j,
                i <= j,
                i >= j,
                i > j,
                i == j,
                i != j,
                j < i,
                j <= i,
                j >= i,
                j > i,
                j == i,
                j != i,
            ]
            .into_iter()
            .enumerate()
            {
                let offset = usize::from(byte) * 12 + predicate;
                if values {
                    expected[0x1103 + offset] = u8::from(truth);
                } else {
                    expected[0x101 + offset] = if truth { 0xA5 } else { 0x5A };
                }
            }
        }
        case.expected.push((0x4F00, expected));
        case
    })
    .collect()
}
