// Included only in the disposable measurement tree. One CLI build per process.
use super::{MirDiagnostic, emit::MirEmissionSummary, ir::*};
use crate::codegen::tracked_emitter::TrackedEmitter;
use std::{cell::RefCell, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Profile,
    Census,
    Verify,
    Images,
    Layout,
    Check,
}
#[derive(Default)]
struct Log {
    programs: Vec<MirProgram>,
    rows: Vec<serde_json::Value>,
    // At most the immediately preceding selector's returned input survives.
    previous: Option<Entry>,
    current: Option<Vec<Entry>>,
    prior_hits: [usize; 4],
    local_hits: [usize; 4],
    borrowed: usize,
}

type Plan = (
    super::emit::MirObjectLayout,
    super::emit::MirBranchRelaxationPlan,
);

struct Entry {
    program: MirProgram,
    origin: u16,
    verified: bool,
    images: Vec<Image>,
    plan: Option<Plan>,
}
struct Image {
    physical: bool,
    references: Vec<MirProgram>,
    emitter: TrackedEmitter,
    summary: MirEmissionSummary,
}
thread_local! {
    static DATA: RefCell<Log> = RefCell::new(Log::default());
    static MODE: Mode = match std::env::var("MIR_AUDIT").unwrap().as_str() {
        "profile" => Mode::Profile, "census" => Mode::Census,
        "verify" => Mode::Verify, "images" => Mode::Images, "layout" => Mode::Layout, "check" => Mode::Check,
        _ => panic!("unknown mode"),
    };
}
fn mode() -> Mode {
    MODE.with(|m| *m)
}
fn measuring() -> bool {
    matches!(mode(), Mode::Census | Mode::Profile)
}

impl Log {
    fn id(&mut self, p: &MirProgram) -> usize {
        if mode() != Mode::Census {
            return 0;
        }
        if let Some(i) = self.programs.iter().position(|old| old == p) {
            return i + 1;
        }
        self.programs.push(p.clone());
        self.programs.len()
    }
    fn entry(&mut self, p: &MirProgram, o: u16) -> Option<&mut Entry> {
        let v = self.current.as_mut()?;
        let i = if let Some(i) = v.iter().position(|e| e.origin == o && &e.program == p) {
            i
        } else {
            v.push(Entry {
                program: p.clone(),
                origin: o,
                verified: false,
                images: vec![],
                plan: None,
            });
            v.len() - 1
        };
        Some(&mut v[i])
    }
    fn find(
        &mut self,
        p: &MirProgram,
        o: u16,
        k: usize,
        matches: impl Fn(&Entry) -> bool,
    ) -> Option<&Entry> {
        let v = self.current.as_ref()?;
        if let Some(e) = v
            .iter()
            .find(|e| e.origin == o && &e.program == p && matches(e))
        {
            self.local_hits[k] += 1;
            return Some(e);
        }
        let e = self
            .previous
            .as_ref()
            .filter(|e| e.origin == o && &e.program == p && matches(e))?;
        self.prior_hits[k] += 1;
        Some(e)
    }
}

pub(super) fn boundary(before: bool, family: &str, p: &MirProgram) {
    DATA.with_borrow_mut(|s| {
        if measuring() {
            let id = s.id(p);
            s.rows.push(serde_json::json!([
                if before { "enter" } else { "leave" },
                family,
                id
            ]));
        }
        if before {
            assert!(s.current.is_none());
            if !s.previous.as_ref().is_some_and(|e| &e.program == p) {
                s.previous = None;
            }
            s.current = Some(vec![]);
        } else {
            // No evidence flows through an intervening selector without a request.
            s.previous = s
                .current
                .take()
                .unwrap()
                .into_iter()
                .find(|e| &e.program == p);
        }
    })
}
pub(super) fn reset_window() {
    DATA.with_borrow_mut(|s| {
        assert!(s.current.is_none());
        s.previous = None;
        if measuring() {
            s.rows.push(serde_json::json!(["reset"]));
        }
    });
}

pub(super) fn borrowed() {
    DATA.with_borrow_mut(|s| s.borrowed += 1);
}

pub(super) fn verify(
    p: &MirProgram,
    o: u16,
    phase: MirPhase,
    bound: bool,
    site: &str,
    run: impl FnOnce() -> Result<(), Vec<MirDiagnostic>>,
) -> Result<(), Vec<MirDiagnostic>> {
    let candidate = !measuring() && phase == MirPhase::PreEmission && bound;
    let hit = candidate && DATA.with_borrow_mut(|s| s.find(p, o, 0, |e| e.verified).is_some());
    let start = Instant::now();
    if !hit || mode() == Mode::Check {
        run()?;
    }
    let ns = start.elapsed().as_nanos();
    DATA.with_borrow_mut(|s| {
        if measuring() {
            let id = s.id(p);
            s.rows.push(serde_json::json!([
                "verify",
                format!("{phase:?}"),
                bound,
                o,
                id,
                site,
                ns
            ]));
        }
        if candidate && let Some(e) = s.entry(p, o) {
            e.verified = true;
        }
    });
    Ok(())
}

// Plan construction precedes all physical-map and reference processing.
// Only the two diagnostic-free workloads are supported by this experiment.
pub(super) fn layout(p: &MirProgram, o: u16, build: impl FnOnce() -> Plan) -> Plan {
    if !matches!(mode(), Mode::Layout | Mode::Check) {
        return build();
    }
    let old = DATA.with_borrow_mut(|s| s.find(p, o, 3, |e| e.plan.is_some())?.plan.clone());
    let plan = match old {
        Some(plan) if mode() == Mode::Layout => plan,
        expected => {
            let plan = build();
            if let Some(old) = expected {
                assert!(old == plan, "different layout or branch relaxation plan");
            }
            plan
        }
    };
    DATA.with_borrow_mut(|s| {
        if let Some(e) = s.entry(p, o)
            && e.plan.is_none()
        {
            e.plan = Some(plan.clone());
        }
    });
    plan
}

pub(super) fn emit(
    p: &MirProgram,
    o: u16,
    physical: bool,
    refs: &[&MirProgram],
    site: &str,
    emitter: &mut TrackedEmitter,
    run: impl FnOnce(&mut TrackedEmitter, &mut u128) -> Result<MirEmissionSummary, Vec<MirDiagnostic>>,
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    assert!(*emitter == TrackedEmitter::with_origin(o));
    let candidate = matches!(mode(), Mode::Images | Mode::Check);
    let same = |i: &&Image| i.physical == physical && i.references.iter().eq(refs.iter().copied());
    let hit = if candidate {
        DATA.with_borrow_mut(|s| {
            let e = s.find(p, o, 1 + usize::from(physical), |e| {
                e.images.iter().find(same).is_some()
            })?;
            let i = e.images.iter().find(same)?;
            Some((i.emitter.clone(), i.summary.clone()))
        })
    } else {
        None
    };
    let mut layout = 0;
    let start = Instant::now();
    let result = match hit {
        Some((old, summary)) if mode() == Mode::Images => {
            *emitter = old;
            summary
        }
        expected => {
            let summary = run(emitter, &mut layout)?;
            if let Some((old, previous)) = expected {
                assert!(old == *emitter && previous == summary, "different emission");
            }
            summary
        }
    };
    let ns = start.elapsed().as_nanos();
    DATA.with_borrow_mut(|s| {
        if measuring() {
            let id = s.id(p);
            let ids: Vec<_> = refs.iter().map(|q| s.id(q)).collect();
            s.rows.push(serde_json::json!([
                "emit", physical, ids, o, id, site, ns, layout
            ]));
        }
        if candidate
            && let Some(e) = s.entry(p, o)
            && e.images.iter().find(same).is_none()
        {
            e.images.push(Image {
                physical,
                references: refs.iter().map(|q| (*q).clone()).collect(),
                emitter: emitter.clone(),
                summary: result.clone(),
            });
        }
    });
    Ok(result)
}

pub(super) fn finish(output: &crate::codegen::CodegenOutput) {
    if let Some(file) = std::env::var_os("MIR_RESULT") {
        std::fs::write(file, format!("{output:?}")).unwrap();
    }
    DATA.with_borrow(|s| {
        assert!(s.current.is_none());
        println!(
            "{}",
            serde_json::json!({"rows":s.rows,"prior":s.prior_hits,"local":s.local_hits,
           "borrowed":s.borrowed,"programs":s.programs.len()})
        );
    });
}
