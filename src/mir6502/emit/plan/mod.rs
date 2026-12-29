//! Private standalone selection records. No instruction positions are inferred
//! from printed MIR or from a previous encoding.
mod branch;
mod layout;
mod physical;
use super::*;
use crate::codegen::tracked_emitter::byte::{Access, Byte, FormState};
use crate::mir6502::ir::MirMachineBlockId;
use layout::*;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod writer;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Label {
    Routine(RoutineId),
    Bridge(RoutineId, MirBlockId),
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
    Storage,
    Overflow,
    Relaxation,
    Convergence,
    Relocation,
}

/// The variant records addressing mode and the processor operation. Routine
/// transfers have a Word16 fixup. Absolute distinguishes fixed and image data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Byte(Byte),
    Call(Label),
    Jump(Label),
    Branch(u8, Label),
    Bind(Label),
    Return,
    Barrier,
    Machine(MirMachineBlockId, u8),
}

impl Form {
    fn choose(self, state: &mut FormState) -> Self {
        if let Self::Byte(op) = self {
            Self::Byte(state.select(op))
        } else {
            *state = FormState::default();
            self
        }
    }

    fn immediate(reg: MirReg, value: u8) -> Self {
        Self::Byte(match reg {
            MirReg::A => Byte::LdaImm(value),
            MirReg::X => Byte::LdxImm(value),
            MirReg::Y => Byte::LdyImm(value),
        })
    }

    fn size_and_cycles(self) -> (u8, u8) {
        match self {
            Self::Byte(Byte::LdaImm(_) | Byte::LdxImm(_) | Byte::LdyImm(_)) => (2, 2),
            Self::Byte(Byte::Lda(a) | Byte::Ldx(a) | Byte::Sta(a) | Byte::Stx(a)) => match a {
                Access::ZeroPage(_) => (2, 3),
                Access::Absolute(_) => (3, 4),
            },
            Self::Byte(Byte::Iny | Byte::Dey | Byte::Tax) => (1, 2),
            Self::Call(_) => (3, 6),
            Self::Branch(..) => (2, 2),
            Self::Machine(_, size) => (size, 0),
            Self::Bind(_) => (0, 0),
            Self::Jump(_) => (3, 3),
            Self::Return => (1, 6),
            Self::Byte(Byte::Omit) | Self::Barrier => (0, 0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Item {
    site: Site,
    form: Form,
}

fn operation(
    mir: &MirProgram,
    layout: &MirObjectLayout,
    site: Site,
    op: &MirOp,
    tail: bool,
) -> Result<Form, Unsupported> {
    let access = |mem| {
        layout
            .direct_mem(site.routine, mem)
            .map(resolved_mem_absolute)
            .map(Access::from)
            .ok_or(Unsupported::Operation(site))
    };
    Ok(match op {
        MirOp::LoadImm {
            dst: MirDef::Reg(r),
            value,
            width: MirWidth::Byte,
        } => Form::immediate(*r, *value as u8),
        MirOp::Move {
            dst: MirDef::Reg(r),
            src,
            width: MirWidth::Byte,
        } if const_u8(src).is_some() => Form::immediate(*r, const_u8(src).unwrap()),
        MirOp::Move {
            dst: MirDef::Reg(MirReg::X),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        } => Form::Byte(Byte::Tax),
        MirOp::Load {
            dst: MirDef::Reg(r @ (MirReg::A | MirReg::X)),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } => Form::Byte(if *r == MirReg::A {
            Byte::Lda(access(mem)?)
        } else {
            Byte::Ldx(access(mem)?)
        }),
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            src: MirValue::Def(MirDef::Reg(r @ (MirReg::A | MirReg::X))),
            width: MirWidth::Byte,
        } => Form::Byte(if *r == MirReg::A {
            Byte::Sta(access(mem)?)
        } else {
            Byte::Stx(access(mem)?)
        }),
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
        MirOp::MachineBlock { id, .. } => {
            let code = mir
                .machine_blocks
                .iter()
                .find(|b| b.id == *id)
                .filter(|b| {
                    !b.items.is_empty()
                        && b.items.iter().all(|i| matches!(i, MirMachineItem::Byte(_)))
                })
                .ok_or(Unsupported::Operation(site))?;
            Form::Machine(
                *id,
                u8::try_from(code.items.len()).map_err(|_| Unsupported::Operation(site))?,
            )
        }
        _ => return Err(Unsupported::Operation(site)),
    })
}

struct Region<'a> {
    routine: &'a MirRoutine,
    block: &'a MirBlock,
    items: Vec<Item>,
    width: usize,
    tail: bool,
}

fn select<'a>(
    mir: &'a MirProgram,
    layout: &MirObjectLayout,
) -> Result<Vec<Region<'a>>, Unsupported> {
    if crate::mir6502::parameter_homes::persistent::initializers(mir)
        .next()
        .is_some()
    {
        return Err(Unsupported::Prologue);
    }
    let mut blocks = Vec::new();
    for routine in &mir.routines {
        for block in &routine.blocks {
            blocks.push(region(mir, routine, block, layout)?);
        }
    }
    Ok(blocks)
}

fn region<'a>(
    mir: &MirProgram,
    routine: &'a MirRoutine,
    block: &'a MirBlock,
    layout: &MirObjectLayout,
) -> Result<Region<'a>, Unsupported> {
    let tail = is_tail_call(routine, block);
    let end = Site {
        routine: routine.id,
        block: block.id,
        op: None,
    };
    let mut state = FormState::default();
    let mut items = Vec::new();
    for (index, op) in block.ops.iter().enumerate() {
        let site = Site {
            op: Some(index),
            ..end
        };
        let form = operation(mir, layout, site, op, tail && index + 1 == block.ops.len())?
            .choose(&mut state);
        items.push(Item { site, form });
    }
    let width = items
        .iter()
        .map(|item| usize::from(item.form.size_and_cycles().0))
        .sum();
    Ok(Region {
        routine,
        block,
        items,
        width,
        tail,
    })
}

/// Test the covered answers at the selector boundary, including the removed
/// accesses the final replay still has to resolve.
#[cfg(test)]
pub(in crate::mir6502) fn check_against_writer(
    trial: &PreEmission<'_>,
    before: &MirProgram,
    trace: &Trace,
) {
    let quiet = Trace::disabled();
    let Ok(plan) = resolve(trial.program(), trial.origin(), &quiet) else {
        return;
    };
    let Some(actual) = trial.measure(&quiet) else {
        return;
    };
    let facts = plan.measurement();
    let planned = MeasuredInput {
        mir: trial.program(),
        origin: trial.origin(),
        facts: &facts,
    };
    assert_eq!(planned.bytes(), actual.bytes());
    assert_eq!(planned.block_ranges(), actual.block_ranges());
    assert_eq!(
        planned.physical_memory(&[before], &quiet),
        actual.physical_memory(&[before], &quiet)
    );
    trace.count("x_plan_comparisons", 1);
}
