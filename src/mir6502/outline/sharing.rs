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
}

#[derive(Default)]
struct Reservations {
    occupied: BTreeSet<Key>,
    bytes: BTreeSet<usize>,
    calls: BTreeSet<Key>,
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
        let Some(score) = seq.end.saving(seq.width(), sites.len()) else {
            continue;
        };
        sites.sort_by_key(|s| s.key);
        queue.push((score, Reverse(candidates.len())));
        candidates.push((seq, sites));
    }
    while let Some((score, Reverse(id))) = queue.pop() {
        let (seq, sites) = &candidates[id];
        let mut selected = Vec::new();
        let mut last = None;
        for site in sites {
            let (r, b, i) = site.key;
            if last.is_some_and(|(owner, block, end)| (owner, block) == (r, b) && i < end)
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
        for r in &image.program.routines {
            if !candidate(r) || stack::Owner::new(r, nir, image).is_none() {
                continue;
            }
            let cfg = MirCfg::from_routine(r).ok()?;
            for b in &r.blocks {
                if !cfg.reachable().contains(&b.id) || !b.params.is_empty() {
                    continue;
                }
                let (block, term) = blocks.get(&(r.id, b.id))?;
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
        choose(groups, reserved)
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
            if trial && key != g.first {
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
                if *term != Some(pc)
                    || index.interior(range.start..extent.end)
                    || ending(&index, r, b, pc..extent.end) != Some(seq.end)
                {
                    return Err("changed-ending");
                }
            }
        }
        if self.groups.iter().zip(counts).any(|(g, n)| g.count != n) {
            return Err("missing-sharing-bindings");
        }
        Ok(())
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
}
