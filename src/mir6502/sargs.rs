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
            if let MirOp::SArgsCapture { byte_count, .. } = op {
                trace.event("sargs-final", || {
                    serde_json::json!({
                        "owner": r.id.0, "name": r.name, "bytes": byte_count,
                        "homes": format!("{:?}", r.frame.parameter_homes),
                        "form":"generic", "target": format!("{:?}", helper.map(|h| &h.target)),
                    })
                });
            }
        }
    }
}
