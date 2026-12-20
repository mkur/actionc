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
