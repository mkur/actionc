//! Form the odd factor in A. Keep a copy in Y while extracting the high
//! bits into X, then shift the low bits into position. No new scratch.
use super::{
    bounds::{Bounded, binary, imm, transfer},
    *,
};
use crate::mir6502::byte_products::factors;

pub(super) fn expand(p: &Bounded) -> Option<Vec<MirOp>> {
    let (factor, q) = factors::decode(p.stride)?;
    let odd = 1u16.checked_add(1u16.checked_shl(factor.count.into())?)?;
    let max = p.maximum.checked_add_signed(-p.adjustment)?;
    if u16::from(max.max(p.maximum)).checked_mul(odd)? > 255 {
        return None;
    }
    let mut ops = vec![
        window::load(A, &p.row),
        binary(MirBinaryOp::Lsh, factor.count),
    ];
    let mut add = binary(MirBinaryOp::Add, 0);
    if let MirOp::Binary { right, .. } = &mut add {
        *right = MirValue::PointerCell(p.row.clone())
    }
    ops.push(add);
    if p.adjustment != 0 {
        ops.push(binary(
            if p.adjustment > 0 {
                MirBinaryOp::Add
            } else {
                MirBinaryOp::Sub
            },
            odd as u8,
        ))
    }
    if u16::from(p.maximum) * u16::from(p.stride) > 255 {
        ops.extend([
            transfer(Y, A),
            binary(MirBinaryOp::Rsh, 8 - q),
            transfer(X, A),
            transfer(A, Y),
        ]);
    } else {
        ops.push(imm(X, 0))
    }
    if q != 0 {
        ops.push(binary(MirBinaryOp::Lsh, q))
    }
    Some(ops)
}
