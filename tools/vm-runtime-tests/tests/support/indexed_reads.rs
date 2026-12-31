//! actionc-vm at 7ec0cc4 charges the base cost even on a page crossing.
//! Sample the actual opcode and index before executing a table read.
use actionc_vm::CompilerVm;

pub fn page_penalty(vm: &CompilerVm) -> u64 {
    let r = vm.cpu().registers();
    let ram = vm.bus().ram();
    let index = match ram.read(r.pc) {
        // ORA, AND, EOR, ADC, LDY, LDA, CMP, SBC absolute,X
        0x1d | 0x3d | 0x5d | 0x7d | 0xbc | 0xbd | 0xdd | 0xfd => r.x,
        // ORA, AND, EOR, ADC, LDA, LDX, CMP, SBC absolute,Y
        0x19 | 0x39 | 0x59 | 0x79 | 0xb9 | 0xbe | 0xd9 | 0xf9 => r.y,
        _ => return 0,
    };
    u64::from(ram.read(r.pc.wrapping_add(1)).checked_add(index).is_none())
}
