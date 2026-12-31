//! Two successive lookups in a counted loop. Keep the counter in memory.
//! X holds the first lookup and Y holds the second. Preserve named stores.
use super::super::indexes::posthome_mem_address;
use super::*;
use crate::mir6502::ir::{MirBinaryOp, MirCarryOut, MirRegisterSet};
use crate::mir6502::materialize::{MirDiagnostic, MirPeepholeStats, record_prehome_rewrite_result};
use crate::mir6502::rewrite::context::{MirExitStateChange, PostHomeRewriteContext};
use crate::mir6502::rewrite::driver::MirPostHomeRewriteDriver;
use crate::mir6502::rewrite::plan::MirPostHomeRewritePlan;
use crate::mir6502::rewrite::posthome::structural_plan;

// Only this selector can certify a changed input register on an ordered
// store. Bind both instruction streams to the snapshot and physical homes.
// The driver still checks all discarded definitions and live exit state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct OrderedIndexStores {
    routine: crate::mir6502::ir::RoutineId,
    point: crate::mir6502::analysis::sites::MirProgramPoint,
    slots: Vec<crate::mir6502::ir::MirZpAllocation>,
    before: Vec<MirOp>,
    after: Vec<MirOp>,
}

impl OrderedIndexStores {
    pub(in crate::mir6502) fn matches(
        &self,
        r: &MirRoutine,
        ops: &[MirOp],
        plan: &MirPostHomeRewritePlan,
    ) -> bool {
        self.routine == r.id
            && self.point.generation == plan.generation
            && self.point.site
                == (MirSite::Op {
                    block: plan.block,
                    op_index: plan.range.start,
                })
            && self.slots == r.frame.zero_page_allocations
            && self.before == ops
            && self.after == plan.replacement
    }
}

fn direct_load(op: &MirOp, reg: MirReg) -> Option<&MirMem> {
    match op {
        MirOp::Load {
            dst: MirDef::Reg(r),
            src: MirAddr::Direct(m),
            width: MirWidth::Byte,
        } if *r == reg => Some(m),
        _ => None,
    }
}

struct Index<'a> {
    reg: MirReg,
    homes: Vec<&'a MirMem>,
}

impl Index<'_> {
    fn reload(&self, op: &MirOp, reg: MirReg) -> bool {
        direct_load(op, reg).is_some_and(|m| self.homes.contains(&m))
    }
}

// Both the named and temporary homes of a result can be present. Retain
// every named store. The rewrite driver checks that removed private stores
// have no consumers outside the window, including through the back edge.
fn lookup<'a>(
    ops: &'a [MirOp],
    at: &mut usize,
    out: &mut Vec<MirOp>,
    r: &MirRoutine,
    layout: &MaterializeLayout,
    reg: MirReg,
) -> Option<Index<'a>> {
    let MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::AbsoluteIndexedY { base },
        width: MirWidth::Byte,
    } = ops.get(*at)?
    else {
        return None;
    };
    layout.byte_array_address(base)?;
    let base = base.clone();
    let src = match reg {
        MirReg::X => MirAddr::AbsoluteIndexedY { base },
        MirReg::Y => MirAddr::AbsoluteIndexedX { base },
        _ => return None,
    };
    out.push(MirOp::Load {
        dst: MirDef::Reg(reg),
        src,
        width: MirWidth::Byte,
    });
    *at += 1;
    let mut homes = Vec::new();
    while let Some(MirOp::Store {
        dst: MirAddr::Direct(m),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    }) = ops.get(*at)
    {
        match m {
            MirMem::ZeroPage(_) => {}
            MirMem::Local { .. } if layout.mem_address(r.id, m)? < 256 => {
                out.push(MirOp::Store {
                    dst: MirAddr::Direct(m.clone()),
                    src: MirValue::Def(MirDef::Reg(reg)),
                    width: MirWidth::Byte,
                });
            }
            _ => return None,
        }
        homes.push(m);
        *at += 1;
    }
    (!homes.is_empty()).then_some(Index { reg, homes })
}

// A store immediately after a lookup consumes its result. A later
// store must either reload a captured index or load its own constant.
// No named memory read survives a volatile write.
fn ordered_store(
    ops: &[MirOp],
    at: &mut usize,
    out: &mut Vec<MirOp>,
    r: &MirRoutine,
    layout: &MaterializeLayout,
    indices: &[&Index<'_>],
    current: Option<MirReg>,
) -> bool {
    let Some(op) = ops.get(*at) else {
        return false;
    };
    let (source, offset) = if let Some(index) = indices.iter().find(|i| i.reload(op, MirReg::A)) {
        (index.reg, 1)
    } else if matches!(
        op,
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            width: MirWidth::Byte,
            ..
        }
    ) {
        (MirReg::A, 1)
    } else if let Some(reg) = current {
        (reg, 0)
    } else {
        return false;
    };
    let Some(MirOp::WriteVolatileByte {
        destination,
        source: MirReg::A,
    }) = ops.get(*at + offset)
    else {
        return false;
    };
    if !layout.mem_has_absolute_backing(destination)
        || !layout
            .mem_address(r.id, destination)
            .is_some_and(|a| a >= 0x100)
    {
        return false;
    }
    if source == MirReg::A {
        out.push(op.clone());
    }
    out.push(MirOp::WriteVolatileByte {
        destination: destination.clone(),
        source,
    });
    *at += offset + 1;
    true
}

fn candidate(
    r: &MirRoutine,
    layout: &MaterializeLayout,
    ctx: &PostHomeRewriteContext<'_, '_>,
    c: &MirCountedLoop,
) -> Option<MirPostHomeRewritePlan> {
    if c.shape != MirCountedLoopShape::HeadTested
        || c.direction != MirCountDirection::Ascending
        || c.signed
        || c.width != MirWidth::Byte
        || c.step != 1
        || c.body != c.latch
        || !matches!(c.induction, MirMem::Local { .. })
        || ctx.cfg().predecessors(c.body).len() != 1
    {
        return None;
    }
    let body = &r.blocks[ctx.cfg().block_index(c.body)?];
    let ops = body.ops.get(..body.ops.len().checked_sub(1)?)?;
    if direct_load(ops.first()?, MirReg::Y)? != &c.induction {
        return None;
    }
    let mut out = Vec::new();
    let mut at = 1;
    let first = lookup(ops, &mut at, &mut out, r, layout, MirReg::X)?;
    let mut ordered = ordered_store(
        ops,
        &mut at,
        &mut out,
        r,
        layout,
        &[&first],
        Some(first.reg),
    );
    if !first.reload(ops.get(at)?, MirReg::Y) {
        return None;
    }
    at += 1;
    let second = lookup(ops, &mut at, &mut out, r, layout, MirReg::Y)?;
    let mut addresses = BTreeSet::from([layout.mem_address(r.id, &c.induction)?]);
    for mem in first.homes.iter().chain(&second.homes) {
        if !addresses.insert(posthome_mem_address(r, layout, mem)?) {
            return None;
        }
    }

    // Only instructions which preserve both data registers. Track when
    // the original has established each input, including the accumulator.
    let (mut x_ready, mut y_ready, mut a_ready) = (false, false, false);
    while let Some(op) = ops.get(at) {
        if ordered_store(ops, &mut at, &mut out, r, layout, &[&first, &second], None) {
            ordered = true;
            a_ready = false;
            continue;
        }
        at += 1;
        if first.reload(op, first.reg) {
            x_ready = true;
            continue;
        }
        if second.reload(op, second.reg) {
            y_ready = true;
            continue;
        }
        let base = match op {
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src,
                width: MirWidth::Byte,
            } => {
                a_ready = true;
                match src {
                    MirAddr::AbsoluteIndexedX { base } if x_ready => base,
                    MirAddr::AbsoluteIndexedY { base } if y_ready => base,
                    _ => return None,
                }
            }
            MirOp::BinaryDirectIndexedByte {
                op: MirBinaryOp::And | MirBinaryOp::Or,
                source:
                    MirByteIndexedSource::Absolute {
                        base,
                        index: MirReg::X,
                    },
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            } if a_ready && x_ready => base,
            MirOp::Store {
                dst: MirAddr::AbsoluteIndexedY { base },
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            } if a_ready && y_ready => base,
            _ => return None,
        };
        layout.byte_array_address(base)?;
        out.push(op.clone());
    }
    if !x_ready || !y_ready || !a_ready {
        return None;
    }
    if ordered
        && first
            .homes
            .iter()
            .chain(&second.homes)
            .any(|m| !matches!(m, MirMem::ZeroPage(_)))
    {
        return None;
    }
    let mut plan = structural_plan(
        r,
        ctx,
        c.body,
        1..ops.len(),
        out,
        MirExitStateChange {
            registers: MirRegisterSet {
                x: true,
                y: true,
                ..Default::default()
            },
            flags: MirFlagSet {
                n: true,
                z: true,
                ..Default::default()
            },
            ..Default::default()
        },
        "counted-loop-table-indices",
        91,
    )?;
    if ordered {
        let proof = OrderedIndexStores {
            routine: r.id,
            point: ctx.point(MirSite::Op {
                block: c.body,
                op_index: 1,
            }),
            slots: r.frame.zero_page_allocations.clone(),
            before: ops[1..].to_vec(),
            after: plan.replacement.clone(),
        };
        plan.witness = Some(
            crate::mir6502::rewrite::plan::MirPostHomeWitness::OrderedIndexStores(Box::new(proof)),
        );
    }
    // The branch, setup, trip count and indexed addresses are unchanged.
    // Charge a possible new branch page crossing on every iteration.
    (plan.estimated_byte_saving > 0 && plan.estimated_cycle_saving > 1).then_some(plan)
}

pub(in crate::mir6502::materialize) fn select(
    r: &mut MirRoutine,
    layout: &MaterializeLayout,
    stats: &mut MirPeepholeStats,
) -> Result<(), Vec<MirDiagnostic>> {
    if r.frame.contains_source_asm
        || r.abi == crate::mir6502::ir::MirRoutineAbi::ExternalInterface
        || !r.blocks.iter().any(|b| {
            matches!(
                b.ops.get(1),
                Some(MirOp::Load {
                    src: MirAddr::AbsoluteIndexedY { .. },
                    ..
                })
            ) && matches!(
                b.ops.last(),
                Some(MirOp::UpdateMem {
                    op: MirUpdateOp::Inc,
                    ..
                })
            )
        })
    {
        return Ok(());
    }
    let mut driver = MirPostHomeRewriteDriver::default()
        .with_trace_named(&stats.trace, "counted-loop-table-indices");
    let result = driver
        .run_fixed_point(r, |r, ctx| {
            analyze_counted_loops(r)
                .iter()
                .filter_map(|c| candidate(r, layout, ctx, c))
                .collect()
        })
        .map_err(|error| {
            vec![MirDiagnostic::routine(
                &r.name,
                format!("loop table indices: {error:?}"),
            )]
        })?;
    record_prehome_rewrite_result(r.id, result, stats);
    Ok(())
}

// Called only after a profitable, proven rotation. Each subsequent entry
// can use the byte just compared instead of reloading the same counter.
// The first entry still executes its own LDY. CPY and CMP set identical
// N/Z/C for that byte, and the immediately following LDX defines N/Z.
pub(super) fn reuse_tested_index(r: &mut MirRoutine, plan: RotatedHeadTestedPlan) -> Option<()> {
    if plan.body != plan.latch
        || !matches!(plan.first_entry_state, RotatedHeadFirstEntryState::None)
    {
        return None;
    }
    let body = r.blocks.iter().position(|b| b.id == plan.body)?;
    let [
        first,
        MirOp::Load {
            dst: MirDef::Reg(MirReg::X),
            src: MirAddr::AbsoluteIndexedY { .. },
            width: MirWidth::Byte,
        },
        ..,
    ] = r.blocks[body].ops.as_slice()
    else {
        return None;
    };
    let counter = direct_load(first, MirReg::Y)?;
    let cfg = MirCfg::from_routine(r).ok()?;
    if !matches!(counter, MirMem::Local { .. }) || cfg.predecessors(plan.body).len() != 2 {
        return None;
    }
    let header = cfg.block_index(plan.header)?;
    let entry = cfg.block_index(plan.preheader)?;
    let [
        read,
        MirOp::Compare {
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(_),
            signed: false,
            width: MirWidth::Byte,
            ..
        },
    ] = r.blocks[header].ops.as_slice()
    else {
        return None;
    };
    if direct_load(read, MirReg::A)? != counter {
        return None;
    }
    let exit = *cfg
        .successors(plan.header)
        .iter()
        .find(|id| **id != plan.body)?;
    let live = MirMachineLiveness::analyze(r, &cfg);
    if !machine_register_dead_on_entry(&live, exit, MirReg::Y)
        || !machine_accumulator_dead_on_entry(&live, exit)
        || !machine_accumulator_dead_on_entry(&live, plan.body)
    {
        return None;
    }
    let initial = r.blocks[body].ops.remove(0);
    r.blocks[entry].ops.push(initial);
    if let [MirOp::Load { dst, .. }, MirOp::Compare { left, .. }] =
        r.blocks[header].ops.as_mut_slice()
    {
        *dst = MirDef::Reg(MirReg::Y);
        *left = MirValue::Def(MirDef::Reg(MirReg::Y));
    }
    Some(())
}
