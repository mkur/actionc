//! A single competition between proved, whole-operation sequences. Specialized
//! address sites already own their operations, producers and call witnesses.
use super::{
    sequence::{Index, Instruction},
    *,
};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

const LIMIT: usize = 16;

// Only a real RTS at a verified Action boundary can establish a shared
// result convention. Keep pointers distinct from equal-width integers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::mir6502) enum ResultAbi {
    Void,
    Scalar(u16),
    Pointer,
}
fn result_abi(r: &MirRoutine) -> Option<ResultAbi> {
    if r.abi != MirRoutineAbi::Action || r.frame.contains_source_asm {
        return None;
    }
    Some(match r.direct_result_abi? {
        MirDirectResultAbi::Void => ResultAbi::Void,
        MirDirectResultAbi::Scalar(width) => ResultAbi::Scalar(width.bytes()),
        MirDirectResultAbi::Pointer => ResultAbi::Pointer,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::mir6502) enum End {
    Return(ResultAbi),
    Jump(RoutineId, MirBlockId),
    Leaf,
    Call(RoutineId),
}
impl End {
    pub fn tail(self) -> bool {
        matches!(self, Self::Return(_) | Self::Jump(..))
    }
    fn width(self) -> usize {
        match self {
            Self::Return(_) => 1,
            Self::Leaf => 0,
            _ => 3,
        }
    }
    fn saving(self, len: usize, n: usize) -> Option<usize> {
        if n < 2 {
            return None;
        }
        let delta = len.checked_sub(3)?;
        let saved = if self.tail() {
            (n - 1).checked_mul(delta)?
        } else {
            n.checked_mul(delta)?
                .checked_sub(len.checked_add(usize::from(self == Self::Leaf))?)?
        };
        (saved > 0).then_some(saved)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Sequence {
    pub end: End,
    pub instructions: Vec<Instruction>,
}
impl Sequence {
    pub fn width(&self) -> usize {
        self.instructions
            .iter()
            .map(Instruction::width)
            .sum::<usize>()
            + self.end.width()
    }
    pub fn ops(&self) -> usize {
        self.instructions.len() + usize::from(matches!(self.end, End::Call(_)))
    }
    fn units(&self) -> usize {
        self.ops() + usize::from(self.end.tail())
    }
}

#[derive(Clone, Debug)]
struct Occurrence {
    key: Key,
    range: Range<usize>,
    witness: Option<stack::Witness>,
}
impl Occurrence {
    fn witness_key(&self) -> Option<Key> {
        let MirSite::Op { block, op_index } = self.witness?.site else {
            return None;
        };
        Some((self.key.0, block, op_index))
    }
}
#[derive(Clone, Debug)]
pub(super) struct Group {
    pub sequence: Sequence,
    pub first: Key,
    pub label: String,
    pub count: usize,
    pub saving: usize,
}
#[derive(Clone, Debug)]
pub(super) struct Binding {
    pub group: usize,
    pub witness: Option<stack::Witness>,
}
#[derive(Clone, Debug, Default)]
pub(super) struct Sharing {
    pub groups: Vec<Group>,
    pub sites: BTreeMap<Key, Binding>,
    pub conflicts: usize,
    pub windows: [usize; 3],
    pub unprofitable: [usize; 3],
    pub missing_witness: usize,
    pub unsupported_owners: usize,
    pub stack_observed: bool,
    pub operations: usize,
}

#[derive(Default)]
struct Reservations {
    occupied: BTreeSet<Key>,
    bytes: BTreeSet<usize>,
    calls: BTreeSet<Key>,
    // A final jump depends on the intact, single-block body at its target.
    callees: BTreeSet<RoutineId>,
    changed: BTreeSet<RoutineId>,
}
impl Reservations {
    fn free(&self, s: &Occurrence, len: usize) -> bool {
        let (r, b, i) = s.key;
        (i..i + len)
            .all(|j| !self.occupied.contains(&(r, b, j)) && !self.calls.contains(&(r, b, j)))
            && self.bytes.range(s.range.clone()).next().is_none()
            && s.witness_key().is_none_or(|k| !self.occupied.contains(&k))
    }
    fn reserve(&mut self, s: &Occurrence, len: usize) {
        let (r, b, i) = s.key;
        self.changed.insert(s.key.0);
        self.occupied.extend((i..i + len).map(|j| (r, b, j)));
        self.bytes.extend(s.range.clone());
        self.calls.extend(s.witness_key());
    }
}

type Groups = BTreeMap<Sequence, Vec<Occurrence>>;

// Group IDs are ordered by the full typed key. Scores in the queue are upper
// bounds. A deletion cannot increase the maximum disjoint count for equal-width
// intervals. Reprice only when a group could win, keeping previously overlapping
// occurrences available in case their earlier competitor has disappeared.
fn choose(groups: Groups, mut reserved: Reservations) -> Option<Sharing> {
    let mut result = Sharing::default();
    let mut queue = BinaryHeap::new();
    let mut candidates = Vec::new();
    for (seq, mut sites) in groups {
        let form = match seq.end {
            End::Leaf => 1,
            End::Call(_) => 2,
            _ => 0,
        };
        result.windows[form] += sites.len();
        let Some(score) = seq.end.saving(seq.width(), sites.len()) else {
            result.unprofitable[form] += sites.len();
            continue;
        };
        sites.sort_by_key(|s| s.key);
        queue.push((score, Reverse(candidates.len())));
        candidates.push((seq, sites));
    }
    while let Some((score, Reverse(id))) = queue.pop() {
        let (seq, sites) = &candidates[id];
        if let End::Call(to) = seq.end
            && reserved.changed.contains(&to)
        {
            result.conflicts += sites.len();
            continue;
        }
        let mut selected = Vec::new();
        let mut last = None;
        for site in sites {
            let (r, b, i) = site.key;
            if last.is_some_and(|(owner, block, end)| (owner, block) == (r, b) && i < end)
                || reserved.callees.contains(&r)
                || !reserved.free(site, seq.units())
            {
                continue;
            }
            last = Some((r, b, i + seq.units()));
            selected.push(site);
        }
        let Some(saving) = seq.end.saving(seq.width(), selected.len()) else {
            result.conflicts += sites.len() - selected.len();
            continue;
        };
        if saving < score {
            queue.push((saving, Reverse(id)));
            continue;
        }
        if let End::Call(to) = seq.end {
            reserved.callees.insert(to);
        }
        let group = result.groups.len();
        let first = selected.first()?.key;
        let kind = match seq.end {
            End::Leaf => "Leaf",
            End::Call(_) => "Call",
            _ => "Tail",
        };
        result.conflicts += sites.len() - selected.len();
        result.groups.push(Group {
            sequence: seq.clone(),
            first,
            label: format!("ACTIONC.OUTLINE.{kind}.{}", group + 1),
            count: selected.len(),
            saving,
        });
        for s in selected {
            reserved.reserve(s, seq.units());
            if result
                .sites
                .insert(
                    s.key,
                    Binding {
                        group,
                        witness: s.witness,
                    },
                )
                .is_some()
            {
                return None;
            }
        }
    }
    Some(result)
}

fn ending(index: &Index<'_>, r: &MirRoutine, b: &MirBlock, term: Range<usize>) -> Option<End> {
    let layout = index.image.layout.as_ref()?;
    match &b.terminator {
        MirTerminator::Return
            if r.abi == MirRoutineAbi::Action
                && term.len() == 1
                && index.plain(term.start, &[0x60]) =>
        {
            Some(End::Return(result_abi(r)?))
        }
        MirTerminator::Jump(e) if e.args.is_empty() && term.len() == 3 && e.target != b.id => {
            let to = layout
                .blocks
                .iter()
                .find(|(owner, id, _)| *owner == r.id && *id == e.target)?
                .2
                .start;
            index
                .word(term.start, 0x4c, to)
                .then_some(End::Jump(r.id, e.target))
        }
        _ => None,
    }
}

impl Sharing {
    pub(super) fn discover(
        image: &Executable,
        nir: &crate::nir::NirProgram,
        address: &Plan,
    ) -> Option<Self> {
        let layout = image.layout.as_ref()?;
        let ops = layout.sharing.as_ref()?;
        let index = Index::new(image)?;
        let blocks: BTreeMap<_, _> = layout
            .blocks
            .iter()
            .zip(&layout.terminators)
            .map(|((r, b, range), term)| ((*r, *b), (range.clone(), *term)))
            .collect();
        let mut reserved = Reservations::default();
        for (&key, site) in &address.sites {
            reserved.reserve(
                &Occurrence {
                    key,
                    range: layout.outline_sites.get(&key)?.full.clone(),
                    witness: Some(site.witness),
                },
                site.count,
            );
        }
        let mut groups = Groups::new();
        let mut missing = 0;
        let mut rejected = 0;
        let safe =
            super::super::parameter_homes::unobserved_stack_page(&image.program, &image.memory);
        for r in &image.program.routines {
            if !candidate(r) {
                continue;
            }
            let Some(owner) = stack::Owner::new(r, nir, image) else {
                rejected += 1;
                continue;
            };
            let cfg = MirCfg::from_routine(r).ok()?;
            for b in &r.blocks {
                if !cfg.reachable().contains(&b.id) || !b.params.is_empty() {
                    continue;
                }
                let (block, term) = blocks.get(&(r.id, b.id))?;
                if safe && closed(image) {
                    windows(&index, ops, r, b, &owner, &mut groups, &mut missing);
                }
                let Some(t) = *term else { continue };
                let Some(end) = ending(&index, r, b, t..block.end) else {
                    continue;
                };
                let mut next = t;
                let mut prefix = Vec::new();
                for (i, op) in b.ops.iter().enumerate().rev().take(LIMIT - 1) {
                    let key = (r.id, b.id, i);
                    let Some(range) = ops.get(&key) else { break };
                    if range.end != next
                        || range.start < block.start
                        || index.interior(range.start..block.end)
                    {
                        break;
                    }
                    let Some(ins) = index.instruction(key, op) else {
                        break;
                    };
                    prefix.insert(0, ins);
                    next = range.start;
                    if next != block.start && index.incoming(next) != 0 {
                        break;
                    }
                    let seq = Sequence {
                        end,
                        instructions: prefix.clone(),
                    };
                    groups.entry(seq).or_default().push(Occurrence {
                        key,
                        range: next..block.end,
                        witness: None,
                    });
                }
            }
        }
        let mut result = choose(groups, reserved)?;
        result.stack_observed = !safe;
        result.missing_witness = missing;
        result.unsupported_owners = rejected;
        result.operations = ops.len();
        Some(result)
    }
}

pub(in crate::mir6502) enum Transfer {
    Anchor(String),
    Redirect {
        label: String,
        count: usize,
        tail: bool,
    },
}

impl Plan {
    // Both the anchor and each redirect own the terminator of a shared tail.
    // Other outlined sequences end before the terminator.
    #[cfg(test)]
    pub fn owns_terminator(&self, owner: RoutineId, block: MirBlockId) -> bool {
        self.extra.sites.range((owner, block, 0)..=(owner, block, usize::MAX))
            .any(|(_, site)| self.extra.groups[site.group].sequence.end.tail())
    }

    pub fn protects(&self, owner: RoutineId, blocks: &[MirBlockId]) -> bool {
        self.extra
            .sites
            .keys()
            .any(|&(r, b, _)| r == owner && blocks.contains(&b))
    }

    pub fn transfer(
        &self,
        r: &MirRoutine,
        b: &MirBlock,
        i: usize,
    ) -> Result<Option<Transfer>, &'static str> {
        let key = (r.id, b.id, i);
        let Some(binding) = self.extra.sites.get(&key) else {
            return Ok(None);
        };
        let g = self
            .extra
            .groups
            .get(binding.group)
            .ok_or("missing-sharing-group")?;
        if !g.sequence.accepts(r, b, i) {
            return Err("changed-sharing-site");
        }
        Ok(Some(if g.sequence.end.tail() && key == g.first {
            Transfer::Anchor(g.label.clone())
        } else {
            Transfer::Redirect {
                label: g.label.clone(),
                count: g.sequence.ops(),
                tail: g.sequence.end.tail(),
            }
        }))
    }
}

impl Sequence {
    fn accepts(&self, r: &MirRoutine, b: &MirBlock, i: usize) -> bool {
        let Some(ops) = b.ops.get(i..i + self.ops()) else {
            return false;
        };
        if !self
            .instructions
            .iter()
            .zip(ops)
            .all(|(ins, op)| ins.accepts(r.id, op))
        {
            return false;
        }
        if self.end.tail() && i + self.ops() != b.ops.len() {
            return false;
        }
        match (self.end, &b.terminator) {
            (End::Leaf, _) => true,
            (End::Call(id), _) => {
                matches!(ops.last(),Some(MirOp::Call{target:MirCallTarget::Routine(to),..}) if *to==id)
                    && !(i + self.ops() == b.ops.len() && emit::is_tail_call(r, b))
            }
            (End::Return(id), MirTerminator::Return) => result_abi(r) == Some(id),
            (End::Jump(id, to), MirTerminator::Jump(e)) => {
                id == r.id && e.target == to && e.args.is_empty()
            }
            _ => false,
        }
    }
}

impl Sharing {
    pub(super) fn check(&self, image: &Executable, trial: bool) -> Result<(), &'static str> {
        if self.groups.is_empty() && self.sites.is_empty() {
            return Ok(());
        }
        let layout = image.layout.as_ref().ok_or("missing-layout")?;
        let ops = layout.sharing.as_ref().ok_or("missing-operations")?;
        let index = Index::new(image).ok_or("overlapping-fixups")?;
        let blocks: BTreeMap<_, _> = layout
            .blocks
            .iter()
            .zip(&layout.terminators)
            .map(|((r, b, range), term)| ((*r, *b), (range, *term)))
            .collect();
        let mut counts = vec![0; self.groups.len()];
        let mut contracts = BTreeMap::new();
        for (id, g) in self.groups.iter().enumerate() {
            if g.count < 2 || self.sites.get(&g.first).map(|s| s.group) != Some(id) {
                return Err("unbound-anchor");
            }
        }
        for (&key, site) in &self.sites {
            let (owner, block, i) = key;
            let g = self.groups.get(site.group).ok_or("missing-group")?;
            counts[site.group] += 1;
            let seq = &g.sequence;
            let r = image
                .program
                .routines
                .iter()
                .find(|r| r.id == owner)
                .ok_or("missing-owner")?;
            let b = r
                .blocks
                .iter()
                .find(|b| b.id == block)
                .ok_or("missing-block")?;
            let (extent, term) = blocks.get(&(owner, block)).ok_or("missing-block-range")?;
            let range = ops.get(&key).ok_or("missing-sharing-site")?;
            if !seq.accepts(r, b, i) || range.start < extent.start || range.end > extent.end {
                return Err("changed-sharing-site");
            }
            if let End::Call(to) = seq.end {
                let j = i + seq.instructions.len();
                let call = &b.ops[j];
                if *contracts.entry(site.group).or_insert(call) != call {
                    return Err("changed-call-contract");
                }
                let pc = range.start + if trial { 3 } else { seq.width() };
                if pc >= image.output.bytes.len() || (pc >= extent.end && *term != Some(pc)) {
                    return Err("missing-continuation");
                }
                if !trial && direct(&index, (owner, block, j), call, pc - 3) != Some(to) {
                    return Err("changed-original-call");
                }
            }
            // Original block labels and callable entries remain valid.
            // Inside a block only this group's proved redirects may enter.
            let expected = if trial && seq.end.tail() && key == g.first {
                g.count - 1
            } else {
                0
            };
            if range.start != extent.start && index.incoming(range.start) != expected {
                return Err("unplanned-sharing-entry");
            }
            if trial && !seq.end.tail() {
                if range.len() != 3 || index.interior(range.clone()) {
                    return Err("invalid-sharing-call");
                }
            } else if trial && key != g.first {
                let target = ops.get(&g.first).ok_or("missing-anchor")?.start;
                if range.len() != 3
                    || range.end != extent.end
                    || *term != Some(range.start)
                    || index.interior(range.clone())
                    || !index.word(range.start, 0x4c, target)
                {
                    return Err("invalid-redirect");
                }
            } else {
                let mut pc = range.start;
                for (j, ins) in seq.instructions.iter().enumerate() {
                    let k = (owner, block, i + j);
                    let end = pc + ins.width();
                    if ops.get(&k) != Some(&(pc..end))
                        || index.instruction(k, &b.ops[i + j]).as_ref() != Some(ins)
                    {
                        return Err("changed-sequence");
                    }
                    pc = end;
                }
                if seq.end.tail() {
                    if *term != Some(pc)
                        || index.interior(range.start..extent.end)
                        || ending(&index, r, b, pc..extent.end) != Some(seq.end)
                    {
                        return Err("changed-ending");
                    }
                } else if range.start + seq.width() > extent.end
                    || index.interior(range.start..range.start + seq.width())
                {
                    return Err("invalid-sharing-span");
                }
            }
        }
        if self.groups.iter().zip(counts).any(|(g, n)| g.count != n) {
            return Err("missing-sharing-bindings");
        }
        Ok(())
    }
}

// The callee runs in place. Its operations need no movable storage identity,
// but it must never observe the value of its return PC. Check the actual
// code as well as MIR, including any implicit entry or exit instructions.
fn returning(index: &Index<'_>, target: RoutineId) -> bool {
    index
        .returning
        .get_or_init(|| {
            let mut approved = BTreeSet::new();
            let image = index.image;
            let Some(layout) = &image.layout else {
                return approved;
            };
            let blocks: BTreeMap<_, _> = layout
                .blocks
                .iter()
                .zip(&layout.terminators)
                .map(|((id, b, range), term)| ((*id, *b), (range, *term)))
                .collect();
            for r in &image.program.routines {
                let [b] = r.blocks.as_slice() else { continue };
                if result_abi(r).is_none()
                    || r.frame.direct_parameter_abi.is_none()
                    || !matches!(b.terminator, MirTerminator::Return)
                    || !b.ops.iter().all(|op| {
                        sequence::simple(op)
                            || matches!(
                                op,
                                MirOp::Binary {
                                    op: MirBinaryOp::Add | MirBinaryOp::Sub,
                                    width: MirWidth::Byte,
                                    dst: MirDef::Reg(MirReg::A),
                                    ..
                                }
                            )
                    })
                {
                    continue;
                }
                let Some(&(range, Some(term))) = blocks.get(&(r.id, b.id)) else {
                    continue;
                };
                if layout.calls.entries.get(&r.id) == Some(&range.start)
                    && range.end == term + 1
                    && index.plain(term, &[0x60])
                    && !index.interior(range.clone())
                    && straight_line(index, range.start, term)
                {
                    approved.insert(r.id);
                }
            }
            approved
        })
        .contains(&target)
}

fn straight_line(index: &Index<'_>, mut pc: usize, end: usize) -> bool {
    use crate::codegen::opcode::*;
    let bytes = &index.image.output.bytes;
    while pc < end {
        let code = bytes[pc];
        let width = match code {
            TAX | TAY | TXA | TYA | CLC | SEC => 1,
            LDA_IMM | LDX_IMM | LDY_IMM | ADC_IMM | SBC_IMM | LDA_ZP | LDX_ZP | LDY_ZP | STA_ZP
            | STX_ZP | STY_ZP | ADC_ZP | SBC_ZP => 2,
            LDA_ABS | LDX_ABS | LDY_ABS | STA_ABS | STX_ABS | STY_ABS | ADC_ABS | SBC_ABS => 3,
            _ => return false,
        };
        if pc + width > end {
            return false;
        }
        let ins = &bytes[pc..pc + width];
        let plain = index.plain(pc, ins);
        if width == 3 {
            let address = u16::from_le_bytes([ins[1], ins[2]]);
            if !(0x400..0x8000).contains(&address)
                || !(plain
                    || address
                        .checked_sub(index.image.output.origin)
                        .is_some_and(|o| index.word(pc, code, usize::from(o))))
            {
                return false;
            }
        } else if !plain {
            return false;
        }
        pc += width;
    }
    pc == end
}

fn direct(index: &Index<'_>, key: Key, op: &MirOp, pc: usize) -> Option<RoutineId> {
    let MirOp::Call {
        target: MirCallTarget::Routine(id),
        abi,
        effects,
        ..
    } = op
    else {
        return None;
    };
    if abi.library.is_some()
        || effects.opaque
        || effects.may_call_os
        || effects.clobbers.sp
        || effects.stack_depth_delta.is_some_and(|d| d != 0)
    {
        return None;
    }
    let calls = &index.image.layout.as_ref()?.calls;
    let (to, range) = calls.direct.get(&key)?;
    if !returning(index, *id)
        || to != id
        || *range != (pc..pc + 3)
        || !index.word(pc, 0x20, *calls.entries.get(id)?)
    {
        return None;
    }
    Some(*id)
}

// Build at most LIMIT windows per start. Each prefix stays inside one
// straight-line run. Never look through a missing or elided instruction.
fn windows(
    index: &Index<'_>,
    ops: &Operations,
    r: &MirRoutine,
    b: &MirBlock,
    owner: &stack::Owner,
    groups: &mut Groups,
    missing: &mut usize,
) {
    let instructions: Vec<_> = b
        .ops
        .iter()
        .enumerate()
        .map(|(i, op)| index.instruction((r.id, b.id, i), op))
        .collect();
    for i in 0..b.ops.len() {
        let key = (r.id, b.id, i);
        let Some(range) = ops.get(&key) else { continue };
        let witness = owner.witness(MirSite::Op {
            block: b.id,
            op_index: i,
        });
        let Some(w) = witness else {
            *missing += 1;
            continue;
        };
        let mut pc = range.start;
        let mut prefix = Vec::new();
        let mut proved = false;
        for (j, ins) in instructions.iter().enumerate().skip(i).take(LIMIT) {
            let k = (r.id, b.id, j);
            let Some(ins) = ins else {
                if !prefix.is_empty()
                    && !index.interior(range.start..pc + 3)
                    && let Some(id) = direct(index, k, &b.ops[j], pc)
                {
                    groups
                        .entry(Sequence {
                            end: End::Call(id),
                            instructions: prefix.clone(),
                        })
                        .or_default()
                        .push(Occurrence {
                            key,
                            range: range.start..pc + 3,
                            witness: None,
                        });
                }
                break;
            };
            if ops.get(&k) != Some(&(pc..pc + ins.width())) {
                break;
            }
            pc += ins.width();
            if index.interior(range.start..pc) {
                break;
            }
            prefix.push(ins.clone());
            if pc - range.start <= 3 {
                continue;
            }
            // A longer prefix follows the same original call, with at most
            // fewer straight-line instructions to check on a later path.
            if !proved {
                proved = w.linked_span(
                    index.image,
                    key,
                    &(range.start..pc),
                    &mut stack::Fallthrough::default(),
                    &BTreeSet::new(),
                );
                if !proved {
                    break;
                }
            }
            groups
                .entry(Sequence {
                    end: End::Leaf,
                    instructions: prefix.clone(),
                })
                .or_default()
                .push(Occurrence {
                    key,
                    range: range.start..pc,
                    witness: Some(w),
                });
        }
    }
}

impl Plan {
    pub fn helpers(&self) -> impl Iterator<Item = (&str, Key, usize, Option<RoutineId>)> {
        self.extra
            .groups
            .iter()
            .filter(|g| !g.sequence.end.tail())
            .map(|g| {
                (
                    g.label.as_str(),
                    g.first,
                    g.sequence.instructions.len(),
                    match g.sequence.end {
                        End::Call(id) => Some(id),
                        _ => None,
                    },
                )
            })
    }
}

impl Sharing {
    pub(super) fn witnesses(
        &self,
        image: &Executable,
        trial: bool,
        helpers: &BTreeSet<usize>,
    ) -> Result<(), &'static str> {
        for (&key, site) in &self.sites {
            let seq = &self.groups[site.group].sequence;
            if seq.end != End::Leaf {
                continue;
            }
            let start = image
                .layout
                .as_ref()
                .and_then(|l| l.sharing.as_ref())
                .and_then(|ops| ops.get(&key))
                .ok_or("missing-sharing-site")?
                .start;
            let end = start + if trial { 3 } else { seq.width() };
            let call = site.witness.ok_or("missing-leaf-witness")?;
            if !call.linked_span(
                image,
                key,
                &(start..end),
                &mut stack::Fallthrough::default(),
                helpers,
            ) {
                return Err("invalid-leaf-witness");
            }
        }
        Ok(())
    }

    // Generic bodies precede the existing address bodies. Verify exact
    // ownership and every instruction before allowing sibling JSRs.
    pub(super) fn verify_helpers(
        &self,
        image: &Executable,
        mut start: usize,
        mut split: usize,
        calls: &mut BTreeMap<usize, usize>,
    ) -> Result<usize, &'static str> {
        if self.groups.iter().all(|g| g.sequence.end.tail()) {
            return Ok(start);
        }
        let index = Index::new(image).ok_or("overlapping-fixups")?;
        let ops = image
            .layout
            .as_ref()
            .and_then(|l| l.sharing.as_ref())
            .ok_or("missing-operations")?;
        let out = &image.output;
        let mut destinations = BTreeMap::new();
        let offset = |a: u16| a.checked_sub(out.origin).map(usize::from);
        for (id, g) in self.groups.iter().enumerate().rev() {
            if g.sequence.end.tail() {
                continue;
            }
            let end = start;
            start = end
                .checked_sub(g.sequence.width() + usize::from(g.sequence.end == End::Leaf))
                .ok_or("short-scalar-body")?;
            split = split.checked_sub(1).ok_or("missing-scalar-body")?;
            let entry = &out.routine_addresses[split];
            let range = &out.map.routine_ranges[split];
            if entry.name != g.label
                || range.name != g.label
                || entry.address != range.start
                || offset(range.start) != Some(start)
                || offset(range.end) != Some(end)
            {
                return Err("invalid-scalar-range");
            }
            let mut pc = start;
            for ins in &g.sequence.instructions {
                if !index.matches(g.first.0, ins, pc) {
                    return Err("invalid-scalar-body");
                }
                pc += ins.width();
            }
            if let End::Call(id) = g.sequence.end {
                let target = image
                    .layout
                    .as_ref()
                    .and_then(|l| l.calls.entries.get(&id))
                    .ok_or("missing-call-entry")?;
                if !index.word(pc, 0x4c, *target) {
                    return Err("invalid-callee-jump");
                }
                if !returning(&index, id) {
                    return Err("changed-final-callee");
                }
            } else if !index.plain(pc, &[0x60]) {
                return Err("invalid-leaf-return");
            }
            destinations.insert(id, start);
        }
        for (key, s) in &self.sites {
            let Some(&target) = destinations.get(&s.group) else {
                continue;
            };
            let range = ops.get(key).ok_or("missing-sharing-site")?;
            if range.end > start
                || !index.word(range.start, 0x20, target)
                || calls.insert(range.start + 1, target).is_some()
            {
                return Err("invalid-scalar-call");
            }
        }
        Ok(start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(i: usize) -> Occurrence {
        Occurrence {
            key: (RoutineId(0), MirBlockId(0), i),
            range: i * 2..i * 2 + 10,
            witness: None,
        }
    }
    #[test]
    fn costs_overlap_repricing_and_deterministic_order() {
        for (form, n) in [
            (End::Return(ResultAbi::Void), 4),
            (End::Leaf, 8),
            (End::Call(RoutineId(1)), 7),
        ] {
            assert_eq!(form.saving(n - 1, 2), None);
            assert_eq!(form.saving(n, 2), Some(1));
            assert_eq!(form.saving(n, 1), None);
            assert_eq!(form.saving(usize::MAX, 4), None);
        }
        let seq = |n| Sequence {
            end: End::Leaf,
            instructions: vec![Instruction::Immediate(0xa9, 1); n],
        };
        let groups = BTreeMap::from([
            (seq(5), vec![s(20), s(10), s(0)]),
            (seq(6), vec![s(1), s(11)]),
            (seq(4), vec![s(50), s(40)]),
        ]);
        let result = choose(groups, Reservations::default()).unwrap();
        assert_eq!(result.groups.len(), 2);
        assert_eq!(result.groups[0].first, s(0).key);
        assert_eq!(result.groups[1].first, s(40).key);
        assert_eq!(result.conflicts, 2);
    }

    #[test]
    fn direct_target_and_redirected_suffix_conflict_in_either_order() {
        let target = RoutineId(1);
        for (call_len, tail_len) in [(5, 2), (2, 5)] {
            let seq = |end, n| Sequence {
                end,
                instructions: vec![Instruction::Immediate(0xa9, 1); n],
            };
            let call = seq(End::Call(target), call_len);
            let tail = seq(End::Return(ResultAbi::Void), tail_len);
            let mut first = s(30);
            first.key.0 = target;
            let mut second = s(40);
            second.key.0 = RoutineId(2);
            let result = choose(
                BTreeMap::from([
                    (call.clone(), vec![s(0), s(10), s(20)]),
                    (tail.clone(), vec![first, second]),
                ]),
                Reservations::default(),
            )
            .unwrap();
            assert_eq!(result.groups.len(), 1);
            assert_eq!(
                result.groups[0].sequence,
                if call_len > tail_len { call } else { tail }
            );
        }
    }
}
