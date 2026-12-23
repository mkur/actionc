//! Callee-owned argument capture. Count static entries in the selected image
//! separately from trials and from dynamic visits measured by the VM.
use super::{ir::*, trace::Trace};

pub(super) fn inventory(p: &MirProgram, trace: &Trace) {
    if !trace.enabled() {
        return;
    }
    let helper = p
        .runtime_helpers
        .iter()
        .find(|h| h.helper == MirRuntimeHelper::SArgs);
    for r in &p.routines {
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            if let MirOp::SArgsCapture {
                byte_count,
                generated,
                ..
            } = op
            {
                trace.event("sargs-final", || {
                    serde_json::json!({
                        "owner": r.id.0, "name": r.name, "bytes": byte_count,
                        "homes": format!("{:?}", r.frame.parameter_homes),
                        "form":generated.as_ref().map_or("generic", |g| g.form.name()),
                        "target": generated.as_ref().map_or_else(|| format!("{:?}", helper.map(|h| &h.target)), |g| format!("{g:?}")),
                    })
                });
            }
        }
    }
}

use super::runtime_contracts::{sargs_capture, selected_helper};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Form {
    Loop,
    Direct,
    Unrolled,
}

impl Form {
    pub fn name(self) -> &'static str {
        match self {
            Self::Loop => "loop",
            Self::Direct => "direct",
            Self::Unrolled => "unrolled",
        }
    }
}

/// A generated entry is owned by a single callee. Its code is determined
/// entirely by this typed recipe, including the resolved Break dependency.
#[derive(Clone, PartialEq, Eq)]
pub struct Capture {
    owner: RoutineId,
    params: Vec<MirStorageSlot>,
    homes: Option<Vec<MirParamBinding>>,
    pub(super) form: Form,
    handler: Arc<MirRuntimeImplementation>,
}

impl std::fmt::Debug for Capture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} r{} break={:?}",
            self.form.name(),
            self.owner.0,
            self.handler.target
        )
    }
}

impl Capture {
    pub(super) fn zero_page(&self) -> bool {
        self.homes.is_some()
    }

    pub(super) fn handler(&self) -> &MirRuntimeHelperTarget {
        &self.handler.target
    }

    pub(super) fn handler_routines(&self) -> impl Iterator<Item = RoutineId> + '_ {
        self.handler.routines.iter().map(|r| r.id)
    }

    pub(super) fn scratch(&self) -> Vec<u8> {
        match self.form {
            Form::Loop | Form::Unrolled => vec![0xa0, 0xa1, 0xa2],
            Form::Direct => vec![],
        }
    }

    pub(super) fn valid(&self, p: &MirProgram, r: &MirRoutine) -> bool {
        self.owner == r.id
            && self.params == r.frame.params
            && self.homes == r.frame.parameter_homes
            && matches!(r.frame.abi_parameter_bytes(), Some(5..=96))
            && matches!(r.blocks.first().and_then(|b|b.ops.first()),
                Some(MirOp::SArgsCapture{generated: Some(g),..}) if **g==*self)
            && r.blocks
                .iter()
                .flat_map(|b| &b.ops)
                .filter(|op| matches!(op, MirOp::SArgsCapture { .. }))
                .count()
                == 1
            && self.handler.is_current(p, self.handler())
    }
}

// Read the single JMP relocation from the reviewed standalone body.
// Cartridge SArgs at $A0F5 jumps to the ROM Break entry at $A7DA.
fn break_binding(p: &MirProgram) -> Option<Arc<MirRuntimeImplementation>> {
    let helper = selected_helper(p, MirRuntimeHelper::SArgs)?;
    let target = match helper.target {
        MirRuntimeHelperTarget::KnownAbsolute(0xa0f5) => {
            MirRuntimeHelperTarget::KnownAbsolute(0xa7da)
        }
        MirRuntimeHelperTarget::Routine(id) => {
            let r = p.routines.iter().find(|r| r.id == id)?;
            let [b] = r.blocks.as_slice() else {
                return None;
            };
            let [MirOp::MachineBlock { id, .. }] = b.ops.as_slice() else {
                return None;
            };
            let items = &p.machine_blocks.iter().find(|m| m.id == *id)?.items;
            let mut targets = items.iter().filter_map(|i| {
                if let MirMachineItem::Relocation {
                    target: MirInlineAsmTarget::Routine(id),
                    addend: 0,
                    kind: crate::asm6502::InlineAsmRelocationKind::Absolute16,
                    ..
                } = i
                {
                    Some(*id)
                } else {
                    None
                }
            });
            let id = targets.next()?;
            if targets.next().is_some() {
                return None;
            }
            MirRuntimeHelperTarget::Routine(id)
        }
        _ => return None,
    };
    MirRuntimeImplementation::capture(p, &target, None, None)
}

fn bind(p: &MirProgram, r: &MirRoutine, form: Form) -> Option<Arc<Capture>> {
    let op = r.blocks.first()?.ops.first()?;
    if !matches!(
        op,
        MirOp::SArgsCapture {
            generated: None,
            ..
        }
    ) {
        return None;
    }
    sargs_capture(p, r, op)?;
    Some(Arc::new(Capture {
        owner: r.id,
        params: r.frame.params.clone(),
        homes: r.frame.parameter_homes.clone(),
        form,
        handler: break_binding(p)?,
    }))
}

mod cost;
mod proof;
mod selector;
pub(super) use selector::{current, possible, replay, select};

#[cfg(test)]
mod tests;
