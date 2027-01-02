//! Common execution setup for the intact TN programs and their Action! fixtures.
use super::root;
use actionc::compiler::CompiledProgram;
use actionc_vm::{
    CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind, OS_ROM_BASE, RunRequest,
    StopReason, VmRunHooks, VmRunner,
};

pub const ENTRY: u16 = 0x0600;
pub const RETURN: u16 = 0x0620;
pub const STOP: u16 = 0x0610;

pub fn load(compiled: &CompiledProgram) -> CompilerVm {
    let mut vm = CompilerVm::default();
    for (kind, name, base) in [
        (ImageKind::Cartridge, "action.rom", DEFAULT_CART_BASE),
        (ImageKind::Rom, "altirraos-xl.rom", OS_ROM_BASE),
    ] {
        vm.load_image_bytes(
            kind,
            name,
            base,
            std::fs::read(root().join("roms").join(name)).unwrap(),
        )
        .unwrap();
    }
    let loaded = vm
        .load_atari_object_for_execution(ExecutionProfile::CartridgeObject, compiled.object_bytes())
        .unwrap();
    assert!(
        loaded
            .segments
            .iter()
            .all(|s| s.end < ENTRY || s.start > RETURN)
    );
    vm.bus_mut().ram_mut().write(RETURN, 0x60);
    vm
}

pub fn call<H: VmRunHooks<Error = String>>(
    mut vm: CompilerVm,
    hooks: &mut H,
    address: u16,
    arguments: &[u8],
) -> CompilerVm {
    let byte = |i| arguments.get(i).copied().unwrap_or(0);
    let ram = vm.bus_mut().ram_mut();
    ram.map(
        ENTRY,
        &[
            0xA9,
            byte(0),
            0xA2,
            byte(1),
            0xA0,
            byte(2),
            0x20,
            address as u8,
            (address >> 8) as u8,
            0x4C,
            STOP as u8,
            (STOP >> 8) as u8,
        ],
    )
    .unwrap();
    if arguments.len() > 3 {
        ram.map(0xA3, &arguments[3..]).unwrap();
    }
    ram.write(STOP, 0xEA);
    vm.set_pc(ENTRY);
    let sp = vm.cpu().registers().sp;
    let result = VmRunner::new(vm)
        .run_with_hooks(
            RunRequest {
                max_steps: 40_000_000,
                stop_after_pc: Some(STOP),
                history_len: 8,
            },
            hooks,
        )
        .unwrap();
    assert_eq!(
        result.stop_reason(),
        StopReason::PcReached { pc: STOP },
        "{:?}",
        result.report
    );
    assert_eq!(result.report.registers.sp, sp, "TN call leaked stack space");
    result.into_vm()
}

pub fn bytes(vm: &CompilerVm, address: u16, count: usize) -> Vec<u8> {
    (0..count)
        .map(|i| vm.bus().ram().read(address + i as u16))
        .collect()
}

#[allow(dead_code)] // Used by the full-program tests, not every model fixture.
pub fn counted(vm: &CompilerVm, address: u16) -> Vec<u8> {
    bytes(vm, address + 1, vm.bus().ram().read(address) as usize)
}

/// Exercise the real Print loop after Init has populated the row table.
pub fn check_print<H: VmRunHooks<Error = String>>(
    mut vm: CompilerVm,
    hooks: &mut H,
    entry: u16,
) -> CompilerVm {
    let screen = 0x7100;
    let start = screen + 40 + 2;
    let ram = vm.bus_mut().ram_mut();
    ram.write_word(0x58, screen);
    ram.write(0xfe, 1);
    ram.write(0xff, 2);
    ram.map(0x680, &[4, 0, 0x20, 0x40, 0x60]).unwrap();
    ram.map(start - 1, &[0xa5; 6]).unwrap();
    vm = call(vm, hooks, entry, &0x680u16.to_le_bytes());
    assert_eq!(bytes(&vm, start - 1, 6), [0xa5, 0x40, 0, 0x20, 0x60, 0xa5]);
    assert_eq!(vm.bus().ram().read(0xff), 6);
    assert_eq!(vm.bus().ram().read(0xfe), 1);
    vm
}

// The pinned VM charges taken branches but omits their page-cross cycle.
// Exclude the caller in page six from timings.
struct Timed<'a, H> {
    hooks: &'a mut H,
    previous: u64,
    cycles: u64,
    initial_sp: u8,
    peak_stack: u8,
}

impl<H: VmRunHooks<Error = String>> VmRunHooks for Timed<'_, H> {
    type Error = String;

    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        self.hooks.before_step(vm)
    }

    fn after_step(&mut self, _: &CompilerVm, step: &actionc_vm::CpuStep) -> Result<(), String> {
        let depth = self.initial_sp.wrapping_sub(step.registers_after.sp);
        self.peak_stack = self.peak_stack.max(depth);
        let elapsed = step.cycles - self.previous;
        self.previous = step.cycles;
        if !(ENTRY..=STOP).contains(&step.pc) {
            self.cycles += elapsed;
            if step.opcode & 0x1f == 0x10
                && (step.pc.wrapping_add(2) ^ step.registers_after.pc) & 0xff00 != 0
            {
                self.cycles += 1;
            }
        }
        Ok(())
    }
}

pub fn timed_call<H: VmRunHooks<Error = String>>(
    vm: CompilerVm,
    hooks: &mut H,
    address: u16,
    arguments: &[u8],
) -> (CompilerVm, u64, u8) {
    let mut timed = Timed {
        hooks,
        previous: vm.cpu().cycles(),
        initial_sp: vm.cpu().registers().sp,
        peak_stack: 0,
        cycles: 0,
    };
    let vm = call(vm, &mut timed, address, arguments);
    (vm, timed.cycles, timed.peak_stack)
}
