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
    pub(super) restore: Restore,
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
            && continuation(r, self.form) == Some(self.restore)
    }
}

// Generic capture leaves X intact and Y=$FF with N set and Z clear.
// Each candidate reproduces those values. An inline copy skips the return
// address arithmetic (C/V), and direct stores leave a different byte in A.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Restore {
    pub c: bool,
    pub v: bool,
}

impl Restore {
    fn bytes(self) -> usize {
        usize::from(self.c) + usize::from(self.v)
    }

    fn supported(self, image: &std::ops::Range<u16>) -> bool {
        // The last ADC adds the carry from advancing the return PC by 3
        // to its high byte. No valid descriptor wraps $FFFF. Overflow
        // can only be set by an adjustment from $7Fxx to $80xx.
        !self.v || image.start >= 0x8000 || image.end <= 0x8000
    }
}

fn continuation(r: &MirRoutine, form: Form) -> Option<Restore> {
    use super::analysis::{cfg::MirCfg, machine_liveness::MirMachineLiveness, sites::MirSite};
    let cfg = MirCfg::from_routine(r).ok()?;
    let site = MirSite::Op {
        block: r.blocks.first()?.id,
        op_index: 0,
    };
    let live = MirMachineLiveness::analyze(r, &cfg).live_after(site).ok()?;
    (form != Form::Direct || !live.registers.a).then_some(Restore {
        c: live.flags.c,
        v: live.flags.v,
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
    Some(Arc::new(Capture {
        restore: continuation(r, form)?,
        owner: r.id,
        params: r.frame.params.clone(),
        homes: r.frame.parameter_homes.clone(),
        form,
    }))
}

fn direct_owners(p: &MirProgram) -> impl Iterator<Item = RoutineId> + '_ {
    p.routines
        .iter()
        .filter_map(|r| match r.blocks.first()?.ops.first()? {
            MirOp::SArgsCapture {
                generated: Some(g), ..
            } if g.form == Form::Direct => Some(r.id),
            _ => None,
        })
}

mod cost;
mod direct;
pub(super) use direct::{private_capture, unobserved_capture};
mod proof;
mod selector;
pub(super) use selector::{current, possible, replay, retired_body, select};

#[cfg(test)]
mod tests;
