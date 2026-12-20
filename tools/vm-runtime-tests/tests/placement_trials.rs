//! Run Toolkit SORT's complete uninstrumented load file against a host sort.
use actionc::compiler::Runtime;
use actionc_vm::{RunRequest, VmRunner};
use std::path::PathBuf;

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod fixed_point;

// POKEY defaults to a constant in the VM. Vary RANDOM until SORT
// starts printing so a comparison bug cannot pass on 500 identical bytes.
struct Random(u32);
impl actionc_vm::VmRunHooks for Random {
    type Error = String;
    fn before_step(&mut self, vm: &mut actionc_vm::CompilerVm) -> Result<(), String> {
        if vm.bus().cio_channel0_output().is_empty() {
            self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
            vm.bus_mut().write(0xD20A, (self.0 >> 24) as u8);
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires measured images from tools/compare6502/placement_trials.rs"]
fn toolkit_sort_orders_every_random_byte_in_both_directions() {
    let dir = PathBuf::from(std::env::var_os("ACTIONC_PLACEMENT_IMAGES").unwrap());
    for (runtime, name) in [
        (Runtime::ActionCart, "cart"),
        (Runtime::Standalone, "standalone"),
    ] {
        let bytes = std::fs::read(dir.join(format!("Sort-{name}.xex"))).unwrap();
        let (mut vm, profile) = fixed_point::vm_for(runtime);
        if runtime == Runtime::Standalone {
            vm.load_bundled_altirra_os().unwrap();
        }
        vm.load_atari_object_for_execution(profile, &bytes).unwrap();
        let outcome = VmRunner::new(vm)
            .run_with_hooks(
                RunRequest {
                    max_steps: 40_000_000,
                    history_len: 4,
                    ..Default::default()
                },
                &mut Random(1),
            )
            .unwrap();
        let output = outcome.vm.bus().decoded_cio_channel0_output();
        let mut words = output.split_whitespace();
        let mut values = |label| {
            assert_eq!(
                words.next(),
                Some(label),
                "{runtime:?} {:?}",
                outcome.report
            );
            (0..500)
                .map(|_| words.next().unwrap().parse::<u8>().unwrap())
                .collect::<Vec<_>>()
        };
        let mut expected = values("Unsorted");
        expected.sort_unstable();
        assert_ne!(expected.first(), expected.last());
        assert_eq!(values("Ascending"), expected);
        expected.reverse();
        assert_eq!(values("Descending"), expected);
    }
}

#[allow(dead_code)]
#[path = "support/tn_machine.rs"]
mod machine;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct SortClock {
    entry: u16,
    start: Option<u64>,
    cycles: Option<u64>,
}

impl actionc_vm::VmRunHooks for SortClock {
    type Error = String;

    fn before_step(&mut self, vm: &mut actionc_vm::CompilerVm) -> Result<(), Self::Error> {
        let pc = vm.cpu().registers().pc;
        if pc == self.entry && self.start.is_none() {
            self.start = Some(vm.cpu().cycles());
        }
        // First instruction after the JSR in machine::call.
        if pc == machine::ENTRY + 9 && self.cycles.is_none() {
            self.cycles = Some(vm.cpu().cycles() - self.start.unwrap());
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires images and entry addresses from the private-home qualification driver"]
fn measured_sort_entries_preserve_data_and_stack() {
    let dir = PathBuf::from(std::env::var_os("ACTIONC_PLACEMENT_IMAGES").unwrap());
    const DATA: u16 = 0x7000;
    for (runtime, name) in [
        (Runtime::ActionCart, "cart"),
        (Runtime::Standalone, "standalone"),
    ] {
        for demo in ["Sort", "Sort2"] {
            let base = dir.join(format!("{demo}-{name}"));
            let bytes = std::fs::read(base.with_extension("xex")).unwrap();
            let entry = std::fs::read_to_string(base.with_extension("entry"))
                .unwrap()
                .parse()
                .unwrap();
            let (mut vm, profile) = fixed_point::vm_for(runtime);
            if runtime == Runtime::Standalone {
                vm.load_bundled_altirra_os().unwrap();
            }
            vm.load_atari_object_for_execution(profile, &bytes).unwrap();
            let mut seed = 1u32;
            let mut data = Vec::new();
            let mut strings = Vec::new();
            let mut pool = Vec::new();
            let count: u16 = if demo == "Sort" { 500 } else { 40 };
            if demo == "Sort" {
                for _ in 0..count {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    data.push((seed >> 24) as u8);
                }
            } else {
                for i in 0..count {
                    let text = format!("  FILE{:04}ACT 010", i * 17 % count);
                    let ptr = 0x7400u16 + pool.len() as u16;
                    data.extend(ptr.to_le_bytes());
                    strings.push((text.clone(), ptr));
                    pool.push(text.len() as u8);
                    pool.extend(text.bytes());
                }
                strings.sort();
                vm.bus_mut().ram_mut().map(0x7400, &pool).unwrap();
            }
            vm.bus_mut().ram_mut().map(DATA, &data).unwrap();
            let end = DATA + data.len() as u16;
            vm.bus_mut().ram_mut().write(DATA - 1, 0x5a);
            vm.bus_mut().ram_mut().write(end, 0xa5);
            for order in 0..=u8::from(demo == "Sort") {
                if demo == "Sort" {
                    data.sort_unstable();
                    if order == 1 {
                        data.reverse();
                    }
                } else {
                    data = strings
                        .iter()
                        .flat_map(|(_, ptr)| ptr.to_le_bytes())
                        .collect();
                }
                let mut clock = SortClock {
                    entry,
                    start: None,
                    cycles: None,
                };
                let [lo, hi] = count.to_le_bytes();
                vm = machine::call(
                    vm,
                    &mut clock,
                    entry,
                    &[DATA as u8, (DATA >> 8) as u8, lo, hi, order],
                );
                assert_eq!(
                    machine::bytes(&vm, DATA, data.len()),
                    data,
                    "{demo}/{name}/{order}"
                );
                assert_eq!(vm.bus().ram().read(DATA - 1), 0x5a);
                assert_eq!(vm.bus().ram().read(end), 0xa5);
                assert_eq!(machine::bytes(&vm, 0x7400, pool.len()), pool);
                println!("{demo}-{name} {order} {}", clock.cycles.unwrap());
            }
        }
    }
}
