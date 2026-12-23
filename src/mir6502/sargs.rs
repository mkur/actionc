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

use super::runtime_contracts::sargs_capture;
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
/// entirely by this typed recipe. Control falls through to the callee body.
#[derive(Clone, PartialEq, Eq)]
pub struct Capture {
    owner: RoutineId,
    params: Vec<MirStorageSlot>,
    homes: Option<Vec<MirParamBinding>>,
    pub(super) form: Form,
}

impl std::fmt::Debug for Capture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} r{}", self.form.name(), self.owner.0)
    }
}

impl Capture {
    pub(super) fn zero_page(&self) -> bool {
        self.homes.is_some()
    }

    pub(super) fn scratch(&self) -> Vec<u8> {
        match self.form {
            Form::Loop | Form::Unrolled => vec![0xa0, 0xa1, 0xa2],
            Form::Direct => vec![],
        }
    }

    pub(super) fn valid(&self, r: &MirRoutine) -> bool {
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
            && continuation_allows(r, self.form)
    }
}

// Generic capture leaves X intact and Y=$FF with N set and Z clear.
// Each candidate reproduces those values. An inline copy skips the return
// address arithmetic (C/V), and direct stores leave a different byte in A.
pub(super) fn continuation_allows(r: &MirRoutine, form: Form) -> bool {
    use super::analysis::{cfg::MirCfg, machine_liveness::MirMachineLiveness, sites::MirSite};
    let Ok(cfg) = MirCfg::from_routine(r) else {
        return false;
    };
    let Some(block) = r.blocks.first() else {
        return false;
    };
    let site = MirSite::Op {
        block: block.id,
        op_index: 0,
    };
    MirMachineLiveness::analyze(r, &cfg)
        .live_after(site)
        .is_ok_and(|live| {
            !live.flags.c && !live.flags.v && (form != Form::Direct || !live.registers.a)
        })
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
    if !continuation_allows(r, form) {
        return None;
    }
    Some(Arc::new(Capture {
        owner: r.id,
        params: r.frame.params.clone(),
        homes: r.frame.parameter_homes.clone(),
        form,
    }))
}

mod cost;
mod proof;
mod selector;
pub(super) use selector::{current, possible, replay, select};

#[cfg(test)]
mod tests;
