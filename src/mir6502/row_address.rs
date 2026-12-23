//! Selection of byte reads through a word displacement and a byte column.
use super::{ir::*, trace::Trace};

const A: MirDef = MirDef::Reg(MirReg::A);
const PAIR: MirAddressConsumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
    lo: MirFixedZpSlot(0xac),
});

// A shape filter only. Include compact tails where A still holds the low byte.
fn candidate(ops: &[MirOp]) -> bool {
    matches!(
        ops,
        [
            MirOp::MaterializeIndexedAddress {
                base: MirValue::Word { .. },
                index: MirValue::Word { .. },
                scale: 1,
                consumer: PAIR,
            },
            MirOp::LoadIndirect {
                consumer: PAIR,
                dst: A,
                offset: 0
            }
        ]
    )
}

pub(super) fn inventory(p: &MirProgram, trace: &Trace) {
    if !trace.enabled() {
        return;
    }
    let mut loads = 0;
    let mut calls = 0;
    for b in p.routines.iter().flat_map(|r| &r.blocks) {
        loads += b.ops.windows(2).filter(|w| candidate(w)).count();
        calls += b
            .ops
            .iter()
            .filter(|op| {
                matches!(
                    op,
                    MirOp::RuntimeHelper {
                        helper: MirRuntimeHelper::Mul
                            | MirRuntimeHelper::MulByte
                            | MirRuntimeHelper::MulByteShiftAdd { .. },
                        ..
                    }
                )
            })
            .count();
    }
    trace.event(
        "row-address-final",
        || serde_json::json!({"word_index_loads":loads, "multiplications":calls}),
    );
}

#[cfg(test)]
mod tests;

/// Source identities, never a promise that the current machine code still
/// implements this access. Selection rechecks the operands and the live CFG.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Read {
    pub owner: RoutineId,
    pub block: MirBlockId,
    pub base: MirMem,
    pub col: MirMem,
    pub product: Option<Product>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Product {
    pub row: MirMem,
    pub width: MirWidth,
    pub adjustment: i8,
    pub stride: u8,
}
