//! Only a complete tree of private comparisons can skip eager value operations.

use super::{prehome::PreHomeAnalysisSnapshot, sites::MirRoutineGeneration};
use super::sites::{MirProgramPoint, MirSite};
use super::storage_ownership::ObjectAddressControl;
use super::use_def::{MirDefSite, MirTempLane};
use crate::mir6502::ir::*;
use crate::mir6502::rewrite::context::PreHomeRewriteContext;
use crate::nir::SymbolId;
use std::collections::{BTreeMap, BTreeSet};

/// Compared by value as part of the prefix key. Never cache site proofs here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct PrivateInputs {
    frame: BTreeSet<(RoutineId, MirMem)>,
    globals: BTreeMap<SymbolId, u16>,
}

impl PrivateInputs {
    fn permits(&self, owner: RoutineId, mem: &MirMem) -> bool {
        match mem {
            MirMem::Global { id, offset: 0 } => self.globals.contains_key(id),
            _ => self.frame.contains(&(owner, mem.clone())),
        }
    }
}

/// Collect logical backing before destructive per-routine lowering.
pub(in crate::mir6502) fn private_inputs(program: &MirProgram) -> PrivateInputs {
    let mut inputs = PrivateInputs::default();
    let mut control = None;
    for r in &program.routines {
        if !r.blocks.iter().any(possible_tree) {
            continue;
        }
        let control = control.get_or_insert_with(|| ObjectAddressControl::new(program));
        for slot in r.frame.params.iter().chain(&r.frame.locals) {
            if slot.storage != MirStorageClass::Scalar
                || slot.storage_size != 1
                || slot.scalar_width != Some(MirWidth::Byte)
            {
                continue;
            }
            let mem = match slot.base {
                MirStorageBase::Param(id)
                    if slot.init.is_none()
                        && (r.frame.inline_parameter(id)
                            || r.frame.parameter_lane(id, 0).is_some()) =>
                {
                    MirMem::Param { id, offset: 0 }
                }
                MirStorageBase::Local(id)
                    if matches!(
                        slot.init,
                        None | Some(MirStorageInit::Bytes { .. } | MirStorageInit::ZeroFill { .. })
                    ) =>
                {
                    MirMem::Local { id, offset: 0 }
                }
                _ => continue,
            };
            if control.compiler_controls_address(r.id, &mem) {
                inputs.frame.insert((r.id, mem));
            }
        }
    }
    if control.is_some() {
        for g in &program.globals {
            if let MirGlobalBacking::Ordinary { offset } = g.backing
                && g.width == Some(MirWidth::Byte)
                && g.storage_size == 1
                && matches!(
                    g.init,
                    None | Some(
                        MirGlobalInit::Bytes { array: None, .. }
                            | MirGlobalInit::ZeroFill { array: None, .. }
                    )
                )
            {
                inputs.globals.insert(g.id, offset);
            }
        }
    }
    inputs
}

pub(in crate::mir6502) fn root(op: &MirOp) -> Option<MirTempId> {
    match op {
        MirOp::Binary {
            op: MirBinaryOp::And | MirBinaryOp::Or,
            width: MirWidth::Byte,
            dst: MirDef::VTemp(temp),
            carry_in: None,
            carry_out: MirCarryOut::Ignore,
            ..
        } => Some(*temp),
        _ => None,
    }
}

pub(in crate::mir6502) fn possible_tree(b: &MirBlock) -> bool {
    let mut comparisons = 0;
    for op in &b.ops {
        if matches!(
            op,
            MirOp::Compare {
                width: MirWidth::Byte,
                signed: false,
                dst: MirCondDest::Temp(_),
                right: MirValue::ConstU8(_),
                ..
            }
        ) {
            comparisons += 1;
        } else if comparisons >= 2 && root(op).is_some() {
            return true;
        }
    }
    false
}

pub(in crate::mir6502) fn return_candidate(b: &MirBlock) -> bool {
    matches!(b.terminator, MirTerminator::Return)
        && matches!(
            b.ops.as_slice(),
            [
                ..,
                MirOp::Binary {
                    op: MirBinaryOp::And | MirBinaryOp::Or,
                    width: MirWidth::Byte,
                    ..
                },
                MirOp::Store {
                    width: MirWidth::Byte,
                    ..
                }
            ]
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::mir6502) enum Rejection {
    Result,
    Shape,
    Input,
    Flow,
    Depth,
}

#[derive(Debug)]
pub(in crate::mir6502) enum Tree<'a> {
    Test {
        load: Option<&'a MirOp>,
        op: MirCompareOp,
        left: &'a MirValue,
        right: &'a MirValue,
    },
    And(Box<(Self, Self)>),
    Or(Box<(Self, Self)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::mir6502) enum Input<'a> {
    Cell(&'a MirMem),
    Capture(MirTempId),
}

#[derive(Debug)]
pub(in crate::mir6502) struct Expression<'a> {
    pub block: &'a MirBlock,
    pub start: usize,
    pub tree: Tree<'a>,
    pub leaves: usize,
    pub end: usize,
    pub root: MirTempId,
    pub input: Input<'a>,
}

#[derive(Debug)]
pub(in crate::mir6502) struct BooleanReturn<'a> {
    pub expression: Expression<'a>,
    pub destination: &'a MirAddr,
}

pub(in crate::mir6502) fn discover<'a>(
    r: &'a MirRoutine,
    c: &PreHomeRewriteContext<'_, '_>,
    point: MirProgramPoint,
    private: &PrivateInputs,
) -> Result<BooleanReturn<'a>, Rejection> {
    let MirSite::Terminator { block } = point.site else {
        return Err(Rejection::Result);
    };
    if !c.valid_point(point) {
        return Err(Rejection::Flow);
    }
    let b = &r.blocks[c.cfg().block_index(block).ok_or(Rejection::Flow)?];
    let Some(abi @ MirDirectResultAbi::Scalar(MirAbiIntegerWidth::Byte)) = r.direct_result_abi
    else {
        return Err(Rejection::Result);
    };
    let Some(MirOp::Store {
        dst: destination @ MirAddr::Direct(MirMem::FixedZeroPage(slot)),
        src,
        ..
    }) = b.ops.last()
    else {
        return Err(Rejection::Result);
    };
    if !return_candidate(b) || crate::mir6502::abi::direct_result_slots(abi) != [slot.0] {
        return Err(Rejection::Result);
    }
    if !c.branch_machine_state_dead(block).is_proven() {
        return Err(Rejection::Flow);
    }
    let store = b.ops.len() - 1;
    let expr = expression(
        r,
        c,
        c.point(MirSite::Op {
            block,
            op_index: store - 1,
        }),
        private,
    )?;
    if !matches!(expr.input, Input::Cell(MirMem::Param { .. })) {
        return Err(Rejection::Input);
    }
    if src != &MirValue::Def(MirDef::VTemp(expr.root)) || c.temp_uses(expr.root).len() != 1 {
        return Err(Rejection::Flow);
    }
    Ok(BooleanReturn {
        expression: expr,
        destination,
    })
}

/// The root survives as a join parameter, so unlike its private children it
/// may feed several uses. All must refer to this one byte definition.
pub(in crate::mir6502) fn expression<'a>(
    r: &'a MirRoutine,
    c: &PreHomeRewriteContext<'_, '_>,
    point: MirProgramPoint,
    private: &PrivateInputs,
) -> Result<Expression<'a>, Rejection> {
    let MirSite::Op { block, op_index } = point.site else {
        return Err(Rejection::Shape);
    };
    if !c.valid_point(point) {
        return Err(Rejection::Flow);
    }
    let b = &r.blocks[c.cfg().block_index(block).ok_or(Rejection::Flow)?];
    let temp = root(&b.ops[op_index]).ok_or(Rejection::Shape)?;
    if !root_flow(c, temp, point.site) {
        return Err(Rejection::Flow);
    }
    let mut matcher = Matcher {
        block: b,
        cursor: op_index,
        input: None,
        leaves: 0,
    };
    let tree = matcher.parse(c, &MirValue::Def(MirDef::VTemp(temp)), op_index, 0)?;
    let input = matcher.input.ok_or(Rejection::Input)?;
    match input {
        Input::Cell(mem) if !private.permits(r.id, mem) => return Err(Rejection::Input),
        Input::Capture(temp) => {
            // The producer stays outside the entire bypassed interval.
            // A capture may have unrelated users, but no other definition.
            let defs = c.temp_definitions(temp);
            let [def] = defs.as_slice() else {
                return Err(Rejection::Flow);
            };
            let first = c.point(MirSite::Op {
                block,
                op_index: matcher.cursor,
            });
            if def.lane.byte != 0
                || !c.value_available_at(*def, first).is_proven()
                || !root_flow(c, temp, def.site)
            {
                return Err(Rejection::Flow);
            }
        }
        _ => {}
    }
    Ok(Expression {
        block: b,
        start: matcher.cursor,
        end: op_index + 1,
        root: temp,
        input,
        tree,
        leaves: matcher.leaves,
    })
}

pub(in crate::mir6502) fn root_flow(
    c: &PreHomeRewriteContext<'_, '_>,
    temp: MirTempId,
    site: MirSite,
) -> bool {
    let lane = MirTempLane { temp, byte: 0 };
    let def = MirDefSite { site, lane };
    let uses = c.temp_uses(temp);
    c.temp_definitions(temp) == [def]
        && !uses.is_empty()
        && uses.into_iter().all(|u| {
            c.unique_reaching_definition(u, lane)
                == crate::mir6502::rewrite::context::MirProof::Proven(def)
        })
}

/// A complete parameter-only expression. Only direct branching can also
/// consume a single comparison or an identity move into the result store.
pub(in crate::mir6502) fn parameter_tree(
    leaf: &super::leaf_routines::LeafRoutine,
    direct: bool,
) -> Option<(Tree<'_>, usize)> {
    let template = &leaf.routine;
    let [b] = template.blocks.as_slice() else {
        return None;
    };
    let [
        super::leaf_routines::LeafParam {
            id,
            offset: 0,
            width: MirWidth::Byte,
        },
    ] = leaf.params.as_slice()
    else {
        return None;
    };
    if leaf.return_widths != [MirWidth::Byte] {
        return None;
    }
    let snapshot = PreHomeAnalysisSnapshot::new(template, MirRoutineGeneration::initial()).ok()?;
    let c = PreHomeRewriteContext::new(&snapshot);
    let Some(abi @ MirDirectResultAbi::Scalar(MirAbiIntegerWidth::Byte)) =
        template.direct_result_abi
    else {
        return None;
    };
    let MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
        src: MirValue::Def(MirDef::VTemp(output)),
        width: MirWidth::Byte,
    } = b.ops.last()?
    else {
        return None;
    };
    if b.terminator != MirTerminator::Return
        || crate::mir6502::abi::direct_result_slots(abi) != [slot.0]
        || !c.branch_machine_state_dead(b.id).is_proven()
    {
        return None;
    }
    let mut user = b.ops.len() - 1;
    let mut temp = *output;
    let site = |op_index| MirSite::Op {
        block: b.id,
        op_index,
    };
    if direct
        && let MirOp::Move {
            dst: MirDef::VTemp(dst),
            src: MirValue::Def(MirDef::VTemp(input)),
            width: MirWidth::Byte,
        } = b.ops.get(user.checked_sub(1)?)?
    {
        if *dst != temp
            || !c
                .exclusive_byte_temp_flow(temp, site(user - 1), site(user))
                .is_proven()
        {
            return None;
        }
        temp = *input;
        user -= 1;
    }
    let cursor = user.checked_sub(1)?;
    if !c
        .exclusive_byte_temp_flow(temp, site(cursor), site(user))
        .is_proven()
    {
        return None;
    }
    let mut matcher = Matcher {
        block: b,
        cursor,
        input: None,
        leaves: 0,
    };
    let tree = matcher
        .parse(&c, &MirValue::Def(MirDef::VTemp(temp)), user, 0)
        .ok()?;
    // Each test consumes one parameter load and one comparison. No external
    // captures, skipped producers or other effects may survive substitution.
    if matcher.cursor != 0
        || matcher.leaves * 3 != user + 1
        || (!direct && matcher.leaves < 2)
        || matcher.input != Some(Input::Cell(&MirMem::Param { id: *id, offset: 0 }))
    {
        return None;
    }
    Some((tree, matcher.leaves))
}

/// Estimate only complete parameter trees with the same single-byte
/// capture and result transport used by automatic leaf expansion.
pub(in crate::mir6502) fn clone_leaf_count(
    leaf: &super::leaf_routines::LeafRoutine,
    caller: &MirRoutine,
) -> Option<usize> {
    let (_, leaves) = parameter_tree(leaf, false)?;
    let template = &leaf.routine;
    let snapshot = PreHomeAnalysisSnapshot::new(caller, MirRoutineGeneration::initial()).ok()?;
    let c = PreHomeRewriteContext::new(&snapshot);
    let state =
        super::machine_liveness::MirMachineLiveness::for_value_split(caller, snapshot.cfg());
    let mut matched = false;
    for block in &caller.blocks {
        for (i, op) in block.ops.iter().enumerate() {
            let MirOp::Call {
                target: MirCallTarget::Routine(target),
                args,
                result,
                additional_results,
                ..
            } = op
            else {
                continue;
            };
            if *target != template.id {
                continue;
            }
            matched = true;
            let [
                MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(input)),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A),
                },
            ] = args.as_slice()
            else {
                return None;
            };
            let Some(MirCallResult {
                dst: MirDef::VTemp(out),
                width: MirWidth::Byte,
                home: MirResultHome::ReturnSlot { offset: 0 },
            }) = result
            else {
                return None;
            };
            let site = |op_index| MirSite::Op {
                block: block.id,
                op_index,
            };
            if !additional_results.is_empty()
                || !c
                    .exclusive_byte_temp_flow(*input, site(i.checked_sub(1)?), site(i))
                    .is_proven()
                || !root_flow(&c, *out, site(i))
                || !state.value_split_dead(site(i))
            {
                return None;
            }
        }
    }
    matched.then_some(leaves)
}

struct Matcher<'a> {
    block: &'a MirBlock,
    cursor: usize,
    input: Option<Input<'a>>,
    leaves: usize,
}

impl<'a> Matcher<'a> {
    // Consume instructions in reverse postorder. The expected definition
    // must be adjacent even if intervening instructions look effect-free.
    fn consume(
        &mut self,
        c: &PreHomeRewriteContext<'_, '_>,
        temp: MirTempId,
        user: usize,
    ) -> Result<&'a MirOp, Rejection> {
        self.cursor = self.cursor.checked_sub(1).ok_or(Rejection::Shape)?;
        let site = |op_index| MirSite::Op {
            block: self.block.id,
            op_index,
        };
        if !c
            .exclusive_byte_temp_flow(temp, site(self.cursor), site(user))
            .is_proven()
        {
            return Err(Rejection::Flow);
        }
        Ok(&self.block.ops[self.cursor])
    }

    /// Consume an adjacent, private load or clone move. A shared
    /// producer stays in the prefix and its virtual byte is read directly.
    fn operand(
        &mut self,
        c: &PreHomeRewriteContext<'_, '_>,
        left: &'a MirValue,
        def: usize,
    ) -> Result<(Option<&'a MirOp>, &'a MirValue, Input<'a>), Rejection> {
        let temp = match left {
            MirValue::PointerCell(mem) => return Ok((None, left, Input::Cell(mem))),
            MirValue::Def(MirDef::VTemp(temp)) => *temp,
            _ => return Err(Rejection::Input),
        };
        let prev = self.cursor.checked_sub(1).map(|i| &self.block.ops[i]);
        if c.temp_uses(temp).len() == 1 {
            match prev {
                Some(MirOp::Load {
                    dst: MirDef::VTemp(dst),
                    width: MirWidth::Byte,
                    src: MirAddr::Direct(mem),
                }) if *dst == temp => {
                    let load = self.consume(c, temp, def)?;
                    return Ok((Some(load), left, Input::Cell(mem)));
                }
                Some(MirOp::Move {
                    dst: MirDef::VTemp(dst),
                    width: MirWidth::Byte,
                    src: src @ MirValue::Def(MirDef::VTemp(input)),
                }) if *dst == temp => {
                    self.consume(c, temp, def)?;
                    return Ok((None, src, Input::Capture(*input)));
                }
                _ => {}
            }
        }
        Ok((None, left, Input::Capture(temp)))
    }

    fn parse(
        &mut self,
        c: &PreHomeRewriteContext<'_, '_>,
        src: &MirValue,
        user: usize,
        depth: usize,
    ) -> Result<Tree<'a>, Rejection> {
        if depth > 64 {
            return Err(Rejection::Depth);
        }
        let MirValue::Def(MirDef::VTemp(temp)) = src else {
            return Err(Rejection::Shape);
        };
        let producer = if depth == 0 {
            &self.block.ops[self.cursor]
        } else {
            self.consume(c, *temp, user)?
        };
        let def = self.cursor;
        match producer {
            MirOp::Binary {
                op: op @ (MirBinaryOp::And | MirBinaryOp::Or),
                left,
                right,
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
                dst: MirDef::VTemp(dst),
            } if dst == temp => {
                let rhs = self.parse(c, right, def, depth + 1)?;
                let lhs = self.parse(c, left, def, depth + 1)?;
                let pair = Box::new((lhs, rhs));
                Ok(if *op == MirBinaryOp::And {
                    Tree::And(pair)
                } else {
                    Tree::Or(pair)
                })
            }
            MirOp::Compare {
                op,
                dst: MirCondDest::Temp(dst),
                left,
                right: right @ MirValue::ConstU8(_),
                width: MirWidth::Byte,
                signed: false,
            } if dst == temp => {
                let (load, left, id) = self.operand(c, left, def)?;
                if *self.input.get_or_insert(id) != id {
                    return Err(Rejection::Input);
                }
                self.leaves += 1;
                Ok(Tree::Test {
                    load,
                    op: *op,
                    left,
                    right,
                })
            }
            _ => Err(Rejection::Shape),
        }
    }
}

#[cfg(test)]
#[path = "boolean_returns_tests.rs"]
pub(in crate::mir6502) mod tests;
