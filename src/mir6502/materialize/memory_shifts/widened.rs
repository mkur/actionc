//! Repeated low ASL / high ADC steps with a known zero initial high byte.
use super::*;
use crate::mir6502::analysis::effects::MirFlagSet;
use crate::mir6502::ir::{MirBlock, MirCarryIn::*, MirCarryOut::*};

const A: MirDef = MirDef::Reg(MirReg::A);
const BYTE: MirWidth = MirWidth::Byte;

fn shift(carry: bool) -> MirOp {
    MirOp::Binary {
        op: MirBinaryOp::Lsh,
        dst: A,
        left: MirValue::Def(A),
        right: MirValue::ConstU8(1),
        width: BYTE,
        carry_in: carry.then_some(FromPrevious),
        carry_out: if carry { Ignore } else { Produce },
    }
}

fn add(right: MirValue, carry: MirCarryIn, carry_out: MirCarryOut) -> MirOp {
    MirOp::Binary {
        op: MirBinaryOp::Add,
        dst: A,
        left: MirValue::Def(A),
        right,
        width: BYTE,
        carry_in: Some(carry),
        carry_out,
    }
}

fn load(mem: &MirMem) -> MirOp {
    MirOp::Load {
        dst: A,
        src: MirAddr::Direct(mem.clone()),
        width: BYTE,
    }
}

fn store(op: &MirOp) -> Option<&MirMem> {
    match op {
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            src: MirValue::Def(A),
            width: BYTE,
        } => Some(mem),
        _ => None,
    }
}

fn imm(value: u16) -> MirOp {
    MirOp::LoadImm {
        dst: A,
        width: BYTE,
        value,
    }
}

pub(super) fn possible(ops: &[MirOp]) -> bool {
    ops.len() >= 11 && ops[0] == shift(false) && ops[2] == imm(0)
}

pub(super) fn owned_lanes(program: &MirProgram) -> BTreeMap<RoutineId, BTreeSet<MirMem>> {
    use crate::mir6502::analysis::storage_ownership::{StorageOwnership, StorageRole};
    let ownership = std::cell::LazyCell::new(|| StorageOwnership::new(program));
    let mut lanes = BTreeMap::new();
    for r in &program.routines {
        for window in r
            .blocks
            .iter()
            .flat_map(|b| b.ops.windows(11))
            .filter(|w| possible(w))
        {
            for mem in [store(&window[1]), store(&window[4])].into_iter().flatten() {
                if ownership.role(r.id, mem) == StorageRole::Temporary {
                    lanes
                        .entry(r.id)
                        .or_insert_with(BTreeSet::new)
                        .insert(mem.clone());
                }
            }
        }
    }
    lanes
}

pub(super) fn select(
    r: &MirRoutine,
    b: &MirBlock,
    start: usize,
    ctx: &PostHomeRewriteContext<'_, '_>,
    layout: &MaterializeLayout,
    owned: &BTreeSet<MirMem>,
) -> Option<MirPostHomeRewritePlan> {
    let ops = &b.ops[start..];
    if !possible(ops) || ops[3] != add(MirValue::ConstU8(0), FromPrevious, Ignore) {
        return None;
    }
    let low = store(&ops[1])?;
    let high = store(&ops[4])?;
    if low == high || !owned.contains(low) || !owned.contains(high) {
        return None;
    }
    let double = add(MirValue::PointerCell(high.clone()), FromPrevious, Ignore);
    let step = [
        load(low),
        shift(false),
        ops[1].clone(),
        load(high),
        double.clone(),
        ops[4].clone(),
    ];
    let rest = ops[5..].strip_prefix(&step)?;
    let extra = if rest.starts_with(&step) { 2 } else { 1 };
    let end = 5 + extra * step.len();
    let mut body = ops[..3].to_vec();
    body.push(shift(true));
    for _ in 0..extra {
        body.push(MirOp::UpdateMem {
            op: MirUpdateOp::Asl,
            mem: low.clone(),
            width: BYTE,
        });
        body.push(shift(true));
    }
    // Price the unchanged prefix and final high store on both sides.
    // Compare the cheapest original (9 bytes/12 cycles + 11/17 per extra bit)
    // against the most expensive replacement (10/14 + 4/8).
    let saving = (7 * extra - 1, 9 * extra - 2);
    let plan = |n, replacement, exit, stat, bonus: (usize, usize)| {
        let mut p = structural_plan(
            r,
            ctx,
            b.id,
            start..start + end + n,
            replacement,
            exit,
            stat,
            46,
        )?;
        p.estimated_byte_saving = (saving.0 + bonus.0) as u16;
        p.estimated_cycle_saving = (saving.1 + bonus.1) as u16;
        Some(p)
    };
    let tail = &ops[end..];
    // Adding a page multiple leaves low intact and supplies C=0 to the
    // high addition. That last ADC also restores the original V.
    if let [
        zero,
        adc,
        save_low,
        MirOp::LoadImm {
            dst: A,
            value,
            width: BYTE,
        },
        high_adc,
        save_high,
        ..,
    ] = tail
        && *zero == imm(0)
        && *adc == add(MirValue::PointerCell(low.clone()), Clear, Produce)
        && save_low == &ops[1]
        && high_adc == &double
        && save_high == &ops[4]
        && let Ok(k) = u8::try_from(*value)
    {
        let mut direct = body.clone();
        direct.push(add(MirValue::ConstU8(k), Clear, Ignore));
        direct.push(save_high.clone());
        if let Some(p) = plan(
            6,
            direct,
            MirExitStateChange::default(),
            "private-widened-shift-add",
            (8, 12),
        ) {
            return Some(p);
        }
    }
    // Keep source-order stores. TAX replaces at least a high store/load
    // pair. Ask liveness for X and for the final A and N/Z differences.
    if let [lo, dst, hi, upper, ..] = tail
        && *lo == load(low)
        && *hi == load(high)
        && let Some(target) = store(dst)
        && layout.mem_allows_word_lane_store_reordering(target)
        && store(upper) == Some(&offset_mem(target, 1))
    {
        let x = MirDef::Reg(MirReg::X);
        let mut direct = body.clone();
        direct.extend([
            MirOp::Move {
                dst: x.clone(),
                src: MirValue::Def(A),
                width: BYTE,
            },
            lo.clone(),
            dst.clone(),
            MirOp::Store {
                dst: MirAddr::Direct(offset_mem(target, 1)),
                src: MirValue::Def(x),
                width: BYTE,
            },
        ]);
        let changes = MirExitStateChange {
            registers: MirRegisterSet {
                a: true,
                x: true,
                ..Default::default()
            },
            flags: MirFlagSet {
                n: true,
                z: true,
                v: true,
                c: false,
            },
            ..Default::default()
        };
        if let Some(p) = plan(4, direct, changes, "private-widened-shift-store", (3, 4)) {
            return Some(p);
        }
    }
    body.push(ops[4].clone());
    let exit = MirExitStateChange {
        flags: MirFlagSet {
            v: true,
            ..Default::default()
        },
        ..Default::default()
    };
    plan(0, body, exit, "private-widened-shift", (0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::ir::*;

    fn example() -> MirRoutine {
        let low = MirMem::Spill {
            id: MirSpillId(0),
            offset: 0,
        };
        let high = MirMem::Spill {
            id: MirSpillId(1),
            offset: 0,
        };
        let mut r = super::super::tests::routine(low.clone(), false, false);
        r.frame.spills.push(MirSpillId(1));
        let save = |mem: &MirMem| MirOp::Store {
            dst: MirAddr::Direct(mem.clone()),
            src: MirValue::Def(A),
            width: BYTE,
        };
        r.blocks[0].ops = vec![
            shift(false),
            save(&low),
            imm(0),
            add(MirValue::ConstU8(0), FromPrevious, Ignore),
            save(&high),
            load(&low),
            shift(false),
            save(&low),
            load(&high),
            add(MirValue::PointerCell(high.clone()), FromPrevious, Ignore),
            save(&high),
        ];
        r
    }

    #[test]
    fn widened_shift_needs_private_lanes_an_exact_chain_and_dead_overflow() {
        for case in 0..6 {
            let mut r = example();
            let ops = &mut r.blocks[0].ops;
            match case {
                1 => ops[4] = ops[1].clone(),
                2 => ops[9] = add(MirValue::ConstU8(2), FromPrevious, Ignore),
                3 => {
                    if let MirOp::Binary { carry_in, .. } = &mut ops[9] {
                        *carry_in = Some(Clear);
                    }
                }
                4 => {
                    let end = MirEdge {
                        target: MirBlockId(1),
                        args: vec![],
                    };
                    r.blocks[0].terminator = MirTerminator::Branch {
                        cond: MirCond::FlagTest(MirFlagTest::VSet),
                        then_edge: end.clone(),
                        else_edge: end,
                    };
                    r.blocks.push(MirBlock {
                        id: MirBlockId(1),
                        label: "exit".into(),
                        params: vec![],
                        ops: vec![],
                        terminator: MirTerminator::Return,
                    });
                }
                5 => {
                    for op in ops {
                        match op {
                            MirOp::Load {
                                src: MirAddr::Direct(mem),
                                ..
                            }
                            | MirOp::Store {
                                dst: MirAddr::Direct(mem),
                                ..
                            } if matches!(
                                mem,
                                MirMem::Spill {
                                    id: MirSpillId(0),
                                    ..
                                }
                            ) =>
                            {
                                *mem = MirMem::FixedZeroPage(MirFixedZpSlot(0xae))
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            let original = r.clone();
            super::super::tests::check(&mut r);
            assert_eq!(r != original, case == 0, "case {case}");
        }
    }
}
