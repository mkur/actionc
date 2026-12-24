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
