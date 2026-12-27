//! Project a fixed-size permutation over final payload offsets. The actual
//! emitter still has to realize this projection, including its fixups.
use super::{
    super::{analysis::effects::classify_op, ir::*, preparation::Executable},
    Plan,
};
use crate::codegen::{AddressingMode, CodegenRelocationKind as Kind, decode_6502_opcode};
use crate::compiler::OptimizationGoal;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy)]
pub(super) struct Block {
    pub start: usize,
    pub term: Option<usize>,
    pub end: usize,
}

pub(super) struct Image<'a> {
    pub exe: &'a Executable,
    pub blocks: BTreeMap<(RoutineId, MirBlockId), Block>,
    // All relative fixups, including local skips within expanded MIR operations.
    pub branches: BTreeMap<usize, usize>,
    pub jumps: BTreeSet<usize>,
}

impl<'a> Image<'a> {
    pub fn new(exe: &'a Executable) -> Option<Self> {
        let layout = exe.layout.as_ref()?;
        let mut blocks = BTreeMap::new();
        let mut jumps = BTreeSet::new();
        let bytes = &exe.output.bytes;
        for ((rid, b, range), &term) in layout.blocks.iter().zip(&layout.terminators) {
            if let Some(t) = term {
                if t < range.start || t > range.end {
                    return None;
                }
                if t + 3 == range.end && bytes.get(t) == Some(&0x4c) {
                    jumps.insert(t);
                }
            }
            blocks.insert(
                (*rid, *b),
                Block {
                    start: range.start,
                    term,
                    end: range.end,
                },
            );
        }
        let mut branches = BTreeMap::new();
        for r in &exe.output.relocations {
            if r.kind == Kind::Relative8 {
                let pc = usize::from(r.value_offset).checked_sub(1)?;
                let target = usize::from(r.target_offset);
                if r.addend != 0 || bytes.get(pc + 1).copied() != displacement(pc, target) {
                    return None;
                }
                branches.insert(pc, target);
            }
        }
        Some(Self {
            exe,
            blocks,
            branches,
            jumps,
        })
    }
}

pub(super) fn displacement(pc: usize, target: usize) -> Option<u8> {
    i8::try_from(target as isize - (pc as isize + 2))
        .ok()
        .map(|d| d as u8)
}

pub(super) fn taken(origin: u16, pc: usize, target: usize) -> i32 {
    let base = usize::from(origin);
    3 + i32::from((base + pc + 2) >> 8 != (base + target) >> 8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Cost {
    pub entry: i32,
    pub saving: i32,
    pub trips: Option<u16>,
}

impl Cost {
    pub fn profitable(self) -> bool {
        self.saving > 0
            && match self.trips {
                Some(0 | 1) => false,
                Some(n) => self
                    .saving
                    .checked_mul(i32::from(n))
                    .is_some_and(|s| s > self.entry),
                None => self.entry <= 3 && 2 * self.saving > self.entry,
            }
    }
}

/// Recover only a surviving exact byte register recurrence. In particular,
/// do not use a previous memory counter's bound as a trip count.
fn count(r: &MirRoutine, p: &Plan) -> Option<u16> {
    let h = &r.blocks[p.start];
    let [
        MirOp::Compare {
            left: MirValue::Def(MirDef::Reg(reg @ (MirReg::X | MirReg::Y))),
            right: MirValue::ConstU8(limit),
            width: MirWidth::Byte,
            signed: false,
            op: MirCompareOp::Lt,
            ..
        },
    ] = h.ops.as_slice()
    else {
        return None;
    };
    let MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::CClear),
        then_edge,
        ..
    } = &h.terminator
    else {
        return None;
    };
    if then_edge.target != p.body {
        return None;
    }
    let MirOp::LoadImm {
        dst: MirDef::Reg(seed),
        value,
        width: MirWidth::Byte,
    } = r.blocks[p.start - 1].ops.last()?
    else {
        return None;
    };
    if reg != seed || *value > 255 {
        return None;
    }
    let mut inc = false;
    for block in &r.blocks[p.start + p.split..p.start + p.original.len()] {
        for op in &block.ops {
            if matches!(op, MirOp::UpdateReg { op: MirUpdateOp::Inc, reg: x } if reg == x) {
                if inc || block.id != p.latch {
                    return None;
                }
                inc = true;
            } else {
                let m = classify_op(op).machine;
                for flags in [
                    m.register_writes,
                    m.conservative_register_clobbers,
                    m.register_clobbers,
                ] {
                    if (*reg == MirReg::X && flags.x) || (*reg == MirReg::Y && flags.y) {
                        return None;
                    }
                }
            }
        }
    }
    inc.then(|| u16::from(*limit).saturating_sub(*value))
}

/// Original bytes [header .. body) [body .. jump) [jump .. jump+3)
/// become [jump] [body] [header]. A local skip to the old jump reaches
/// the end of the body, which is now the start of the test.
#[derive(Clone, Debug)]
pub(super) struct Rotation {
    pre: usize,
    pub head: usize,
    pub test: usize,
    pub body: usize,
    pub jump: usize,
    pub invert: bool,
}

impl Rotation {
    pub fn contains(&self, pc: usize) -> bool {
        (self.head..self.jump + 3).contains(&pc)
    }

    pub fn position(&self, pc: usize) -> usize {
        if !self.contains(pc) {
            pc
        } else if pc >= self.jump {
            self.head + (pc - self.jump)
        } else if pc >= self.body {
            self.head + 3 + (pc - self.body)
        } else {
            self.head + 3 + (self.jump - self.body) + (pc - self.head)
        }
    }

    pub fn target(&self, pc: usize, to: usize) -> usize {
        if pc == self.test && self.invert {
            self.position(self.body)
        } else if to == self.head && (self.pre..self.head).contains(&pc) {
            // A skip inside P (e.g. over INC high) ends at its terminator.
            // That was the same PC as H. It is now the relocated JMP.
            self.head
        } else if to == self.jump {
            self.position(self.head)
        } else {
            self.position(to)
        }
    }

    // A guard falls directly into P or skips the loop to its exit. The
    // join can follow some straight-line work on the loop's exit path.
    // An arbitrary edge into the moved strip has no such relationship.
    fn is_bypass(&self, image: &Image<'_>, r: &MirRoutine, p: &Plan, pc: usize, to: usize) -> bool {
        if pc + 2 != self.pre || !(self.test + 2..self.body).contains(&to) || p.start < 2 {
            return false;
        }
        let guard = &r.blocks[p.start - 2];
        let MirTerminator::Branch {
            cond: MirCond::FlagTest(_) | MirCond::FusedCompare { .. },
            then_edge,
            else_edge,
        } = &guard.terminator
        else {
            return false;
        };
        let block = |id| image.blocks.get(&(p.routine, id));
        if !block(guard.id).is_some_and(|b| b.term == Some(pc) && b.end == self.pre)
            || !then_edge.args.is_empty()
            || !else_edge.args.is_empty()
        {
            return false;
        }
        let join = match (then_edge.target, else_edge.target) {
            (a, b) | (b, a) if a == p.entry => b,
            _ => return false,
        };
        for i in p.start + 1..p.start + p.split {
            let exit = &r.blocks[i];
            if exit.id == join {
                return block(join).is_some_and(|b| b.start == to);
            }
            if !super::direct_jump(exit, r.blocks[i + 1].id) {
                return false;
            }
        }
        false
    }

    fn from_image(image: &Image<'_>, p: &Plan) -> Option<Self> {
        let block = |id| image.blocks.get(&(p.routine, id)).copied();
        let pre = block(p.entry)?;
        let h = block(p.header)?;
        let test = h.term?;
        let body = block(p.body)?.start;
        let l = block(p.latch)?;
        let jump = l.term?;
        let exit = block(p.exit)?.start;
        let invert = h.end == body;
        if pre.term != Some(h.start)
            || pre.end != h.start
            || test + 2 != h.end
            || !image.jumps.contains(&jump)
            || body >= jump
            || !(h.end <= body && body <= l.start)
            || (if invert { exit != l.end } else { exit != h.end })
            || image.branches.get(&test) != Some(&if invert { exit } else { body })
        {
            return None;
        }
        let output = &image.exe.output;
        let to = output.origin.checked_add(u16::try_from(h.start).ok()?)?;
        if output.bytes.get(jump + 1..jump + 3)? != to.to_le_bytes() {
            return None;
        }
        Some(Self {
            pre: pre.start,
            head: h.start,
            test,
            body,
            jump,
            invert,
        })
    }
}

#[derive(Debug)]
pub(super) struct Change {
    pub plan: Plan,
    pub rotation: Rotation,
    pub cost: Cost,
    pub edges: BTreeSet<usize>,
    /// Original PC of the one guard that pays an extra cycle on bypass.
    pub bypass: Option<usize>,
}

type Refusal = &'static str;

pub(super) fn price(
    image: &Image<'_>,
    r: &MirRoutine,
    p: Plan,
    goal: OptimizationGoal,
) -> Result<Change, Refusal> {
    let rot = Rotation::from_image(image, &p).ok_or("transfer-shape")?;
    let out = &image.exe.output;
    let origin = out.origin;
    let addr = |pos: usize| u16::try_from(usize::from(origin) + pos).map_err(|_| "code-range");
    if !image
        .exe
        .memory
        .no_direct_observer(addr(rot.head)?..addr(rot.jump + 3)?)
    {
        return Err("code-observer");
    }
    let mut edges = BTreeSet::new();
    let mut delta = BTreeMap::new();
    let mut bypass = None;
    for (&pc, &to) in &image.branches {
        if !rot.contains(pc) && !rot.contains(to) {
            continue;
        }
        edges.insert(pc);
        let next = rot.position(pc);
        let dest = rot.target(pc, to);
        displacement(next, dest).ok_or("branch-reach")?;
        if pc == rot.test {
            continue;
        }
        let change = taken(origin, next, dest) - taken(origin, pc, to);
        if (rot.body..rot.jump).contains(&pc) {
            delta.insert(pc, change);
        } else if change > 0 {
            if goal != OptimizationGoal::Speed || !rot.is_bypass(image, r, &p, pc, to) {
                return Err("outside-page");
            }
            bypass = Some(pc);
        }
    }
    for fix in &out.relocations {
        let to = usize::from(fix.target_offset);
        let effective = to.checked_add_signed(fix.addend as isize);
        if fix.kind == Kind::Relative8
            || !(rot.contains(to) || effective.is_some_and(|v| rot.contains(v)))
        {
            continue;
        }
        let pc = usize::from(fix.value_offset)
            .checked_sub(1)
            .ok_or("reference")?;
        if fix.kind != Kind::Word16 || fix.addend != 0 || !image.jumps.contains(&pc) {
            return Err("code-reference");
        }
        edges.insert(pc);
    }
    if !edges.contains(&rot.jump) {
        return Err("missing-jump-fixup");
    }
    for &pc in &edges {
        if !rot.contains(pc) {
            let end = pc
                + if image.branches.contains_key(&pc) {
                    2
                } else {
                    3
                };
            if !image.exe.memory.no_direct_observer(addr(pc)?..addr(end)?) {
                return Err("code-observer");
            }
        }
    }
    let old_target = image.branches[&rot.test];
    let new_test = rot.position(rot.test);
    let old = taken(origin, rot.test, old_target);
    let new = taken(origin, new_test, rot.position(rot.body));
    let trips = count(r, &p);
    let extra = body_penalty(image, &rot, &delta).ok_or("unmodeled-body")?;
    // With no trip proof the payback rule is qualified only for indexed
    // memory loops. Scalar reductions can have mostly empty entries.
    if trips.is_none() && !extra.indexed {
        return Err("unknown-scalar");
    }
    let cost = Cost {
        entry: 3 + 2 - if rot.invert { old } else { 2 },
        saving: 3 + (if rot.invert { 2 } else { old }) - new - extra.worst,
        trips,
    };
    // Bypassing and entering are mutually exclusive. At speed, allow
    // one extra cycle on a skip only for an indexed loop that saves at
    // least that much after two trips. Skip frequency remains unknown.
    if bypass.is_some() && (!extra.indexed || 2 * cost.saving - cost.entry < 1) {
        return Err("bypass-payback");
    }
    if !cost.profitable() {
        return Err("profitability");
    }
    Ok(Change {
        plan: p,
        rotation: rot,
        cost,
        edges,
        bypass,
    })
}

pub(super) struct BodyCost {
    pub worst: i32,
    indexed: bool,
}

/// Worst extra taken-page cost through an acyclic instruction sequence.
/// Include local skips generated by the emitter for word updates.
pub(super) fn body_penalty(
    image: &Image<'_>,
    rot: &Rotation,
    delta: &BTreeMap<usize, i32>,
) -> Option<BodyCost> {
    let mut indexed = false;
    let out = &image.exe.output;
    let mut costs = BTreeMap::from([(rot.body, 0)]);
    let mut pc = rot.head;
    while pc < rot.jump {
        let opcode = out.bytes[pc];
        let (_, mode, len) = decode_6502_opcode(opcode)?;
        let next = pc + len;
        if next > rot.jump || matches!(opcode, 0x00 | 0x20 | 0x40 | 0x6c) {
            return None;
        }
        if mode == AddressingMode::Relative && !image.branches.contains_key(&pc) {
            return None;
        }
        if pc < rot.test && (mode == AddressingMode::Relative || matches!(opcode, 0x4c | 0x60)) {
            return None;
        }
        if pc >= rot.body {
            indexed |= matches!(
                mode,
                AddressingMode::AbsoluteX
                    | AddressingMode::AbsoluteY
                    | AddressingMode::IndirectIndexedY
                    | AddressingMode::IndexedIndirectX
                    | AddressingMode::ZeroPageX
                    | AddressingMode::ZeroPageY
            );
            let prior = *costs.get(&pc)?;
            let mut add = |dest: usize, value: i32| -> Option<()> {
                if dest <= pc || dest > rot.jump {
                    return None;
                }
                costs
                    .entry(dest)
                    .and_modify(|v| *v = (*v).max(value))
                    .or_insert(value);
                Some(())
            };
            if mode == AddressingMode::Relative {
                add(*image.branches.get(&pc)?, prior + delta.get(&pc)?)?;
            }
            if opcode == 0x4c {
                let addr = u16::from_le_bytes([out.bytes[pc + 1], out.bytes[pc + 2]]);
                add(usize::from(addr.checked_sub(out.origin)?), prior)?;
            } else if opcode == 0x60 {
                return None;
            } else {
                add(next, prior)?;
            }
        }
        pc = next;
    }
    Some(BodyCost {
        worst: *costs.get(&rot.jump)?,
        indexed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relative_offsets_and_pages_use_the_next_pc() {
        for (d, ok) in [(-129, false), (-128, true), (127, true), (128, false)] {
            let target = (302i32 + d) as usize;
            assert_eq!(displacement(300, target).is_some(), ok);
        }
        assert_eq!(taken(0x20ff, 0, 1), 3);
        assert_eq!(taken(0x20fe, 0, 1), 4);
        for offset in 0..=255 {
            let target = usize::from(offset) + 8;
            let next = usize::from(offset) + 32;
            assert_eq!(
                taken(0x3000 + offset, 30, 8),
                3 + i32::from(target / 256 != next / 256)
            );
        }
    }

    #[test]
    fn known_and_unknown_counts_have_distinct_payback_rules() {
        let mut c = Cost {
            entry: 3,
            saving: 2,
            trips: None,
        };
        assert!(c.profitable());
        for n in [0, 1] {
            c.trips = Some(n);
            assert!(!c.profitable());
        }
        c.entry = 2;
        c.saving = 1;
        for n in [None, Some(2)] {
            c.trips = n;
            assert!(!c.profitable());
        }
        c.trips = Some(3);
        assert!(c.profitable());
        c = Cost {
            entry: 4,
            saving: 3,
            trips: None,
        };
        assert!(!c.profitable());
        c = Cost {
            entry: 0,
            saving: 0,
            trips: Some(99),
        };
        assert!(!c.profitable());
    }
}
