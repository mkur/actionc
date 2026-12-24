//! Observe the actual target before its parameter capture, including the tail caller's SP.
use actionc::{
    compiler::Runtime,
    mir6502::{self, Mir6502Config},
};
use actionc_vm::{CompilerVm, RunRequest, StopReason, VmRunHooks, VmRunner};

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

struct Entry {
    addresses: Vec<u16>,
    hits: Vec<(usize, [u8; 4], u8)>,
}
impl VmRunHooks for Entry {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let r = vm.cpu().registers();
        if let Some(i) = self.addresses.iter().position(|pc| *pc == r.pc) {
            self.hits
                .push((i, [r.a, r.x, r.y, vm.bus().ram().read(0xa3)], r.sp));
        }
        Ok(())
    }
}

fn check(source: &str, runtime: Runtime, origin: u16, enabled: bool) {
    let file = support::Source::new(source);
    let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &loaded.program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&loaded.program, &model),
    ))
    .unwrap();
    let out = mir6502::generate_output_with_config_and_runtime(
        &nir,
        origin,
        &Mir6502Config {
            enable_branching_tail_call_forwarding: enabled,
            ..Mir6502Config::optimized()
        },
        runtime,
    )
    .unwrap();
    let entry = |name: &str| {
        out.routine_addresses
            .iter()
            .find(|r| r.name == name)
            .unwrap()
            .address
    };
    let (mut vm, profile) = support::vm_for(runtime);
    vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&out))
        .unwrap();
    let mut hook = Entry {
        addresses: ["Plus", "Minus", "Either", "Natural", "Reverse"]
            .into_iter()
            .map(entry)
            .collect(),
        hits: vec![],
    };
    for (index, (owner, choice, tag)) in [
        ("Evaluate", 0, 11),
        ("Evaluate", 1, 12),
        ("Evaluate", 2, 13),
        ("Arrange", 0, 21),
        ("Arrange", 1, 22),
    ]
    .into_iter()
    .enumerate()
    {
        let [lo, hi] = entry(owner).to_le_bytes();
        for first in [0u16, 1, 0x7fff, 0x8000, 0xff00, 0x1234, 0xffff] {
            let second = first ^ 0x5ba9;
            let [a, x] = first.to_le_bytes();
            let [y, h] = second.to_le_bytes();
            for carry in [0x18, 0x38] {
                let sp = vm.cpu().registers().sp;
                let ram = vm.bus_mut().ram_mut();
                ram.write(0x670, choice);
                ram.write(0x671, 0);
                ram.write(0xa3, h);
                // CLC/SEC, load A/X/Y, JSR, then reach the continuation.
                ram.map(
                    0x600,
                    &[carry, 0xa9, a, 0xa2, x, 0xa0, y, 0x20, lo, hi, 0xea],
                )
                .unwrap();
                vm.set_pc(0x600);
                hook.hits.clear();
                let result = VmRunner::new(vm)
                    .run_with_hooks(
                        RunRequest {
                            max_steps: 5000,
                            stop_after_pc: Some(0x60a),
                            history_len: 8,
                        },
                        &mut hook,
                    )
                    .unwrap();
                assert_eq!(result.stop_reason(), StopReason::PcReached { pc: 0x60a });
                vm = result.into_vm();
                assert_eq!(vm.cpu().registers().sp, sp);
                assert_eq!(hook.hits, [(index, [a, x, y, h], sp.wrapping_sub(2))]);
                let ram = vm.bus().ram();
                assert_eq!(ram.read(0x671), tag);
                let bytes = if index == 4 {
                    [y, h, a, x]
                } else {
                    [a, x, y, h]
                };
                for (i, b) in bytes.into_iter().enumerate() {
                    assert_eq!(ram.read(0x672 + i as u16), b);
                }
                if index < 3 {
                    assert_eq!(
                        ram.read(0xa0),
                        [a.wrapping_add(y), a.wrapping_sub(y), a | y][index]
                    );
                }
            }
        }
    }
}
#[test]
fn branch_targets_receive_both_words_and_the_original_return_address() {
    let lf =
        include_str!("../../../fixtures/runtime/branching_tail_calls.act").replace("\r\n", "\n");
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for enabled in [false, true] {
            check(&lf, runtime, 0x3000, enabled);
            check(&lf.replace('\n', "\r\n"), runtime, 0x41c7, enabled);
        }
    }
}

#[allow(dead_code)]
#[path = "support/tn_machine.rs"]
mod machine;

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

const DATA: u16 = 0x6ff7;
const POOL: u16 = 0x7400;
struct NoHooks;
impl VmRunHooks for NoHooks {
    type Error = String;
}

fn guarded_call(mut vm: CompilerVm, target: u16, args: &[u8], data: &[u8]) -> CompilerVm {
    let end = DATA + data.len() as u16;
    let ram = vm.bus_mut().ram_mut();
    ram.write(DATA - 1, 0x5a);
    ram.write(end, 0xa5);
    if !data.is_empty() {
        ram.map(DATA, data).unwrap();
    }
    vm = machine::call(vm, &mut NoHooks, target, args);
    assert_eq!(vm.bus().ram().read(DATA - 1), 0x5a);
    assert_eq!(vm.bus().ram().read(end), 0xa5);
    vm
}

fn sort_boundaries(mut vm: CompilerVm, entry: u16, strings: bool) -> CompilerVm {
    let mut seed = 1u32;
    for n in [0u16, 1, 2, 3, 7, 17, 31, if strings { 63 } else { 257 }] {
        for pattern in 0..6 {
            let keys: Vec<u8> = (0..n)
                .map(|i| match pattern {
                    0 => 72,
                    1 => i as u8,
                    2 => !(i as u8),
                    3 => {
                        if i % 2 == 0 {
                            0
                        } else {
                            255
                        }
                    }
                    4 => (i * 7 % 5) as u8,
                    _ => {
                        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        (seed >> 24) as u8
                    }
                })
                .collect();
            let mut data = vec![];
            let mut pool = vec![];
            if strings {
                for &key in &keys {
                    data.extend((POOL + pool.len() as u16).to_le_bytes());
                    pool.push(3);
                    pool.extend(format!("{key:03}").bytes());
                }
                if !pool.is_empty() {
                    vm.bus_mut().ram_mut().map(POOL, &pool).unwrap();
                }
            } else {
                data.extend_from_slice(&keys);
            }
            let mut expected = keys.clone();
            expected.sort_unstable();
            let [lo, hi] = n.to_le_bytes();
            for order in [0, 1] {
                if order == 1 {
                    expected.reverse();
                }
                vm = guarded_call(
                    vm,
                    entry,
                    &[DATA as u8, (DATA >> 8) as u8, lo, hi, order],
                    &data,
                );
                let mut actual = machine::bytes(&vm, DATA, data.len());
                if strings {
                    let mut indices: Vec<_> = actual
                        .chunks_exact(2)
                        .map(|b| {
                            let offset =
                                u16::from_le_bytes([b[0], b[1]]).checked_sub(POOL).unwrap();
                            assert_eq!(offset % 4, 0);
                            offset / 4
                        })
                        .collect();
                    actual = indices.iter().map(|&i| keys[usize::from(i)]).collect();
                    indices.sort_unstable();
                    assert_eq!(indices, (0..n).collect::<Vec<_>>());
                    assert_eq!(machine::bytes(&vm, POOL, pool.len()), pool);
                }
                assert_eq!(
                    actual, expected,
                    "strings={strings} n={n} pattern={pattern} order={order}"
                );
            }
        }
    }
    vm
}

// The entry-reachable link omits SortC and SortI. Set up exactly their
// globals and call the shared QuickSort body in the same measured XEX.
fn word_arms(mut vm: CompilerVm, labels: &str) {
    let addr = |name| {
        let line = labels
            .lines()
            .find(|line| line.split_whitespace().last() == Some(name))
            .unwrap();
        u16::from_str_radix(line.split_whitespace().nth(1).unwrap(), 16).unwrap()
    };
    let words = [
        0x8000u16, 2, 0x7fff, 0xffff, 0, 0x8001, 0x100, 255, 0x8000, 0x1234,
    ];
    let bytes = |words: &[u16]| {
        words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect::<Vec<_>>()
    };
    for (kind, array) in [(1, "GLOBAL_CARRAY"), (2, "GLOBAL_IARRAY")] {
        for order in [0, 1] {
            let ram = vm.bus_mut().ram_mut();
            ram.write(addr("GLOBAL_SORTKIND"), kind);
            ram.write(addr("GLOBAL_SORTDESCENDING"), order);
            ram.map(addr(array), &DATA.to_le_bytes()).unwrap();
            vm = guarded_call(
                vm,
                addr("PROC_QUICKSORT"),
                &(words.len() as u16).to_le_bytes(),
                &bytes(&words),
            );
            let mut expected = words;
            if kind == 1 {
                expected.sort_unstable();
            } else {
                expected.sort_unstable_by_key(|&n| n as i16);
            }
            if order == 1 {
                expected.reverse();
            }
            assert_eq!(
                machine::bytes(&vm, DATA, 2 * words.len()),
                bytes(&expected),
                "kind={kind} order={order}"
            );
        }
    }
}

#[test]
#[ignore = "requires measured images and MADS labels from 6502-branching-tail-calls/measure.py"]
fn sort_covers_page_boundaries_duplicates_and_all_comparison_arms() {
    let dir = std::path::PathBuf::from(std::env::var_os("ACTIONC_PLACEMENT_IMAGES").unwrap());
    for (runtime, name) in [
        (Runtime::ActionCart, "cart"),
        (Runtime::Standalone, "standalone"),
    ] {
        for demo in ["Sort", "Sort2"] {
            let base = dir.join(format!("{demo}-{name}"));
            let (mut vm, profile) = support::vm_for(runtime);
            if runtime == Runtime::Standalone {
                vm.load_bundled_altirra_os().unwrap();
            }
            vm.load_atari_object_for_execution(
                profile,
                &std::fs::read(base.with_extension("xex")).unwrap(),
            )
            .unwrap();
            let entry = std::fs::read_to_string(base.with_extension("entry"))
                .unwrap()
                .parse()
                .unwrap();
            let vm = sort_boundaries(vm, entry, demo == "Sort2");
            word_arms(
                vm,
                &std::fs::read_to_string(base.with_extension("lab")).unwrap(),
            );
        }
    }
}
