//! A fused indirect subtraction can coexist with a private source home when
//! the selected invocation proves that its pointer writes stay outside the
//! image and the zero-page carriers. Validate this in both physical layouts.
use super::*;
use crate::mir6502::{
    analysis::{cfg::MirCfg, effects::writes_ordinary_pointee, record_bases::MirPhysicalMemory},
    standalone::{
        visit_data_image_routines, visit_global_init_routines, visit_op_routines,
        visit_storage_init_routines, visit_terminator_routines,
    },
};
use std::{collections::BTreeMap, ops::Range};

/// Residence can analyze the direct lanes of this operation. Its pointee
/// still requires the independent physical proof at selection and emission.
pub(super) fn writes_home_pointee(routine: &MirRoutine, op: &MirOp) -> bool {
    writes_ordinary_pointee(op)
        || is_subtraction(op)
        || matches!(op,
            MirOp::Store {
                dst: MirAddr::AbsoluteIndexedX { base } | MirAddr::AbsoluteIndexedY { base }, ..
            } if physical::inline_array_base(routine, base))
}

fn is_subtraction(op: &MirOp) -> bool {
    matches!(op, MirOp::AbsoluteWordSubToIndirect { .. })
}

pub(super) fn needs_proof(routine: &MirRoutine) -> bool {
    routine
        .blocks
        .iter()
        .flat_map(|block| &block.ops)
        .any(is_subtraction)
}

pub(super) fn unproven(
    program: &MirProgram,
    memory: Option<&MirPhysicalMemory>,
) -> BTreeSet<RoutineId> {
    program
        .routines
        .iter()
        .filter(|r| needs_proof(r))
        .filter(|r| memory.is_none_or(|m| !proven(program, m, r)))
        .map(|r| r.id)
        .collect()
}

pub(super) fn proven(
    program: &MirProgram,
    memory: &MirPhysicalMemory,
    routine: &MirRoutine,
) -> bool {
    prove(program, memory, routine).is_some()
}

fn prove(program: &MirProgram, memory: &MirPhysicalMemory, routine: &MirRoutine) -> Option<()> {
    let [body] = routine.blocks.as_slice() else {
        return None;
    };
    if routine.abi != MirRoutineAbi::Action || !matches!(body.terminator, MirTerminator::Return) {
        return None;
    }

    let mut entries = program
        .routines
        .iter()
        .filter(|r| r.abi == MirRoutineAbi::ProgramEntry);
    let entry = entries.next()?;
    if entries.next().is_some() {
        return None;
    }
    let cfg = MirCfg::from_routine(entry).ok()?;
    let startup = cfg.entry()?;
    if !cfg.predecessors(startup).is_empty() {
        return None;
    }

    let mut escaped = BTreeSet::new();
    for static_data in &program.statics {
        visit_data_image_routines(&static_data.image, &mut escaped);
    }
    for init in program.globals.iter().filter_map(|g| g.init.as_ref()) {
        visit_global_init_routines(init, &mut escaped);
    }
    let mut call = None;
    for owner in &program.routines {
        for init in owner
            .frame
            .locals
            .iter()
            .chain(&owner.frame.params)
            .filter_map(|s| s.init.as_ref())
        {
            visit_storage_init_routines(init, &mut escaped);
        }
        for block in &owner.blocks {
            visit_terminator_routines(&block.terminator, &mut escaped);
            for (index, op) in block.ops.iter().enumerate() {
                visit_op_routines(op, &mut escaped);
                if let MirOp::Call {
                    target: MirCallTarget::Routine(target),
                    ..
                } = op
                {
                    if *target == entry.id {
                        return None;
                    }
                    if *target == routine.id {
                        if owner.id != entry.id || block.id != startup || call.is_some() {
                            return None;
                        }
                        call = Some(&block.ops[..index]);
                    }
                }
            }
        }
    }
    // Escaped routine addresses can install callbacks that run before or
    // during initialization. Follow the closed direct-call graph from entry.
    if !escaped.is_empty() {
        return None;
    }
    let mut pending = vec![entry.id];
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let owner = program.routines.iter().find(|r| r.id == id)?;
        if owner.abi == MirRoutineAbi::ExternalInterface {
            return None;
        }
        for block in &owner.blocks {
            for op in &block.ops {
                match op {
                    MirOp::Call {
                        target: MirCallTarget::Routine(target),
                        ..
                    } => pending.push(*target),
                    MirOp::Call { .. }
                    | MirOp::MachineBlock { .. }
                    | MirOp::RuntimeHelper { .. }
                    | MirOp::Barrier { .. } => return None,
                    _ => {}
                }
            }
        }
    }

    let image = memory.program_image.as_ref()?;
    if image.is_empty() || image.start < 0x400 || image.end > 0x8000 {
        return None;
    }
    let mut state = Bytes::default();
    for global in &program.globals {
        if matches!(global.init, Some(MirGlobalInit::ProgramEndWord { .. }))
            && matches!(global.backing, MirGlobalBacking::Ordinary { .. })
        {
            let lo = memory.address(
                entry.id,
                &MirMem::Global {
                    id: global.id,
                    offset: 0,
                },
            )?;
            let [low, high] = image.end.to_le_bytes();
            state.cells.insert(lo, low);
            state.cells.insert(lo.checked_add(1)?, high);
        }
    }
    for op in call? {
        state.step(op, entry, memory, image)?;
    }
    // Start the leaf with only the facts in ordinary RAM.
    state.registers.clear();
    state.cells.retain(|addr, _| *addr >= 0x400);
    for op in &body.ops {
        state.step(op, routine, memory, image)?;
    }
    Some(())
}

#[derive(Default)]
struct Bytes {
    registers: BTreeMap<MirReg, u8>,
    cells: BTreeMap<u16, u8>,
}

impl Bytes {
    fn step(
        &mut self,
        op: &MirOp,
        routine: &MirRoutine,
        memory: &MirPhysicalMemory,
        image: &Range<u16>,
    ) -> Option<()> {
        let address = |mem: &MirMem| memory.address(routine.id, mem);
        match op {
            MirOp::LoadImm {
                dst: MirDef::Reg(reg),
                value,
                width: MirWidth::Byte,
            } => {
                self.registers.insert(*reg, u8::try_from(*value).ok()?);
            }
            MirOp::Load {
                dst: MirDef::Reg(reg),
                src: MirAddr::Direct(mem),
                width: MirWidth::Byte,
            } => {
                let address = address(mem)?;
                if address >= 0x8000 {
                    return None;
                }
                let value = self.cells.get(&address).copied();
                set_byte(&mut self.registers, *reg, value);
            }
            MirOp::ReadVolatileByte { source } if address(source)? < 0x8000 => {
                self.registers.remove(&MirReg::A);
            }
            MirOp::Move {
                dst: MirDef::Reg(reg),
                src,
                width: MirWidth::Byte,
            } => {
                let value = self.value(src, address)?;
                set_byte(&mut self.registers, *reg, value);
            }
            MirOp::Store {
                dst: MirAddr::Direct(mem),
                src,
                width: MirWidth::Byte,
            } => {
                let dst = address(mem)?;
                if dst >= 0x8000
                    || (0x100..0x200).contains(&dst)
                    || (image.contains(&dst)
                        && !memory.contains_write(dst, 1)
                        && !memory.ordinary(routine.id, mem))
                {
                    return None;
                }
                let value = self.value(src, address)?;
                set_byte(&mut self.cells, dst, value);
                if !matches!(src, MirValue::Def(MirDef::Reg(_))) {
                    set_byte(&mut self.registers, MirReg::A, value);
                }
            }
            MirOp::StoreIndirect {
                consumer,
                src,
                offset,
            } => {
                let dst = self.indirect(routine, *consumer, *offset, 1, image)?;
                let value = self.value(src, address)?;
                set_byte(&mut self.cells, dst, value);
                set_byte(&mut self.registers, MirReg::A, value);
                self.registers.remove(&MirReg::Y);
            }
            MirOp::AbsoluteWordSubToIndirect {
                source,
                destination,
                destination_offset,
                ..
            }
            | MirOp::CopyDirectWordToIndirect {
                source,
                destination,
                destination_offset,
                ..
            } => {
                if address(source)? >= 0x7FFF
                    || matches!(op, MirOp::AbsoluteWordSubToIndirect { rhs, .. }
                        if address(rhs).is_none_or(|rhs| rhs >= 0x7FFF))
                {
                    return None;
                }
                let dst = self.indirect(routine, *destination, *destination_offset, 2, image)?;
                self.cells.remove(&dst);
                self.cells.remove(&(dst + 1));
                self.registers.clear();
            }
            _ => return None,
        }
        Some(())
    }

    fn value(
        &self,
        src: &MirValue,
        address: impl Fn(&MirMem) -> Option<u16>,
    ) -> Option<Option<u8>> {
        Some(match src {
            MirValue::ConstU8(value) => Some(*value),
            MirValue::ConstU16(value) => Some(u8::try_from(*value).ok()?),
            MirValue::Def(MirDef::Reg(reg)) => self.registers.get(reg).copied(),
            MirValue::PointerCell(mem) => {
                let address = address(mem)?;
                if address >= 0x8000 {
                    return None;
                }
                self.cells.get(&address).copied()
            }
            MirValue::StorageAddrByte { mem, byte } => {
                address(mem)?.to_le_bytes().get(usize::from(*byte)).copied()
            }
            _ => return None,
        })
    }

    fn indirect(
        &self,
        routine: &MirRoutine,
        consumer: MirAddressConsumer,
        offset: u16,
        width: u16,
        image: &Range<u16>,
    ) -> Option<u16> {
        let MirAddressConsumer::IndirectIndexedY(pair) = consumer else {
            return None;
        };
        let lo = match pair {
            MirPointerPair::Fixed { lo } => lo.0,
            MirPointerPair::Virtual(slot) => {
                routine
                    .frame
                    .zero_page_allocations
                    .iter()
                    .find(|a| a.slot == slot && a.size >= 2)?
                    .start
                    .0
            }
        };
        let lo = u16::from(lo);
        let hi = u16::from((lo as u8).wrapping_add(1));
        let pointer = u16::from_le_bytes([*self.cells.get(&lo)?, *self.cells.get(&hi)?]);
        let dst = pointer.checked_add(offset)?;
        let end = dst.checked_add(width)?;
        // Each instruction rereads the pair. Staying in ordinary RAM also
        // excludes the stack, bank controls, and either layout's source homes.
        (offset.checked_add(width)? <= 256
            && dst >= 0x400
            && end <= 0x8000
            && (end <= image.start || dst >= image.end))
            .then_some(dst)
    }
}

fn set_byte<K: Ord>(bytes: &mut BTreeMap<K, u8>, key: K, value: Option<u8>) {
    if let Some(value) = value {
        bytes.insert(key, value);
    } else {
        bytes.remove(&key);
    }
}
