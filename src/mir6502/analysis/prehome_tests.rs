use super::*;
use crate::mir6502::analysis::reaching_defs::MirReachingDefinitionError;
use crate::mir6502::analysis::sites::{MirProgramPointError, MirSite};
use crate::mir6502::analysis::use_def::MirTempLane;
use crate::mir6502::ir::*;
use crate::mir6502::rewrite::context::{MirProof, MirProofBlocker, PreHomeRewriteContext};

const LANE: MirTempLane = MirTempLane {
    temp: MirTempId(1),
    byte: 0,
};

fn block(id: u32, ops: Vec<MirOp>, terminator: MirTerminator) -> MirBlock {
    MirBlock {
        id: MirBlockId(id),
        label: format!("b{id}"),
        params: vec![],
        ops,
        terminator,
    }
}

fn routine(blocks: Vec<MirBlock>) -> MirRoutine {
    MirRoutine {
        id: RoutineId(0),
        name: "prehome".into(),
        abi: MirRoutineAbi::Action,
        direct_result_abi: None,
        scalar_signature: None,
        inline: Default::default(),
        frame: MirFrame::default(),
        temps: vec![MirTemp { id: LANE.temp }],
        effects: Default::default(),
        blocks,
    }
}

fn define(value: u16) -> MirOp {
    MirOp::LoadImm {
        dst: MirDef::VTemp(LANE.temp),
        value,
        width: MirWidth::Byte,
    }
}

fn read() -> MirOp {
    MirOp::Move {
        dst: MirDef::Reg(MirReg::A),
        src: MirValue::Def(MirDef::VTemp(LANE.temp)),
        width: MirWidth::Byte,
    }
}

fn diamond() -> MirRoutine {
    let join = MirTerminator::Jump(MirEdge::plain(MirBlockId(3)));
    routine(vec![
        block(
            0,
            vec![define(1)],
            MirTerminator::Branch {
                cond: MirCond::BoolValue(MirValue::ConstU8(1)),
                then_edge: MirEdge::plain(MirBlockId(1)),
                else_edge: MirEdge::plain(MirBlockId(2)),
            },
        ),
        block(1, vec![], join.clone()),
        block(2, vec![], join),
        block(3, vec![read()], MirTerminator::Return),
        block(4, vec![read()], MirTerminator::Return),
    ])
}

#[test]
fn cfg_is_checked_even_when_discovery_needs_no_facts() {
    let mut r = diamond();
    let generation = MirRoutineGeneration::initial();
    let snapshot = PreHomeAnalysisSnapshot::new(&r, generation).unwrap();
    let context = PreHomeRewriteContext::new(&snapshot);
    assert_eq!(context.generation(), generation);
    assert_cold(&snapshot);
    drop(snapshot);

    r.blocks.push(r.blocks[0].clone());
    assert_eq!(
        PreHomeAnalysisSnapshot::new(&r, generation).unwrap_err(),
        MirCfg::from_routine(&r).unwrap_err()
    );
}

#[test]
fn reaching_definitions_are_local_to_the_snapshot_even_when_ids_are_reused() {
    let mut r = diamond();
    let generation = MirRoutineGeneration::initial();
    let index = MirTempUseDefIndex::from_routine(&r);
    let [join, unreachable] = *index.uses_of_temp(LANE.temp) else {
        panic!("expected two uses")
    };
    let snapshot = PreHomeAnalysisSnapshot::new(&r, generation).unwrap();
    let context = PreHomeRewriteContext::new(&snapshot);
    let point = context.point(join.site);
    assert_cold(&snapshot);
    let MirProof::Proven(def) = context.unique_reaching_definition(join, LANE) else {
        panic!("entry definition should dominate the join");
    };
    assert_eq!(
        def.site,
        MirSite::Op {
            block: MirBlockId(0),
            op_index: 0
        }
    );
    assert_eq!(
        snapshot.reaching_definitions(),
        &MirReachingDefinitions::analyze(&r, snapshot.cfg())
    );
    assert!(std::ptr::eq(
        snapshot.reaching_definitions(),
        snapshot.reaching_definitions()
    ));
    assert_eq!(
        context.unique_reaching_definition(unreachable, LANE),
        MirProof::Blocked(MirProofBlocker::ReachingDefinitions(
            MirReachingDefinitionError::UnreachableBlock(MirBlockId(4))
        ))
    );
    assert!(snapshot.machine_liveness.get().is_none());
    drop(snapshot);

    r.blocks[1].ops.push(define(2));
    let edited = PreHomeAnalysisSnapshot::new(&r, generation).unwrap();
    assert_cold(&edited);
    assert_eq!(
        PreHomeRewriteContext::new(&edited).unique_reaching_definition(join, LANE),
        MirProof::Blocked(MirProofBlocker::MultipleReachingDefinitions {
            lane: LANE,
            count: 2
        })
    );
    assert_eq!(
        edited.reaching_definitions(),
        &MirReachingDefinitions::analyze(&r, edited.cfg())
    );

    assert!(edited.dominance.get().is_none());
    let next = PreHomeAnalysisSnapshot::new(&r, generation.next()).unwrap();
    assert!(matches!(
        PreHomeRewriteContext::new(&next).value_available_at(def, point),
        MirProof::Blocked(MirProofBlocker::InvalidPoint(
            MirProgramPointError::StaleGeneration { .. }
        ))
    ));
    assert_cold(&next);
}

#[test]
fn prehome_liveness_is_independent_in_either_query_order() {
    let source = MirDef::VTempByte {
        id: LANE.temp,
        byte: 0,
    };
    let r = routine(vec![
        block(
            0,
            vec![define(1)],
            MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
        ),
        block(
            1,
            vec![MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::Def(source),
                width: MirWidth::Byte,
            }],
            MirTerminator::Return,
        ),
    ]);
    for temps_first in [true, false] {
        let s = PreHomeAnalysisSnapshot::new(&r, MirRoutineGeneration::initial()).unwrap();
        let context = PreHomeRewriteContext::new(&s);
        let check_temps = || {
            assert!(context.temp_live_out(MirBlockId(0), LANE));
            assert!(!context.temp_live_out(MirBlockId(0), MirTempLane { byte: 1, ..LANE }));
            assert_eq!(s.temp_liveness(), &MirTempLiveness::analyze(&r, s.cfg()));
        };
        assert!(s.temp_liveness.get().is_none() && s.home_liveness.get().is_none());
        if temps_first {
            check_temps();
            assert!(s.home_liveness.get().is_none());
        }
        assert_eq!(s.home_liveness(), &MirHomeLiveness::analyze(&r, s.cfg()));
        if !temps_first {
            assert!(s.temp_liveness.get().is_none());
            check_temps();
        }
        assert!(std::ptr::eq(s.temp_liveness(), s.temp_liveness()));
        assert!(std::ptr::eq(s.home_liveness(), s.home_liveness()));
        assert!(s.reaching_definitions.get().is_none() && s.machine_liveness.get().is_none());
    }
}

#[test]
fn pointer_pair_checks_both_bytes_and_rejects_stale_points_before_analysis() {
    use crate::mir6502::analysis::effects::MirHomeByte;
    let lo = MirFixedZpSlot(0xAC);
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo });
    let mut r = routine(vec![block(
        0,
        vec![MirOp::LoadIndirect {
            consumer,
            dst: MirDef::Reg(MirReg::A),
            offset: 0,
        }],
        MirTerminator::Return,
    )]);
    let generation = MirRoutineGeneration::initial();
    let s = PreHomeAnalysisSnapshot::new(&r, generation).unwrap();
    let context = PreHomeRewriteContext::new(&s);
    let old = context.point(MirSite::Op {
        block: MirBlockId(0),
        op_index: 0,
    });
    assert_eq!(
        context.pointer_pair_dead_after(consumer, old),
        MirProof::Proven(())
    );
    drop(s);

    for slot in [lo, MirFixedZpSlot(lo.0 + 1)] {
        r.blocks[0].ops.push(MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            src: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
            width: MirWidth::Byte,
        });
        let s = PreHomeAnalysisSnapshot::new(&r, generation.next()).unwrap();
        let context = PreHomeRewriteContext::new(&s);
        assert!(matches!(
            context.pointer_pair_dead_after(consumer, old),
            MirProof::Blocked(MirProofBlocker::InvalidPoint(
                MirProgramPointError::StaleGeneration { .. }
            ))
        ));
        assert!(s.home_liveness.get().is_none());
        assert_eq!(
            context.pointer_pair_dead_after(consumer, context.point(old.site)),
            MirProof::Blocked(MirProofBlocker::HomeLive {
                home: MirHomeByte::FixedZeroPage(slot),
                point: old.site
            })
        );
        assert_eq!(s.home_liveness(), &MirHomeLiveness::analyze(&r, s.cfg()));
        drop(s);
        r.blocks[0].ops.pop();
    }
}

fn assert_cold(s: &PreHomeAnalysisSnapshot<'_>) {
    assert!(s.reaching_definitions.get().is_none());
    assert!(s.home_liveness.get().is_none());
    assert!(s.temp_liveness.get().is_none());
    assert!(s.machine_liveness.get().is_none());
    assert!(s.use_def.get().is_none());
    assert!(s.dominance.get().is_none());
    assert!(s.param_availability.get().is_none());
}

#[test]
fn an_extra_use_blocks_exclusive_flow_before_reaching_or_dominance() {
    let r = routine(vec![block(
        0,
        vec![define(1), read(), read()],
        MirTerminator::Return,
    )]);
    let s = PreHomeAnalysisSnapshot::new(&r, MirRoutineGeneration::initial()).unwrap();
    let context = PreHomeRewriteContext::new(&s);
    let at = |op_index| MirSite::Op {
        block: MirBlockId(0),
        op_index,
    };
    assert!(matches!(
        context.exclusive_byte_temp_flow(LANE.temp, at(0), at(1)),
        MirProof::Blocked(MirProofBlocker::UnexpectedTempUse(_))
    ));
    assert!(s.use_def.get().is_some());
    assert_eq!(s.use_def(), &MirTempUseDefIndex::from_routine(&r));
    assert!(s.reaching_definitions.get().is_none() && s.dominance.get().is_none());

    assert!(s.dominance().site_dominates(at(0), at(1)));
    assert!(!s.dominance().site_dominates(at(2), at(1)));
    assert_eq!(s.dominance(), &MirDominance::from_cfg(s.cfg()));
    assert!(s.reaching_definitions.get().is_none());
    assert!(s.param_availability.get().is_none());
}

#[test]
fn one_definition_reaching_a_join_need_not_dominate_it() {
    let mut r = diamond();
    r.blocks[0].ops.clear();
    r.blocks[1].ops.push(define(1));
    let s = PreHomeAnalysisSnapshot::new(&r, MirRoutineGeneration::initial()).unwrap();
    let usage = MirTempUseDefIndex::from_routine(&r).uses_of_temp(LANE.temp)[0];
    assert!(matches!(
        PreHomeRewriteContext::new(&s).unique_reaching_definition(usage, LANE),
        MirProof::Blocked(MirProofBlocker::DefinitionDoesNotDominateUse { .. })
    ));
    assert!(s.dominance.get().is_some());
    assert!(s.use_def.get().is_none());
}

#[test]
fn parameter_availability_sees_the_call_clobber_without_other_facts() {
    use crate::mir6502::analysis::param_availability::MirParamHomeByte;
    let home = MirParamHomeByte {
        param: crate::nir::ParamId(0),
        offset: 0,
    };
    let capture = MirOp::Store {
        dst: MirAddr::Direct(MirMem::Param {
            id: home.param,
            offset: home.offset,
        }),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    let clobbers = MirRegisterSet {
        a: true,
        ..Default::default()
    };
    let call = MirOp::Call {
        target: MirCallTarget::Routine(RoutineId(1)),
        abi: MirCallAbi {
            library: None,
            params: vec![],
            result: None,
            additional_results: vec![],
            clobbers,
            preserves: Default::default(),
        },
        args: vec![],
        result: None,
        additional_results: vec![],
        effects: MirEffects {
            clobbers,
            ..Default::default()
        },
    };
    let r = routine(vec![block(0, vec![capture, call], MirTerminator::Return)]);
    let s = PreHomeAnalysisSnapshot::new(&r, MirRoutineGeneration::initial()).unwrap();
    let context = PreHomeRewriteContext::new(&s);
    let before = context.point(MirSite::Op {
        block: MirBlockId(0),
        op_index: 1,
    });
    let after = context.point(MirSite::Terminator {
        block: MirBlockId(0),
    });
    assert_eq!(
        context.parameter_register_at(home, before),
        MirProof::Proven(MirReg::A)
    );
    assert_eq!(
        context.parameter_register_at(home, after),
        MirProof::Blocked(MirProofBlocker::ParameterRegisterUnavailable {
            home,
            point: after.site
        })
    );
    assert_eq!(
        s.param_availability(),
        &MirParamRegisterAvailability::analyze(&r, s.cfg())
    );
    assert!(s.dominance.get().is_none() && s.use_def.get().is_none());
    assert!(s.reaching_definitions.get().is_none() && s.machine_liveness.get().is_none());
}

fn op(block: u32, op_index: usize) -> MirSite {
    MirSite::Op {
        block: MirBlockId(block),
        op_index,
    }
}

fn check_local(
    s: &PreHomeAnalysisSnapshot<'_>,
    site: MirSite,
    lane: MirTempLane,
    expected: Option<MirSite>,
) {
    let local = super::super::reaching_defs::local_definition(s.source, s.cfg(), site, lane);
    assert_eq!(local, expected.map(|site| MirDefSite { site, lane }));
    let reference = s
        .reaching_definitions()
        .definitions_reaching_site(site, lane);
    if let Some(def) = local {
        assert_eq!(reference, Ok(BTreeSet::from([def])));
    }
    assert_eq!(s.definitions_reaching_site(site, lane), reference);
}

#[test]
fn local_lookup_stops_before_a_read_modify_write_and_tracks_each_lane() {
    let word = MirOp::LoadImm {
        dst: MirDef::VTemp(LANE.temp),
        width: MirWidth::Word,
        value: 0x1234,
    };
    let update = MirOp::Move {
        dst: MirDef::VTemp(LANE.temp),
        src: MirValue::Def(MirDef::VTemp(LANE.temp)),
        width: MirWidth::Byte,
    };
    let r = routine(vec![block(
        0,
        vec![word, update, define(9)],
        MirTerminator::Return,
    )]);
    let s = PreHomeAnalysisSnapshot::new(&r, MirRoutineGeneration::initial()).unwrap();
    let end = MirSite::Terminator {
        block: MirBlockId(0),
    };
    check_local(&s, op(0, 0), LANE, None);
    assert!(
        s.definitions_reaching_site(op(0, 0), LANE)
            .unwrap()
            .is_empty()
    );
    check_local(&s, op(0, 1), LANE, Some(op(0, 0)));
    check_local(&s, op(0, 2), LANE, Some(op(0, 1)));
    check_local(&s, end, LANE, Some(op(0, 2)));
    check_local(&s, end, MirTempLane { byte: 1, ..LANE }, Some(op(0, 0)));
    check_local(&s, end, MirTempLane { byte: 2, ..LANE }, None);
}

#[test]
fn local_parameters_are_defined_after_entry_with_their_declared_width() {
    let entry = MirSite::BlockEntry {
        block: MirBlockId(0),
    };
    for width in [MirWidth::Byte, MirWidth::Word] {
        let mut first = block(0, vec![read()], MirTerminator::Return);
        first.params.push(MirBlockParam {
            dest: LANE.temp,
            width,
        });
        let r = routine(vec![first]);
        let s = PreHomeAnalysisSnapshot::new(&r, MirRoutineGeneration::initial()).unwrap();
        check_local(&s, entry, LANE, None);
        check_local(&s, op(0, 0), LANE, Some(entry));
        check_local(
            &s,
            op(0, 0),
            MirTempLane { byte: 1, ..LANE },
            (width == MirWidth::Word).then_some(entry),
        );
    }
}

#[test]
fn joins_backedges_and_invalid_sites_need_the_solver() {
    let mut r = diamond();
    r.blocks[1].ops.push(define(2));
    r.blocks[4].ops.insert(0, define(3));
    let s = PreHomeAnalysisSnapshot::new(&r, MirRoutineGeneration::initial()).unwrap();
    for site in [op(3, 0), op(4, 1), op(0, 1), op(99, 0)] {
        check_local(&s, site, LANE, None);
    }
    assert_eq!(
        s.definitions_reaching_site(op(3, 0), LANE).unwrap().len(),
        2
    );

    let jump = MirTerminator::Jump(MirEdge::plain(MirBlockId(1)));
    let r = routine(vec![
        block(0, vec![], jump.clone()),
        block(1, vec![read(), define(7)], jump),
    ]);
    let s = PreHomeAnalysisSnapshot::new(&r, MirRoutineGeneration::initial()).unwrap();
    check_local(&s, op(1, 0), LANE, None);
    assert_eq!(
        s.definitions_reaching_site(op(1, 0), LANE).unwrap(),
        BTreeSet::from([MirDefSite {
            site: op(1, 1),
            lane: LANE
        }])
    );
}

#[test]
fn local_proofs_match_the_exact_site_and_keep_the_solver_cold_after_edits() {
    study::MODE.set(Some(study::Mode::Local));
    let read_low = MirOp::Move {
        dst: MirDef::Reg(MirReg::A),
        src: MirValue::Def(MirDef::VTempByte {
            id: LANE.temp,
            byte: 0,
        }),
        width: MirWidth::Byte,
    };
    let mut r = routine(vec![block(
        0,
        vec![define(1), define(2), read_low],
        MirTerminator::Return,
    )]);
    let generation = MirRoutineGeneration::initial();
    for (generation, index) in [(generation, 1), (generation.next(), 0)] {
        let s = PreHomeAnalysisSnapshot::new(&r, generation).unwrap();
        assert_cold(&s);
        let context = PreHomeRewriteContext::new(&s);
        let usage = MirTempUseDefIndex::from_routine(&r).uses_of_temp(LANE.temp)[0];
        let def = MirDefSite {
            site: op(0, index),
            lane: LANE,
        };
        let point = context.point(usage.site);
        assert_eq!(
            context.unique_reaching_definition(usage, LANE),
            MirProof::Proven(def)
        );
        assert_eq!(
            context.definition_reaches_use(def, usage),
            MirProof::Proven(())
        );
        assert_eq!(context.value_available_at(def, point), MirProof::Proven(()));
        let other_site = MirDefSite {
            site: op(0, 1 - index),
            ..def
        };
        let other_byte = MirDefSite {
            lane: MirTempLane { byte: 1, ..LANE },
            ..def
        };
        assert!(!s.definition_reaches_use(other_site, usage).unwrap());
        assert!(!s.definition_reaches_use(other_byte, usage).unwrap());
        assert!(s.use_def.get().is_none());
        assert_eq!(
            context.temp_definition_dead_after(def, point),
            MirProof::Proven(())
        );
        assert!(s.reaching_definitions.get().is_none());
        drop(s);
        r.blocks[0].ops.remove(0);
    }
}

#[test]
fn two_nonlocal_queries_share_one_solve_and_distinguish_membership_from_availability() {
    study::MODE.set(Some(study::Mode::Local));
    let mut r = diamond();
    r.blocks[1].ops.push(define(2));
    let s = PreHomeAnalysisSnapshot::new(&r, MirRoutineGeneration::initial()).unwrap();
    let usage = MirTempUseDefIndex::from_routine(&r).uses_of_temp(LANE.temp)[0];
    let def = MirDefSite {
        site: op(1, 0),
        lane: LANE,
    };
    let before = study::SOLVES.get();
    assert!(s.definition_reaches_use(def, usage).unwrap());
    assert!(!s.value_available_at(def, usage.site).unwrap());
    assert_eq!(study::SOLVES.get(), before + 1);
}
