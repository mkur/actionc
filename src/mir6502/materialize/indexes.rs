pub(super) mod masked;
use super::*;
use crate::mir6502::analysis::effects::{MirFlagSet, MirHomeByte, classify_op};
use crate::mir6502::analysis::sites::MirSite;
use crate::mir6502::ir::{MirRegisterSet, MirRoutine};
use crate::mir6502::rewrite::context::{MirExitStateChange, MirProof, PostHomeRewriteContext};
use crate::mir6502::rewrite::plan::MirPostHomeRewritePlan;
use crate::mir6502::rewrite::posthome::structural_plan;

const DELAYED_BYTE_INDEX_ENABLED: bool = true;

#[derive(Debug, Clone)]
pub(super) struct DelayedByteIndexPlan {
    #[cfg(test)]
    producer_ops: BTreeSet<usize>,
    exprs: BTreeMap<MirTempId, DelayedByteIndexExpr>,
    producer_ops_by_temp: BTreeMap<MirTempId, BTreeSet<usize>>,
    static_affine_exprs: BTreeMap<MirTempId, StaticAffineByteIndexExpr>,
    static_affine_producer_ops_by_temp: BTreeMap<MirTempId, BTreeSet<usize>>,
}

impl DelayedByteIndexPlan {
    pub(super) fn empty() -> Self {
        Self {
            #[cfg(test)]
            producer_ops: BTreeSet::new(),
            exprs: BTreeMap::new(),
            producer_ops_by_temp: BTreeMap::new(),
            static_affine_exprs: BTreeMap::new(),
            static_affine_producer_ops_by_temp: BTreeMap::new(),
        }
    }

    #[cfg(test)]
    pub(super) fn producer_ops(&self) -> &BTreeSet<usize> {
        &self.producer_ops
    }

    pub(super) fn expr_for_value(&self, value: &MirValue) -> Option<&DelayedByteIndexExpr> {
        let MirValue::Def(MirDef::VTemp(temp)) = value else {
            return None;
        };
        self.exprs.get(temp)
    }

    pub(super) fn producer_ops_for_value(&self, value: &MirValue) -> Option<&BTreeSet<usize>> {
        let MirValue::Def(MirDef::VTemp(temp)) = value else {
            return None;
        };
        self.producer_ops_by_temp.get(temp)
    }

    fn static_affine_expr_for_value(&self, value: &MirValue) -> Option<&StaticAffineByteIndexExpr> {
        let MirValue::Def(MirDef::VTemp(temp)) = value else {
            return None;
        };
        self.static_affine_exprs.get(temp)
    }

    fn static_affine_producer_ops_for_value(&self, value: &MirValue) -> Option<&BTreeSet<usize>> {
        let MirValue::Def(MirDef::VTemp(temp)) = value else {
            return None;
        };
        self.static_affine_producer_ops_by_temp.get(temp)
    }
}

#[derive(Debug, Clone)]
pub(super) enum DelayedByteIndexExpr {
    Value(MirValue),
    Binary {
        op: MirBinaryOp,
        left: Box<DelayedByteIndexExpr>,
        right: MirValue,
        carry_in: Option<MirCarryIn>,
    },
}

#[derive(Debug, Clone)]
struct StaticAffineByteIndexExpr {
    root: MirValue,
    displacement: u16,
}

#[derive(Debug, Clone)]
struct StaticAffineByteIndexCandidate {
    producer_index: usize,
    expr: StaticAffineByteIndexExpr,
    temps: BTreeSet<MirTempId>,
}

#[derive(Debug, Clone)]
struct DelayedByteIndexCandidate {
    producer_index: usize,
    expr: DelayedByteIndexExpr,
    temps: BTreeSet<MirTempId>,
    mems: Vec<MirMem>,
}

#[derive(Debug, Clone)]
pub(super) struct IndexedAddrParts {
    pub(super) base: MirValue,
    pub(super) index: MirValue,
    pub(super) elem_size: u16,
    pub(super) offset: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct ByteIndexUpperBound {
    pub mem: MirMem,
    pub max: u8,
}

#[derive(Debug, Clone)]
pub(super) struct CanonicalStaticByteIndex {
    pub base: MirMem,
    pub indexed_base: MirMem,
    pub root: MirValue,
    pub index_delta: u8,
    pub producer_ops: BTreeSet<usize>,
}

#[derive(Debug, Clone)]
pub(super) struct CanonicalStaticAffineByteIndex {
    pub indexed_base: MirMem,
    pub root: MirValue,
    pub producer_ops: BTreeSet<usize>,
}

#[derive(Debug, Clone)]
pub(super) struct GuardedStaticByteIndexCandidate {
    pub consumed: usize,
    pub replacement: Vec<MirOp>,
    pub producer_ops: BTreeSet<usize>,
    pub required_upper_bound: ByteIndexUpperBound,
}

pub(super) fn narrow_known_byte_index(
    mut parts: IndexedAddrParts,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
) -> (IndexedAddrParts, bool) {
    let MirValue::Def(MirDef::VTemp(id)) = parts.index else {
        return (parts, false);
    };
    if temp_widths.get(&id) != Some(&MirWidth::Byte) {
        return (parts, false);
    }
    parts.index = MirValue::Def(MirDef::VTempByte { id, byte: 0 });
    (parts, true)
}

pub(super) fn collect_delayed_byte_index_plan(ops: &[MirOp]) -> DelayedByteIndexPlan {
    if !DELAYED_BYTE_INDEX_ENABLED {
        return DelayedByteIndexPlan::empty();
    }

    let temp_widths = collect_temp_widths(ops);
    let mut candidates = BTreeMap::<MirTempId, DelayedByteIndexCandidate>::new();
    let mut static_affine_candidates = BTreeMap::<MirTempId, StaticAffineByteIndexCandidate>::new();
    for (index, op) in ops.iter().enumerate() {
        if let Some((temp, candidate)) =
            delayed_byte_index_candidate(op, index, &candidates, &temp_widths)
        {
            candidates.insert(temp, candidate);
        }
        if let Some((temp, candidate)) =
            static_affine_byte_index_candidate(op, index, &static_affine_candidates, &temp_widths)
        {
            static_affine_candidates.insert(temp, candidate);
        }
    }

    #[cfg(test)]
    let mut producer_ops = BTreeSet::new();
    let mut exprs = BTreeMap::new();
    let mut producer_ops_by_temp = BTreeMap::new();
    let mut static_affine_exprs = BTreeMap::new();
    let mut static_affine_producer_ops_by_temp = BTreeMap::new();
    for (use_index, op) in ops.iter().enumerate() {
        let Some(root) = indexed_addr_temp_index(op) else {
            continue;
        };
        if let Some(candidate) = candidates.get(&root)
            && delayed_byte_index_candidate_is_safe(ops, use_index, candidate, &candidates)
        {
            #[cfg(test)]
            {
                for temp in &candidate.temps {
                    if let Some(dep) = candidates.get(temp) {
                        producer_ops.insert(dep.producer_index);
                    }
                }
            }
            producer_ops_by_temp.insert(
                root,
                candidate
                    .temps
                    .iter()
                    .filter_map(|temp| candidates.get(temp).map(|dep| dep.producer_index))
                    .collect(),
            );
            exprs.insert(root, candidate.expr.clone());
        }

        if let Some(candidate) = static_affine_candidates.get(&root)
            && static_affine_byte_index_candidate_is_safe(
                ops,
                use_index,
                candidate,
                &static_affine_candidates,
            )
        {
            let affine_producers = candidate
                .temps
                .iter()
                .filter_map(|temp| {
                    static_affine_candidates
                        .get(temp)
                        .map(|dep| dep.producer_index)
                })
                .collect::<BTreeSet<_>>();
            static_affine_producer_ops_by_temp.insert(root, affine_producers);
            static_affine_exprs.insert(root, candidate.expr.clone());
        }
    }

    DelayedByteIndexPlan {
        #[cfg(test)]
        producer_ops,
        exprs,
        producer_ops_by_temp,
        static_affine_exprs,
        static_affine_producer_ops_by_temp,
    }
}

pub(super) fn canonical_static_affine_byte_index(
    ops: &[MirOp],
    use_index: usize,
    addr: &MirAddr,
    indexes: &DelayedByteIndexPlan,
) -> Option<CanonicalStaticAffineByteIndex> {
    let parts = indexed_addr_parts(addr)?;
    if parts.elem_size != 1 {
        return None;
    }
    let expr = indexes.static_affine_expr_for_value(&parts.index)?;

    let resolved_base = resolve_indexed_base_producer(ops, use_index, parts.base.clone());
    let base = address_value_mem(&resolved_base)?;
    let address_offset = parts.offset.checked_add(expr.displacement)?;
    let indexed_base = checked_offset_mem(&base, address_offset)?;
    let mut producer_ops = indexes
        .static_affine_producer_ops_for_value(&parts.index)?
        .clone();
    if resolved_base != parts.base
        && let MirValue::Def(MirDef::VTemp(temp)) = parts.base
        && let Some((producer_index, _)) = find_temp_producer(ops, use_index, temp)
    {
        producer_ops.insert(producer_index);
    }
    Some(CanonicalStaticAffineByteIndex {
        indexed_base,
        root: expr.root.clone(),
        producer_ops,
    })
}

pub(super) fn canonical_static_byte_index(
    ops: &[MirOp],
    use_index: usize,
    addr: &MirAddr,
    delayed_byte_indexes: &DelayedByteIndexPlan,
) -> Option<CanonicalStaticByteIndex> {
    let parts = indexed_addr_parts(addr)?;
    if parts.elem_size != 1 {
        return None;
    }

    let resolved_base = resolve_indexed_base_producer(ops, use_index, parts.base.clone());
    let base = address_value_mem(&resolved_base)?;
    let mut producer_ops = BTreeSet::new();
    if resolved_base != parts.base
        && let MirValue::Def(MirDef::VTemp(temp)) = parts.base
        && let Some((producer_index, _)) = find_temp_producer(ops, use_index, temp)
    {
        producer_ops.insert(producer_index);
    }

    let index_expr = if let Some(expr) = delayed_byte_indexes.expr_for_value(&parts.index) {
        producer_ops.extend(
            delayed_byte_indexes
                .producer_ops_for_value(&parts.index)
                .into_iter()
                .flatten()
                .copied(),
        );
        expr.clone()
    } else {
        DelayedByteIndexExpr::Value(resolve_indexed_byte_index_producer(
            ops,
            use_index,
            parts.index,
        ))
    };
    let (root, index_delta) = canonical_byte_index_expr(&index_expr)?;
    let address_offset = parts.offset.checked_add(u16::from(index_delta))?;
    let indexed_base = checked_offset_mem(&base, address_offset)?;
    Some(CanonicalStaticByteIndex {
        base,
        indexed_base,
        root,
        index_delta,
        producer_ops,
    })
}

fn checked_offset_mem(mem: &MirMem, delta: u16) -> Option<MirMem> {
    match mem {
        MirMem::Absolute(address) => Some(MirMem::Absolute(address.checked_add(delta)?)),
        MirMem::Static { id, offset } => Some(MirMem::Static {
            id: *id,
            offset: offset.checked_add(delta)?,
        }),
        MirMem::Global { id, offset } => Some(MirMem::Global {
            id: *id,
            offset: offset.checked_add(delta)?,
        }),
        MirMem::Local { id, offset } => Some(MirMem::Local {
            id: *id,
            offset: offset.checked_add(delta)?,
        }),
        MirMem::Param { id, offset } => Some(MirMem::Param {
            id: *id,
            offset: offset.checked_add(delta)?,
        }),
        MirMem::Spill { id, offset } => Some(MirMem::Spill {
            id: *id,
            offset: offset.checked_add(delta)?,
        }),
        MirMem::FixedZeroPage(slot) => Some(MirMem::FixedZeroPage(MirFixedZpSlot(
            slot.0.checked_add(u8::try_from(delta).ok()?)?,
        ))),
        // MirZpSlot identifies an allocated scalar home and has no structured
        // byte offset. Directly allocated locals remain Local/Param/Spill here.
        MirMem::ZeroPage(_) => (delta == 0).then(|| mem.clone()),
    }
}

fn canonical_byte_index_expr(expr: &DelayedByteIndexExpr) -> Option<(MirValue, u8)> {
    match expr {
        DelayedByteIndexExpr::Value(root @ MirValue::PointerCell(_)) => Some((root.clone(), 0)),
        DelayedByteIndexExpr::Binary {
            op: MirBinaryOp::Add,
            left,
            right: MirValue::ConstU8(delta),
            carry_in: None | Some(MirCarryIn::Clear),
        } => {
            let (root, prior_delta) = canonical_byte_index_expr(left)?;
            Some((root, prior_delta.checked_add(*delta)?))
        }
        _ => None,
    }
}

pub(super) fn guarded_static_indexed_byte_load(
    ops: &[MirOp],
    index: usize,
    indexes: &DelayedByteIndexPlan,
    layout: &MaterializeLayout,
) -> Option<GuardedStaticByteIndexCandidate> {
    let MirOp::Load {
        dst: dst @ MirDef::VTemp(_),
        src,
        width: MirWidth::Byte,
    } = ops.get(index)?
    else {
        return None;
    };
    let source = canonical_static_byte_index(ops, index, src, indexes)?;
    let delta = source.index_delta;
    let MirValue::PointerCell(mem) = &source.root else {
        return None;
    };
    if delta == 0 || source.producer_ops.is_empty() {
        return None;
    }

    // With no index wrap the effective addresses agree. An NMOS indexed
    // load can also read the final low byte on the original base page.
    // Require that page to be fixed and identical before and after folding.
    let folded = match &source.indexed_base {
        MirMem::Absolute(address) => *address,
        MirMem::Global { id, offset } if layout.mem_has_absolute_backing(&source.indexed_base) => {
            layout.global_address(*id)?.checked_add(*offset)?
        }
        _ => return None,
    };
    if (folded as u8) < delta {
        return None;
    }

    let mut replacement = Vec::new();
    materialize_index_to_y(source.root.clone(), &mut replacement);
    replacement.push(MirOp::Load {
        dst: dst.clone(),
        src: MirAddr::AbsoluteIndexedY {
            base: source.indexed_base,
        },
        width: MirWidth::Byte,
    });
    Some(GuardedStaticByteIndexCandidate {
        consumed: 1,
        replacement,
        producer_ops: source.producer_ops,
        required_upper_bound: ByteIndexUpperBound {
            mem: mem.clone(),
            max: u8::MAX - delta,
        },
    })
}

pub(super) fn adjacent_static_indexed_byte_copy_candidate(
    ops: &[MirOp],
    index: usize,
    delayed_byte_indexes: &DelayedByteIndexPlan,
) -> Option<GuardedStaticByteIndexCandidate> {
    let MirOp::Load {
        dst: load_dst,
        src,
        width: MirWidth::Byte,
    } = ops.get(index)?
    else {
        return None;
    };
    let MirOp::Store {
        dst,
        src: MirValue::Def(store_src),
        width: MirWidth::Byte,
    } = ops.get(index + 1)?
    else {
        return None;
    };
    if store_src != load_dst {
        return None;
    }

    let source = canonical_static_byte_index(ops, index, src, delayed_byte_indexes)?;
    let destination = canonical_static_byte_index(ops, index + 1, dst, delayed_byte_indexes)?;
    if source.base != destination.base
        || source.root != destination.root
        || source.index_delta.abs_diff(destination.index_delta) != 1
    {
        return None;
    }
    let MirValue::PointerCell(index_mem) = &source.root else {
        return None;
    };
    let max_delta = source.index_delta.max(destination.index_delta);
    let mut replacement = Vec::new();
    materialize_index_to_y(source.root.clone(), &mut replacement);
    replacement.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::AbsoluteIndexedY {
            base: source.indexed_base,
        },
        width: MirWidth::Byte,
    });
    replacement.push(MirOp::Store {
        dst: MirAddr::AbsoluteIndexedY {
            base: destination.indexed_base,
        },
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    let mut producer_ops = source.producer_ops;
    producer_ops.extend(destination.producer_ops);
    Some(GuardedStaticByteIndexCandidate {
        consumed: 2,
        replacement,
        producer_ops,
        required_upper_bound: ByteIndexUpperBound {
            mem: index_mem.clone(),
            max: u8::MAX - max_delta,
        },
    })
}

pub(super) fn materialize_delayed_byte_indexed_read(
    dst: MirDef,
    base: MirValue,
    index: &DelayedByteIndexExpr,
    offset: u16,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    if let Some(base) = address_value_mem(&base).map(|mem| offset_mem(&mem, offset)) {
        materialize_delayed_byte_index_to_y(index, out);
        out.push(MirOp::Load {
            dst,
            src: MirAddr::AbsoluteIndexedY { base },
            width: MirWidth::Byte,
        });
        return;
    }
    let fixed_zp = (offset == 0)
        .then(|| fixed_pointer_pair_from_value(&base, layout))
        .flatten();
    if fixed_zp.is_none() {
        materialize_byte_field_base(base, offset, layout, out);
    }
    materialize_delayed_byte_index_to_y(index, out);
    out.push(MirOp::Load {
        dst,
        src: MirAddr::FixedIndirectIndexedY {
            zp: fixed_zp.unwrap_or(MirFixedZpSlot(POINTER_SCRATCH_LO)),
        },
        width: MirWidth::Byte,
    });
}

pub(super) fn materialize_delayed_byte_indexed_write(
    base: MirValue,
    index: &DelayedByteIndexExpr,
    offset: u16,
    src: MirValue,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    if let Some(base) = address_value_mem(&base).map(|mem| offset_mem(&mem, offset)) {
        materialize_delayed_byte_index_to_y(index, out);
        let src = materialize_byte_value_to_a(src, out);
        out.push(MirOp::Store {
            dst: MirAddr::AbsoluteIndexedY { base },
            src,
            width: MirWidth::Byte,
        });
        return;
    }
    let fixed_zp = (offset == 0)
        .then(|| fixed_pointer_pair_from_value(&base, layout))
        .flatten();
    if fixed_zp.is_none() {
        materialize_byte_field_base(base, offset, layout, out);
    }
    materialize_delayed_byte_index_to_y(index, out);
    let src = materialize_byte_value_to_a(src, out);
    out.push(MirOp::Store {
        dst: MirAddr::FixedIndirectIndexedY {
            zp: fixed_zp.unwrap_or(MirFixedZpSlot(POINTER_SCRATCH_LO)),
        },
        src,
        width: MirWidth::Byte,
    });
}

// With an unrestricted byte index, any nonzero field offset must be
// applied to the base. Y then retains the full 0..255 index, including carry
// into the address high byte performed by the CPU's indirect-Y mode.
fn materialize_byte_field_base(
    base: MirValue,
    offset: u16,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    let window = crate::mir6502::analysis::address_uses::MirIndirectWindow::byte_index(
        offset,
        MirWidth::Byte,
        255,
    )
    .unwrap();
    if window.base_adjustment == 0 {
        materialize_base_address(base, DEFAULT_POINTER_PAIR, layout, out);
    } else {
    materialize_indexed_address_to_consumer(
        base,
        MirValue::ConstU16(window.base_adjustment),
        1,
        DEFAULT_POINTER_PAIR,
        layout,
        out,
    );
    }
}

pub(super) fn materialize_delayed_indexed_address_to_consumer(
    base: MirValue,
    index: &DelayedByteIndexExpr,
    elem_size: u16,
    consumer: MirAddressConsumer,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    let captured_index = MirValue::Def(MirDef::Reg(MirReg::A));
    if elem_size == 3
        && matches!(consumer, MirAddressConsumer::IndirectIndexedY(_))
        && crate::mir6502::ir::byte_triple_address_inputs(&base, &captured_index)
    {
        // The base is an immediate address, so evaluating the delayed byte
        // expression first cannot reorder any memory reads.
        materialize_delayed_byte_index_to_a(index, out);
        out.push(MirOp::MaterializeIndexedAddress {
            consumer,
            base,
            index: captured_index,
            scale: 3,
        });
        return;
    }
    materialize_base_address(base, consumer, layout, out);
    materialize_delayed_byte_index_to_a(index, out);
    out.push(MirOp::AdvanceAddress {
        consumer,
        index: MirValue::Def(MirDef::Reg(MirReg::A)),
        scale: elem_size.min(u8::MAX as u16) as u8,
    });
}

fn delayed_byte_index_candidate(
    op: &MirOp,
    producer_index: usize,
    candidates: &BTreeMap<MirTempId, DelayedByteIndexCandidate>,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
) -> Option<(MirTempId, DelayedByteIndexCandidate)> {
    match op {
        MirOp::Load {
            dst,
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } if delayed_index_mem_is_stable_source(mem) => {
            let temp = split_def_as_temp(dst)?;
            let mut temps = BTreeSet::new();
            temps.insert(temp);
            let mems = vec![mem.clone()];
            Some((
                temp,
                DelayedByteIndexCandidate {
                    producer_index,
                    expr: DelayedByteIndexExpr::Value(MirValue::PointerCell(mem.clone())),
                    temps,
                    mems,
                },
            ))
        }
        MirOp::LoadImm {
            dst,
            value,
            width: MirWidth::Byte,
        } if *value <= 0x00FF => {
            let temp = split_def_as_temp(dst)?;
            let mut temps = BTreeSet::new();
            temps.insert(temp);
            Some((
                temp,
                DelayedByteIndexCandidate {
                    producer_index,
                    expr: DelayedByteIndexExpr::Value(MirValue::ConstU8(*value as u8)),
                    temps,
                    mems: Vec::new(),
                },
            ))
        }
        MirOp::Move {
            dst,
            src,
            width: MirWidth::Byte,
        } => {
            let temp = split_def_as_temp(dst)?;
            let expr = delayed_stable_value(src)?;
            let mut temps = BTreeSet::new();
            temps.insert(temp);
            Some((
                temp,
                DelayedByteIndexCandidate {
                    producer_index,
                    expr: DelayedByteIndexExpr::Value(expr),
                    temps,
                    mems: delayed_value_mems(src),
                },
            ))
        }
        MirOp::Binary {
            op,
            dst,
            left,
            right,
            width: MirWidth::Byte,
            carry_in,
            carry_out: MirCarryOut::Ignore,
        } if delayed_byte_binary_op_is_supported(*op)
            && delayed_byte_binary_rhs_is_supported(*op, right)
            && !matches!(carry_in, Some(MirCarryIn::FromPrevious)) =>
        {
            let temp = split_def_as_temp(dst)?;
            let left = delayed_expr_from_value(left, candidates)?;
            let right = delayed_simple_value(right, candidates)?;
            let mut temps = BTreeSet::new();
            temps.insert(temp);
            temps.extend(left.temps.iter().copied());
            temps.extend(right.temps.iter().copied());
            let mut mems = left.mems;
            mems.extend(right.mems);
            Some((
                temp,
                DelayedByteIndexCandidate {
                    producer_index,
                    expr: DelayedByteIndexExpr::Binary {
                        op: *op,
                        left: Box::new(left.expr),
                        right: right.value,
                        carry_in: *carry_in,
                    },
                    temps,
                    mems,
                },
            ))
        }
        MirOp::Binary {
            op,
            dst,
            left,
            right,
            width: MirWidth::Word,
            carry_in,
            carry_out: MirCarryOut::Ignore,
        } if delayed_word_binary_preserves_byte_range(*op, right)
            && !matches!(carry_in, Some(MirCarryIn::FromPrevious)) =>
        {
            let temp = split_def_as_temp(dst)?;
            let left = delayed_byte_range_expr_from_value(left, candidates, temp_widths)?;
            let right = delayed_simple_value(right, candidates)?;
            let mut temps = BTreeSet::new();
            temps.insert(temp);
            temps.extend(left.temps.iter().copied());
            temps.extend(right.temps.iter().copied());
            let mut mems = left.mems;
            mems.extend(right.mems);
            Some((
                temp,
                DelayedByteIndexCandidate {
                    producer_index,
                    expr: DelayedByteIndexExpr::Binary {
                        op: *op,
                        left: Box::new(left.expr),
                        right: right.value,
                        carry_in: *carry_in,
                    },
                    temps,
                    mems,
                },
            ))
        }
        _ => None,
    }
}

fn static_affine_byte_index_candidate(
    op: &MirOp,
    producer_index: usize,
    candidates: &BTreeMap<MirTempId, StaticAffineByteIndexCandidate>,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
) -> Option<(MirTempId, StaticAffineByteIndexCandidate)> {
    match op {
        MirOp::Extend {
            dst,
            src,
            from_width: MirWidth::Byte,
            to_width: MirWidth::Word,
            signed: false,
        } => {
            let temp = split_def_as_temp(dst)?;
            let root = static_affine_byte_root(src, temp_widths)?;
            let mut temps = BTreeSet::new();
            temps.insert(temp);
            Some((
                temp,
                StaticAffineByteIndexCandidate {
                    producer_index,
                    expr: StaticAffineByteIndexExpr {
                        root,
                        displacement: 0,
                    },
                    temps,
                },
            ))
        }
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst,
            left,
            right,
            width: MirWidth::Word,
            carry_in: None | Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Ignore,
        } => {
            let temp = split_def_as_temp(dst)?;
            let (prior, delta) = static_affine_add_operands(left, right, candidates)?;
            let displacement = prior.expr.displacement.checked_add(delta)?;
            let mut temps = prior.temps.clone();
            temps.insert(temp);
            Some((
                temp,
                StaticAffineByteIndexCandidate {
                    producer_index,
                    expr: StaticAffineByteIndexExpr {
                        root: prior.expr.root.clone(),
                        displacement,
                    },
                    temps,
                },
            ))
        }
        _ => None,
    }
}

fn static_affine_byte_root(
    value: &MirValue,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
) -> Option<MirValue> {
    match value {
        MirValue::Def(MirDef::VTemp(id)) if temp_widths.get(id) == Some(&MirWidth::Byte) => {
            Some(MirValue::Def(MirDef::VTempByte { id: *id, byte: 0 }))
        }
        MirValue::Def(MirDef::VTempByte { byte: 0, .. }) | MirValue::ConstU8(_) => {
            Some(value.clone())
        }
        _ => None,
    }
}

fn static_affine_add_operands<'a>(
    left: &MirValue,
    right: &MirValue,
    candidates: &'a BTreeMap<MirTempId, StaticAffineByteIndexCandidate>,
) -> Option<(&'a StaticAffineByteIndexCandidate, u16)> {
    static_affine_candidate_and_constant(left, right, candidates)
        .or_else(|| static_affine_candidate_and_constant(right, left, candidates))
}

fn static_affine_candidate_and_constant<'a>(
    candidate_value: &MirValue,
    constant_value: &MirValue,
    candidates: &'a BTreeMap<MirTempId, StaticAffineByteIndexCandidate>,
) -> Option<(&'a StaticAffineByteIndexCandidate, u16)> {
    let MirValue::Def(MirDef::VTemp(temp)) = candidate_value else {
        return None;
    };
    Some((candidates.get(temp)?, constant_value_u16(constant_value)?))
}

fn static_affine_byte_index_candidate_is_safe(
    ops: &[MirOp],
    use_index: usize,
    candidate: &StaticAffineByteIndexCandidate,
    candidates: &BTreeMap<MirTempId, StaticAffineByteIndexCandidate>,
) -> bool {
    let producer_indices = candidate
        .temps
        .iter()
        .filter_map(|temp| {
            candidates
                .get(temp)
                .map(|candidate| candidate.producer_index)
        })
        .collect::<BTreeSet<_>>();
    let Some(first_producer) = producer_indices.iter().next().copied() else {
        return false;
    };
    if !can_delay_index_producers(ops, first_producer, use_index) {
        return false;
    }

    let mut allowed_users = producer_indices.clone();
    allowed_users.insert(use_index);
    candidate.temps.iter().all(|temp| {
        let Some(producer) = candidates.get(temp) else {
            return false;
        };
        ops.iter()
            .enumerate()
            .skip(producer.producer_index + 1)
            .filter(|(_, op)| op_uses_temp(op, *temp))
            .all(|(op_index, op)| {
                allowed_users.contains(&op_index) && !op_uses_temp_more_than_once(op, *temp)
            })
    })
}

#[derive(Debug, Clone)]
struct DelayedResolvedExpr {
    expr: DelayedByteIndexExpr,
    temps: BTreeSet<MirTempId>,
    mems: Vec<MirMem>,
}

#[derive(Debug, Clone)]
struct DelayedResolvedValue {
    value: MirValue,
    temps: BTreeSet<MirTempId>,
    mems: Vec<MirMem>,
}

fn delayed_expr_from_value(
    value: &MirValue,
    candidates: &BTreeMap<MirTempId, DelayedByteIndexCandidate>,
) -> Option<DelayedResolvedExpr> {
    if let MirValue::Def(MirDef::VTemp(temp)) = value {
        let candidate = candidates.get(temp)?;
        return Some(DelayedResolvedExpr {
            expr: candidate.expr.clone(),
            temps: candidate.temps.clone(),
            mems: candidate.mems.clone(),
        });
    }
    let value = delayed_stable_value(value)?;
    let mems = delayed_value_mems(&value);
    Some(DelayedResolvedExpr {
        expr: DelayedByteIndexExpr::Value(value),
        temps: BTreeSet::new(),
        mems,
    })
}

fn delayed_byte_range_expr_from_value(
    value: &MirValue,
    candidates: &BTreeMap<MirTempId, DelayedByteIndexCandidate>,
    temp_widths: &BTreeMap<MirTempId, MirWidth>,
) -> Option<DelayedResolvedExpr> {
    if let MirValue::Def(MirDef::VTemp(temp)) = value {
        if let Some(candidate) = candidates.get(temp) {
            return Some(DelayedResolvedExpr {
                expr: candidate.expr.clone(),
                temps: candidate.temps.clone(),
                mems: candidate.mems.clone(),
            });
        }
        if temp_widths.get(temp) == Some(&MirWidth::Byte) {
            return Some(DelayedResolvedExpr {
                expr: DelayedByteIndexExpr::Value(MirValue::Def(MirDef::VTempByte {
                    id: *temp,
                    byte: 0,
                })),
                temps: BTreeSet::new(),
                mems: Vec::new(),
            });
        }
        return None;
    }
    let value = delayed_stable_value(value)?;
    let mems = delayed_value_mems(&value);
    Some(DelayedResolvedExpr {
        expr: DelayedByteIndexExpr::Value(value),
        temps: BTreeSet::new(),
        mems,
    })
}

fn delayed_simple_value(
    value: &MirValue,
    candidates: &BTreeMap<MirTempId, DelayedByteIndexCandidate>,
) -> Option<DelayedResolvedValue> {
    if let MirValue::Def(MirDef::VTemp(temp)) = value {
        let candidate = candidates.get(temp)?;
        if let DelayedByteIndexExpr::Value(value) = &candidate.expr {
            return Some(DelayedResolvedValue {
                value: value.clone(),
                temps: candidate.temps.clone(),
                mems: candidate.mems.clone(),
            });
        }
        return None;
    }
    let value = delayed_stable_value(value)?;
    let mems = delayed_value_mems(&value);
    Some(DelayedResolvedValue {
        value,
        temps: BTreeSet::new(),
        mems,
    })
}

fn delayed_stable_value(value: &MirValue) -> Option<MirValue> {
    match value {
        MirValue::ConstU8(_)
        | MirValue::PointerCell(_)
        | MirValue::StorageAddrByte { .. }
        | MirValue::RoutineAddrByte { .. } => Some(value.clone()),
        MirValue::ConstU16(value) if *value <= 0x00FF => Some(MirValue::ConstU8(*value as u8)),
        _ => None,
    }
}

fn delayed_value_mems(value: &MirValue) -> Vec<MirMem> {
    let mut mems = Vec::new();
    match value {
        MirValue::PointerCell(mem) | MirValue::StorageAddrByte { mem, .. } => {
            mems.push(mem.clone());
        }
        MirValue::Word { lo, hi } => {
            mems.extend(delayed_value_mems(lo));
            mems.extend(delayed_value_mems(hi));
        }
        _ => {}
    }
    mems
}

fn indexed_addr_temp_index(op: &MirOp) -> Option<MirTempId> {
    let index = match op {
        MirOp::Load {
            src:
                MirAddr::ComputedIndex {
                    index,
                    elem_size: 1,
                    ..
                }
                | MirAddr::PointerIndex {
                    index,
                    elem_size: 1,
                    ..
                },
            width: MirWidth::Byte,
            ..
        }
        | MirOp::Load {
            src:
                MirAddr::ComputedIndex {
                    index,
                    elem_size: 2,
                    offset: 0,
                    ..
                }
                | MirAddr::PointerIndex {
                    index,
                    elem_size: 2,
                    offset: 0,
                    ..
                },
            width: MirWidth::Word,
            ..
        }
        | MirOp::Store {
            dst:
                MirAddr::ComputedIndex {
                    index,
                    elem_size: 1,
                    ..
                }
                | MirAddr::PointerIndex {
                    index,
                    elem_size: 1,
                    ..
                },
            width: MirWidth::Byte,
            ..
        } => index,
        _ => return None,
    };
    let MirValue::Def(MirDef::VTemp(temp)) = index else {
        return None;
    };
    Some(*temp)
}

fn delayed_byte_index_candidate_is_safe(
    ops: &[MirOp],
    use_index: usize,
    candidate: &DelayedByteIndexCandidate,
    candidates: &BTreeMap<MirTempId, DelayedByteIndexCandidate>,
) -> bool {
    let Some(first_producer) = candidate
        .temps
        .iter()
        .filter_map(|temp| {
            candidates
                .get(temp)
                .map(|candidate| candidate.producer_index)
        })
        .min()
    else {
        return false;
    };
    if !can_delay_index_producers(ops, first_producer, use_index) {
        return false;
    }

    let producer_indices = candidate
        .temps
        .iter()
        .filter_map(|temp| {
            candidates
                .get(temp)
                .map(|candidate| candidate.producer_index)
        })
        .collect::<BTreeSet<_>>();
    let mut allowed_users = producer_indices.clone();
    allowed_users.insert(use_index);

    for temp in &candidate.temps {
        let Some(producer) = candidates.get(temp) else {
            return false;
        };
        // A delayed expression is structurally single-owner: every local use
        // of its producer chain must belong to that expression and indexed
        // consumer. Terminator and successor uses are deliberately left to
        // the shared routine-wide definition/deadness proof.
        for (op_index, op) in ops.iter().enumerate().skip(producer.producer_index + 1) {
            if !op_uses_temp(op, *temp) {
                continue;
            }
            if !allowed_users.contains(&op_index) || op_uses_temp_more_than_once(op, *temp) {
                return false;
            }
        }
    }

    if ops[first_producer + 1..use_index]
        .iter()
        .any(op_uses_previous_carry)
    {
        return false;
    }
    candidate.mems.iter().all(|mem| {
        ops[first_producer + 1..use_index]
            .iter()
            .all(|op| !op_may_write_mem(op, mem))
    })
}

fn can_delay_index_producers(ops: &[MirOp], first_producer: usize, use_index: usize) -> bool {
    // Keep index evaluation on its original side of an ordered bus access.
    first_producer < use_index
        && !ops[first_producer + 1..use_index].iter().any(|op| {
            matches!(op, MirOp::ReadVolatileByte { .. } | MirOp::WriteVolatileByte { .. })
        })
}

fn delayed_byte_binary_op_is_supported(op: MirBinaryOp) -> bool {
    matches!(
        op,
        MirBinaryOp::Add
            | MirBinaryOp::Sub
            | MirBinaryOp::And
            | MirBinaryOp::Or
            | MirBinaryOp::Xor
            | MirBinaryOp::Rsh
    )
}

fn delayed_byte_binary_rhs_is_supported(op: MirBinaryOp, right: &MirValue) -> bool {
    op != MirBinaryOp::Rsh || matches!(delayed_stable_value(right), Some(MirValue::ConstU8(0..=8)))
}

fn delayed_word_binary_preserves_byte_range(op: MirBinaryOp, right: &MirValue) -> bool {
    match op {
        MirBinaryOp::And | MirBinaryOp::Or | MirBinaryOp::Xor => {
            delayed_stable_value(right).is_some()
        }
        MirBinaryOp::Rsh => matches!(delayed_stable_value(right), Some(MirValue::ConstU8(0..=8))),
        _ => false,
    }
}

fn delayed_index_mem_is_stable_source(mem: &MirMem) -> bool {
    !matches!(
        mem,
        MirMem::Spill { .. } | MirMem::ZeroPage(_) | MirMem::FixedZeroPage(_)
    )
}

fn materialize_delayed_byte_index_to_y(index: &DelayedByteIndexExpr, out: &mut Vec<MirOp>) {
    match index {
        DelayedByteIndexExpr::Value(value) => materialize_index_to_y(value.clone(), out),
        DelayedByteIndexExpr::Binary { .. } => {
            materialize_delayed_byte_index_to_a(index, out);
            out.push(MirOp::Move {
                dst: MirDef::Reg(MirReg::Y),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            });
        }
    }
}

fn materialize_delayed_byte_index_to_a(index: &DelayedByteIndexExpr, out: &mut Vec<MirOp>) {
    match index {
        DelayedByteIndexExpr::Value(value) => materialize_byte_value_to_a_reg(value.clone(), out),
        DelayedByteIndexExpr::Binary {
            op,
            left,
            right,
            carry_in,
        } => {
            materialize_delayed_byte_index_to_a(left, out);
            out.push(MirOp::Binary {
                op: *op,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: right.clone(),
                width: MirWidth::Byte,
                carry_in: normalized_byte_carry_in(*op, *carry_in),
                carry_out: MirCarryOut::Ignore,
            });
        }
    }
}

fn materialize_byte_value_to_a_reg(value: MirValue, out: &mut Vec<MirOp>) {
    match value {
        MirValue::ConstU8(value) => out.push(MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: u16::from(value),
            width: MirWidth::Byte,
        }),
        MirValue::PointerCell(mem) => out.push(MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        }),
        other => out.push(MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: other,
            width: MirWidth::Byte,
        }),
    }
}

fn normalized_byte_carry_in(op: MirBinaryOp, carry_in: Option<MirCarryIn>) -> Option<MirCarryIn> {
    match (op, carry_in) {
        (MirBinaryOp::Add, None) => Some(MirCarryIn::Clear),
        (MirBinaryOp::Sub, None) => Some(MirCarryIn::Set),
        _ => carry_in,
    }
}

/// Select both effective addresses before introducing pointer scratch.  Keep
/// the index definitions in place, including any wrapping byte arithmetic.
pub(super) fn static_byte_copy(
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
    widths: &BTreeMap<MirTempId, MirWidth>,
) -> Option<IndexRewriteCandidate> {
    let [
        MirOp::Load {
            dst: value @ MirDef::VTemp(_),
            src,
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst,
            src: MirValue::Def(stored),
            width: MirWidth::Byte,
        },
    ] = ops.get(index..index + 2)?
    else {
        return None;
    };
    if value != stored {
        return None;
    }
    let operand = |addr: &MirAddr| {
        let parts = indexed_addr_parts(addr)?;
        if parts.elem_size != 1 {
            return None;
        }
        let base = checked_offset_mem(&address_value_mem(&parts.base)?, parts.offset)?;
        layout.byte_array_address(&base)?;
        let (parts, _) = narrow_known_byte_index(parts, widths);
        // Both indices must already exist before the load, including the
        // destination's index. Leave uncaptured memory inputs in place.
        match parts.index {
            MirValue::Def(MirDef::VTempByte { id, .. }) if *value != MirDef::VTemp(id) => {
                Some((base, parts.index))
            }
            MirValue::ConstU8(_) => Some((base, parts.index)),
            _ => None,
        }
    };
    let (to, dest_index) = operand(dst)?;
    let (from, source_index) = operand(src)?;
    let shared = dest_index == source_index;
    let mut replacement = Vec::new();
    materialize_index_to_y(dest_index, &mut replacement);
    let src = if shared {
        MirAddr::AbsoluteIndexedY { base: from }
    } else {
        materialize_index_to_register(source_index, MirReg::X, &mut replacement);
        MirAddr::AbsoluteIndexedX { base: from }
    };
    replacement.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src,
        width: MirWidth::Byte,
    });
    replacement.push(MirOp::Store {
        dst: MirAddr::AbsoluteIndexedY { base: to },
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    Some(IndexRewriteCandidate {
        start: index,
        consumed: 2,
        replacement,
        stat: if shared {
            "static-shared-index-copy"
        } else {
            "static-distinct-index-copy"
        },
        observations: Vec::new(),
        family_priority: 96,
        required_upper_bound: None,
    })
}

pub(super) fn try_fuse_indexed_byte_copy(
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
    delayed_byte_indexes: &DelayedByteIndexPlan,
    out: &mut Vec<MirOp>,
) -> usize {
    let same_base =
        try_fuse_same_base_indexed_byte_copy(ops, index, layout, delayed_byte_indexes, out);
    if same_base > 0 {
        return same_base;
    }

    let Some(MirOp::Load {
        dst: load_dst,
        src,
        width: MirWidth::Byte,
    }) = ops.get(index)
    else {
        return 0;
    };
    let Some(mut src_parts) = indexed_addr_parts(src) else {
        return 0;
    };
    let Some(MirOp::Store {
        dst,
        src: MirValue::Def(store_src),
        width: MirWidth::Byte,
    }) = ops.get(index + 1)
    else {
        return 0;
    };
    if store_src != load_dst {
        return 0;
    }
    let Some(mut dst_parts) = indexed_addr_parts(dst) else {
        return 0;
    };
    if src_parts.offset > u16::from(u8::MAX) || dst_parts.offset > u16::from(u8::MAX) {
        return 0;
    }

    // Address materialization uses A as its arithmetic accumulator. When
    // copy propagation has placed a shared source/destination index in A,
    // materializing the first pointer destroys the index needed by the
    // second pointer. Preserve that shared index in Y before either address
    // is built. Y is already scratch for the eventual indirect accesses.
    if src_parts.index == MirValue::Def(MirDef::Reg(MirReg::A))
        && dst_parts.index == src_parts.index
    {
        out.push(MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        });
        src_parts.index = MirValue::Def(MirDef::Reg(MirReg::Y));
        dst_parts.index = MirValue::Def(MirDef::Reg(MirReg::Y));
    }

    materialize_indexed_address_for_consumer(
        dst_parts.clone(),
        DEST_POINTER_PAIR,
        layout,
        Some(delayed_byte_indexes),
        out,
    );
    // A static byte source does not need its own indirect pointer. Keep the
    // same destination-before-source preparation order, but reuse ordinary
    // absolute indexed-Y selection instead of expanding table+index in A.
    // Virtual indexes remain live across destination preparation; explicit
    // register inputs retain the existing generic path below.
    if materialize_static_byte_copy_source(
        ops,
        index,
        &src_parts,
        delayed_byte_indexes,
        layout,
        out,
    ) {
        out.push(MirOp::StoreIndirect {
            consumer: DEST_POINTER_PAIR,
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            offset: dst_parts.offset,
        });
        return 2;
    }
    materialize_indexed_address_for_consumer(
        src_parts.clone(),
        DEFAULT_POINTER_PAIR,
        layout,
        Some(delayed_byte_indexes),
        out,
    );
    out.push(MirOp::LoadIndirect {
        consumer: DEFAULT_POINTER_PAIR,
        dst: MirDef::Reg(MirReg::A),
        offset: src_parts.offset,
    });
    out.push(MirOp::StoreIndirect {
        consumer: DEST_POINTER_PAIR,
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        offset: dst_parts.offset,
    });
    2
}

fn materialize_static_byte_copy_source(
    ops: &[MirOp],
    index: usize,
    source: &IndexedAddrParts,
    delayed: &DelayedByteIndexPlan,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) -> bool {
    if source.elem_size != 1 || matches!(source.index, MirValue::Def(MirDef::Reg(_))) {
        return false;
    }
    let base = resolve_indexed_base_producer(ops, index, source.base.clone());
    if address_value_mem(&base).is_none() {
        return false;
    }
    if let Some(expr) = delayed.expr_for_value(&source.index) {
        // Preserve byte arithmetic (and its wrapping), rather than folding a
        // delayed addition into the table address without a range proof.
        materialize_delayed_byte_indexed_read(
            MirDef::Reg(MirReg::A),
            base,
            expr,
            source.offset,
            layout,
            out,
        );
        return true;
    }
    let (source, _) = narrow_known_byte_index(source.clone(), &collect_temp_widths(ops));
    materialize_direct_byte_indexed_read(
        MirDef::Reg(MirReg::A),
        &base,
        source.index,
        source.offset,
        out,
    )
}

/// Copies one byte between two indexes of the same pointer-backed array while
/// retaining a single base pointer. Both effective indexes must fit directly
/// in Y; the destination index must also be materializable without clobbering
/// the byte held in A after the source load.
pub(super) fn try_fuse_same_base_indexed_byte_copy(
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
    delayed_byte_indexes: &DelayedByteIndexPlan,
    out: &mut Vec<MirOp>,
) -> usize {
    let Some(MirOp::Load {
        dst: load_dst,
        src,
        width: MirWidth::Byte,
    }) = ops.get(index)
    else {
        return 0;
    };
    let Some(src_parts) = indexed_addr_parts(src) else {
        return 0;
    };
    let Some(MirOp::Store {
        dst,
        src: MirValue::Def(store_src),
        width: MirWidth::Byte,
    }) = ops.get(index + 1)
    else {
        return 0;
    };
    if store_src != load_dst {
        return 0;
    }
    let Some(dst_parts) = indexed_addr_parts(dst) else {
        return 0;
    };

    // Keeping the unadjusted base in one pointer pair is exact only while both
    // byte indexes are interpreted as unsigned Y displacements. Non-zero
    // address offsets would require a separate no-wrap proof.
    if src_parts.base != dst_parts.base
        || src_parts.elem_size != 1
        || dst_parts.elem_size != 1
        || src_parts.offset != 0
        || dst_parts.offset != 0
        || address_value_mem(&src_parts.base).is_some()
        || !same_base_pointer_is_reusable(&src_parts.base, layout)
        || !same_base_source_index_is_eligible(&src_parts.index, delayed_byte_indexes)
        || !same_base_destination_index_is_eligible(&dst_parts.index, delayed_byte_indexes)
    {
        return 0;
    }

    let pointer_slot = fixed_pointer_pair_from_value(&src_parts.base, layout);
    if pointer_slot.is_none() {
        materialize_base_address(src_parts.base, DEFAULT_POINTER_PAIR, layout, out);
    }
    let pointer_slot = pointer_slot.unwrap_or(MirFixedZpSlot(POINTER_SCRATCH_LO));

    materialize_same_base_index_to_y(&src_parts.index, delayed_byte_indexes, out);
    out.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::FixedIndirectIndexedY { zp: pointer_slot },
        width: MirWidth::Byte,
    });
    materialize_same_base_index_to_y(&dst_parts.index, delayed_byte_indexes, out);
    out.push(MirOp::Store {
        dst: MirAddr::FixedIndirectIndexedY { zp: pointer_slot },
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    2
}

fn same_base_pointer_is_reusable(value: &MirValue, layout: &MaterializeLayout) -> bool {
    match value {
        MirValue::Word { lo, hi } => {
            same_base_pointer_is_reusable(lo, layout) && same_base_pointer_is_reusable(hi, layout)
        }
        MirValue::PointerCell(mem) => layout.mem_allows_pure_read_reordering(mem),
        MirValue::Def(MirDef::VTemp(_) | MirDef::VTempByte { .. })
        | MirValue::ConstU8(_)
        | MirValue::ConstU16(_)
        | MirValue::StaticAddr(_)
        | MirValue::GlobalAddr(_)
        | MirValue::RoutineAddr(_)
        | MirValue::RoutineAddrByte { .. }
        | MirValue::StorageAddrByte { .. } => true,
        MirValue::Def(MirDef::Reg(_)) => false,
    }
}

fn same_base_source_index_is_eligible(
    index: &MirValue,
    delayed_byte_indexes: &DelayedByteIndexPlan,
) -> bool {
    delayed_byte_indexes.expr_for_value(index).is_some()
        || (index_value_is_byte_sized(index)
            && !matches!(index, MirValue::Def(MirDef::Reg(MirReg::A))))
}

fn same_base_destination_index_is_eligible(
    index: &MirValue,
    delayed_byte_indexes: &DelayedByteIndexPlan,
) -> bool {
    match delayed_byte_indexes.expr_for_value(index) {
        Some(DelayedByteIndexExpr::Value(value)) => {
            !matches!(value, MirValue::Def(MirDef::Reg(MirReg::A)))
        }
        Some(DelayedByteIndexExpr::Binary { .. }) => false,
        None => {
            index_value_is_byte_sized(index)
                && !matches!(index, MirValue::Def(MirDef::Reg(MirReg::A)))
        }
    }
}

fn materialize_same_base_index_to_y(
    index: &MirValue,
    delayed_byte_indexes: &DelayedByteIndexPlan,
    out: &mut Vec<MirOp>,
) {
    if let Some(index) = delayed_byte_indexes.expr_for_value(index) {
        materialize_delayed_byte_index_to_y(index, out);
    } else {
        materialize_index_to_y(index.clone(), out);
    }
}

pub(super) fn materialize_indexed_address_for_consumer(
    parts: IndexedAddrParts,
    consumer: MirAddressConsumer,
    layout: &MaterializeLayout,
    delayed_byte_indexes: Option<&DelayedByteIndexPlan>,
    out: &mut Vec<MirOp>,
) -> bool {
    if let Some(delayed) = delayed_byte_indexes.and_then(|plan| plan.expr_for_value(&parts.index)) {
        materialize_delayed_indexed_address_to_consumer(
            parts.base,
            delayed,
            parts.elem_size,
            consumer,
            layout,
            out,
        );
        true
    } else {
        materialize_indexed_address_to_consumer(
            parts.base,
            parts.index,
            parts.elem_size,
            consumer,
            layout,
            out,
        );
        false
    }
}

pub(super) fn indexed_addr_has_delayed_index(
    parts: &IndexedAddrParts,
    delayed_byte_indexes: &DelayedByteIndexPlan,
) -> bool {
    delayed_byte_indexes.expr_for_value(&parts.index).is_some()
}

pub(super) fn try_fuse_indexed_word_copy(
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) -> usize {
    // Delayed byte-index producers are currently only skipped for byte-width,
    // elem-size-1 accesses. If that plan grows to cover word copies or wider
    // element sizes, this fused path must rematerialize delayed indexes too.
    let Some(MirOp::Load {
        dst: load_dst,
        src,
        width: MirWidth::Word,
    }) = ops.get(index)
    else {
        return 0;
    };
    let Some((src_base, src_index, src_elem_size, src_offset)) =
        indexed_addr_parts_resolved_for_copy(ops, index, src)
    else {
        return 0;
    };
    let Some(MirOp::Store {
        dst,
        src: MirValue::Def(store_src),
        width: MirWidth::Word,
    }) = ops.get(index + 1)
    else {
        return 0;
    };
    if store_src != load_dst {
        return 0;
    }
    let Some((dst_base, dst_index, dst_elem_size, dst_offset)) =
        indexed_addr_parts_resolved_for_copy(ops, index + 1, dst)
    else {
        return 0;
    };

    // Both lanes must fit before selecting a paired indirect copy.
    if src_offset >= u16::from(u8::MAX) || dst_offset >= u16::from(u8::MAX) {
        return 0;
    }

    // This fusion keeps the destination in $AE/$AF while constructing the
    // source in $AC/$AD. General constant-stride address expansion uses
    // $AE/$AF as its index scratch, so neither address may need that path.
    // The ordinary load-then-store materializer stages the word and computes
    // one address at a time, retaining the general constant-scale selector.
    if !matches!(src_elem_size, 1 | 2) || !matches!(dst_elem_size, 1 | 2) {
        return 0;
    }

    let use_scaled_y = src_elem_size == 2
        && dst_elem_size == 2
        && src_offset == 0
        && dst_offset == 0
        && src_index == dst_index
        && index_value_is_byte_sized(&src_index)
        && scaled_y_posthome_base_is_eligible(&src_base, layout)
        && scaled_y_posthome_base_is_eligible(&dst_base, layout);
    let destination_consumer = if use_scaled_y {
        INDEX_SCALED_Y_POINTER_PAIR
    } else {
        INDEX_POINTER_PAIR
    };
    let source_consumer = if use_scaled_y {
        DEFAULT_SCALED_Y_POINTER_PAIR
    } else {
        DEFAULT_POINTER_PAIR
    };

    materialize_indexed_address_to_consumer(
        dst_base,
        dst_index,
        dst_elem_size,
        destination_consumer,
        layout,
        out,
    );
    let dst_offset =
        materialize_wide_indirect_offset(destination_consumer, dst_offset, MirWidth::Word, out);
    materialize_indexed_address_to_consumer(
        src_base,
        src_index,
        src_elem_size,
        source_consumer,
        layout,
        out,
    );
    let src_offset =
        materialize_wide_indirect_offset(source_consumer, src_offset, MirWidth::Word, out);
    out.push(MirOp::LoadIndirect {
        consumer: source_consumer,
        dst: MirDef::Reg(MirReg::A),
        offset: src_offset,
    });
    out.push(MirOp::StoreIndirect {
        consumer: destination_consumer,
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        offset: dst_offset,
    });
    out.push(MirOp::LoadIndirect {
        consumer: source_consumer,
        dst: MirDef::Reg(MirReg::A),
        offset: src_offset.saturating_add(1),
    });
    out.push(MirOp::StoreIndirect {
        consumer: destination_consumer,
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        offset: dst_offset.saturating_add(1),
    });
    2
}

pub(super) fn try_fuse_indexed_to_indirect_word_copy(
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) -> usize {
    let Some(MirOp::Load {
        dst: load_dst,
        src,
        width: MirWidth::Word,
    }) = ops.get(index)
    else {
        return 0;
    };
    let Some((src_base, src_index, src_elem_size, src_offset)) =
        indexed_addr_parts_resolved_for_copy(ops, index, src)
    else {
        return 0;
    };
    let Some(MirOp::Store {
        dst: MirAddr::Deref {
            ptr: dst_ptr,
            offset: dst_offset,
        },
        src: MirValue::Def(store_src),
        width: MirWidth::Word,
    }) = ops.get(index + 1)
    else {
        return 0;
    };
    if store_src != load_dst {
        return 0;
    }
    let dst_ptr = resolve_indexed_base_producer(ops, index + 1, dst_ptr.clone());
    let use_scaled_y = src_elem_size == 2
        && src_offset <= u16::from(u8::MAX - 1)
        && *dst_offset <= u16::from(u8::MAX - 1)
        && index_value_is_byte_sized(&src_index)
        && scaled_y_posthome_base_is_eligible(&src_base, layout)
        && !value_uses_temp(&dst_ptr);
    if !use_scaled_y {
        return 0;
    }

    out.push(MirOp::MaterializeAddress {
        consumer: DEST_POINTER_PAIR,
        value: dst_ptr,
    });
    materialize_indexed_address_to_consumer(
        src_base,
        src_index,
        src_elem_size,
        DEFAULT_SCALED_Y_POINTER_PAIR,
        layout,
        out,
    );
    out.push(MirOp::CopyIndirectWord {
        source: DEFAULT_SCALED_Y_POINTER_PAIR,
        destination: DEST_POINTER_PAIR,
        source_offset: src_offset,
        destination_offset: *dst_offset,
    });
    2
}

pub(super) fn try_fuse_indirect_to_indexed_word_copy(
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) -> usize {
    let Some(MirOp::Load {
        dst: load_dst,
        src:
            MirAddr::Deref {
                ptr: source_ptr,
                offset: source_offset,
            },
        width: MirWidth::Word,
    }) = ops.get(index)
    else {
        return 0;
    };
    let Some(MirOp::Store {
        dst,
        src: MirValue::Def(store_src),
        width: MirWidth::Word,
    }) = ops.get(index + 1)
    else {
        return 0;
    };
    if store_src != load_dst {
        return 0;
    }
    let Some((destination_base, destination_index, destination_elem_size, destination_offset)) =
        indexed_addr_parts_resolved_for_copy(ops, index + 1, dst)
    else {
        return 0;
    };
    let source_ptr = resolve_indexed_base_producer(ops, index, source_ptr.clone());
    let eligible = destination_elem_size == 2
        && *source_offset <= u16::from(u8::MAX - 1)
        && destination_offset <= u16::from(u8::MAX - 1)
        && index_value_is_byte_sized(&destination_index)
        && scaled_y_posthome_base_is_eligible(&destination_base, layout)
        && !value_uses_temp(&source_ptr);
    if !eligible {
        return 0;
    }

    materialize_indexed_address_to_consumer(
        destination_base,
        destination_index,
        destination_elem_size,
        DEST_POINTER_PAIR,
        layout,
        out,
    );
    out.push(MirOp::MaterializeAddress {
        consumer: DEFAULT_POINTER_PAIR,
        value: source_ptr,
    });
    out.push(MirOp::CopyIndirectWord {
        source: DEFAULT_POINTER_PAIR,
        destination: DEST_POINTER_PAIR,
        source_offset: *source_offset,
        destination_offset,
    });
    2
}

pub(super) fn try_fuse_private_indirect_word_copy(
    ops: &[MirOp],
    index: usize,
    _layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) -> usize {
    let Some(MirOp::Load {
        dst: load_dst,
        src,
        width: MirWidth::Word,
    }) = ops.get(index)
    else {
        return 0;
    };
    let Some((source_ptr, source_offset)) = indirect_pointer_parts(src) else {
        return 0;
    };
    let Some(MirOp::Store {
        dst,
        src: MirValue::Def(store_src),
        width: MirWidth::Word,
    }) = ops.get(index + 1)
    else {
        return 0;
    };
    let Some((destination_ptr, destination_offset)) = indirect_pointer_parts(dst) else {
        return 0;
    };
    if store_src != load_dst
        || source_offset > u16::from(u8::MAX - 1)
        || destination_offset > u16::from(u8::MAX - 1)
    {
        return 0;
    }

    let source_ptr = resolve_indexed_base_producer(ops, index, source_ptr);
    let destination_ptr = resolve_indexed_base_producer(ops, index + 1, destination_ptr);
    if !private_pointer_value_is_rematerializable(&source_ptr)
        || !private_pointer_value_is_rematerializable(&destination_ptr)
    {
        return 0;
    }

    out.push(MirOp::MaterializeAddress {
        consumer: DEST_POINTER_PAIR,
        value: destination_ptr,
    });
    out.push(MirOp::MaterializeAddress {
        consumer: DEFAULT_POINTER_PAIR,
        value: source_ptr,
    });
    out.push(MirOp::CopyIndirectWord {
        source: DEFAULT_POINTER_PAIR,
        destination: DEST_POINTER_PAIR,
        source_offset,
        destination_offset,
    });
    2
}

fn indirect_pointer_parts(addr: &MirAddr) -> Option<(MirValue, u16)> {
    match addr {
        MirAddr::PointerCell { ptr, offset } => Some((pointer_value_from_mem(ptr), *offset)),
        MirAddr::Deref { ptr, offset } => Some((ptr.clone(), *offset)),
        _ => None,
    }
}

fn private_pointer_value_is_rematerializable(value: &MirValue) -> bool {
    let MirValue::Word { lo, hi } = value else {
        return false;
    };
    let (MirValue::PointerCell(lo), MirValue::PointerCell(hi)) = (lo.as_ref(), hi.as_ref()) else {
        return false;
    };
    matches!(lo, MirMem::Local { .. } | MirMem::Param { .. }) && *hi == offset_mem(lo, 1)
}

pub(super) fn indexed_addr_parts(addr: &MirAddr) -> Option<IndexedAddrParts> {
    match addr {
        MirAddr::ComputedIndex {
            base,
            index,
            elem_size,
            offset,
        } => Some(IndexedAddrParts {
            base: base.clone(),
            index: index.clone(),
            elem_size: *elem_size,
            offset: *offset,
        }),
        MirAddr::PointerIndex {
            ptr,
            index,
            elem_size,
            offset,
        } => Some(IndexedAddrParts {
            base: pointer_value_from_mem(ptr),
            index: index.clone(),
            elem_size: *elem_size,
            offset: *offset,
        }),
        _ => None,
    }
}

pub(super) fn try_fuse_indexed_byte_inc_dec_update(
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) -> usize {
    let Some(MirOp::Load {
        dst: load_dst,
        src: load_addr @ MirAddr::ComputedIndex { .. },
        width: MirWidth::Byte,
    }) = ops.get(index)
    else {
        return 0;
    };
    let Some(parts) = indexed_addr_parts(load_addr) else {
        return 0;
    };
    if parts.elem_size != 1 || parts.offset != 0 {
        return 0;
    }
    let Some(base) = address_value_mem(&parts.base) else {
        return 0;
    };
    if !layout.mem_allows_direct_indexed_update(&base) {
        return 0;
    }
    let Some(MirOp::Binary {
        op,
        dst: result_dst,
        left: MirValue::Def(binary_left),
        right: MirValue::ConstU8(1),
        width: MirWidth::Byte,
        carry_in,
        carry_out: MirCarryOut::Ignore,
    }) = ops.get(index + 1)
    else {
        return 0;
    };
    if binary_left != load_dst
        || !matches!(
            (op, carry_in),
            (MirBinaryOp::Add, None | Some(MirCarryIn::Clear))
                | (MirBinaryOp::Sub, None | Some(MirCarryIn::Set))
        )
    {
        return 0;
    }
    let Some(MirOp::Store {
        dst: store_addr,
        src: MirValue::Def(store_src),
        width: MirWidth::Byte,
    }) = ops.get(index + 2)
    else {
        return 0;
    };
    if store_addr != load_addr || store_src != result_dst {
        return 0;
    }

    out.push(MirOp::Move {
        dst: MirDef::Reg(MirReg::X),
        src: parts.index,
        width: MirWidth::Byte,
    });
    let indexed = MirAddr::AbsoluteIndexedX { base };
    out.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: indexed.clone(),
        width: MirWidth::Byte,
    });
    out.push(MirOp::Binary {
        op: *op,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::ConstU8(1),
        width: MirWidth::Byte,
        carry_in: *carry_in,
        carry_out: MirCarryOut::Ignore,
    });
    out.push(MirOp::Store {
        dst: indexed,
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    3
}

fn indexed_addr_parts_resolved_for_copy(
    ops: &[MirOp],
    use_index: usize,
    addr: &MirAddr,
) -> Option<(MirValue, MirValue, u16, u16)> {
    let parts = indexed_addr_parts(addr)?;
    Some((
        resolve_indexed_base_producer(ops, use_index, parts.base),
        resolve_indexed_byte_index_producer(ops, use_index, parts.index),
        parts.elem_size,
        parts.offset,
    ))
}

pub(super) fn indexed_word_copy_rematerialized_producer_ops(
    ops: &[MirOp],
    index: usize,
) -> BTreeSet<usize> {
    let mut producers = [index, index.saturating_add(1)]
        .into_iter()
        .filter_map(|use_index| match ops.get(use_index) {
            Some(MirOp::Load { src, .. }) | Some(MirOp::Store { dst: src, .. }) => {
                indexed_addr_parts(src).map(|parts| (use_index, parts))
            }
            _ => None,
        })
        .flat_map(|(use_index, parts)| {
            let base = resolve_indexed_base_producer(ops, use_index, parts.base.clone());
            let index = resolve_indexed_byte_index_producer(ops, use_index, parts.index.clone());
            [(parts.base, base), (parts.index, index)]
                .into_iter()
                .filter_map(move |(original, resolved)| {
                    if original == resolved {
                        return None;
                    }
                    let MirValue::Def(MirDef::VTemp(temp)) = original else {
                        return None;
                    };
                    find_temp_producer(ops, use_index, temp)
                        .map(|(producer_index, _)| producer_index)
                })
        })
        .collect::<BTreeSet<_>>();
    for use_index in [index, index.saturating_add(1)] {
        let pointer = match ops.get(use_index) {
            Some(MirOp::Load {
                src: MirAddr::Deref { ptr, .. },
                ..
            })
            | Some(MirOp::Store {
                dst: MirAddr::Deref { ptr, .. },
                ..
            }) => ptr,
            _ => continue,
        };
        let resolved = resolve_indexed_base_producer(ops, use_index, pointer.clone());
        if resolved != *pointer
            && let MirValue::Def(MirDef::VTemp(temp)) = pointer
            && let Some((producer_index, _)) = find_temp_producer(ops, use_index, *temp)
        {
            producers.insert(producer_index);
        }
    }
    producers
}

pub(super) fn resolve_indexed_base_producer(
    ops: &[MirOp],
    use_index: usize,
    value: MirValue,
) -> MirValue {
    let MirValue::Def(MirDef::VTemp(temp)) = value else {
        return value;
    };
    let Some((producer_index, producer)) = find_temp_producer(ops, use_index, temp) else {
        return MirValue::Def(MirDef::VTemp(temp));
    };
    match producer {
        MirOp::Load {
            src: MirAddr::Direct(mem),
            width: MirWidth::Word,
            ..
        } if indexed_producer_mem_is_stable_source(mem)
            && mem_is_stable_until(ops, producer_index + 1, use_index, mem)
            && mem_is_stable_until(ops, producer_index + 1, use_index, &offset_mem(mem, 1)) =>
        {
            pointer_value_from_mem(mem)
        }
        MirOp::LeaAddr {
            target,
            width: MirWidth::Word,
            ..
        } => storage_address_value(target),
        _ => MirValue::Def(MirDef::VTemp(temp)),
    }
}

fn resolve_indexed_byte_index_producer(
    ops: &[MirOp],
    use_index: usize,
    value: MirValue,
) -> MirValue {
    let MirValue::Def(MirDef::VTemp(temp)) = value else {
        return value;
    };
    let Some((producer_index, producer)) = find_temp_producer(ops, use_index, temp) else {
        return MirValue::Def(MirDef::VTemp(temp));
    };
    match producer {
        MirOp::Load {
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
            ..
        } if indexed_producer_mem_is_stable_source(mem)
            && mem_is_stable_until(ops, producer_index + 1, use_index, mem) =>
        {
            MirValue::PointerCell(mem.clone())
        }
        MirOp::LoadImm {
            value,
            width: MirWidth::Byte,
            ..
        } if *value <= 0x00FF => MirValue::ConstU8(*value as u8),
        _ => MirValue::Def(MirDef::VTemp(temp)),
    }
}

fn find_temp_producer(ops: &[MirOp], use_index: usize, temp: MirTempId) -> Option<(usize, &MirOp)> {
    ops[..use_index]
        .iter()
        .enumerate()
        .rev()
        .find(|(_, op)| op_def(op).and_then(split_def_as_temp) == Some(temp))
}

fn mem_is_stable_until(ops: &[MirOp], start: usize, end: usize, mem: &MirMem) -> bool {
    // A call's ABI effects do not summarize the body of a user routine.
    // Keep the captured base across calls and opaque execution boundaries.
    ops[start..end].iter().all(|op| {
        !matches!(
            op,
            MirOp::Call { .. } | MirOp::MachineBlock { .. } | MirOp::ReadVolatileByte { .. } | MirOp::WriteVolatileByte { .. } | MirOp::Barrier { .. }
        ) && !op_may_write_mem(op, mem)
    })
}

fn indexed_producer_mem_is_stable_source(mem: &MirMem) -> bool {
    !matches!(mem, MirMem::Spill { .. } | MirMem::ZeroPage(_))
}

pub(in crate::mir6502) fn discover_indexed_base_pointer_staging(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for materialize_index in 0..block.ops.len() {
            let Some((consumer, base_lo, base_hi)) =
                materialize_indexed_base_pointer_cells(&block.ops[materialize_index])
            else {
                continue;
            };
            if !materialized_pointer_has_word_store_consumers(
                &block.ops,
                materialize_index,
                consumer,
            ) {
                continue;
            }
            let Some(staging) = indexed_base_pointer_staging_shape_at(
                &block.ops,
                materialize_index,
                &base_lo,
                &base_hi,
            ) else {
                continue;
            };
            let start = staging.lo_load_index;
            let remove = BTreeSet::from([
                staging.lo_load_index,
                staging.lo_store_index,
                staging.hi_load_index,
                staging.hi_store_index,
            ]);
            let mut replacement = Vec::new();
            for index in start..=materialize_index {
                if remove.contains(&index) {
                    continue;
                }
                let mut op = block.ops[index].clone();
                if index == materialize_index
                    && let MirOp::MaterializeIndexedAddress { base, .. } = &mut op
                {
                    *base = pointer_value_from_mem(&staging.source_lo);
                }
                replacement.push(op);
            }
            if let Some(plan) = structural_plan(
                routine,
                context,
                block.id,
                start..materialize_index + 1,
                replacement,
                MirExitStateChange::default(),
                "indexed-base-pointer-staging",
                0,
            ) {
                plans.push(plan);
            }
        }
    }
    plans
}

pub(in crate::mir6502) fn discover_helper_indexed_store_placements(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            let Some((consumed, replacement)) =
                helper_indexed_store_placement_at(&block.ops, index, routine.id, layout)
            else {
                continue;
            };
            if let Some(plan) = structural_plan(
                routine,
                context,
                block.id,
                index..index + consumed,
                replacement,
                MirExitStateChange::default(),
                "helper-indexed-store-placement",
                0,
            ) {
                plans.push(plan);
            }
        }
    }
    plans
}

fn helper_indexed_store_placement_at(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let source_lo = load_reg_direct_byte(ops.get(index)?, MirReg::A)?;
    let staged_lo = store_reg_direct_byte(ops.get(index + 1)?, MirReg::A)?;
    let source_hi = load_reg_direct_byte(ops.get(index + 2)?, MirReg::A)?;
    let staged_hi = store_reg_direct_byte(ops.get(index + 3)?, MirReg::A)?;
    if source_hi != offset_mem(&source_lo, 1)
        || !private_helper_staging_mem(&staged_lo)
        || !private_helper_staging_mem(&staged_hi)
        || staged_lo == staged_hi
        || !layout.mem_allows_pure_read_reordering(&source_lo)
        || !layout.mem_allows_pure_read_reordering(&source_hi)
    {
        return None;
    }

    let helper_index = (index + 4..=index + 10)
        .find(|candidate| matches!(ops.get(*candidate), Some(MirOp::RuntimeHelper { .. } | MirOp::SArgsCapture { .. })))?;
    if ops[index + 4..helper_index]
        .iter()
        .any(|op| op_reads_mem(op, &staged_lo) || op_reads_mem(op, &staged_hi))
    {
        return None;
    }
    let MirOp::RuntimeHelper {
        effects: helper_effects,
        ..
    } = ops.get(helper_index)?
    else {
        return None;
    };
    let result_slot = store_reg_direct_byte(ops.get(helper_index + 1)?, MirReg::A)?;
    if !private_helper_staging_mem(&result_slot) {
        return None;
    }
    let MirOp::MaterializeIndexedAddress {
        consumer,
        base,
        index: materialized_index,
        scale,
    } = ops.get(helper_index + 2)?
    else {
        return None;
    };
    let MirValue::Word { lo, hi } = materialized_index else {
        return None;
    };
    if !matches!(lo.as_ref(), MirValue::PointerCell(mem) if *mem == staged_lo)
        || !matches!(hi.as_ref(), MirValue::PointerCell(mem) if *mem == staged_hi)
        || load_reg_direct_byte(ops.get(helper_index + 3)?, MirReg::A)? != result_slot
    {
        return None;
    }
    let MirPointerPair::Fixed { lo: consumer_lo } = consumer.pointer_pair() else {
        return None;
    };
    let MirOp::StoreIndirect {
        consumer: store_consumer,
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        offset,
    } = ops.get(helper_index + 4)?
    else {
        return None;
    };
    if store_consumer != consumer
        || super::memory::effects_may_write_fixed_pair(helper_effects, consumer_lo)
        || mem_overlaps_fixed_pair(routine_id, layout, &result_slot, consumer_lo)
        || ops[index + 4..helper_index]
            .iter()
            .any(|op| op_may_write_fixed_pair(op, consumer_lo))
    {
        return None;
    }

    let mut replacement = vec![MirOp::MaterializeIndexedAddress {
        consumer: *consumer,
        base: base.clone(),
        index: pointer_value_from_mem(&source_lo),
        scale: *scale,
    }];
    replacement.extend_from_slice(&ops[index + 4..=helper_index]);
    replacement.push(MirOp::StoreIndirect {
        consumer: *consumer,
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        offset: *offset,
    });
    Some((helper_index + 5 - index, replacement))
}

fn load_reg_direct_byte(op: &MirOp, reg: MirReg) -> Option<MirMem> {
    let MirOp::Load {
        dst: MirDef::Reg(dst),
        src: MirAddr::Direct(mem),
        width: MirWidth::Byte,
    } = op
    else {
        return None;
    };
    (*dst == reg).then(|| mem.clone())
}

fn store_reg_direct_byte(op: &MirOp, reg: MirReg) -> Option<MirMem> {
    let MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(src)),
        width: MirWidth::Byte,
    } = op
    else {
        return None;
    };
    (*src == reg).then(|| mem.clone())
}

fn private_helper_staging_mem(mem: &MirMem) -> bool {
    matches!(mem, MirMem::Spill { .. } | MirMem::ZeroPage(_))
}

fn op_may_write_fixed_pair(op: &MirOp, lo: MirFixedZpSlot) -> bool {
    let hi = MirFixedZpSlot(lo.0.saturating_add(1));
    op_may_write_mem(op, &MirMem::FixedZeroPage(lo))
        || op_may_write_mem(op, &MirMem::FixedZeroPage(hi))
}

fn mem_overlaps_fixed_pair(
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    mem: &MirMem,
    lo: MirFixedZpSlot,
) -> bool {
    match mem {
        MirMem::ZeroPage(_) => true,
        MirMem::FixedZeroPage(slot) => {
            super::memory::ranges_overlap(u16::from(slot.0), 1, u16::from(lo.0), 2)
        }
        _ => layout
            .mem_address(routine_id, mem)
            .is_some_and(|address| super::memory::ranges_overlap(address, 1, u16::from(lo.0), 2)),
    }
}

pub(in crate::mir6502) fn discover_scaled_y_word_reads(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
) -> Vec<MirPostHomeRewritePlan> {
    const STAT: &str = "scaled-y-word-read";
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for materialize_index in 0..block.ops.len() {
            let MirOp::MaterializeIndexedAddress {
                consumer: MirAddressConsumer::IndirectIndexedY(pair),
                base,
                index,
                scale: 2,
            } = &block.ops[materialize_index]
            else {
                continue;
            };
            if !scaled_y_posthome_index_is_eligible(index)
                || !scaled_y_posthome_base_is_eligible(base, layout)
            {
                continue;
            }
            let MirPointerPair::Fixed { lo } = pair else {
                continue;
            };
            let consumer = MirAddressConsumer::IndirectIndexedY(*pair);
            let Some(last_access) = scaled_y_read_window_end(
                &block.ops,
                materialize_index,
                consumer,
                [
                    MirHomeByte::FixedZeroPage(*lo),
                    MirHomeByte::FixedZeroPage(MirFixedZpSlot(lo.0.saturating_add(1))),
                ],
            ) else {
                continue;
            };

            // Both the full-address and scaled-Y materializations define A
            // and clobber the processor flags. Their concrete intermediate
            // values are therefore not MIR outputs that need a deadness
            // proof. The replacement's additional observable state is Y plus
            // the pointer pair, which is recorded in the exit-state change
            // below and checked transactionally at the end of the full read
            // window.
            let scaled_consumer = MirAddressConsumer::ScaledIndirectIndexedY(*pair);
            let replacement = block.ops[materialize_index..=last_access]
                .iter()
                .cloned()
                .map(|mut op| {
                    match &mut op {
                        MirOp::MaterializeIndexedAddress {
                            consumer: op_consumer,
                            ..
                        }
                        | MirOp::LoadIndirect {
                            consumer: op_consumer,
                            ..
                        } if *op_consumer == consumer => *op_consumer = scaled_consumer,
                        _ => {}
                    }
                    op
                })
                .collect();
            let exit_state_change = MirExitStateChange {
                registers: MirRegisterSet {
                    y: true,
                    ..MirRegisterSet::default()
                },
                homes: BTreeSet::from([
                    MirHomeByte::FixedZeroPage(*lo),
                    MirHomeByte::FixedZeroPage(MirFixedZpSlot(lo.0.saturating_add(1))),
                ]),
                ..MirExitStateChange::default()
            };
            if let Some(plan) = structural_plan(
                routine,
                context,
                block.id,
                materialize_index..last_access + 1,
                replacement,
                exit_state_change,
                STAT,
                0,
            ) {
                plans.push(plan);
            }
        }
    }
    plans
}

pub(in crate::mir6502) fn discover_scaled_y_word_stores(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
) -> Vec<MirPostHomeRewritePlan> {
    const STAT: &str = "scaled-y-word-store";
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for materialize_index in 0..block.ops.len() {
            let MirOp::MaterializeIndexedAddress {
                consumer: MirAddressConsumer::IndirectIndexedY(pair),
                base,
                index,
                scale: 2,
            } = &block.ops[materialize_index]
            else {
                continue;
            };
            if !scaled_y_posthome_index_is_eligible(index)
                || !scaled_y_posthome_base_is_eligible(base, layout)
            {
                continue;
            }
            let MirPointerPair::Fixed { lo } = pair else {
                continue;
            };
            let consumer = MirAddressConsumer::IndirectIndexedY(*pair);
            let pair_homes = [
                MirHomeByte::FixedZeroPage(*lo),
                MirHomeByte::FixedZeroPage(MirFixedZpSlot(lo.0.saturating_add(1))),
            ];
            let Some(last_access) =
                scaled_y_store_window_end(&block.ops, materialize_index, consumer, pair_homes)
            else {
                continue;
            };

            let materialize_point = context.point(MirSite::Op {
                block: block.id,
                op_index: materialize_index,
            });
            if let MirProof::Blocked(blocker) =
                context.register_dead_after(MirReg::A, materialize_point)
            {
                context.record_blocker(STAT, block.id, materialize_index, &blocker);
                continue;
            }
            if let MirProof::Blocked(blocker) =
                context.flags_dead_after(MirFlagSet::all(), materialize_point)
            {
                context.record_blocker(STAT, block.id, materialize_index, &blocker);
                continue;
            }

            let scaled_consumer = MirAddressConsumer::ScaledIndirectIndexedY(*pair);
            let replacement = block.ops[materialize_index..=last_access]
                .iter()
                .cloned()
                .map(|mut op| {
                    match &mut op {
                        MirOp::MaterializeIndexedAddress {
                            consumer: op_consumer,
                            ..
                        }
                        | MirOp::StoreIndirect {
                            consumer: op_consumer,
                            ..
                        } if *op_consumer == consumer => *op_consumer = scaled_consumer,
                        _ => {}
                    }
                    op
                })
                .collect();
            let exit_state_change = MirExitStateChange {
                registers: MirRegisterSet {
                    y: true,
                    ..MirRegisterSet::default()
                },
                flags: MirFlagSet {
                    z: true,
                    n: true,
                    ..MirFlagSet::default()
                },
                homes: BTreeSet::from(pair_homes),
            };
            if let Some(plan) = structural_plan(
                routine,
                context,
                block.id,
                materialize_index..last_access + 1,
                replacement,
                exit_state_change,
                STAT,
                1,
            ) {
                plans.push(plan);
            }
        }
    }
    plans
}

fn scaled_y_read_window_end(
    ops: &[MirOp],
    materialize_index: usize,
    consumer: MirAddressConsumer,
    pair_homes: [MirHomeByte; 2],
) -> Option<usize> {
    let mut low_access = None;
    let mut high_access = None;
    for (index, op) in ops.iter().enumerate().skip(materialize_index + 1) {
        match op {
            MirOp::LoadIndirect {
                consumer: op_consumer,
                offset,
                ..
            } if *op_consumer == consumer => {
                match *offset {
                    0 if low_access.is_none() => low_access = Some(index),
                    1 if high_access.is_none() => high_access = Some(index),
                    _ => return None,
                }
                if low_access.is_some() && high_access.is_some() {
                    return Some(index);
                }
            }
            MirOp::MaterializeAddress {
                consumer: op_consumer,
                ..
            }
            | MirOp::MaterializeIndexedAddress {
                consumer: op_consumer,
                ..
            }
            | MirOp::AdvanceAddress {
                consumer: op_consumer,
                ..
            } if op_consumer.pointer_pair() == consumer.pointer_pair() => break,
            MirOp::StoreIndirect {
                consumer: op_consumer,
                ..
            } if op_consumer.pointer_pair() == consumer.pointer_pair() => return None,
            MirOp::IndirectByteCompound { target, source, .. }
                if target.pointer_pair() == consumer.pointer_pair()
                    || source.pointer_pair() == consumer.pointer_pair() =>
            {
                return None;
            }
            _ => {
                let effects = classify_op(op);
                if effects.reads_reg(MirReg::Y)
                    || effects.may_clobber_reg_compat(MirReg::Y)
                    || pair_homes.iter().any(|home| {
                        effects.homes.reads.contains(home)
                            || effects.homes.writes.contains(home)
                            || effects.addresses.pair_reads.contains(home)
                            || effects.addresses.pair_writes.contains(home)
                    })
                {
                    return None;
                }
            }
        }
    }
    low_access.or(high_access)
}

fn scaled_y_store_window_end(
    ops: &[MirOp],
    materialize_index: usize,
    consumer: MirAddressConsumer,
    pair_homes: [MirHomeByte; 2],
) -> Option<usize> {
    let mut low_access = None;
    for (index, op) in ops.iter().enumerate().skip(materialize_index + 1) {
        match op {
            MirOp::StoreIndirect {
                consumer: op_consumer,
                src,
                offset,
            } if *op_consumer == consumer => {
                if matches!(src, MirValue::Def(MirDef::Reg(MirReg::Y))) {
                    return None;
                }
                match (*offset, low_access) {
                    (0, None) => low_access = Some(index),
                    (1, None) => return Some(index),
                    (1, Some(_)) => return Some(index),
                    _ => return None,
                }
            }
            MirOp::MaterializeAddress {
                consumer: op_consumer,
                ..
            }
            | MirOp::MaterializeIndexedAddress {
                consumer: op_consumer,
                ..
            }
            | MirOp::AdvanceAddress {
                consumer: op_consumer,
                ..
            } if op_consumer.pointer_pair() == consumer.pointer_pair() => break,
            MirOp::LoadIndirect {
                consumer: op_consumer,
                ..
            } if op_consumer.pointer_pair() == consumer.pointer_pair() => return None,
            MirOp::IndirectByteCompound { target, source, .. }
                if target.pointer_pair() == consumer.pointer_pair()
                    || source.pointer_pair() == consumer.pointer_pair() =>
            {
                return None;
            }
            _ => {
                let effects = classify_op(op);
                if effects.reads_reg(MirReg::Y)
                    || effects.may_clobber_reg_compat(MirReg::Y)
                    || pair_homes.iter().any(|home| {
                        effects.homes.reads.contains(home)
                            || effects.homes.writes.contains(home)
                            || effects.addresses.pair_reads.contains(home)
                            || effects.addresses.pair_writes.contains(home)
                    })
                {
                    return None;
                }
            }
        }
    }
    low_access
}

fn scaled_y_posthome_index_is_eligible(index: &MirValue) -> bool {
    matches!(
        index,
        MirValue::ConstU8(_)
            | MirValue::ConstU16(0..=0x00FF)
            | MirValue::PointerCell(_)
            | MirValue::StorageAddrByte { .. }
            | MirValue::RoutineAddrByte { .. }
            | MirValue::Def(MirDef::Reg(_))
    )
}

fn scaled_y_posthome_base_is_eligible(base: &MirValue, layout: &MaterializeLayout) -> bool {
    let (lo, hi) = split_value_as_word(base.clone(), layout);
    [lo, hi].iter().all(|byte| {
        matches!(
            byte,
            MirValue::ConstU8(_)
                | MirValue::ConstU16(0..=0x00FF)
                | MirValue::PointerCell(_)
                | MirValue::StorageAddrByte { .. }
                | MirValue::RoutineAddrByte { .. }
        )
    })
}

#[derive(Debug, Clone)]
struct IndexedBasePointerStaging {
    lo_load_index: usize,
    lo_store_index: usize,
    hi_load_index: usize,
    hi_store_index: usize,
    source_lo: MirMem,
}

fn materialize_indexed_base_pointer_cells(
    op: &MirOp,
) -> Option<(MirAddressConsumer, MirMem, MirMem)> {
    let MirOp::MaterializeIndexedAddress {
        consumer,
        base: MirValue::Word { lo, hi },
        scale: 2,
        ..
    } = op
    else {
        return None;
    };
    let (MirValue::PointerCell(base_lo), MirValue::PointerCell(base_hi)) =
        (lo.as_ref(), hi.as_ref())
    else {
        return None;
    };
    Some((*consumer, base_lo.clone(), base_hi.clone()))
}

fn materialized_pointer_has_word_store_consumers(
    ops: &[MirOp],
    materialize_index: usize,
    consumer: MirAddressConsumer,
) -> bool {
    let mut stores = 0usize;
    for op in ops.iter().skip(materialize_index + 1) {
        match op {
            MirOp::StoreIndirect {
                consumer: store_consumer,
                ..
            } if *store_consumer == consumer => {
                stores = stores.saturating_add(1);
                if stores >= 2 {
                    return true;
                }
            }
            MirOp::MaterializeAddress {
                consumer: op_consumer,
                ..
            }
            | MirOp::MaterializeIndexedAddress {
                consumer: op_consumer,
                ..
            }
            | MirOp::AdvanceAddress {
                consumer: op_consumer,
                ..
            } if *op_consumer == consumer => return false,
            MirOp::Call { .. }
            | MirOp::RuntimeHelper { .. }
            | MirOp::SArgsCapture { .. }
            | MirOp::ReadVolatileByte { .. }
            | MirOp::WriteVolatileByte { .. }
            | MirOp::Barrier { .. }
            | MirOp::MachineBlock { .. } => return false,
            _ => {}
        }
    }
    false
}

fn indexed_base_pointer_staging_shape_at(
    ops: &[MirOp],
    materialize_index: usize,
    base_lo: &MirMem,
    base_hi: &MirMem,
) -> Option<IndexedBasePointerStaging> {
    let hi_store_index = find_previous_store_a_to_mem(ops, materialize_index, base_hi)?;
    let (hi_load_index, source_hi) = load_a_direct_before_store(ops, hi_store_index)?;
    let lo_store_index = find_previous_store_a_to_mem(ops, hi_load_index, base_lo)?;
    let (lo_load_index, source_lo) = load_a_direct_before_store(ops, lo_store_index)?;
    if source_hi != offset_mem(&source_lo, 1) {
        return None;
    }
    if !indexed_producer_mem_is_stable_source(&source_lo) {
        return None;
    }
    let staging_indices = [lo_load_index, lo_store_index, hi_load_index, hi_store_index];
    if !staged_pointer_fold_is_safe(
        ops,
        materialize_index,
        base_lo,
        base_hi,
        &source_lo,
        &source_hi,
        &staging_indices,
    ) {
        return None;
    }
    Some(IndexedBasePointerStaging {
        lo_load_index,
        lo_store_index,
        hi_load_index,
        hi_store_index,
        source_lo,
    })
}

fn find_previous_store_a_to_mem(ops: &[MirOp], before: usize, mem: &MirMem) -> Option<usize> {
    ops[..before].iter().rposition(|op| {
        matches!(
            op,
            MirOp::Store {
                dst: MirAddr::Direct(dst),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            } if dst == mem
        )
    })
}

fn load_a_direct_before_store(ops: &[MirOp], store_index: usize) -> Option<(usize, MirMem)> {
    let load_index = store_index.checked_sub(1)?;
    let MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(src),
        width: MirWidth::Byte,
    } = &ops[load_index]
    else {
        return None;
    };
    Some((load_index, src.clone()))
}

fn staged_pointer_fold_is_safe(
    ops: &[MirOp],
    materialize_index: usize,
    base_lo: &MirMem,
    base_hi: &MirMem,
    source_lo: &MirMem,
    source_hi: &MirMem,
    staging_indices: &[usize; 4],
) -> bool {
    let lo_load_index = staging_indices[0];
    let lo_store_index = staging_indices[1];
    let hi_load_index = staging_indices[2];
    let hi_store_index = staging_indices[3];
    if !mem_is_stable_except(
        ops,
        lo_load_index + 1,
        materialize_index,
        source_lo,
        staging_indices,
    ) || !mem_is_stable_except(
        ops,
        hi_load_index + 1,
        materialize_index,
        source_hi,
        staging_indices,
    ) {
        return false;
    }
    for (index, op) in ops.iter().enumerate().take(materialize_index) {
        if staging_indices.contains(&index) {
            continue;
        }
        if index > lo_store_index && (op_reads_mem(op, base_lo) || op_may_write_mem(op, base_lo)) {
            return false;
        }
        if index > hi_store_index && (op_reads_mem(op, base_hi) || op_may_write_mem(op, base_hi)) {
            return false;
        }
    }
    true
}

fn mem_is_stable_except(
    ops: &[MirOp],
    start: usize,
    end: usize,
    mem: &MirMem,
    ignored_indices: &[usize; 4],
) -> bool {
    ops[start..end].iter().enumerate().all(|(offset, op)| {
        let index = start + offset;
        ignored_indices.contains(&index)
            || (!matches!(
                op,
                MirOp::Call { .. } | MirOp::MachineBlock { .. } | MirOp::ReadVolatileByte { .. } | MirOp::WriteVolatileByte { .. } | MirOp::Barrier { .. }
            ) && !op_may_write_mem(op, mem))
    })
}

pub(super) fn try_fuse_dynamic_inline_byte_index(
    ops: &[MirOp],
    index: usize,
    out: &mut Vec<MirOp>,
) -> usize {
    let Some(MirOp::LeaAddr {
        dst: base_dst,
        target,
        width: MirWidth::Word,
    }) = ops.get(index)
    else {
        return 0;
    };
    let Some(base_temp) = split_def_as_temp(base_dst) else {
        return 0;
    };
    let Some((index_temp, index_value, consumed_index_ops)) =
        dynamic_byte_index_value(ops, index + 1)
    else {
        return 0;
    };
    let access_index = index + 1 + consumed_index_ops;
    let Some(access) = ops.get(access_index) else {
        return 0;
    };

    match access {
        MirOp::Load {
            dst: load_dst,
            src:
                MirAddr::ComputedIndex {
                    base: MirValue::Def(MirDef::VTemp(access_base)),
                    index: MirValue::Def(MirDef::VTemp(access_index_temp)),
                    elem_size: 1,
                    offset,
                },
            width: MirWidth::Byte,
        } if *access_base == base_temp && *access_index_temp == index_temp => {
            if let Some(MirOp::Store {
                dst: store_dst,
                src: MirValue::Def(store_src),
                width: MirWidth::Byte,
            }) = ops.get(access_index + 1)
                && store_src == load_dst
            {
                if indexed_addr_parts(store_dst).is_some() {
                    return 0;
                }
                materialize_index_to_y(index_value, out);
                out.push(MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::AbsoluteIndexedY {
                        base: offset_mem(target, *offset),
                    },
                    width: MirWidth::Byte,
                });
                out.push(MirOp::Store {
                    dst: store_dst.clone(),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                });
                return consumed_index_ops + 3;
            }
            0
        }
        MirOp::Store {
            dst:
                MirAddr::ComputedIndex {
                    base: MirValue::Def(MirDef::VTemp(access_base)),
                    index: MirValue::Def(MirDef::VTemp(access_index_temp)),
                    elem_size: 1,
                    offset,
                },
            src,
            width: MirWidth::Byte,
        } if *access_base == base_temp && *access_index_temp == index_temp => {
            materialize_index_to_y(index_value, out);
            let src = materialize_byte_value_to_a(src.clone(), out);
            out.push(MirOp::Store {
                dst: MirAddr::AbsoluteIndexedY {
                    base: offset_mem(target, *offset),
                },
                src,
                width: MirWidth::Byte,
            });
            consumed_index_ops + 2
        }
        _ => 0,
    }
}

fn dynamic_byte_index_value(ops: &[MirOp], index: usize) -> Option<(MirTempId, MirValue, usize)> {
    match ops.get(index)? {
        MirOp::Load {
            dst,
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        } => Some((
            split_def_as_temp(dst)?,
            MirValue::PointerCell(mem.clone()),
            1,
        )),
        MirOp::LoadImm {
            dst,
            value,
            width: MirWidth::Byte,
        } => Some((split_def_as_temp(dst)?, MirValue::ConstU8(*value as u8), 1)),
        MirOp::Move {
            dst,
            src,
            width: MirWidth::Byte,
        } if !value_uses_temp(src) => Some((split_def_as_temp(dst)?, src.clone(), 1)),
        _ => None,
    }
}

pub(super) fn try_prepare_dynamic_byte_index(
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) -> usize {
    let Some((index_temp, index_value, consumed_index_ops)) = dynamic_byte_index_value(ops, index)
    else {
        return 0;
    };
    let access_index = index + consumed_index_ops;
    let Some(access) = ops.get(access_index) else {
        return 0;
    };
    match access {
        MirOp::Load {
            dst: load_dst,
            src:
                MirAddr::PointerIndex {
                    ptr,
                    index: MirValue::Def(MirDef::VTemp(access_index_temp)),
                    elem_size: 1,
                    offset,
                },
            width: MirWidth::Byte,
        } if *access_index_temp == index_temp => {
            let Some(MirOp::Store {
                dst: store_dst,
                src: MirValue::Def(store_src),
                width: MirWidth::Byte,
            }) = ops.get(access_index + 1)
            else {
                return 0;
            };
            if store_src != load_dst {
                return 0;
            }
            if indexed_addr_parts(store_dst).is_some() {
                return 0;
            }
            materialize_dynamic_byte_index_read(
                pointer_value_from_mem(ptr),
                index_value,
                *offset,
                store_dst,
                layout,
                out,
            );
            consumed_index_ops + 2
        }
        MirOp::Store {
            dst:
                MirAddr::PointerIndex {
                    ptr,
                    index: MirValue::Def(MirDef::VTemp(access_index_temp)),
                    elem_size: 1,
                    offset,
                },
            src,
            width: MirWidth::Byte,
        } if *access_index_temp == index_temp => {
            materialize_dynamic_byte_index_write(
                pointer_value_from_mem(ptr),
                index_value,
                *offset,
                src.clone(),
                layout,
                out,
            );
            consumed_index_ops + 1
        }
        _ => 0,
    }
}

// This shortcut emits a scale of two. A word field in a larger record
// must keep the stride of its enclosing element, including in the LEA path.
pub(super) fn try_prepare_dynamic_word_index(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) -> usize {
    if let Some(consumed) =
        try_prepare_pointer_word_index_with_lea(ops, index, routine_id, layout, out)
    {
        return consumed;
    }

    let Some((index_temp, index_value, consumed_index_ops)) = dynamic_byte_index_value(ops, index)
    else {
        return 0;
    };
    let access_index = index + consumed_index_ops;
    let Some(access) = ops.get(access_index) else {
        return 0;
    };
    match access {
        MirOp::Load {
            dst: load_dst,
            src:
                MirAddr::PointerIndex {
                    ptr,
                    index: MirValue::Def(MirDef::VTemp(access_index_temp)),
                    elem_size,
                    offset,
                },
            width: MirWidth::Word,
        } if *access_index_temp == index_temp && *elem_size == 2 => {
            let Some(MirOp::Store {
                dst: MirAddr::Direct(store_dst),
                src: MirValue::Def(store_src),
                width: MirWidth::Word,
            }) = ops.get(access_index + 1)
            else {
                return 0;
            };
            if store_src != load_dst {
                return 0;
            }
            materialize_dynamic_word_index_read(
                pointer_value_from_mem(ptr),
                index_value,
                *offset,
                store_dst,
                out,
            );
            consumed_index_ops + 2
        }
        MirOp::Store {
            dst:
                MirAddr::PointerIndex {
                    ptr,
                    index: MirValue::Def(MirDef::VTemp(access_index_temp)),
                    elem_size,
                    offset,
                },
            src,
            width: MirWidth::Word,
        } if *access_index_temp == index_temp && *elem_size == 2 => {
            materialize_dynamic_word_index_write(
                pointer_value_from_mem(ptr),
                index_value,
                *offset,
                src.clone(),
                layout,
                out,
            );
            consumed_index_ops + 1
        }
        MirOp::Store {
            dst:
                MirAddr::ComputedIndex {
                    base,
                    index: MirValue::Def(MirDef::VTemp(access_index_temp)),
                    elem_size,
                    offset,
                },
            src,
            width: MirWidth::Word,
        } if *access_index_temp == index_temp && *elem_size == 2 => {
            let Some(base) = direct_index_base_value(base) else {
                return 0;
            };
            materialize_dynamic_word_index_write(
                base,
                index_value,
                *offset,
                src.clone(),
                layout,
                out,
            );
            consumed_index_ops + 1
        }
        _ => 0,
    }
}

fn try_prepare_pointer_word_index_with_lea(
    ops: &[MirOp],
    index: usize,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) -> Option<usize> {
    let MirOp::LeaAddr {
        dst: base_dst,
        target,
        width: MirWidth::Word,
    } = ops.get(index)?
    else {
        return None;
    };
    let base_temp = split_def_as_temp(base_dst)?;
    let (index_temp, index_value, consumed_index_ops) = dynamic_byte_index_value(ops, index + 1)?;
    let access_index = index + 1 + consumed_index_ops;
    match ops.get(access_index)? {
        MirOp::Load {
            dst: load_dst,
            src:
                MirAddr::ComputedIndex {
                    base: MirValue::Def(MirDef::VTemp(access_base)),
                    index: MirValue::Def(MirDef::VTemp(access_index_temp)),
                    elem_size,
                    offset,
                },
            width: MirWidth::Word,
        } if *access_base == base_temp && *access_index_temp == index_temp && *elem_size == 2 => {
            let MirOp::Store {
                dst: MirAddr::Direct(store_dst),
                src: MirValue::Def(store_src),
                width: MirWidth::Word,
            } = ops.get(access_index + 1)?
            else {
                return None;
            };
            if store_src != load_dst {
                return None;
            }
            materialize_dynamic_word_index_read(
                indexed_base_from_lea_target(target, routine_id, layout),
                index_value,
                *offset,
                store_dst,
                out,
            );
            Some(consumed_index_ops + 3)
        }
        MirOp::Load {
            dst: load_dst,
            src:
                MirAddr::PointerIndex {
                    ptr,
                    index: MirValue::Def(MirDef::VTemp(access_index_temp)),
                    elem_size,
                    offset,
                },
            width: MirWidth::Word,
        } if ptr == target && *access_index_temp == index_temp && *elem_size == 2 => {
            let MirOp::Store {
                dst: MirAddr::Direct(store_dst),
                src: MirValue::Def(store_src),
                width: MirWidth::Word,
            } = ops.get(access_index + 1)?
            else {
                return None;
            };
            if store_src != load_dst {
                return None;
            }
            materialize_dynamic_word_index_read(
                pointer_value_from_mem(ptr),
                index_value,
                *offset,
                store_dst,
                out,
            );
            Some(consumed_index_ops + 3)
        }
        MirOp::Store {
            dst:
                MirAddr::ComputedIndex {
                    base: MirValue::Def(MirDef::VTemp(access_base)),
                    index: MirValue::Def(MirDef::VTemp(access_index_temp)),
                    elem_size,
                    offset,
                },
            src,
            width: MirWidth::Word,
        } if *access_base == base_temp && *access_index_temp == index_temp && *elem_size == 2 => {
            materialize_dynamic_word_index_write(
                indexed_base_from_lea_target(target, routine_id, layout),
                index_value,
                *offset,
                src.clone(),
                layout,
                out,
            );
            Some(consumed_index_ops + 2)
        }
        MirOp::Store {
            dst:
                MirAddr::PointerIndex {
                    ptr,
                    index: MirValue::Def(MirDef::VTemp(access_index_temp)),
                    elem_size,
                    offset,
                },
            src,
            width: MirWidth::Word,
        } if ptr == target && *access_index_temp == index_temp && *elem_size == 2 => {
            materialize_dynamic_word_index_write(
                pointer_value_from_mem(ptr),
                index_value,
                *offset,
                src.clone(),
                layout,
                out,
            );
            Some(consumed_index_ops + 2)
        }
        _ => None,
    }
}

pub(super) fn storage_address_value(mem: &MirMem) -> MirValue {
    MirValue::Word {
        lo: Box::new(MirValue::StorageAddrByte {
            mem: mem.clone(),
            byte: 0,
        }),
        hi: Box::new(MirValue::StorageAddrByte {
            mem: mem.clone(),
            byte: 1,
        }),
    }
}

fn direct_index_base_value(value: &MirValue) -> Option<MirValue> {
    match value {
        // ComputedIndex already carries the backing address. Reading a word
        // from that storage would reinterpret the first element as a pointer.
        // Descriptor-backed arrays instead arrive through PointerIndex above.
        MirValue::GlobalAddr(_) | MirValue::StaticAddr(_) | MirValue::ConstU16(_) => {
            Some(value.clone())
        }
        _ => None,
    }
}

fn materialize_dynamic_word_index_read(
    base: MirValue,
    index: MirValue,
    offset: u16,
    dst: &MirMem,
    out: &mut Vec<MirOp>,
) {
    materialize_dynamic_word_index_address(base, index, DEFAULT_POINTER_PAIR, out);
    let offset = materialize_wide_indirect_offset(DEFAULT_POINTER_PAIR, offset, MirWidth::Word, out);
    out.push(MirOp::LoadIndirect {
        consumer: DEFAULT_POINTER_PAIR,
        dst: MirDef::Reg(MirReg::A),
        offset,
    });
    out.push(MirOp::Store {
        dst: MirAddr::Direct(dst.clone()),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    out.push(MirOp::LoadIndirect {
        consumer: DEFAULT_POINTER_PAIR,
        dst: MirDef::Reg(MirReg::A),
        offset: offset.saturating_add(1),
    });
    out.push(MirOp::Store {
        dst: MirAddr::Direct(offset_mem(dst, 1)),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
}

fn materialize_dynamic_word_index_write(
    base: MirValue,
    index: MirValue,
    offset: u16,
    src: MirValue,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    materialize_dynamic_word_index_address(base, index, DEFAULT_POINTER_PAIR, out);
    let offset = materialize_wide_indirect_offset(DEFAULT_POINTER_PAIR, offset, MirWidth::Word, out);
    let (lo, hi) = split_value_as_word(src, layout);
    out.push(MirOp::StoreIndirect {
        consumer: DEFAULT_POINTER_PAIR,
        src: lo,
        offset,
    });
    out.push(MirOp::StoreIndirect {
        consumer: DEFAULT_POINTER_PAIR,
        src: hi,
        offset: offset.saturating_add(1),
    });
}

pub(super) fn materialize_dynamic_byte_index_read(
    base: MirValue,
    index: MirValue,
    offset: u16,
    dst: &MirAddr,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    if materialize_direct_byte_indexed_read(
        MirDef::Reg(MirReg::A),
        &base,
        index.clone(),
        offset,
        out,
    ) {
        out.push(MirOp::Store {
            dst: dst.clone(),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        });
        return;
    }
    if offset == 0 {
        materialize_byte_indexed_read(MirDef::Reg(MirReg::A), base, index, layout, out);
        out.push(MirOp::Store {
            dst: dst.clone(),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        });
        return;
    }
    materialize_dynamic_index_address(base, index, 1, DEFAULT_POINTER_PAIR, out);
    let offset = materialize_wide_indirect_offset(DEFAULT_POINTER_PAIR, offset, MirWidth::Byte, out);
    out.push(MirOp::LoadIndirect {
        consumer: DEFAULT_POINTER_PAIR,
        dst: MirDef::Reg(MirReg::A),
        offset,
    });
    out.push(MirOp::Store {
        dst: dst.clone(),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
}

pub(super) fn materialize_dynamic_byte_index_write(
    base: MirValue,
    index: MirValue,
    offset: u16,
    src: MirValue,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    if materialize_direct_byte_indexed_write(&base, index.clone(), offset, src.clone(), out) {
        return;
    }
    if offset == 0 {
        materialize_byte_indexed_write(base, index, src, layout, out);
        return;
    }
    materialize_dynamic_index_address(base, index, 1, DEFAULT_POINTER_PAIR, out);
    let offset = materialize_wide_indirect_offset(DEFAULT_POINTER_PAIR, offset, MirWidth::Byte, out);
    let src = materialize_byte_value_to_a(src, out);
    out.push(MirOp::StoreIndirect {
        consumer: DEFAULT_POINTER_PAIR,
        src,
        offset,
    });
}

pub(super) fn materialize_indexed_read_to_def(
    dst: MirDef,
    parts: IndexedAddrParts,
    width: MirWidth,
    layout: &MaterializeLayout,
    delayed_byte_indexes: Option<&DelayedByteIndexPlan>,
    out: &mut Vec<MirOp>,
) -> bool {
    if width == MirWidth::Byte
        && parts.elem_size == 1
        && let Some(delayed) =
            delayed_byte_indexes.and_then(|plan| plan.expr_for_value(&parts.index))
    {
        materialize_delayed_byte_indexed_read(dst, parts.base, delayed, parts.offset, layout, out);
        return true;
    }
    if width == MirWidth::Word
        && parts.elem_size == 2
        && parts.offset == 0
        && let Some(delayed) =
            delayed_byte_indexes.and_then(|plan| plan.expr_for_value(&parts.index))
    {
        materialize_delayed_byte_index_to_a(delayed, out);
        materialize_computed_index_read(
            dst,
            parts.base,
            MirValue::Def(MirDef::Reg(MirReg::A)),
            parts.elem_size,
            parts.offset,
            width,
            layout,
            out,
        );
        return true;
    }
    materialize_computed_index_read(
        dst,
        parts.base,
        parts.index,
        parts.elem_size,
        parts.offset,
        width,
        layout,
        out,
    );
    false
}

pub(super) fn materialize_indexed_write_from_value(
    parts: IndexedAddrParts,
    src: MirValue,
    width: MirWidth,
    layout: &MaterializeLayout,
    delayed_byte_indexes: Option<&DelayedByteIndexPlan>,
    out: &mut Vec<MirOp>,
) -> bool {
    if width == MirWidth::Byte
        && parts.elem_size == 1
        && let Some(delayed) =
            delayed_byte_indexes.and_then(|plan| plan.expr_for_value(&parts.index))
    {
        materialize_delayed_byte_indexed_write(parts.base, delayed, parts.offset, src, layout, out);
        return true;
    }
    materialize_computed_index_write(
        parts.base,
        parts.index,
        parts.elem_size,
        parts.offset,
        src,
        width,
        layout,
        out,
    );
    false
}

pub(super) fn materialize_indexed_byte_read_to_a(
    src: &MirAddr,
    layout: &MaterializeLayout,
    delayed_byte_indexes: &DelayedByteIndexPlan,
    out: &mut Vec<MirOp>,
) -> Option<bool> {
    let parts = indexed_addr_parts(src)?;
    (parts.elem_size == 1).then(|| {
        materialize_indexed_read_to_def(
            MirDef::Reg(MirReg::A),
            parts,
            MirWidth::Byte,
            layout,
            Some(delayed_byte_indexes),
            out,
        )
    })
}

pub(super) fn materialize_computed_index_read(
    dst: MirDef,
    base: MirValue,
    index: MirValue,
    elem_size: u16,
    offset: u16,
    width: MirWidth,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    let split_dst = (width == MirWidth::Word).then(|| split_def(dst.clone()));
    if (width == MirWidth::Byte || split_dst.as_ref().is_some_and(Option::is_some))
        && let Some(offset) = folded_const_index_offset(&index, elem_size, offset, width)
    {
        if width == MirWidth::Byte
            && let Some(zp) = fixed_pointer_pair_from_value(&base, layout)
        {
            materialize_index_to_y(MirValue::ConstU8(offset as u8), out);
            out.push(MirOp::Load {
                dst,
                src: MirAddr::FixedIndirectIndexedY { zp },
                width: MirWidth::Byte,
            });
            return;
        }
        materialize_base_address(base, DEFAULT_POINTER_PAIR, layout, out);
        match width {
            MirWidth::Byte => out.push(MirOp::LoadIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                dst,
                offset,
            }),
            MirWidth::Word => {
                let (lo_dst, hi_dst) = split_dst.flatten().expect("checked above");
                out.push(MirOp::LoadIndirect {
                    consumer: DEFAULT_POINTER_PAIR,
                    dst: lo_dst,
                    offset,
                });
                out.push(MirOp::LoadIndirect {
                    consumer: DEFAULT_POINTER_PAIR,
                    dst: hi_dst,
                    offset: offset + 1,
                });
            }
        }
        return;
    }
    if width == MirWidth::Byte && elem_size == 1 && offset == 0 {
        materialize_byte_indexed_read(dst, base, index, layout, out);
        return;
    }
    if width == MirWidth::Byte
        && elem_size == 1
        && offset != 0
        && index_value_is_byte_sized(&index)
        && !matches!(index, MirValue::Def(MirDef::Reg(_)))
    {
        if materialize_direct_byte_indexed_read(dst.clone(), &base, index.clone(), offset, out) {
            return;
        }
        materialize_byte_field_base(base, offset, layout, out);
        materialize_index_to_y(index, out);
        out.push(MirOp::Load {
            dst,
            src: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(POINTER_SCRATCH_LO),
            },
            width,
        });
        return;
    }
    if scaled_y_word_read_is_eligible(&base, &index, elem_size, offset, width, layout) {
        materialize_indexed_address_to_consumer(
            base,
            index,
            elem_size,
            DEFAULT_SCALED_Y_POINTER_PAIR,
            layout,
            out,
        );
        match width {
            MirWidth::Byte => out.push(MirOp::LoadIndirect {
                consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                dst,
                offset,
            }),
            MirWidth::Word => {
                let (lo_dst, hi_dst) = split_dst.flatten().expect("eligibility requires split dst");
                out.push(MirOp::LoadIndirect {
                    consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                    dst: lo_dst,
                    offset: 0,
                });
                out.push(MirOp::LoadIndirect {
                    consumer: DEFAULT_SCALED_Y_POINTER_PAIR,
                    dst: hi_dst,
                    offset: 1,
                });
            }
        }
        return;
    }
    materialize_indexed_address(base.clone(), index.clone(), elem_size, layout, out);
    let offset = materialize_wide_indirect_offset(DEFAULT_POINTER_PAIR, offset, width, out);
    match width {
        MirWidth::Byte => out.push(MirOp::LoadIndirect {
            consumer: DEFAULT_POINTER_PAIR,
            dst,
            offset,
        }),
        MirWidth::Word => {
            if let Some((lo_dst, hi_dst)) = split_def(dst.clone()) {
                out.push(MirOp::LoadIndirect {
                    consumer: DEFAULT_POINTER_PAIR,
                    dst: lo_dst,
                    offset,
                });
                out.push(MirOp::LoadIndirect {
                    consumer: DEFAULT_POINTER_PAIR,
                    dst: hi_dst,
                    offset: offset.saturating_add(1),
                });
            } else {
                out.push(MirOp::Load {
                    dst,
                    src: MirAddr::ComputedIndex {
                        base,
                        index,
                        elem_size,
                        offset,
                    },
                    width,
                });
            }
        }
    }
}

fn scaled_y_word_read_is_eligible(
    base: &MirValue,
    index: &MirValue,
    elem_size: u16,
    offset: u16,
    width: MirWidth,
    layout: &MaterializeLayout,
) -> bool {
    if elem_size != 2 || !index_value_is_byte_sized(index) {
        return false;
    }
    if !matches!(
        (width, offset),
        (MirWidth::Byte, 0 | 1) | (MirWidth::Word, 0)
    ) {
        return false;
    }
    let (lo, hi) = split_value_as_word(base.clone(), layout);
    [lo, hi]
        .iter()
        .all(|byte| !matches!(byte, MirValue::Def(MirDef::Reg(MirReg::A | MirReg::Y))))
}

fn indexed_base_from_lea_target(
    target: &MirMem,
    routine_id: RoutineId,
    layout: &MaterializeLayout,
) -> MirValue {
    if layout.is_descriptor_storage(routine_id, target) {
        pointer_value_from_mem(target)
    } else {
        storage_address_value(target)
    }
}

pub(super) fn materialize_computed_index_write(
    base: MirValue,
    index: MirValue,
    elem_size: u16,
    offset: u16,
    src: MirValue,
    width: MirWidth,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    if let Some(offset) = folded_const_index_offset(&index, elem_size, offset, width) {
        if width == MirWidth::Byte
            && let Some(zp) = fixed_pointer_pair_from_value(&base, layout)
        {
            materialize_index_to_y(MirValue::ConstU8(offset as u8), out);
            let src = materialize_byte_value_to_a(src, out);
            out.push(MirOp::Store {
                dst: MirAddr::FixedIndirectIndexedY { zp },
                src,
                width: MirWidth::Byte,
            });
            return;
        }
        materialize_base_address(base, DEFAULT_POINTER_PAIR, layout, out);
        match width {
            MirWidth::Byte => {
                let src = materialize_byte_value_to_a(src, out);
                out.push(MirOp::StoreIndirect {
                    consumer: DEFAULT_POINTER_PAIR,
                    src,
                    offset,
                });
            }
            MirWidth::Word => {
                let (lo, hi) = split_value_as_word(src, layout);
                out.push(MirOp::StoreIndirect {
                    consumer: DEFAULT_POINTER_PAIR,
                    src: lo,
                    offset,
                });
                out.push(MirOp::StoreIndirect {
                    consumer: DEFAULT_POINTER_PAIR,
                    src: hi,
                    offset: offset + 1,
                });
            }
        }
        return;
    }
    if width == MirWidth::Byte && elem_size == 1 && offset == 0 {
        materialize_byte_indexed_write(base, index, src, layout, out);
        return;
    }
    if width == MirWidth::Byte
        && elem_size == 1
        && offset != 0
        && index_value_is_byte_sized(&index)
        && !matches!(index, MirValue::Def(MirDef::Reg(_)))
    {
        if materialize_direct_byte_indexed_write(&base, index.clone(), offset, src.clone(), out) {
            return;
        }
        materialize_byte_field_base(base, offset, layout, out);
        materialize_index_to_y(index, out);
        let src = materialize_byte_value_to_a(src, out);
        out.push(MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY {
                zp: MirFixedZpSlot(POINTER_SCRATCH_LO),
            },
            src,
            width,
        });
        return;
    }
    materialize_indexed_address(base, index, elem_size, layout, out);
    let offset = materialize_wide_indirect_offset(DEFAULT_POINTER_PAIR, offset, width, out);
    match width {
        MirWidth::Byte => {
            let src = materialize_byte_value_to_a(src, out);
            out.push(MirOp::StoreIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                src,
                offset,
            });
        }
        MirWidth::Word => {
            let (lo, hi) = split_value_as_word(src, layout);
            out.push(MirOp::StoreIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                src: lo,
                offset,
            });
            out.push(MirOp::StoreIndirect {
                consumer: DEFAULT_POINTER_PAIR,
                src: hi,
                offset: offset.saturating_add(1),
            });
        }
    }
}

fn materialize_wide_indirect_offset(
    consumer: MirAddressConsumer,
    offset: u16,
    width: MirWidth,
    out: &mut Vec<MirOp>,
) -> u16 {
    if u32::from(offset) + u32::from(width_bytes(width)) > 256 {
        out.push(MirOp::AdvanceAddress {
            consumer,
            index: MirValue::ConstU16(offset),
            scale: 1,
        });
        0
    } else {
        offset
    }
}

fn folded_const_index_offset(
    index: &MirValue,
    elem_size: u16,
    offset: u16,
    width: MirWidth,
) -> Option<u16> {
    let MirValue::ConstU8(index) = index else {
        return None;
    };
    let offset = u16::from(*index)
        .checked_mul(elem_size)?
        .checked_add(offset)?;
    let last_byte = offset.checked_add(width_bytes(width).saturating_sub(1))?;
    if last_byte <= u8::MAX as u16 {
        Some(offset)
    } else {
        None
    }
}

fn materialize_byte_indexed_read(
    dst: MirDef,
    base: MirValue,
    index: MirValue,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    if materialize_direct_byte_indexed_read(dst.clone(), &base, index.clone(), 0, out) {
        return;
    }
    if !index_value_is_byte_sized(&index) {
        let consumer = if address_value_mem(&base).is_some() {
            DEFAULT_PAGED_Y_POINTER_PAIR
        } else {
            DEFAULT_POINTER_PAIR
        };
        materialize_indexed_address_to_consumer(base, index, 1, consumer, layout, out);
        out.push(MirOp::LoadIndirect {
            consumer,
            dst,
            offset: 0,
        });
        return;
    }
    if let Some(zp) = fixed_pointer_pair_from_value(&base, layout) {
        materialize_index_to_y(index, out);
        out.push(MirOp::Load {
            dst,
            src: MirAddr::FixedIndirectIndexedY { zp },
            width: MirWidth::Byte,
        });
        return;
    }
    materialize_base_address(base, DEFAULT_POINTER_PAIR, layout, out);
    materialize_index_to_y(index, out);
    out.push(MirOp::Load {
        dst,
        src: MirAddr::FixedIndirectIndexedY {
            zp: MirFixedZpSlot(POINTER_SCRATCH_LO),
        },
        width: MirWidth::Byte,
    });
}

fn materialize_byte_indexed_write(
    base: MirValue,
    index: MirValue,
    src: MirValue,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    if materialize_direct_byte_indexed_write(&base, index.clone(), 0, src.clone(), out) {
        return;
    }
    if !index_value_is_byte_sized(&index) {
        let consumer = if address_value_mem(&base).is_some() {
            DEFAULT_PAGED_Y_POINTER_PAIR
        } else {
            DEFAULT_POINTER_PAIR
        };
        materialize_indexed_address_to_consumer(base, index, 1, consumer, layout, out);
        let src = materialize_byte_value_to_a(src, out);
        out.push(MirOp::StoreIndirect {
            consumer,
            src,
            offset: 0,
        });
        return;
    }
    if let Some(zp) = fixed_pointer_pair_from_value(&base, layout) {
        materialize_index_to_y(index, out);
        let src = materialize_byte_value_to_a(src, out);
        out.push(MirOp::Store {
            dst: MirAddr::FixedIndirectIndexedY { zp },
            src,
            width: MirWidth::Byte,
        });
        return;
    }
    materialize_base_address(base, DEFAULT_POINTER_PAIR, layout, out);
    materialize_index_to_y(index, out);
    let src = materialize_byte_value_to_a(src, out);
    out.push(MirOp::Store {
        dst: MirAddr::FixedIndirectIndexedY {
            zp: MirFixedZpSlot(POINTER_SCRATCH_LO),
        },
        src,
        width: MirWidth::Byte,
    });
}

fn materialize_direct_byte_indexed_read(
    dst: MirDef,
    base: &MirValue,
    index: MirValue,
    offset: u16,
    out: &mut Vec<MirOp>,
) -> bool {
    if !index_value_is_byte_sized(&index) {
        return false;
    }
    let Some(base) = address_value_mem(base).map(|mem| offset_mem(&mem, offset)) else {
        return false;
    };
    materialize_index_to_y(index, out);
    out.push(MirOp::Load {
        dst,
        src: MirAddr::AbsoluteIndexedY { base },
        width: MirWidth::Byte,
    });
    true
}

fn materialize_direct_byte_indexed_write(
    base: &MirValue,
    index: MirValue,
    offset: u16,
    src: MirValue,
    out: &mut Vec<MirOp>,
) -> bool {
    if !index_value_is_byte_sized(&index) {
        return false;
    }
    let Some(base) = address_value_mem(base).map(|mem| offset_mem(&mem, offset)) else {
        return false;
    };
    materialize_index_to_y(index, out);
    let src = materialize_byte_value_to_a(src, out);
    out.push(MirOp::Store {
        dst: MirAddr::AbsoluteIndexedY { base },
        src,
        width: MirWidth::Byte,
    });
    true
}

fn address_value_mem(value: &MirValue) -> Option<MirMem> {
    match value {
        MirValue::ConstU16(address) => Some(MirMem::Absolute(*address)),
        MirValue::StaticAddr(id) => Some(MirMem::Static { id: *id, offset: 0 }),
        MirValue::GlobalAddr(id) => Some(MirMem::Global { id: *id, offset: 0 }),
        MirValue::Word { lo, hi } => {
            let MirValue::StorageAddrByte { mem, byte: 0 } = lo.as_ref() else {
                return None;
            };
            let MirValue::StorageAddrByte {
                mem: hi_mem,
                byte: 1,
            } = hi.as_ref()
            else {
                return None;
            };
            (mem == hi_mem).then(|| mem.clone())
        }
        _ => None,
    }
}

fn fixed_pointer_pair_from_value(
    value: &MirValue,
    layout: &MaterializeLayout,
) -> Option<MirFixedZpSlot> {
    let MirValue::Word { lo, hi } = value else {
        return None;
    };
    let (MirValue::PointerCell(lo), MirValue::PointerCell(hi)) = (lo.as_ref(), hi.as_ref()) else {
        return None;
    };
    if offset_mem(lo, 1) != *hi {
        return None;
    }
    let lo_address = fixed_zero_page_mem_address(lo, layout)?;
    let hi_address = fixed_zero_page_mem_address(hi, layout)?;
    (lo_address.checked_add(1) == Some(hi_address)).then_some(MirFixedZpSlot(lo_address))
}

fn fixed_zero_page_mem_address(mem: &MirMem, layout: &MaterializeLayout) -> Option<u8> {
    let address = match mem {
        MirMem::Absolute(address) => *address,
        MirMem::Global { id, offset } => layout.global_address(*id)?.checked_add(*offset)?,
        MirMem::FixedZeroPage(slot) => return Some(slot.0),
        _ => return None,
    };
    u8::try_from(address).ok()
}

fn materialize_indexed_address(
    base: MirValue,
    index: MirValue,
    elem_size: u16,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    materialize_indexed_address_to_consumer(
        base,
        index,
        elem_size,
        DEFAULT_POINTER_PAIR,
        layout,
        out,
    );
}

pub(super) fn materialize_indexed_address_to_consumer(
    base: MirValue,
    index: MirValue,
    elem_size: u16,
    consumer: MirAddressConsumer,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    if matches!(index, MirValue::ConstU8(0)) {
        materialize_base_address(base, consumer, layout, out);
        return;
    }
    let scale = elem_size.min(u8::MAX as u16) as u8;
    if matches!(scale, 1 | 2)
        || (scale == 3
            && matches!(consumer, MirAddressConsumer::IndirectIndexedY(_))
            && crate::mir6502::ir::byte_triple_address_inputs(&base, &index))
    {
        out.push(MirOp::MaterializeIndexedAddress {
            consumer,
            base,
            index,
            scale,
        });
    } else {
        materialize_base_address(base, consumer, layout, out);
        out.push(MirOp::AdvanceAddress {
            consumer,
            index,
            scale,
        });
    }
}

pub(super) fn materialize_base_address(
    base: MirValue,
    consumer: MirAddressConsumer,
    layout: &MaterializeLayout,
    out: &mut Vec<MirOp>,
) {
    let (lo, hi) = split_value_as_word(base, layout);
    out.push(MirOp::MaterializeAddress {
        consumer,
        value: MirValue::Word {
            lo: Box::new(lo),
            hi: Box::new(hi),
        },
    });
}

fn materialize_dynamic_word_index_address(
    base: MirValue,
    index: MirValue,
    consumer: MirAddressConsumer,
    out: &mut Vec<MirOp>,
) {
    materialize_dynamic_index_address(base, index, 2, consumer, out);
}

fn materialize_dynamic_index_address(
    base: MirValue,
    index: MirValue,
    scale: u8,
    consumer: MirAddressConsumer,
    out: &mut Vec<MirOp>,
) {
    // This mirrors materialize_indexed_address_to_consumer but intentionally
    // preserves the dynamic-index peephole shape for now: byte dynamic indexes
    // keep their AbsoluteIndexedY fast path, and word dynamic indexes feed
    // explicit low/high byte lanes. If this path grows, route it through
    // IndexedAddrParts without losing those code shapes.
    if matches!(index, MirValue::ConstU8(0)) {
        out.push(MirOp::MaterializeAddress {
            consumer,
            value: base,
        });
        return;
    }
    if matches!(scale, 1 | 2) {
        out.push(MirOp::MaterializeIndexedAddress {
            consumer,
            base,
            index,
            scale,
        });
        return;
    }
    out.push(MirOp::MaterializeAddress {
        consumer,
        value: base,
    });
    out.push(MirOp::AdvanceAddress {
        consumer,
        index,
        scale,
    });
}

pub(super) fn index_value_is_byte_sized(value: &MirValue) -> bool {
    match value {
        MirValue::ConstU8(_)
        | MirValue::PointerCell(_)
        | MirValue::StorageAddrByte { .. }
        | MirValue::RoutineAddrByte { .. }
        | MirValue::Def(MirDef::Reg(_))
        | MirValue::Def(MirDef::VTempByte { .. }) => true,
        MirValue::ConstU16(value) => *value <= u8::MAX as u16,
        _ => false,
    }
}

pub(super) fn materialize_index_to_y(value: MirValue, out: &mut Vec<MirOp>) {
    materialize_index_to_register(value, MirReg::Y, out);
}

fn materialize_index_to_register(value: MirValue, reg: MirReg, out: &mut Vec<MirOp>) {
    match value {
        MirValue::ConstU8(value) => out.push(MirOp::LoadImm {
            dst: MirDef::Reg(reg),
            value: value as u16,
            width: MirWidth::Byte,
        }),
        MirValue::PointerCell(mem) => out.push(MirOp::Load {
            dst: MirDef::Reg(reg),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        }),
        other => out.push(MirOp::Move {
            dst: MirDef::Reg(reg),
            src: other,
            width: MirWidth::Byte,
        }),
    }
}

pub(super) fn discover_direct_indexed_byte_binaries(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            let Some((consumed, replacement)) =
                direct_indexed_byte_binary_replacement(routine, &block.ops, index, layout)
            else {
                continue;
            };
            if let Some(plan) = structural_plan(
                routine,
                context,
                block.id,
                index..index + consumed,
                replacement,
                MirExitStateChange::default(),
                "direct-indexed-byte-binary-selected",
                94,
            ) {
                plans.push(plan);
            }
        }
    }
    plans
}

pub(super) fn discover_static_indexed_byte_stores(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
) -> Vec<MirPostHomeRewritePlan> {
    let mut plans = Vec::new();
    for block in &routine.blocks {
        for index in 0..block.ops.len() {
            let Some((consumed, replacement, exit_state_change)) =
                static_indexed_byte_store_replacement(routine, &block.ops, index, layout)
            else {
                continue;
            };
            if let Some(plan) = structural_plan(
                routine,
                context,
                block.id,
                index..index + consumed,
                replacement,
                exit_state_change,
                "static-indexed-byte-store-recovered",
                95,
            ) {
                plans.push(plan);
            }
        }
    }
    plans
}

fn static_indexed_byte_store_replacement(
    routine: &MirRoutine,
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>, MirExitStateChange)> {
    let base = storage_address_byte_to_a(ops.get(index)?, 0)?;
    let pair_lo = store_a_to_fixed_zp(ops.get(index + 1)?)?;
    let high_base = storage_address_byte_to_a(ops.get(index + 2)?, 1)?;
    let pair_hi = store_a_to_fixed_zp(ops.get(index + 3)?)?;
    if base != high_base || pair_hi.0 != pair_lo.0.checked_add(1)? {
        return None;
    }
    let index_load = ops.get(index + 4)?;
    let MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(index_home),
        width: MirWidth::Byte,
    } = index_load
    else {
        return None;
    };
    let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: pair_lo });
    if !matches!(
        ops.get(index + 5)?,
        MirOp::AdvanceAddress {
            consumer: op_consumer,
            index: MirValue::Def(MirDef::Reg(MirReg::A)),
            scale: 1,
        } if op_consumer.pointer_pair() == consumer.pointer_pair()
    ) {
        return None;
    }
    let start = layout.mem_address(routine.id, &base)?;
    let end = start.checked_add(u16::from(u8::MAX))?;
    let index_address = posthome_mem_address(routine, layout, index_home)?;
    if [pair_lo.0, pair_hi.0].into_iter().any(|address| {
        let address = u16::from(address);
        address == index_address || (start..=end).contains(&address)
    }) {
        return None;
    }
    let pair_homes = [
        MirHomeByte::FixedZeroPage(pair_lo),
        MirHomeByte::FixedZeroPage(pair_hi),
    ];

    let mut store_index = None;
    for (candidate, op) in ops.iter().enumerate().skip(index + 6) {
        if matches!(
            op,
            MirOp::StoreIndirect {
                consumer: op_consumer,
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                offset: 0,
            } if op_consumer.pointer_pair() == consumer.pointer_pair()
        ) {
            store_index = Some(candidate);
            break;
        }
        let effects = classify_op(op);
        if effects.reads_reg(MirReg::Y)
            || effects.may_clobber_reg_compat(MirReg::Y)
            || pair_homes.iter().any(|home| {
                effects.homes.reads.contains(home)
                    || effects.homes.writes.contains(home)
                    || effects.addresses.pair_reads.contains(home)
                    || effects.addresses.pair_writes.contains(home)
            })
        {
            return None;
        }
    }
    let store_index = store_index?;
    let mut replacement = vec![
        index_load.clone(),
        MirOp::Move {
            dst: MirDef::Reg(MirReg::Y),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ];
    replacement.extend_from_slice(&ops[index + 6..store_index]);
    replacement.push(MirOp::Store {
        dst: MirAddr::AbsoluteIndexedY { base },
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    });
    Some((
        store_index + 1 - index,
        replacement,
        MirExitStateChange {
            registers: MirRegisterSet {
                y: true,
                ..MirRegisterSet::default()
            },
            flags: MirFlagSet {
                z: true,
                n: true,
                ..MirFlagSet::default()
            },
            homes: BTreeSet::from(pair_homes),
        },
    ))
}

fn storage_address_byte_to_a(op: &MirOp, byte: u8) -> Option<MirMem> {
    let MirOp::Move {
        dst: MirDef::Reg(MirReg::A),
        src: MirValue::StorageAddrByte {
            mem,
            byte: source_byte,
        },
        width: MirWidth::Byte,
    } = op
    else {
        return None;
    };
    (*source_byte == byte).then(|| mem.clone())
}

fn store_a_to_fixed_zp(op: &MirOp) -> Option<MirFixedZpSlot> {
    let MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    } = op
    else {
        return None;
    };
    Some(*slot)
}

fn direct_indexed_byte_binary_replacement(
    routine: &MirRoutine,
    ops: &[MirOp],
    index: usize,
    layout: &MaterializeLayout,
) -> Option<(usize, Vec<MirOp>)> {
    let MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src,
        width: MirWidth::Byte,
    } = ops.get(index)?
    else {
        return None;
    };
    let (source, direct_source) = match src {
        MirAddr::AbsoluteIndexedX { base } => (
            Some(base),
            MirByteIndexedSource::Absolute {
                base: base.clone(),
                index: MirReg::X,
            },
        ),
        MirAddr::AbsoluteIndexedY { base } => (
            Some(base),
            MirByteIndexedSource::Absolute {
                base: base.clone(),
                index: MirReg::Y,
            },
        ),
        MirAddr::FixedIndirectIndexedY { zp } => {
            (None, MirByteIndexedSource::FixedIndirectY { zp: *zp })
        }
        _ => return None,
    };
    let MirOp::Store {
        dst: MirAddr::Direct(rhs_home),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    } = ops.get(index + 1)?
    else {
        return None;
    };
    let MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(accumulator_home),
        width: MirWidth::Byte,
    } = ops.get(index + 2)?
    else {
        return None;
    };
    let MirOp::Binary {
        op: MirBinaryOp::Add,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::PointerCell(binary_rhs),
        width: MirWidth::Byte,
        carry_in: Some(MirCarryIn::Clear),
        carry_out: MirCarryOut::Ignore,
    } = ops.get(index + 3)?
    else {
        return None;
    };
    let result_home = match ops.get(index + 4) {
        Some(MirOp::Store {
            dst: MirAddr::Direct(result_home),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }) => Some(result_home),
        _ => None,
    };
    if rhs_home != binary_rhs
        || rhs_home == accumulator_home
        || !matches!(rhs_home, MirMem::Spill { .. } | MirMem::ZeroPage(_))
        || !matches!(accumulator_home, MirMem::Spill { .. } | MirMem::ZeroPage(_))
        || source.is_some_and(|source| {
            !indexed_byte_range_is_disjoint_from_home(routine, layout, source, rhs_home)
                || !indexed_byte_range_is_disjoint_from_home(
                    routine,
                    layout,
                    source,
                    accumulator_home,
                )
        })
    {
        return None;
    }

    let mut replacement = vec![
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(accumulator_home.clone()),
            width: MirWidth::Byte,
        },
        MirOp::BinaryDirectIndexedByte {
            op: MirBinaryOp::Add,
            source: direct_source,
            carry_in: Some(MirCarryIn::Clear),
            carry_out: MirCarryOut::Ignore,
        },
    ];
    let consumed = if result_home.is_some() { 5 } else { 4 };
    if let Some(result_home) = result_home {
        replacement.push(MirOp::Store {
            dst: MirAddr::Direct(result_home.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        });
    }
    Some((consumed, replacement))
}

fn indexed_byte_range_is_disjoint_from_home(
    routine: &MirRoutine,
    layout: &MaterializeLayout,
    source: &MirMem,
    home: &MirMem,
) -> bool {
    let Some(source_start) = posthome_mem_address(routine, layout, source) else {
        return false;
    };
    let Some(source_end) = source_start.checked_add(u16::from(u8::MAX)) else {
        return false;
    };
    let Some(home_address) = posthome_mem_address(routine, layout, home) else {
        return false;
    };
    home_address < source_start || home_address > source_end
}

pub(super) fn posthome_mem_address(
    routine: &MirRoutine,
    layout: &MaterializeLayout,
    mem: &MirMem,
) -> Option<u16> {
    match mem {
        MirMem::FixedZeroPage(slot) => Some(u16::from(slot.0)),
        MirMem::ZeroPage(slot) => {
            routine
                .frame
                .zero_page_allocations
                .iter()
                .find_map(|allocation| {
                    (allocation.slot == *slot).then_some(u16::from(allocation.start.0))
                })
        }
        _ => layout.mem_address(routine.id, mem),
    }
}
