//! Private standalone selection records. No instruction positions are inferred
//! from printed MIR or from a previous encoding.
use super::*;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Label {
    Routine(RoutineId),
    Block(RoutineId, MirBlockId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Site {
    routine: RoutineId,
    block: MirBlockId,
    op: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unsupported {
    Operation(Site),
    Terminator(Site),
    Prologue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    ZeroPage(u8),
    Absolute(Absolute),
}

impl Access {
    fn direct(mem: ResolvedMem) -> Self {
        let abs = resolved_mem_absolute(mem);
        if !abs.is_output_relative() && abs.address() <= 255 {
            Self::ZeroPage(abs.low())
        } else {
            Self::Absolute(abs)
        }
    }
}

/// The variant records addressing mode and the processor operation. Routine
/// transfers have a Word16 fixup. Absolute distinguishes fixed and image data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Immediate(MirReg, u8),
    Load(MirReg, Access),
    Store(MirReg, Access),
    Tax,
    Call(Label),
    Jump(Label),
    Return,
    Barrier,
}

impl Form {
    fn size_and_cycles(self) -> (u8, u8) {
        match self {
            Self::Immediate(..) => (2, 2),
            Self::Load(_, a) | Self::Store(_, a) => match a {
                Access::ZeroPage(_) => (2, 3),
                Access::Absolute(_) => (3, 4),
            },
            Self::Tax => (1, 2),
            Self::Call(_) => (3, 6),
            Self::Jump(_) => (3, 3),
            Self::Return => (1, 6),
            Self::Barrier => (0, 0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Item {
    site: Site,
    form: Form,
}

fn operation(
    layout: &MirObjectLayout,
    site: Site,
    op: &MirOp,
    tail: bool,
) -> Result<Form, Unsupported> {
    let access = |mem| {
        layout
            .direct_mem(site.routine, mem)
            .map(Access::direct)
            .ok_or(Unsupported::Operation(site))
    };
    Ok(match op {
        MirOp::LoadImm {
            dst: MirDef::Reg(r),
            value,
            width: MirWidth::Byte,
        } => Form::Immediate(*r, *value as u8),
        MirOp::Move {
            dst: MirDef::Reg(r),
            src,
            width: MirWidth::Byte,
        } if const_u8(src).is_some() => Form::Immediate(*r, const_u8(src).unwrap()),
        MirOp::Move {
            dst: MirDef::Reg(MirReg::X),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        } => Form::Tax,
        MirOp::Load {
            dst: MirDef::Reg(r @ (MirReg::A | MirReg::X)),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } => Form::Load(*r, access(mem)?),
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            src: MirValue::Def(MirDef::Reg(r @ (MirReg::A | MirReg::X))),
            width: MirWidth::Byte,
        } => Form::Store(*r, access(mem)?),
        MirOp::Call {
            target: MirCallTarget::Routine(id),
            ..
        } => {
            if tail {
                Form::Jump(Label::Routine(*id))
            } else {
                Form::Call(Label::Routine(*id))
            }
        }
        MirOp::Barrier { .. } => Form::Barrier,
        _ => return Err(Unsupported::Operation(site)),
    })
}

fn select(
    mir: &MirProgram,
    layout: &MirObjectLayout,
) -> Result<Vec<(Label, Vec<Item>)>, Unsupported> {
    if crate::mir6502::parameter_homes::persistent::initializers(mir)
        .next()
        .is_some()
    {
        return Err(Unsupported::Prologue);
    }
    let mut blocks = Vec::new();
    for routine in &mir.routines {
        for block in &routine.blocks {
            let tail = is_tail_call(routine, block);
            let end = Site {
                routine: routine.id,
                block: block.id,
                op: None,
            };
            let mut items = Vec::new();
            for (index, op) in block.ops.iter().enumerate() {
                let site = Site {
                    op: Some(index),
                    ..end
                };
                let form = operation(layout, site, op, tail && index + 1 == block.ops.len())?;
                items.push(Item { site, form });
            }
            if !tail {
                if !matches!(
                    block.terminator,
                    MirTerminator::Return | MirTerminator::Exit
                ) {
                    return Err(Unsupported::Terminator(end));
                }
                items.push(Item {
                    site: end,
                    form: Form::Return,
                });
            }
            blocks.push((Label::Block(routine.id, block.id), items));
        }
    }
    Ok(blocks)
}
