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
    assert!(snapshot.reaching_definitions.get().is_none());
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
    assert!(snapshot.reaching_definitions.get().is_none());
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
    assert!(edited.reaching_definitions.get().is_none());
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

    let next = PreHomeAnalysisSnapshot::new(&r, generation.next()).unwrap();
    assert!(matches!(
        PreHomeRewriteContext::new(&next).value_available_at(def, point),
        MirProof::Blocked(MirProofBlocker::InvalidPoint(
            MirProgramPointError::StaleGeneration { .. }
        ))
    ));
    assert!(next.reaching_definitions.get().is_none());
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
