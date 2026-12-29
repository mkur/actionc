//! A missing public byte may survive only until a guaranteed independent
//! overwrite. This proof uses logical references before any homes are chosen.
use super::direct::Plan;
use super::*;
use crate::mir6502::analysis::{
    effects::{classify_op, classify_terminator},
    known_callees::fixed_storage_address,
};
use std::collections::BTreeSet;

const MAX_POINTS: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Point {
    routine: RoutineId,
    block: MirBlockId,
    index: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Evidence {
    point: Point,
    pub reason: &'static str,
}

impl Evidence {
    pub(super) fn detail(self) -> serde_json::Value {
        serde_json::json!({"routine":self.point.routine.0, "block":self.point.block.0,
            "op":self.point.index,"reason":self.reason})
    }
}

struct Proof<'a> {
    program: &'a MirProgram,
    origin: u16,
    slot: MirFixedZpSlot,
    fuel: usize,
}

// Unknown backing is never evidence of either disjointness or an overwrite.
fn overlaps(start: u16, bytes: u16, slot: MirFixedZpSlot) -> bool {
    u16::from(slot.0).wrapping_sub(start) < bytes
}

impl Proof<'_> {
    fn may_read(&self, r: &MirRoutine, mem: &MirMem, bytes: u16) -> bool {
        if let Some(start) = fixed_storage_address(self.program, mem) {
            return overlaps(start, bytes, self.slot);
        }
        // Only in-bounds references into separately allocated source objects.
        // The ABI byte is reserved across this expansion, including omissions.
        if self.origin < 0x100 {
            return true;
        }
        let (offset, size) = match *mem {
            MirMem::Global { id, offset } => (
                offset,
                self.program
                    .globals
                    .iter()
                    .find(|g| g.id == id && matches!(g.backing, MirGlobalBacking::Ordinary { .. }))
                    .map(|g| g.logical_size(g.storage_size)),
            ),
            MirMem::Local { id, offset } => (
                offset,
                r.frame
                    .locals
                    .iter()
                    .find(|s| s.base == MirStorageBase::Local(id) && s.offset == 0)
                    .map(|s| s.logical_size(s.storage_size)),
            ),
            MirMem::Param { id, offset } => (
                offset,
                r.frame
                    .params
                    .iter()
                    .find(|s| s.base == MirStorageBase::Param(id) && s.offset == 0)
                    .map(|s| s.storage_size),
            ),
            _ => return true,
        };
        !offset
            .checked_add(bytes)
            .zip(size)
            .is_some_and(|(end, size)| end <= size)
    }

    fn operation(&self, r: &MirRoutine, op: &MirOp) -> Result<bool, &'static str> {
        // Restrict implicit inputs to operations with complete pre-home
        // footprints. In particular arithmetic helpers may take error paths.
        match op {
            MirOp::LoadImm { .. }
            | MirOp::Move { .. }
            | MirOp::Compare { .. }
            | MirOp::Unary { .. }
            | MirOp::Extend { .. }
            | MirOp::Truncate { .. }
            | MirOp::Load {
                src: MirAddr::Direct(_),
                ..
            }
            | MirOp::Store {
                dst: MirAddr::Direct(_),
                ..
            }
            | MirOp::Binary {
                op:
                    MirBinaryOp::Add
                    | MirBinaryOp::Sub
                    | MirBinaryOp::And
                    | MirBinaryOp::Or
                    | MirBinaryOp::Xor,
                ..
            }
            | MirOp::Binary {
                op: MirBinaryOp::Lsh | MirBinaryOp::Rsh,
                right: MirValue::ConstU8(_) | MirValue::ConstU16(_),
                ..
            } => {}
            MirOp::Call { .. } => return Err("call"),
            MirOp::Load { .. }
            | MirOp::Store { .. }
            | MirOp::LoadIndirect { .. }
            | MirOp::StoreIndirect { .. } => return Err("indirect"),
            _ => return Err("unproved-effect"),
        }
        let effects = classify_op(op);
        let m = &effects.memory;
        if m.blocks_motion()
            || m.opaque
            || m.indirect_reads
            || m.indirect_writes
            || m.structured_reads != MirMemoryEffect::None
            || m.structured_writes != MirMemoryEffect::None
            || effects.homes.unknown_reads
            || !effects.addresses.pair_reads.is_empty()
        {
            return Err("unproved-effect");
        }
        if m.direct_reads
            .iter()
            .any(|a| self.may_read(r, &a.base, a.bytes))
        {
            return Err("read-or-alias");
        }
        let MirOp::Store {
            dst: MirAddr::Direct(mem),
            width,
            ..
        } = op
        else {
            return Ok(false);
        };
        // Only an actual unconditional store may end a path. Test reads
        // first even if a single instruction both reads and writes the byte.
        Ok(
            fixed_storage_address(self.program, mem).is_some_and(|start| {
                overlaps(
                    start,
                    crate::mir6502::abi::action_arg_width_bytes(*width),
                    self.slot,
                )
            }),
        )
    }

    fn check(&mut self, entry: Point) -> Result<(), Evidence> {
        let mut pending = vec![(entry, false)];
        let mut active = BTreeSet::new();
        let mut done = BTreeSet::new();
        while let Some((point, finish)) = pending.pop() {
            if finish {
                active.remove(&point);
                done.insert(point);
                continue;
            }
            if done.contains(&point) {
                continue;
            }
            let blocked = |reason| Evidence { point, reason };
            if !active.insert(point) {
                return Err(blocked("cycle"));
            }
            self.fuel = self
                .fuel
                .checked_sub(1)
                .ok_or_else(|| blocked("work-limit"))?;
            pending.push((point, true));
            let r = self
                .program
                .routines
                .iter()
                .find(|r| r.id == point.routine)
                .ok_or_else(|| blocked("missing-routine"))?;
            let b = r
                .blocks
                .iter()
                .find(|b| b.id == point.block)
                .ok_or_else(|| blocked("missing-block"))?;
            if let Some(op) = b.ops.get(point.index) {
                if !self.operation(r, op).map_err(blocked)? {
                    pending.push((
                        Point {
                            index: point.index + 1,
                            ..point
                        },
                        false,
                    ));
                }
                continue;
            }
            let term = classify_terminator(&b.terminator);
            if !term.memory.reads.is_empty() || term.memory.blocks_motion() {
                return Err(blocked("edge-read"));
            }
            let edge = |e: &MirEdge| {
                (
                    Point {
                        block: e.target,
                        index: 0,
                        ..point
                    },
                    false,
                )
            };
            match &b.terminator {
                MirTerminator::Branch {
                    cond: MirCond::BoolValue(_),
                    then_edge,
                    else_edge,
                } => {
                    pending.push(edge(else_edge));
                    pending.push(edge(then_edge));
                }
                MirTerminator::Jump(e) => pending.push(edge(e)),
                _ => return Err(blocked("return")),
            }
        }
        Ok(())
    }
}

pub(super) fn prove(
    program: &MirProgram,
    caller: RoutineId,
    origin: u16,
    plan: &mut Plan<'_>,
    trace: &crate::mir6502::trace::Trace,
) {
    let mut proof = Proof {
        program,
        slot: plan.slot,
        origin,
        fuel: MAX_POINTS,
    };
    let mut checked = BTreeMap::new();
    for site in plan.sites.values_mut() {
        for exit in &mut site.exits {
            let entry = Point {
                routine: caller,
                block: exit.target,
                index: 0,
            };
            exit.proof = Some(*checked.entry(entry).or_insert_with(|| proof.check(entry)));
        }
    }
    trace.count("inline_observation_points", MAX_POINTS - proof.fuel);
    trace.count("inline_observation_queries", checked.len());
}
