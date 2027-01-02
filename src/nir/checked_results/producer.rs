use super::*;
mod helper;

fn defined(r: &NirRoutine) -> bool {
    !r.entry.external
        && !r.entry.program
        && r.entry.placement == NirRoutinePlacement::Relocatable
        && !data_addresses(r)
            .iter()
            .any(|id| matches!(id, NirStorageId::Param(_)))
        && r.blocks.len() <= 16
        && r.blocks.iter().map(|b| b.ops.len()).sum::<usize>() <= 64
        && r.blocks.iter().all(|b| {
            b.params.is_empty()
                && !b.ops.iter().any(|op| {
                    matches!(
                        op,
                        NirOp::AddrOf {
                            place: NirPlace {
                                kind: NirPlaceKind::Param { .. },
                                ..
                            },
                            ..
                        } | NirOp::ForeignCode { .. }
                            | NirOp::Unsupported { .. }
                            | NirOp::Call {
                                callee: NirCallee::Indirect { .. },
                                ..
                            }
                    )
                })
        })
}

fn typed(value: &NirValue, ty: &NirType) -> bool {
    match value {
        NirValue::Temp { ty: t, .. } => t.kind == ty.kind && t.width == ty.width,
        NirValue::IntegerConst { ty: t, .. } => ty.kind == NirTypeKind::Integer(*t),
        _ => false,
    }
}

fn fresh(next: &mut u32) -> TempId {
    let id = TempId(*next);
    *next += 1;
    id
}

// Only scalar arguments and computed SSA values can cross the boundary.
// Nothing here substitutes a place for a by-value parameter.
#[derive(Default, Clone)]
struct Bindings {
    temps: BTreeMap<TempId, NirValue>,
    output: Option<(LocalId, NirValue)>,
}

impl Bindings {
    fn resolve(&self, v: &NirValue) -> Option<NirValue> {
        match v {
            NirValue::Temp { id, ty } => self.temps.get(id).filter(|v| typed(v, ty)).cloned(),
            NirValue::IntegerConst { .. } => Some(v.clone()),
            _ => None,
        }
    }

    fn scalar(
        &mut self,
        op: &NirOp,
        r: &NirRoutine,
        args: &[NirValue],
        next: &mut u32,
        out: &mut Vec<NirOp>,
    ) -> Option<()> {
        match op {
            NirOp::Load { dest, place, ty } => {
                let value = match place.kind {
                    NirPlaceKind::Param { id, .. } => {
                        args.get(r.params.iter().position(|p| p.id == id)?)?
                    }
                    NirPlaceKind::Local { id, .. } => {
                        &self.output.as_ref().filter(|(output, _)| id == *output)?.1
                    }
                    _ => return None,
                };
                if !typed(value, ty) {
                    return None;
                }
                self.temps.insert(*dest, value.clone());
            }
            NirOp::Binary {
                dest,
                ty,
                op:
                    op @ (NirBinaryOp::Add
                    | NirBinaryOp::Sub
                    | NirBinaryOp::And
                    | NirBinaryOp::Or
                    | NirBinaryOp::Xor),
                left,
                right,
            } => {
                let id = fresh(next);
                out.push(NirOp::Binary {
                    dest: id,
                    ty: ty.clone(),
                    op: *op,
                    left: self.resolve(left)?,
                    right: self.resolve(right)?,
                });
                self.temps.insert(*dest, temp(id, ty));
            }
            _ => return None,
        }
        Some(())
    }
}

pub(super) fn expand(
    p: &NirProgram,
    caller: &NirRoutine,
    c: &Consumer,
    id: RoutineId,
    sig: &NirCallableSignature,
    args: &[NirValue],
    next: &mut u32,
) -> Option<Expansion> {
    let r = p.routines.iter().find(|r| r.id == id)?;
    if caller.id == id
        || !defined(r)
        || sig.id != r.signature.id
        || sig.result.as_ref()?.kind != c.capture.kind
        || args.len() != r.params.len()
        || args.iter().zip(&r.params).any(|(a, p)| !typed(a, &p.ty))
    {
        return None;
    }
    let entry = r.blocks.first()?;
    let NirTerminator::Branch {
        condition,
        then_edge,
        else_edge,
    } = &entry.terminator
    else {
        return None;
    };
    let (
        NirOp::Compare {
            dest,
            ty,
            op,
            left,
            right,
            operand_ty,
        },
        prefix,
    ) = entry.ops.split_last()?
    else {
        return None;
    };
    if *condition != temp(*dest, ty) || !then_edge.args.is_empty() || !else_edge.args.is_empty() {
        return None;
    }
    if prefix.iter().any(|op| matches!(op, NirOp::Call { .. })) {
        return helper::expand(p, caller, c, r, args, next);
    }
    if r.blocks
        .iter()
        .flat_map(|b| &b.ops)
        .any(|op| matches!(op, NirOp::Call { .. }))
    {
        return None;
    }
    let mut bindings = Bindings::default();
    let mut guard = vec![];
    for op in prefix {
        bindings.scalar(op, r, args, next, &mut guard)?;
    }
    let test = fresh(next);
    guard.push(NirOp::Compare {
        dest: test,
        ty: ty.clone(),
        op: *op,
        operand_ty: operand_ty.clone(),
        left: bindings.resolve(left)?,
        right: bindings.resolve(right)?,
    });
    for (on_true, edge) in [(true, then_edge), (false, else_edge)] {
        let block = r.blocks.iter().find(|b| b.id == edge.target)?;
        let mut hit = vec![];
        if let Some(value) = constructor(r, block, c, args, bindings.clone(), next, &mut hit) {
            return Some(Expansion {
                helper: None,
                result_bytes: c.capture.width?.get(),
                guard,
                hit,
                value,
                condition: temp(test, ty),
                on_true,
            });
        }
    }
    None
}

// Require a complete private image with the tag last. Address formation
// is legal only inside an isolated, single-use gap-fill sequence.
fn constructor(
    r: &NirRoutine,
    b: &NirBlock,
    c: &Consumer,
    args: &[NirValue],
    mut bindings: Bindings,
    next: &mut u32,
    hit: &mut Vec<NirOp>,
) -> Option<Option<NirValue>> {
    let NirTerminator::Return(Some(NirValue::Aggregate { place })) = &b.terminator else {
        return None;
    };
    let id = private_local(r, place, NirLocalPurpose::AggregateCapture)?;
    let size = c.capture.width?.get();
    if place.ty.as_ref()?.kind != c.capture.kind || size > 8 {
        return None;
    }
    let (NirOp::Store { place, ty, src }, mut ops) = b.ops.split_last()? else {
        return None;
    };
    if field(place, id, ty)? != 0
        || ty.kind != NirTypeKind::Integer(NirIntegerType::U8)
        || src != c.tag
    {
        return None;
    }
    let storage = NirStorageId::Local(id);
    if r.blocks.iter().any(|other| {
        other.id != b.id
            && (terminator_references(&other.terminator).contains(&storage)
                || other
                    .ops
                    .iter()
                    .any(|op| op_references(op).contains(&storage)))
    }) {
        return None;
    }
    let mut value = None;
    let mut filled = 1;
    while let Some((op, rest)) = ops.split_first() {
        match op {
            NirOp::Store { place, ty, src } => {
                let (offset, expected) = c.field?;
                if value.is_some()
                    || offset != filled
                    || field(place, id, ty)? != offset
                    || expected.kind != ty.kind
                {
                    return None;
                }
                let scalar = bindings.resolve(src)?;
                if !typed(&scalar, ty) {
                    return None;
                }
                value = Some(scalar);
                filled += ty.width?.get();
            }
            NirOp::AddrOf {
                place,
                dest,
                pointee_volatile: false,
                ..
            } => {
                if direct_storage_id(place) != Some(storage) {
                    return None;
                }
                let [
                    NirOp::Cast {
                        src: NirValue::Temp { id: base, .. },
                        dest: ptr,
                        kind: NirCastKind::Pointer,
                        ..
                    },
                    NirOp::Store {
                        place:
                            NirPlace {
                                kind:
                                    NirPlaceKind::Index {
                                        base_addr: NirValue::Temp { id: address, .. },
                                        index,
                                        elem_size,
                                        ..
                                    },
                                ..
                            },
                        ty,
                        src,
                    },
                    tail @ ..,
                ] = rest
                else {
                    return None;
                };
                let uses = NirUseDef::from_routine(r);
                if base != dest
                    || address != ptr
                    || uses.use_count(*dest) != 1
                    || uses.use_count(*ptr) != 1
                    || index.as_integer_const()?.0 != u64::from(filled)
                    || elem_size.get() != 1
                    || ty.width?.get() != 1
                    || src.as_integer_const()?.0 != 0
                {
                    return None;
                }
                filled += 1;
                ops = tail;
                continue;
            }
            _ => bindings.scalar(op, r, args, next, hit)?,
        }
        ops = rest;
    }
    (filled == size && value.is_some() == c.field.is_some()).then_some(value)
}
