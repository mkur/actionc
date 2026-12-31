//! Test-only observation of the exact ordered input and finished frames.
//! All counterfactual queries run after the original request has returned.
use super::*;
use mir::analysis::sites::MirSite;
use mir::selection::{planning::Policy, transaction::Transaction};
use mir::trace::Mir6502Trace;
use std::cell::OnceCell;

#[derive(Default)]
pub(in crate::mir6502) struct Capture {
    pub(super) input: OnceCell<(MirProgram, Mir6502Config, Pool)>,
    pub(in crate::mir6502) lowered: OnceCell<MirProgram>,
    pub(super) final_program: OnceCell<MirProgram>,
}

fn ordered(mut trace: Trace, homes: Option<Capture>) -> Trace {
    trace.initial_zp = true;
    trace.ordered = true;
    trace.planned = true;
    trace.policy = Policy::Estimated;
    let mut tx = Transaction::default();
    tx.homes = homes;
    trace.transaction = Some(std::rc::Rc::new(tx));
    trace
}

fn compare_sites(input: &MirProgram, lowered: &MirProgram, origin: u16) {
    let mut before = ResidenceCalls::at_origin(input, MirCalleeEntryStage::ActualEntry, origin);
    let mut after = ResidenceCalls::at_origin(lowered, MirCalleeEntryStage::ActualEntry, origin);
    let query = |facts: &mut ResidenceCalls<'_>, r: &MirRoutine, site, call: &MirOp| {
        let inputs = facts.inputs_at(r, site, call)?;
        let writes = facts.home_writes_at(r, site, call)?;
        let fixed = facts.fixed_storage();
        Ok::<_, &'static str>((
            inputs,
            zero_page::pool_bytes()
                .filter(|&b| !writes.preserves_private_fixed_byte(MirFixedZpSlot(b), &fixed))
                .collect::<BTreeSet<_>>(),
        ))
    };
    for r in &input.routines {
        let actual = lowered.routines.iter().find(|other| other.id == r.id);
        for b in &r.blocks {
            for (op_index, call) in b.ops.iter().enumerate() {
                let MirOp::Call {
                    target: MirCallTarget::Routine(id),
                    ..
                } = call
                else {
                    continue;
                };
                let site = MirSite::Op {
                    block: b.id,
                    op_index,
                };
                let old = query(&mut before, r, site, call);
                if old.is_ok() {
                    continue;
                }
                let matched = actual.and_then(|a| {
                    [None, Some(b.id)].into_iter().find_map(|scope| {
                        let (original, _) = calls::unique_call(r, *id, scope)?;
                        let (new, _) = calls::unique_call(a, *id, scope)?;
                        (original == site).then_some(new)
                    })
                });
                let status = if matched.is_some() {
                    "unique"
                } else if actual.is_some_and(|a| a.blocks.iter().flat_map(|b| &b.ops).any(|op|
                    matches!(op, MirOp::Call { target: MirCallTarget::Routine(other), .. } if other == id))) {
                    "ambiguous"
                } else {
                    "removed"
                };
                // Query the retained operation. A non-unique match conveys
                // no information about any particular lowered site.
                let answer = query(&mut after, r, site, call);
                eprintln!(
                    "query {:?} {} {site:?} -> {id:?} match={status} {matched:?} {old:?} => {answer:02x?} cause={:?}",
                    r.id,
                    r.name,
                    before.write_blocker(call)
                );
            }
        }
    }
}

fn study(nir: &crate::nir::NirProgram, cfg: &Mir6502Config, origin: u16) {
    let run = |t: &Trace| {
        mir::run_request(nir, origin, cfg, crate::runtime::Runtime::Standalone, t).unwrap()
    };
    let control = run(&ordered(Trace::disabled(), None));
    let t = ordered(Trace::disabled(), Some(Capture::default()));
    assert!(
        control == run(&t),
        "observation changed ordered compilation"
    );
    let tx = t.transaction.as_ref().unwrap();
    let capture = tx.homes.as_ref().unwrap();
    let (input, config, pool) = capture.input.get().unwrap();
    let lowered = capture.lowered.get().unwrap();
    let final_program = capture.final_program.get().unwrap();
    let assigned = tx
        .assignment
        .get()
        .unwrap()
        .input
        .as_deref()
        .unwrap_or(input);
    compare_sites(input, lowered, origin);
    for expanded in [false, true] {
        let session = Mir6502Trace::default();
        let trace = ordered(
            session.context(),
            expanded.then(|| {
                let study = Capture::default();
                assert!(study.lowered.set(lowered.clone()).is_ok());
                study
            }),
        );
        let requests = inventory::Requests::collect_from(
            input,
            input,
            None,
            config,
            &Default::default(),
            origin,
            &trace,
            Some(pool),
        );
        let proposal =
            cross_call::assign(input, input, None, config, origin, &trace, Some(&requests));
        let proposal = proposal.as_ref().unwrap_or(input);
        if !expanded {
            assert!(proposal == assigned);
        }
        for event in session.events() {
            if matches!(
                event.kind,
                "cross-call-home-ineligible"
                    | "cross-call-dependency"
                    | "source-home-inline"
                    | "cross-call-candidate"
            ) && event.data["reason"].is_string()
            {
                eprintln!("blocker {expanded} {} {}", event.kind, event.data);
            }
        }
        for r in &proposal.routines {
            let old = assigned.routines.iter().find(|a| a.id == r.id).unwrap();
            let installed = final_program
                .routines
                .iter()
                .find(|a| a.id == r.id)
                .map(|a| a.frame.resident_bytes());
            if r.frame != old.frame || installed.as_ref() != Some(&old.frame.resident_bytes()) {
                eprintln!(
                    "frame {expanded} {:?} {} old={:02x?} final={installed:02x?} proposal={:02x?}",
                    r.id,
                    r.name,
                    old.frame.resident_bytes(),
                    r.frame.resident_bytes()
                );
            }
        }
    }
}

#[test]
#[ignore = "uses both standalone applications and original packed graphics"]
fn standalone_compiled_callee_study() {
    mir::selection::fixed::workload::applications(|name, nir, cfg, origin| {
        eprintln!("case {name}");
        study(nir, cfg, origin);
    });
}
