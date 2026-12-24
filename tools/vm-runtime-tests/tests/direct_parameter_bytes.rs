//! Exercise the real ABI on each side of an indexed read, including the later call.
use actionc::{
    compiler::Runtime,
    mir6502::{self, Mir6502Config},
};
use actionc_vm::{CompilerVm, RunRequest, StopReason, VmRunHooks, VmRunner};

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

struct Recorded {
    pc: u16,
    calls: Vec<[u8; 4]>,
}

impl VmRunHooks for Recorded {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let r = vm.cpu().registers();
        if r.pc == self.pc {
            self.calls.push([r.a, r.x, r.y, vm.bus().ram().read(0xa3)]);
        }
        Ok(())
    }
}

fn check(src: &str, rt: Runtime, origin: u16, enabled: bool) {
    let file = support::Source::new(src);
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
            enable_direct_parameter_byte_consumption: enabled,
            ..Mir6502Config::optimized()
        },
        rt,
    )
    .unwrap();
    let addr = |name: &str| {
        out.routine_addresses
            .iter()
            .find(|r| r.name == name)
            .unwrap()
            .address
    };
    let (mut vm, profile) = support::vm_for(rt);
    vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&out))
        .unwrap();
    let mut hook = Recorded {
        pc: addr("Recorded"),
        calls: vec![],
    };
    const BYTES: u16 = 0x6ff7;
    const WORDS: u16 = 0x75f7;
    for (name, base) in [("Samples", BYTES), ("Levels", WORDS)] {
        let symbol = out
            .map
            .storage_symbols
            .iter()
            .find(|s| s.name == name)
            .unwrap();
        vm.bus_mut()
            .ram_mut()
            .map(symbol.address, &base.to_le_bytes())
            .unwrap();
    }
    // The low index byte and the low byte of twice the index carry independently.
    for (i, j) in [
        (0u16, 1u16),
        (4, 5),
        (0x7f, 0x80),
        (0x81, 0x100),
        (0xff, 0x102),
        (0x1f3, 0x289),
    ] {
        for (left, right) in [
            (0u16, 0xffffu16),
            (0x80ff, 0x8000),
            (0x7fff, 0x8000),
            (0x1234, 0x1234),
        ] {
            let ram = vm.bus_mut().ram_mut();
            for (index, value) in [(i, left), (j, right)] {
                ram.write(BYTES + index, value as u8);
                ram.map(WORDS + 2 * index, &value.to_le_bytes()).unwrap();
            }
            ram.write(BYTES - 1, 0x55);
            ram.write(WORDS - 1, 0xaa);
            for (name, expected) in [
                ("Earlier", (left as u8) < (right as u8)),
                ("Lower", left < right),
                ("Sequential", left > right),
                ("Matching", left == right),
            ] {
                let [lo, hi] = addr(name).to_le_bytes();
                for carry in [0x18, 0x38] {
                    let sp = vm.cpu().registers().sp;
                    let ram = vm.bus_mut().ram_mut();
                    ram.write(0xa3, (j >> 8) as u8);
                    ram.map(
                        0x600,
                        &[
                            carry,
                            0xa9,
                            i as u8,
                            0xa2,
                            (i >> 8) as u8,
                            0xa0,
                            j as u8,
                            0x20,
                            lo,
                            hi,
                            0xea,
                        ],
                    )
                    .unwrap();
                    vm.set_pc(0x600);
                    hook.calls.clear();
                    let run = VmRunner::new(vm)
                        .run_with_hooks(
                            RunRequest {
                                max_steps: 5000,
                                stop_after_pc: Some(0x60a),
                                history_len: 8,
                            },
                            &mut hook,
                        )
                        .unwrap();
                    assert_eq!(run.stop_reason(), StopReason::PcReached { pc: 0x60a });
                    vm = run.into_vm();
                    assert_eq!(vm.cpu().registers().sp, sp);
                    let ram = vm.bus().ram();
                    assert_eq!(
                        ram.read(0xa0),
                        u8::from(expected),
                        "{rt:?} {name} {i} {j} {left} {right}"
                    );
                    assert_eq!((ram.read(BYTES - 1), ram.read(WORDS - 1)), (0x55, 0xaa));
                    if name == "Matching" {
                        let [a, x] = left.to_le_bytes();
                        let [y, h] = right.to_le_bytes();
                        assert_eq!(hook.calls, [[a, x, y, h]]);
                        assert_eq!(
                            [
                                ram.read(0x674),
                                ram.read(0x675),
                                ram.read(0x676),
                                ram.read(0x677)
                            ],
                            [a, x, y, h]
                        );
                    } else {
                        assert!(hook.calls.is_empty());
                    }
                }
            }
        }
    }
}

#[test]
fn independent_index_carries_and_outgoing_word_arguments() {
    let src =
        include_str!("../../../fixtures/runtime/direct_parameter_bytes.act").replace("\r\n", "\n");
    for rt in [Runtime::ActionCart, Runtime::Standalone] {
        for enabled in [false, true] {
            check(&src, rt, 0x3000, enabled);
            check(&src.replace('\n', "\r\n"), rt, 0x41c7, enabled);
        }
    }
}
