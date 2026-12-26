//! Reuse a surviving absolute jump in another terminator of the same routine.
use super::{
    emit,
    ir::*,
    outline::{self, TransferIndex},
    preparation::Executable,
};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

type Block = (RoutineId, MirBlockId);

// Only plain, distinct successors qualify, so the destination identifies the
// original outgoing edge even if its sibling is deleted.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Edge {
    owner: Block,
    to: MirBlockId,
}

#[derive(Clone, Copy, Debug)]
struct Jump {
    edge: Edge,
    pc: usize,
    dest: usize,
    unconditional: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Form {
    Single,
    Second,
    First,
}

#[derive(Clone, Copy, Debug)]
struct Source {
    pc: usize,
    opcode: u8,
    form: Form,
    jump: Jump,
}

#[derive(Default)]
struct Inventory {
    jumps: BTreeMap<Block, Vec<Jump>>,
    sources: Vec<Source>,
}

impl Inventory {
    fn discover(image: &Executable, outline: Option<&outline::Plan>) -> Option<Self> {
        let layout = image.layout.as_ref()?;
        let index = TransferIndex::new(image)?;
        let mut entries = BTreeSet::new();
        let mut spans = BTreeMap::new();
        for ((r, b, span), term) in layout.blocks.iter().zip(&layout.terminators) {
            if span.end > image.output.bytes.len()
                || span.start > span.end
                || term.is_some_and(|p| p < span.start || p > span.end)
                || spans.insert((*r, *b), (span, *term)).is_some()
            {
                return None;
            }
            entries.insert(span.start);
        }
        let out = &image.output;
        entries.extend(layout.calls.entries.values().copied());
        for addr in out
            .routine_addresses
            .iter()
            .map(|a| a.address)
            .chain(out.map.machine_blocks.iter().map(|a| a.address))
            .chain([out.run_address])
        {
            if let Some(at) = addr.checked_sub(out.origin) {
                entries.insert(usize::from(at));
            }
        }
        let clear = |at| !entries.contains(&at) && index.incoming(at) == 0;
        let mut result = Self::default();
        for r in &image.program.routines {
            for (i, b) in r.blocks.iter().enumerate() {
                let owner = (r.id, b.id);
                let &(span, Some(pc)) = spans.get(&owner)? else {
                    continue;
                };
                if outline.is_some_and(|o| o.owns_terminator(r.id, b.id)) {
                    continue;
                }
                let dest = |e: &MirEdge| Some(spans.get(&(r.id, e.target))?.0.start);
                let jump = |at, e: &MirEdge| {
                    let target = dest(e)?;
                    (e.args.is_empty()
                        && index.word(at, 0x4c, target)
                        && clear(at + 1)
                        && clear(at + 2))
                    .then_some(Jump {
                        edge: Edge {
                            owner,
                            to: e.target,
                        },
                        pc: at,
                        dest: target,
                        unconditional: pc == at,
                    })
                };
                let mut record = |j: Jump, form: Option<Form>| {
                    result.jumps.entry((r.id, j.edge.to)).or_default().push(j);
                    if let Some(form) = form
                        && clear(pc + 1)
                        && !entries.contains(&j.pc)
                        && index.incoming(j.pc) == usize::from(form == Form::Second)
                    {
                        result.sources.push(Source {
                            pc,
                            opcode: out.bytes[pc],
                            form,
                            jump: j,
                        });
                    }
                };
                match (&b.terminator, span.end - pc) {
                    (MirTerminator::Jump(e), 3) => {
                        if let Some(j) = jump(pc, e) {
                            record(j, None)
                        }
                    }
                    (
                        MirTerminator::Branch {
                            cond,
                            then_edge,
                            else_edge,
                        },
                        len @ (5 | 8),
                    ) if then_edge.args.is_empty()
                        && else_edge.args.is_empty()
                        && then_edge.target != else_edge.target =>
                    {
                        let Some(normal) = emit::branch_cond_opcode(cond) else {
                            continue;
                        };
                        let opcode = out.bytes[pc];
                        let (taken, other) = if opcode == normal {
                            (then_edge, else_edge)
                        } else if emit::invert_branch_opcode(normal) == Some(opcode) {
                            (else_edge, then_edge)
                        } else {
                            continue;
                        };
                        let Some(first) = jump(pc + 2, other) else {
                            continue;
                        };
                        if len == 5 {
                            let target = dest(taken)?;
                            if !index.relative(pc, opcode, target) {
                                continue;
                            }
                            let falls = target == span.end
                                && r.blocks
                                    .get(i + 1)
                                    .is_some_and(|next| next.id == taken.target);
                            record(first, falls.then_some(Form::Single));
                        } else if index.relative(pc, opcode, pc + 5)
                            && let Some(second) = jump(pc + 5, taken)
                        {
                            record(first, Some(Form::First));
                            record(second, Some(Form::Second));
                        }
                    }
                    _ => {}
                }
            }
        }
        Some(result)
    }
}

#[derive(Clone, Copy, Debug)]
struct Binding {
    source: Source,
    kept: Jump,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Plan {
    bindings: BTreeMap<Block, Binding>,
    pinned: BTreeSet<Edge>,
}

// Sorted offsets in the control. Used for pricing and independent replay only.
#[derive(Default)]
struct Cuts(Vec<usize>);

impl Cuts {
    fn project(&self, pc: usize) -> Option<usize> {
        let n = self.0.partition_point(|&at| at < pc);
        pc.checked_sub(n.checked_mul(3)?)
    }

    fn distance(&self, pc: usize, dest: usize) -> Option<i8> {
        let end = self.project(pc)?.checked_add(2)?;
        i8::try_from(self.project(dest)? as isize - end as isize).ok()
    }
}

impl Inventory {
    fn select(mut self) -> Option<Plan> {
        self.sources.sort_by_key(|s| (s.form, s.pc));
        let mut plan = Plan::default();
        let mut cuts = Cuts::default();
        for source in self.sources {
            let removed = source.jump;
            let edge = removed.edge;
            if plan.bindings.contains_key(&edge.owner) || plan.pinned.contains(&edge) {
                continue;
            }
            let i = cuts.0.binary_search(&removed.pc).err()?;
            cuts.0.insert(i, removed.pc);
            // Ordinary relaxation gets first choice, including the candidate's own cut.
            let choice = self
                .jumps
                .get(&(edge.owner.0, edge.to))?
                .iter()
                .filter(|j| {
                    j.edge.owner != edge.owner
                        && j.dest == removed.dest
                        && cuts.0.binary_search(&j.pc).is_err()
                })
                .filter_map(|j| {
                    let distance = cuts.distance(source.pc, j.pc)?;
                    let preferred = j.unconditional || plan.pinned.contains(&j.edge);
                    Some(((!preferred, distance.unsigned_abs(), j.pc), *j))
                })
                .min_by_key(|&(key, _)| key);
            if let Some((_, kept)) = choice
                && cuts.distance(source.pc, removed.dest).is_none()
            {
                plan.pinned.insert(kept.edge);
                plan.bindings.insert(edge.owner, Binding { source, kept });
            } else {
                cuts.0.remove(i);
            }
        }
        for b in plan.bindings.values() {
            if cuts.0.binary_search(&b.kept.pc).is_ok() {
                return None;
            }
            cuts.distance(b.source.pc, b.kept.pc)?;
        }
        (!plan.bindings.is_empty()).then_some(plan)
    }
}

impl Edge {
    fn label(self) -> String {
        let (r, b) = self.owner;
        format!("__mir6502_shared_jump_{}_{}_{}", r.0, b.0, self.to.0)
    }
}

pub(super) struct Redirect {
    pub opcode: u8,
    pub label: String,
    pub remaining: Option<MirBlockId>,
}

impl Plan {
    pub fn label(&self, owner: Block, to: MirBlockId) -> Option<String> {
        let edge = Edge { owner, to };
        self.pinned.contains(&edge).then(|| edge.label())
    }

    pub fn redirect(
        &self,
        owner: Block,
        cond: &MirCond,
        yes: &MirEdge,
        no: &MirEdge,
        next: Option<MirBlockId>,
    ) -> Result<Option<Redirect>, &'static str> {
        let Some(binding) = self.bindings.get(&owner) else {
            return Ok(None);
        };
        let source = binding.source;
        let to = source.jump.edge.to;
        let (opcode, other) = match emit::branch_cond_opcode(cond) {
            Some(op) if to == yes.target => (op, no.target),
            Some(op) if to == no.target => (
                emit::invert_branch_opcode(op).ok_or("invalid branch opcode")?,
                yes.target,
            ),
            _ => return Err("changed shared branch edge"),
        };
        let single = source.form == Form::Single;
        let expected = if source.form == Form::Second {
            Some(source.opcode)
        } else {
            emit::invert_branch_opcode(source.opcode)
        };
        if expected != Some(opcode)
            || !yes.args.is_empty()
            || !no.args.is_empty()
            || other == to
            || next == Some(to)
            || (next == Some(other)) != single
            || binding.kept.edge.owner.0 != owner.0
            || binding.kept.edge.to != to
            || !self.pinned.contains(&binding.kept.edge)
        {
            return Err("invalid shared branch binding");
        }
        Ok(Some(Redirect {
            opcode,
            label: binding.kept.edge.label(),
            remaining: (!single).then_some(other),
        }))
    }
}
