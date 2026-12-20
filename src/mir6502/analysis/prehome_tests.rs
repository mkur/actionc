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
