//! Exercise the disk's first autorun with banked, mirrored and plain RAM.
use super::{load_tn, machine, root};
use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, Runtime, compile_file};
use actionc_vm::{CompilerVm, VmRunHooks};

const PORTB: u16 = 0xd301;
const RAM_UNIT: u16 = 0x070a;
const MARKERS: [u8; 5] = [0x93, 0x75, 0x46, 0x38, 0x10];

struct Banks {
    // Slot 0 is main RAM. Only the probe byte and the volume header are banked here.
    slots: [usize; 4],
    current: usize,
    markers: [u8; 5],
    formatted: bool,
    formats: u8,
}

impl VmRunHooks for Banks {
    type Error = String;

    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let port = vm.bus().io().read(PORTB).unwrap();
        let next = if port & 0x10 != 0 {
            0
        } else {
            self.slots[usize::from((port >> 2) & 3)]
        };
        if next != self.current {
            let ram = vm.bus_mut().ram_mut();
            self.markers[self.current] = ram.read(0x4000);
            ram.write(0x4000, self.markers[next]);
            let header = if next == 3 && self.formatted {
                [2, 0xf3, 1]
            } else {
                [0; 3]
            };
            ram.map(0x7400, &header).unwrap();
            self.current = next;
        }
        if vm.cpu().registers().pc == 0xe456 {
            self.formats += 1;
            assert_eq!(port, 0xff);
            assert_eq!(vm.cpu().registers().x, 0x20);
            let ram = vm.bus().ram();
            assert_eq!(ram.read(RAM_UNIT), 8);
            assert_eq!(ram.read(0x0362), 254);
            assert_eq!(ram.read_word(0x0368), 0);
            assert_eq!(ram.read_word(0x036a), 0);
            assert_eq!(machine::bytes(vm, ram.read_word(0x0364), 4), b"D8:\x9b");
            vm.set_pc(machine::RETURN);
        }
        Ok(())
    }
}

#[atari_test::case]
fn ramdisk_setup_checks_banks_and_preserves_a_formatted_volume() {
    let compiled = compile_file(
        root().join("samples/tn/ramdisk.act"),
        &CompileOptions::for_mode(CompileMode::Mir6502)
            .with_runtime(Runtime::Standalone)
            .with_optimization_goal(OptimizationGoal::Size),
    )
    .unwrap();
    let xe = [1, 2, 3, 4];
    for (slots, patch, formatted, status, expected_unit, formats) in [
        (xe, None, false, 1, 8, 1),
        (xe, None, true, 1, 8, 0),
        (xe, None, false, 0xa2, 0xff, 1),
        (xe, Some((0x0360, 0)), false, 1, 0xff, 0), // IOCB already open
        (xe, Some((0x076f, 0)), false, 1, 8, 0),    // different DOS
        (xe, Some((0x0bba, 0x83)), false, 1, 8, 0), // custom bank table
        (xe, Some((RAM_UNIT, 0xff)), false, 1, 0xff, 0),
        (xe, Some((RAM_UNIT, 4)), false, 1, 4, 0),
        ([0; 4], None, false, 1, 0xff, 0),
        ([1, 2, 1, 2], None, false, 1, 0xff, 0),
        ([1, 2, 3, 0], None, false, 1, 0xff, 0),
    ] {
        let mut vm = load_tn(&compiled);
        vm.bus_mut().write(PORTB, 0xff);
        let ram = vm.bus_mut().ram_mut();
        ram.write(0x0700, b'M');
        ram.write(0x076f, 0xa9);
        ram.write(RAM_UNIT, 8);
        ram.write(0x0c3a, 4);
        ram.map(0x0bba, &[0xe3, 0xe7, 0xeb, 0xef]).unwrap();
        ram.write(0x4000, MARKERS[0]);
        ram.write(0x0360, 0xff);
        if let Some((address, value)) = patch {
            ram.write(address, value);
        }
        ram.map(machine::RETURN, &[0xa0, status, 0x60]).unwrap();
        let mut banks = Banks {
            slots,
            current: 0,
            markers: MARKERS,
            formatted,
            formats: 0,
        };
        let vm = machine::call(vm, &mut banks, compiled.run_address(), &[]);
        assert_eq!(vm.bus().io().read(PORTB), Some(0xff));
        assert_eq!(vm.bus().ram().read(0x4000), MARKERS[0]);
        assert_eq!(banks.markers[1..], MARKERS[1..]);
        assert_eq!(vm.bus().ram().read(RAM_UNIT), expected_unit);
        assert_eq!(banks.formats, formats);
    }
}
