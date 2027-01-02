//! Static estimates for binding-sensitive byte operations. Positive means
//! smaller or faster. No path frequency and no authority to allocate.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Saving {
    pub bytes: i64,
    pub cycles: i64,
    pub unknown: usize,
}

fn access(lane: Option<MirParamLane>, via: MirReg, indexed_y: bool) -> Option<(i64, i64)> {
    use MirReg::*;
    match lane {
        None => Some((3, 4)),
        Some(MirParamLane::ZeroPage(_)) => Some((2, 3)),
        Some(MirParamLane::Reg(Y)) if indexed_y => None,
        Some(MirParamLane::Reg(reg)) if reg == via => Some((0, 0)),
        Some(MirParamLane::Reg(reg)) if reg == A || via == A => Some((1, 2)),
        // There is no direct X/Y transfer. Using A requires a separate
        // liveness proof and may force a restore elsewhere.
        _ => None,
    }
}

pub(super) fn estimate(input: &MirProgram, actual: &MirRoutine, candidate: &MirRoutine, scratch: Option<&[MirFixedZpSlot]>) -> Saving {
    let mut result = Saving::default();
    for op in actual.blocks.iter().flat_map(|b| &b.ops) {
        let facts = crate::mir6502::analysis::effects::classify_op(op);
        let via = match op {
            MirOp::Load {
                dst: MirDef::Reg(r),
                ..
            }
            | MirOp::Store {
                src: MirValue::Def(MirDef::Reg(r)),
                ..
            } => Some(*r),
            _ => None,
        };
        let m = &facts.memory;
        for a in m.direct_reads.iter().chain(&m.direct_writes) {
            for offset in 0..a.bytes {
                let lane = candidate.frame.object_lane(&a.base, offset);
                if lane.is_none() {
                    continue;
                }
                let Some((b, c)) =
                    via.and_then(|reg| access(lane, reg, m.indirect_reads || m.indirect_writes))
                else {
                    result.unknown += 1;
                    continue;
                };
                result.bytes += 3 - b;
                result.cycles += 4 - c;
            }
        }
    }
    // A changed capture sequence or displaced scratch needs actual
    // expansion. Never convert these into a fictitious instruction cost.
    let old = crate::mir6502::abi::direct_param_capture(actual);
    let new = crate::mir6502::abi::direct_param_capture(candidate);
    result.unknown += usize::from(old != new);
    result.unknown += crate::mir6502::materialize::displaced_scratch_bytes(
        input,
        &actual.frame,
        &candidate.frame,
        scratch,
    )
    .len();
    result
}

#[cfg(test)]
#[atari_test::case]
fn standalone_price_separates_bytes_cycles_and_unavailable_transfers() {
    use MirReg::*;
    let reg = |r| Some(MirParamLane::Reg(r));
    assert_eq!(access(None, A, false), Some((3, 4)));
    assert_eq!(
        access(Some(MirParamLane::ZeroPage(MirFixedZpSlot(0x90))), A, false),
        Some((2, 3))
    );
    assert_eq!(access(reg(A), A, false), Some((0, 0)));
    for r in [X, Y] {
        assert_eq!(access(reg(r), A, false), Some((1, 2)));
    }
    assert_eq!(access(reg(X), Y, false), None);
    assert_eq!(access(reg(Y), A, true), None);
}

// Compare like-for-like forms only. Require a Pareto improvement so an
// unresolved path or a bytes/cycles conflict retains the original ranking.
pub(super) fn prefer(a: Saving, b: Saving, pressure: Option<(usize, usize)>) -> Option<bool> {
    if a.unknown != 0 || b.unknown != 0 {
        return None;
    }
    if a.bytes == b.bytes && a.cycles == b.cycles {
        return pressure.filter(|(x, y)| x != y).map(|(x, y)| x < y);
    }
    if a.bytes >= b.bytes && a.cycles >= b.cycles {
        Some(true)
    } else if a.bytes <= b.bytes && a.cycles <= b.cycles {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_estimated_order_declines_incomparable_forms() {
    let a = Saving {
        bytes: 2,
        cycles: 3,
        unknown: 0,
    };
    assert_eq!(prefer(a, a, Some((6, 8))), Some(true));
    assert_eq!(prefer(a, a, None), None);
    assert_eq!(
        prefer(
            a,
            Saving {
                bytes: 1,
                cycles: 4,
                ..a
            },
            None
        ),
        None
    );
    assert_eq!(prefer(a, Saving { unknown: 1, ..a }, None), None);
    assert_eq!(prefer(a, Saving::default(), None), Some(true));
}
