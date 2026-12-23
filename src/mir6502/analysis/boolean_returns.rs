//! Only a complete tree of private comparisons can skip eager value operations.

use super::sites::{MirProgramPoint, MirSite};
use super::storage_ownership::ObjectAddressControl;
use crate::mir6502::ir::*;
use crate::mir6502::rewrite::context::PreHomeRewriteContext;
use crate::nir::ParamId;
use std::collections::BTreeSet;

pub(in crate::mir6502) type PrivateInputs = BTreeSet<(RoutineId, ParamId)>;

/// Build the source-address inventory only for programs that return a
/// compound value. Take it before destructive per-routine lowering.
pub(in crate::mir6502) fn private_inputs(program: &MirProgram) -> PrivateInputs {
    let mut inputs = BTreeSet::new();
    let mut control = None;
    for r in &program.routines {
        if !r.blocks.iter().any(candidate) {
            continue;
        }
        for slot in &r.frame.params {
            let MirStorageBase::Param(id) = slot.base else {
                continue;
            };
            if slot.storage == MirStorageClass::Scalar
                && slot.storage_size == 1
                && slot.scalar_width == Some(MirWidth::Byte)
                && slot.init.is_none()
                && (r.frame.inline_parameter(id) || r.frame.parameter_lane(id, 0).is_some())
                && control
                    .get_or_insert_with(|| ObjectAddressControl::new(program))
                    .compiler_controls_address(r.id, &MirMem::Param { id, offset: 0 })
            {
                inputs.insert((r.id, id));
            }
        }
    }
    inputs
}

pub(in crate::mir6502) fn candidate(b: &MirBlock) -> bool {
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

#[derive(Debug)]
pub(in crate::mir6502) struct BooleanReturn<'a> {
    pub block: &'a MirBlock,
    pub start: usize,
    pub tree: Tree<'a>,
    pub leaves: usize,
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
    if !candidate(b) || crate::mir6502::abi::direct_result_slots(abi) != [slot.0] {
        return Err(Rejection::Result);
    }
    if !c.branch_machine_state_dead(block).is_proven() {
        return Err(Rejection::Flow);
    }
    let store = b.ops.len() - 1;
    let mut matcher = Matcher {
        block: b,
        cursor: store,
        input: None,
        leaves: 0,
    };
    let tree = matcher.parse(c, src, store, 0)?;
    let param = matcher.input.ok_or(Rejection::Input)?;
    if !private.contains(&(r.id, param)) {
        return Err(Rejection::Input);
    }
    Ok(BooleanReturn {
        block: b,
        start: matcher.cursor,
        tree,
        leaves: matcher.leaves,
        destination,
    })
}

struct Matcher<'a> {
    block: &'a MirBlock,
    cursor: usize,
    input: Option<ParamId>,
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
        let producer = self.consume(c, *temp, user)?;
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
                // Earlier compare-producer folding can already have
                // embedded the direct byte read in the comparison.
                let (load, id) = match left {
                    MirValue::PointerCell(MirMem::Param { id, offset: 0 }) => (None, id),
                    MirValue::Def(MirDef::VTemp(value)) => {
                        let load = self.consume(c, *value, def)?;
                        let MirOp::Load {
                            dst: MirDef::VTemp(loaded),
                            width: MirWidth::Byte,
                            src: MirAddr::Direct(MirMem::Param { id, offset: 0 }),
                        } = load
                        else {
                            return Err(Rejection::Input);
                        };
                        if loaded != value {
                            return Err(Rejection::Flow);
                        }
                        (Some(load), id)
                    }
                    _ => return Err(Rejection::Input),
                };
                if *self.input.get_or_insert(*id) != *id {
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
