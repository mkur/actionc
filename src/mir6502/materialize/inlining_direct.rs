//! Group-local proof for routing a known return byte to a caller edge.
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
    pub(super) proof: Option<Result<(), super::observation::Evidence>>,
}

impl Exit {
    pub(in crate::mir6502::materialize) fn omit(&self) -> bool {
        matches!(self.proof, Some(Ok(())))
    }
}

impl Site {
    pub(in crate::mir6502::materialize) fn bypass(&self, b: &MirBlock) -> Option<&Exit> {
        if b.ops.len() != 1 || !b.params.is_empty() {
            return None;
        }
        self.exits
            .iter()
            .find(|e| e.block == Some(b.id) && e.omit())
    }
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
            proof: None,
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

/// Captured actuals are constants or already evaluated virtual bytes. Only
/// the comparisons are repeated, never the producer of the actual.
pub(super) fn expand_tree(
    caller: &mut MirRoutine,
    block_index: usize,
    site: &Site,
    tree: &Tree<'_>,
    leaves: usize,
    slot: MirFixedZpSlot,
    next_block: &mut u32,
    next_temp: &mut u32,
) -> Result<Vec<MirBlock>, Vec<MirDiagnostic>> {
    let parent = caller.blocks[block_index].id;
    let mut exits = Vec::new();
    let mut targets = [parent; 2];
    for exit in &site.exits {
        let target = &mut targets[usize::from(exit.byte)];
        if exit.omit() {
            *target = exit.target;
            continue;
        }
        let id = MirBlockId(fresh(next_block, caller)?);
        *target = id;
        exits.push(MirBlock {
            id,
            label: format!("inline_return_{}", id.0),
            params: vec![],
            ops: vec![MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
                src: MirValue::ConstU8(exit.byte),
                width: MirWidth::Byte,
            }],
            terminator: MirTerminator::Jump(MirEdge::plain(exit.target)),
        });
    }
    let mut ids = Vec::with_capacity(leaves);
    for i in 0..leaves {
        let id = if i == 0 {
            parent
        } else {
            MirBlockId(fresh(next_block, caller)?)
        };
        let temp = MirTempId(fresh(next_temp, caller)?);
        caller.temps.push(MirTemp { id: temp });
        ids.push((id, temp));
    }
    let mut tests = Vec::with_capacity(leaves);
    super::super::boolean_returns::wire(
        tree,
        targets[1],
        targets[0],
        &mut |_, op, _, right, yes, no| {
            let (id, temp) = ids.pop().expect("one ID per proved comparison");
            tests.push(MirBlock {
                id,
                label: format!("inline_test_{}", id.0),
                params: vec![],
                ops: vec![MirOp::Compare {
                    dst: MirCondDest::Temp(temp),
                    op,
                    left: site.args[0].value.clone(),
                    right: right.clone(),
                    signed: false,
                    width: MirWidth::Byte,
                }],
                terminator: MirTerminator::Branch {
                    cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(temp))),
                    then_edge: MirEdge::plain(yes),
                    else_edge: MirEdge::plain(no),
                },
            });
            id
        },
    );
    let head = &mut caller.blocks[block_index];
    let first = tests.pop().expect("nonempty tree");
    head.ops.truncate(site.index);
    head.ops.extend(first.ops);
    head.terminator = first.terminator;
    tests.reverse();
    tests.extend(exits);
    Ok(tests)
}

/// Compare by stable ID across splices. A full reference to a one-byte
/// temp can leave its absent high lane live in compatibility liveness.
pub(super) fn valid(original: &MirRoutine, candidate: &MirRoutine, plan: &Plan<'_>) -> bool {
    let generation = MirRoutineGeneration::initial();
    let Ok(before) = PreHomeAnalysisSnapshot::new(original, generation) else {
        return false;
    };
    let Ok(after) = PreHomeAnalysisSnapshot::new(candidate, generation.next()) else {
        return false;
    };
    let c = PreHomeRewriteContext::new(&after);
    for site in plan.sites.values() {
        for temp in [site.result, site.test] {
            if !c.temp_definitions(temp).is_empty() || !c.temp_uses(temp).is_empty() {
                return false;
            }
        }
        for arg in &site.args {
            if let MirValue::Def(MirDef::VTemp(t)) = arg.value {
                let defs = c.temp_definitions(t);
                let [def] = defs.as_slice() else {
                    return false;
                };
                if !crate::mir6502::analysis::boolean_returns::root_flow(&c, t, def.site) {
                    return false;
                }
            }
        }
    }

    // Compatibility liveness also deliberately ignores compare kills.
    // Exempt only fresh scalar temps with proved reaching definitions.
    let high = original.temps.iter().map(|t| t.id).max();
    let mut verified = std::collections::BTreeSet::new();
    let mut private = |t| {
        if Some(t) <= high {
            return false;
        }
        if verified.contains(&t) {
            return true;
        }
        matches!(c.temp_definitions(t).as_slice(), [def] if def.lane.byte == 0
            && crate::mir6502::analysis::boolean_returns::root_flow(&c,t,def.site))
            && verified.insert(t)
    };
    original.blocks.iter().enumerate().all(|(i, b)| {
        let Some(j) = after.cfg().block_index(b.id) else {
            return false;
        };
        let old = before.temp_liveness().live_in(i).unwrap();
        let new = after.temp_liveness().live_in(j).unwrap();
        new.full_temps()
            .all(|t| old.full_temp_live(t) || private(t))
            && new.exact_lanes().all(|(t, lane)| {
                old.full_temp_live(t) || old.exact_lane_live(t, lane) || (lane == 1 && private(t))
            })
    })
}

impl Plan<'_> {
    pub(super) fn routes(&self) -> Vec<serde_json::Value> {
        self.sites
            .iter()
            .flat_map(|(block, site)| {
                site.exits.iter().map(move |exit| serde_json::json!({
                "block":block.0, "op":site.index, "compare":format!("{:?}",site.comparison.op),
                "literal":site.comparison.literal, "reversed":site.comparison.reversed,
                "return":exit.block.map(|b|b.0), "byte":exit.byte, "target":exit.target.0,
                "slot":self.slot.0, "write":!exit.omit(),
                "blocker":exit.proof.and_then(Result::err).map(|e|e.detail()),
            }))
            })
            .collect()
    }
}
