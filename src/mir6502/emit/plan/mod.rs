//! Private standalone selection records. No instruction positions are inferred
//! from printed MIR or from a previous encoding.
mod branch;
mod layout;
mod linked;
pub(super) use linked::{Body, link};
pub(in crate::mir6502) use linked::{Frozen, Prefix, freeze, price_suffix};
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

    /// Base cycles exclude taken-branch penalties. Literal machine bytes
    /// are opaque, even when their length is known.
    fn size_and_cycles(self) -> (u8, Option<u8>) {
        let (size, cycles) = match self {
            Self::Byte(Byte::LdaImm(_) | Byte::LdxImm(_) | Byte::LdyImm(_)) => (2, 2),
            Self::Byte(Byte::Lda(a) | Byte::Ldx(a) | Byte::Sta(a) | Byte::Stx(a)) => match a {
                Access::ZeroPage(_) => (2, 3),
                Access::Absolute(_) => (3, 4),
            },
            Self::Byte(Byte::Iny | Byte::Dey | Byte::Tax) => (1, 2),
            Self::Call(_) => (3, 6),
            Self::Branch(..) => (2, 2),
            Self::Machine(_, size) => return (size, None),
            Self::Bind(_) => (0, 0),
            Self::Jump(_) => (3, 3),
            Self::Return => (1, 6),
            Self::Byte(Byte::Omit) | Self::Barrier => (0, 0),
        };
        (size, Some(cycles))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Item {
    site: Site,
    form: Form,
}

// Admission and selection must agree on every operation. Only selection
// has a layout, processor state and a decision about tail calls.
enum Request<'a> {
    Fixed(Form),
    Call(RoutineId),
    Load(MirReg, &'a MirMem),
    Store(MirReg, &'a MirMem),
}

fn request<'a>(mir: &MirProgram, op: &'a MirOp) -> Option<Request<'a>> {
    Some(match op {
        MirOp::LoadImm {
            dst: MirDef::Reg(r),
            value,
            width: MirWidth::Byte,
        } => Request::Fixed(Form::immediate(*r, *value as u8)),
        MirOp::Move {
            dst: MirDef::Reg(r),
            src,
            width: MirWidth::Byte,
        } if const_u8(src).is_some() => Request::Fixed(Form::immediate(*r, const_u8(src)?)),
        MirOp::Move {
            dst: MirDef::Reg(MirReg::X),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        } => Request::Fixed(Form::Byte(Byte::Tax)),
        MirOp::Load {
            dst: MirDef::Reg(r @ (MirReg::A | MirReg::X)),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } => Request::Load(*r, mem),
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            src: MirValue::Def(MirDef::Reg(r @ (MirReg::A | MirReg::X))),
            width: MirWidth::Byte,
        } => Request::Store(*r, mem),
        MirOp::Call {
            target: MirCallTarget::Routine(id),
            ..
        } => Request::Call(*id),
        MirOp::Barrier { .. } => Request::Fixed(Form::Barrier),
        MirOp::MachineBlock { id, .. } => {
            let code = mir
                .machine_blocks
                .iter()
                .find(|b| b.id == *id)
                .filter(|b| {
                    !b.items.is_empty()
                        && b.items.iter().all(|i| matches!(i, MirMachineItem::Byte(_)))
                })?;
            Request::Fixed(Form::Machine(*id, u8::try_from(code.items.len()).ok()?))
        }
        _ => return None,
    })
}

pub(in crate::mir6502) fn supports(mir: &MirProgram, trace: &Trace) -> bool {
    trace.work("plan_coverage_checks");
    physical::check_storage(mir).is_ok()
        && crate::mir6502::parameter_homes::persistent::initializers(mir)
            .next()
            .is_none()
        && mir.routines.iter().flat_map(|r| &r.blocks).all(|b| {
            !matches!(
                b.terminator,
                MirTerminator::Branch {
                    cond: MirCond::Deferred | MirCond::BoolValue(_),
                    ..
                }
            ) && b.ops.iter().all(|op| request(mir, op).is_some())
        })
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
    Ok(
        match request(mir, op).ok_or(Unsupported::Operation(site))? {
            Request::Fixed(f) => f,
            Request::Call(id) if tail => Form::Jump(Label::Routine(id)),
            Request::Call(id) => Form::Call(Label::Routine(id)),
            Request::Load(r, mem) => Form::Byte(if r == MirReg::A {
                Byte::Lda(access(mem)?)
            } else {
                Byte::Ldx(access(mem)?)
            }),
            Request::Store(r, mem) => Form::Byte(if r == MirReg::A {
                Byte::Sta(access(mem)?)
            } else {
                Byte::Stx(access(mem)?)
            }),
        },
    )
}

struct Region<'a> {
    routine: &'a MirRoutine,
    block: &'a MirBlock,
    items: Vec<Item>,
    width: usize,
    entry: usize,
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
    let mut items = Vec::with_capacity(block.ops.len());
    let mut width = 0;
    for (index, op) in block.ops.iter().enumerate() {
        let site = Site {
            op: Some(index),
            ..end
        };
        let form = operation(mir, layout, site, op, tail && index + 1 == block.ops.len())?
            .choose(&mut state);
        width += usize::from(form.size_and_cycles().0);
        items.push(Item { site, form });
    }
    Ok(Region {
        routine,
        block,
        items,
        width,
        entry: 0,
        tail,
    })
}

/// A failed proof leaves this proposal unmeasured. Never start a second
/// measurement after a solve has already been attempted.
pub(in crate::mir6502) fn measure(
    input: &PreEmission<'_>,
    trace: &Trace,
) -> Option<SelectorMeasurement> {
    trace.work("selector_plan_measurements");
    input.verify().ok()?;
    match resolve(input.program(), input.origin(), trace) {
        Ok(plan) => {
            trace.event("plan-evidence", || {
                serde_json::json!({
                    "routines":plan.mir.routines.len(), "blocks":plan.regions.len(),
                    "fixups":plan.relocations.len(), "occupied_end":plan.occupied_end,
                    "payload":plan.positions.payload, "packaged_len":plan.packaged_len(),
                })
            });
            Some(plan.measurement())
        }
        Err(reason) => {
            trace.event(
                "plan-declined",
                || serde_json::json!({"reason":format!("{reason:?}")}),
            );
            None
        }
    }
}
