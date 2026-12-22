// Observations only. Each late family is compared to the input of that family.
use super::{MirProgram, emit, pre_emission::PreEmission, study};
use crate::codegen::tracked_emitter::TrackedEmitter;
use serde_json::json;
use std::{cell::RefCell, time::Instant};
#[derive(Default)]
struct State {
    before: Option<MirProgram>,
    proposals: Vec<MirProgram>,
    images: Vec<MirProgram>,
}
thread_local! { static STATE:RefCell<State>=RefCell::new(State::default()); }
pub(super) fn enabled() -> bool {
    study::log() && std::env::var_os("MIR_PRED").is_some()
}
pub(super) fn start(p: &MirProgram) {
    if enabled() {
        STATE.with_borrow_mut(|s| s.before = Some(p.clone()));
    }
}
pub(super) fn end(p: Option<&MirProgram>) {
    if enabled() {
        STATE.with_borrow_mut(|s| {
            let changed = p != s.before.as_ref();
            let index = s.proposals.iter().position(|v| Some(v) == p);
            study::event(|| json!(["result", changed, index, p.is_some()]));
            s.before = None;
            s.proposals.clear();
        });
    }
}
pub(super) fn proposal(p: &MirProgram, origin: u16) {
    if !enabled() || !study::local() {
        return;
    }
    STATE.with_borrow_mut(|s| {
        let old = s.before.as_ref().unwrap();
        if old == p || s.proposals.contains(p) {
            return;
        }
        let t = Instant::now();
        let ids = old
            .routines
            .iter()
            .zip(&p.routines)
            .filter_map(|(a, b)| (a != b).then_some(a.id))
            .collect::<Vec<_>>();
        let find = t.elapsed().as_nanos();
        let t = Instant::now();
        let score = |pr: &MirProgram| {
            pr.routines
                .iter()
                .filter(|r| ids.contains(&r.id))
                .flat_map(|r| &r.blocks)
                .flat_map(|b| &b.ops)
                .map(|op| {
                    let m = super::analysis::effects::classify_op(op).memory;
                    1 + m.direct_reads.len()
                        + m.direct_writes.len()
                        + 2 * (m.indirect_reads as usize + m.indirect_writes as usize)
                })
                .sum::<usize>()
        };
        let weight = score(p) as i64 - score(old) as i64;
        let scoring = t.elapsed().as_nanos();
        let t = Instant::now();
        let local = study::reference(|| {
            emit::local_lengths(old, origin, &ids).zip(emit::local_lengths(p, origin, &ids))
        });
        let measuring = t.elapsed().as_nanos();
        study::event(|| {
            json!([
                "prediction",
                ids.iter().map(|i| format!("{i:?}")).collect::<Vec<_>>(),
                weight,
                local,
                find,
                scoring,
                measuring
            ])
        });
        s.proposals.push(p.clone());
    });
}
pub(super) fn pre(p: &MirProgram, origin: u16) {
    if !enabled() {
        return;
    }
    let t = Instant::now();
    let benefit = study::reference(|| emit::access_score(p, origin));
    let scoring = t.elapsed().as_nanos();
    let t = Instant::now();
    let size = study::reference(|| {
        let mut out = TrackedEmitter::with_origin(origin);
        let input = PreEmission::new(p, origin);
        emit::emit_input(
            &input,
            &mut out,
            false,
            &[],
            &super::trace::Trace::disabled(),
        )
        .ok()?;
        out.finish_with_relocations()
            .ok()
            .map(|e| e.bytes.len() + 12)
    });
    let measuring = t.elapsed().as_nanos();
    study::event(|| json!(["pre", benefit, size, scoring, measuring]));
}
pub(super) fn parent(p: &MirProgram, stage: &str) {
    if enabled() {
        STATE.with_borrow(|s| {
            study::event(|| json!(["parent", stage, s.images.iter().rposition(|v| v == p)]));
        });
    }
}
pub(super) fn post(p: &MirProgram) {
    if enabled() {
        STATE.with_borrow_mut(|s| s.images.push(p.clone()));
    }
}
