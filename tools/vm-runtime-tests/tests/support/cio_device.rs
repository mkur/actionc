use actionc::compiler::CompiledProgram;
use actionc_vm::{
    CIO_COMMAND_GETCHR, CompilerVm, IOCB_BUFFER_BASE, IOCB_COMMAND_BASE, IOCB_LENGTH_BASE,
};

use super::support;

// Inspect the actual register/IOCB arguments before the host file bridge runs.
// The stub supplies A and Y, then returns through the driver's own JSR.
pub fn run(
    fixture: &str,
    program: &CompiledProgram,
    expected_calls: usize,
    mut respond: impl FnMut(&mut CompilerVm, usize) -> (u8, u8),
) -> CompilerVm {
    let (mut vm, profile) = support::vm_for(program.runtime());
    vm.load_atari_object_for_execution(profile, program.object_bytes())
        .unwrap();
    // Poison the IOCBs and the next slot so a missing zero write or an
    // out-of-range channel is observable even without a real device.
    vm.bus_mut().ram_mut().map(0x0340, &[0x5a; 9 * 16]).unwrap();
    let mut calls = 0;
    for _ in 0..1_000_000 {
        match vm.cpu().registers().pc {
            0x07f0 => {
                assert_eq!(calls, expected_calls, "{fixture}");
                return vm;
            }
            actionc_vm::CIOV => {
                assert!(calls < expected_calls, "unexpected CIOV call {calls}");
                let (a, y) = respond(&mut vm, calls);
                calls += 1;
                vm.bus_mut()
                    .ram_mut()
                    .map(0x0780, &[0xa9, a, 0xa0, y, 0x60])
                    .unwrap();
                vm.set_pc(0x0780);
            }
            _ => {}
        }
        vm.step_cpu().unwrap();
    }
    panic!("{fixture} did not finish after {calls} calls");
}

// Deliver a binary GET on channel 2, including short transfers with EOF.
pub fn block(vm: &mut CompilerVm, requested: u16, bytes: &[u8], status: u8) -> (u8, u8) {
    let offset = u16::from(vm.cpu().registers().x);
    assert_eq!(offset, 0x20);
    let ram = vm.bus_mut().ram_mut();
    assert_eq!(ram.read(IOCB_COMMAND_BASE + offset), CIO_COMMAND_GETCHR);
    assert_eq!(ram.read_word(IOCB_LENGTH_BASE + offset), requested);
    assert!(requested > 0 && bytes.len() <= usize::from(requested));
    let dest = ram.read_word(IOCB_BUFFER_BASE + offset);
    if !bytes.is_empty() {
        ram.map(dest, bytes).unwrap();
    }
    ram.write_word(IOCB_LENGTH_BASE + offset, bytes.len() as u16);
    (0, status)
}
