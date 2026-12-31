//! The visit order follows calls. Helper declarations, procedures and machine
//! blocks retain their program order regardless of the component traversal.
use super::super::{analysis::boolean_returns::PrivateInputs, selection::graph::Calls};
use super::*;

fn schedule(program: &MirProgram) -> Vec<usize> {
    let calls = Calls::collect(program);
    let indices: BTreeMap<_, _> = program
        .routines
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id, i))
        .collect();
    calls
        .components
        .iter()
        .flatten()
        .map(|id| indices[id])
        .collect()
}

pub(super) fn lower(
    program: &mut MirProgram,
    config: &Mir6502Config,
    layout: &MaterializeLayout,
    private: Option<&PrivateInputs>,
    zp: &[MirFixedZpSlot],
    trial: &mut prefix::Trial,
    stats: &mut MirPeepholeStats,
    trace: &trace::Trace,
    helpers: &mut Vec<MirRuntimeHelper>,
    fates: &mut BTreeMap<RoutineId, HomeFateTracker>,
) -> Result<(), Vec<MirDiagnostic>> {
    let mut requests = vec![vec![]; program.routines.len()];
    for index in schedule(program) {
        let r = &mut program.routines[index];
        trace.count("callee_first_visits", 1);
        let (tracker, requested) =
            procedure::compile(r, config, layout, private, zp, trial, stats, trace)?;
        requests[index] = requested;
        fates.insert(r.id, tracker);
    }
    helpers.extend(requests.into_iter().flatten());
    Ok(())
}

#[test]
fn standalone_callee_first_diamond_and_isolated() {
    use crate::mir6502::{lower_program, selection::transaction_tests::source};
    let n = source(
        "BYTE x=$660 PROC Leaf() x==+1 RETURN PROC Left() Leaf() RETURN
        PROC Right() Leaf() RETURN PROC Alone() RETURN PROC Main() Left() Right() RETURN",
    );
    let mut p = lower_program(&n).unwrap();
    let ids = |p: &MirProgram| {
        schedule(p)
            .into_iter()
            .map(|i| p.routines[i].id)
            .collect::<Vec<_>>()
    };
    let order = ids(&p);
    assert_eq!(order.len(), 5);
    assert_eq!(order.iter().collect::<BTreeSet<_>>().len(), 5);
    let pos = |n: &str| {
        order
            .iter()
            .position(|&id| p.routines.iter().any(|r| r.id == id && r.name == n))
            .unwrap()
    };
    for sibling in ["Left", "Right"] {
        assert!(pos("Leaf") < pos(sibling) && pos(sibling) < pos("Main"));
    }
    p.routines.reverse();
    assert_eq!(order, ids(&p));
}
