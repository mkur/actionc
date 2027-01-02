//! The visit order follows calls. Helper declarations, procedures and machine
//! blocks retain their program order regardless of the component traversal.
#[cfg(test)]
use super::super::selection::graph::Calls;
use super::super::{
    analysis::boolean_returns::PrivateInputs,
    parameter_homes::{Pool, initial::ordered},
};
use super::*;

pub(super) fn lower(
    program: &mut MirProgram,
    config: &Mir6502Config,
    origin: u16,
    pool: &Pool,
    layout: &mut MaterializeLayout,
    private: Option<&PrivateInputs>,
    zp: &[MirFixedZpSlot],
    trial: &mut prefix::Trial,
    stats: &mut MirPeepholeStats,
    trace: &trace::Trace,
    helpers: &mut Vec<MirRuntimeHelper>,
    fates: &mut BTreeMap<RoutineId, HomeFateTracker>,
) -> Result<SpillReservations, Vec<MirDiagnostic>> {
    let fuse = config.enable_peepholes;
    #[cfg(test)]
    let fuse = fuse && !trace.transaction.as_ref().and_then(|tx| tx.homes.as_ref())
        .is_some_and(|study| study.without_branch_writes);
    let mut compiled =
        super::super::selection::interface::compiled::Published::new(program, origin, fuse);
    let initial_helpers = program.runtime_helpers.len();
    let mut prologues = vec![vec![]; program.routines.len()];
    let mut requests = vec![vec![]; program.routines.len()];
    let mut typed = program.clone();
    let inline_observed = layout.inline_storage_observed(&pool.observations);
    let mut visit = |program: &mut MirProgram, index: usize, plan: Option<&arithmetic_homes::scheduled::Plan>| {
        let r = &mut program.routines[index];
        trace.count("callee_first_visits", 1);
        layout.select_frame(r);
        prepend_action_abi_param_prologue(r, &mut program.machine_blocks, &mut prologues[index]);
        let (tracker, requested) =
            procedure::compile(r, config, layout, private, zp, trial, stats, trace, plan)?;
        coalesce_leaf_word_param_with_result_home(r, stats);
        elide_write_only_param_homes(r, stats);
        zp::assign_scratch(&mut r.frame, zp);
        requests[index] = requested;
        fates.insert(r.id, tracker);
        for &helper in prologues[index].iter().chain(&requests[index]) {
            ensure_helper_decl(program, helper);
        }
        Ok(())
    };
    #[cfg(test)]
    trace.inject_failure("reserved")?;
    let mut reservations = SpillReservations::default();
    let assignment = ordered::assign_with(
        &mut typed,
        config,
        origin,
        pool,
        trace,
        Some(ordered::Schedule {
            program,
            inline_observed,
            #[cfg(test)]
            provisional: vec![],
            published: &mut compiled,
            reservations: &mut reservations,
            compile: &mut visit,
        }),
    )?;
    trace
        .transaction
        .as_ref()
        .unwrap()
        .assignment
        .set(assignment)
        .map_err(|_| {
            vec![MirDiagnostic::routine(
                "<zero-page>",
                "duplicate allocation",
            )]
        })?;
    trace.count("ordered_assignments", 1);
    #[cfg(test)]
    trace.inject_failure("allocated")?;
    #[cfg(test)]
    {
        compiled.check(program);
        if let Some(study) = &trace.transaction.as_ref().unwrap().homes {
            study.blockers(program, &compiled);
        }
    }
    program.runtime_helpers.truncate(initial_helpers);
    helpers.extend(prologues.into_iter().flatten());
    helpers.extend(requests.into_iter().flatten());
    Ok(reservations)
}

#[cfg(test)]
#[atari_test::case]
fn standalone_callee_first_diamond_and_isolated() {
    use crate::mir6502::{lower_program, selection::transaction_tests::source};
    let n = source(
        "BYTE x=$660 PROC Leaf() x==+1 RETURN PROC Left() Leaf() RETURN
        PROC Right() Leaf() RETURN PROC Alone() RETURN PROC Main() Left() Right() RETURN",
    );
    let mut p = lower_program(&n).unwrap();
    let ids = |p: &MirProgram| {
        Calls::collect(p)
            .components
            .into_iter()
            .flatten()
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

#[cfg(test)]
#[atari_test::case]
fn standalone_callee_first_movable_frames() {
    use crate::mir6502::{lower_program, selection::transaction_tests::source};
    let n = source("BYTE x=$660 PROC Leaf(BYTE a) x=a RETURN PROC Main() Leaf(7) RETURN");
    let mut p = lower_program(&n).unwrap();
    p.routines.reverse();
    let id = p.routines[1].id;
    let mem = MirMem::Param {
        id: crate::nir::ParamId(0),
        offset: 0,
    };
    for origin in [0x3000, 0x41c7] {
        let mut layout = MaterializeLayout::new(&p, origin);
        let old = layout.mem_address(id, &mem).unwrap();
        layout.select_frame(&p.routines[1]);
        assert_eq!(layout.mem_address(id, &mem), None);
        p.routines[0].frame.spills.push(MirSpillId(1));
        let mut moved = MaterializeLayout::new(&p, origin);
        assert_eq!(moved.mem_address(id, &mem), Some(old + 1));
        moved.select_frame(&p.routines[1]);
        assert!(layout.matches_for(&moved, id));
        p.routines[0].frame.spills.clear();
    }
}
