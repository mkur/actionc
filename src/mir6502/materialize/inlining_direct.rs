//! Group-local proof for routing a known return byte to a caller edge.
#![allow(dead_code)] // Consumed by the next expansion slice.
use super::*;
use crate::mir6502::analysis::{
    boolean_returns::{Tree, parameter_tree},
    prehome::PreHomeAnalysisSnapshot,
    sites::{MirRoutineGeneration, MirSite},
};
use crate::mir6502::rewrite::context::PreHomeRewriteContext;

#[derive(Debug)]
pub(in crate::mir6502::materialize) struct Plan<'a> {
    pub tree: Option<(Tree<'a>, usize)>,
    pub slot: MirFixedZpSlot,
    pub sites: BTreeMap<MirBlockId, Site>,
}

#[derive(Debug)]
pub(in crate::mir6502::materialize) struct Site {
    pub index: usize,
    pub result: MirTempId,
    pub test: MirTempId,
    pub args: Vec<MirCallArg>,
    pub comparison: Comparison,
    pub exits: Vec<Exit>,
}

#[derive(Debug)]
pub(in crate::mir6502::materialize) struct Exit {
    pub block: Option<MirBlockId>,
    pub byte: u8,
    pub target: MirBlockId,
}

#[derive(Debug)]
pub(in crate::mir6502::materialize) struct Comparison {
    pub op: MirCompareOp,
    pub literal: u8,
    pub reversed: bool,
}

impl Comparison {
    pub(super) fn evaluate(&self, byte: u8) -> bool {
        let (a, b) = if self.reversed {
            (self.literal, byte)
        } else {
            (byte, self.literal)
        };
        match self.op {
            MirCompareOp::Eq => a == b,
            MirCompareOp::Ne => a != b,
            MirCompareOp::Lt => a < b,
            MirCompareOp::Le => a <= b,
            MirCompareOp::Gt => a > b,
            MirCompareOp::Ge => a >= b,
        }
    }
}

fn literal(value: &MirValue) -> Option<u8> {
    match value {
        MirValue::ConstU8(n) => Some(*n),
        MirValue::ConstU16(n) => u8::try_from(*n).ok(),
        _ => None,
    }
}

fn shape(b: &MirBlock, i: usize, values: &[(Option<MirBlockId>, u8)]) -> Option<Site> {
    let [
        MirOp::Call {
            args,
            result:
                Some(MirCallResult {
                    dst: MirDef::VTemp(result),
                    home: MirResultHome::ReturnSlot { offset: 0 },
                    width: MirWidth::Byte,
                }),
            additional_results,
            ..
        },
        MirOp::Compare {
            dst: MirCondDest::Temp(test),
            op,
            left,
            right,
            signed: false,
            width: MirWidth::Byte,
        },
    ] = &b.ops[i..]
    else {
        return None;
    };
    let MirTerminator::Branch {
        cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(cond))),
        then_edge,
        else_edge,
    } = &b.terminator
    else {
        return None;
    };
    if !additional_results.is_empty()
        || test != cond
        || then_edge.target == else_edge.target
        || !then_edge.args.is_empty()
        || !else_edge.args.is_empty()
    {
        return None;
    }
    let output = MirValue::Def(MirDef::VTemp(*result));
    let reversed = *right == output;
    if !reversed && *left != output {
        return None;
    }
    let comparison = Comparison {
        op: *op,
        literal: literal(if reversed { left } else { right })?,
        reversed,
    };
    let exits: Vec<_> = values
        .iter()
        .map(|&(block, byte)| Exit {
            block,
            byte,
            target: if comparison.evaluate(byte) {
                then_edge.target
            } else {
                else_edge.target
            },
        })
        .collect();
    if exits.iter().all(|e| e.target == exits[0].target) {
        return None;
    }
    Some(Site {
        index: i,
        result: *result,
        test: *test,
        args: args.clone(),
        comparison,
        exits,
    })
}

/// Borrow only the immutable leaf. Caller evidence is consumed on the
/// immediately following candidate copy and never survives a selection.
pub(super) fn plan<'a>(caller: &MirRoutine, leaf: &'a LeafRoutine) -> Option<Plan<'a>> {
    let Some(abi @ MirDirectResultAbi::Scalar(MirAbiIntegerWidth::Byte)) =
        leaf.routine.direct_result_abi
    else {
        return None;
    };
    if leaf.return_widths != [MirWidth::Byte]
        || leaf.params.iter().any(|p| p.width != MirWidth::Byte)
    {
        return None;
    }
    let slot = MirFixedZpSlot(crate::mir6502::abi::direct_result_slots(abi)[0]);
    let mut values = vec![];
    let mut tree = None;
    for b in &leaf.routine.blocks {
        if b.terminator != MirTerminator::Return {
            continue;
        }
        let returns = return_values(b);
        let [(MirWidth::Byte, src)] = returns.as_slice() else {
            return None;
        };
        if !matches!(b.ops.last()?, MirOp::Store { dst:MirAddr::Direct(MirMem::FixedZeroPage(s)),.. } if *s==slot)
        {
            return None;
        }
        if let Some(byte) = literal(src) {
            values.push((Some(b.id), byte));
        } else {
            tree = Some(parameter_tree(leaf, true)?);
            values.extend([(None, 0), (None, 1)]);
        }
    }
    let mut sites = BTreeMap::new();
    for b in &caller.blocks {
        for (i, op) in b.ops.iter().enumerate() {
            if matches!(op,MirOp::Call {target:MirCallTarget::Routine(id),..} if *id==leaf.routine.id)
            {
                crate::mir6502::abi::validate_direct_call_result(&leaf.routine, op).ok()?;
                sites.insert(b.id, shape(b, i, &values)?);
            }
        }
    }
    if sites.is_empty() {
        return None;
    }
    let snapshot = PreHomeAnalysisSnapshot::new(caller, MirRoutineGeneration::initial()).ok()?;
    let c = PreHomeRewriteContext::new(&snapshot);
    for (&block, s) in &sites {
        let call = MirSite::Op {
            block,
            op_index: s.index,
        };
        let compare = MirSite::Op {
            block,
            op_index: s.index + 1,
        };
        if !c
            .exclusive_byte_temp_flow(s.result, call, compare)
            .is_proven()
            || !c
                .exclusive_byte_temp_flow(s.test, compare, MirSite::Terminator { block })
                .is_proven()
            || !snapshot.machine_liveness().value_split_dead(call)
            || !c.branch_machine_state_dead(block).is_proven()
        {
            return None;
        }
        for arg in &s.args {
            if arg.width != MirWidth::Byte {
                return None;
            }
            if let MirValue::Def(MirDef::VTemp(t)) = arg.value {
                let defs = c.temp_definitions(t);
                let [def] = defs.as_slice() else { return None };
                if def.lane.byte != 0 || !c.value_available_at(*def, c.point(call)).is_proven() {
                    return None;
                }
            } else {
                literal(&arg.value)?;
            }
        }
    }
    Some(Plan { tree, slot, sites })
}
