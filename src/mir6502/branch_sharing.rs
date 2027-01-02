//! Shorten carry-proven jumps and, for size, share retained jump destinations.
use super::{
    emit,
    goal::branch_crosses_page,
    ir::*,
    outline::{self, TransferIndex},
    preparation::Executable,
};
use std::collections::{BTreeMap, BTreeSet};

mod carry;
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

enum Scan {
    Size,
    SamePage,
    Shortened,
}

#[derive(Default)]
struct Inventory {
    same_page_origin: Option<u16>,
    jumps: BTreeMap<Block, Vec<Jump>>,
    sources: Vec<Source>,
    carries: Vec<carry::Carry>,
    protected: usize,
}

impl Inventory {
    #[cfg(test)]
    fn discover(image: &Executable, outline: Option<&outline::Plan>) -> Option<Self> {
        Self::inspect(image, outline, Scan::Size)
    }
    fn inspect(image: &Executable, outline: Option<&outline::Plan>, scan: Scan) -> Option<Self> {
        let layout = image.layout.as_ref()?;
        let index = TransferIndex::new(image)?;
        let mut entries = BTreeMap::new();
        let mut mark = |at| *entries.entry(at).or_insert(0usize) += 1;
        let mut spans = BTreeMap::new();
        for ((r, b, span), term) in layout.blocks.iter().zip(&layout.terminators) {
            if span.end > image.output.bytes.len()
                || span.start > span.end
                || term.is_some_and(|p| p < span.start || p > span.end)
                || spans.insert((*r, *b), (span, *term)).is_some()
            {
                return None;
            }
            mark(span.start);
        }
        let out = &image.output;
        // A deletion can move every later instruction and change earlier
        // operands referring to it. Reject direct storage observations of code.
        let start = out.map.routine_ranges.iter().map(|r| r.start).min()?;
        let end = out
            .origin
            .checked_add(u16::try_from(out.bytes.len()).ok()?)?;
        if !image.memory.no_direct_observer(start..end) {
            return None;
        }
        for &at in layout.calls.entries.values() {
            mark(at);
        }
        for addr in out
            .routine_addresses
            .iter()
            .map(|a| a.address)
            .chain(out.map.machine_blocks.iter().map(|a| a.address))
            .chain([out.run_address])
        {
            if let Some(at) = addr.checked_sub(out.origin) {
                mark(usize::from(at));
            }
        }
        let clear = |at| !entries.contains_key(&at) && index.incoming(at) == 0;
        let mut result = Self {
            same_page_origin: matches!(scan, Scan::SamePage).then_some(out.origin),
            ..Self::default()
        };
        let shortened = matches!(scan, Scan::Shortened);
        for r in &image.program.routines {
            carry::collect(&mut result, r, outline, &index, &spans, &entries, shortened)?;
            if !matches!(scan, Scan::Size) {
                continue;
            }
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
                        && !entries.contains_key(&j.pc)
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
    same_page_only: bool,
    bindings: BTreeMap<Block, Binding>,
    pinned: BTreeSet<Edge>,
    carries: BTreeMap<Block, carry::Carry>,
}

// Sorted offsets in the control. Used for pricing and independent replay only.
#[derive(Default)]
struct Cuts {
    removed: Vec<usize>,
    shortened: Vec<usize>,
}

impl Cuts {
    fn project(&self, pc: usize) -> Option<usize> {
        let n = self.removed.partition_point(|&at| at < pc);
        let m = self.shortened.partition_point(|&at| at < pc);
        pc.checked_sub(n.checked_mul(3)?.checked_add(m)?)
    }

    fn distance(&self, pc: usize, dest: usize) -> Option<i8> {
        let end = self.project(pc)?.checked_add(2)?;
        i8::try_from(self.project(dest)? as isize - end as isize).ok()
    }
}

impl Inventory {
    #[cfg(test)]
    fn select(self) -> Option<Plan> {
        self.select_traced(&Trace::disabled())
    }

    fn select_traced(mut self, trace: &Trace) -> Option<Plan> {
        self.sources.sort_by_key(|s| (s.form, s.pc));
        let mut plan = Plan {
            same_page_only: self.same_page_origin.is_some(),
            ..Plan::default()
        };
        let mut cuts = Cuts::default();
        for source in self.sources {
            let removed = source.jump;
            let edge = removed.edge;
            if plan.bindings.contains_key(&edge.owner) || plan.pinned.contains(&edge) {
                continue;
            }
            let i = cuts.removed.binary_search(&removed.pc).err()?;
            cuts.removed.insert(i, removed.pc);
            // Ordinary relaxation gets first choice, including the candidate's own cut.
            let choice = self
                .jumps
                .get(&(edge.owner.0, edge.to))?
                .iter()
                .filter(|j| {
                    j.edge.owner != edge.owner
                        && j.dest == removed.dest
                        && cuts.removed.binary_search(&j.pc).is_err()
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
                cuts.removed.remove(i);
            }
        }
        // An earlier cut can bring a later backward edge into reach. A
        // later cut cannot help an earlier one. Never consume a shared JMP.
        self.carries.sort_by_key(|s| s.jump.pc);
        for site in self.carries {
            let j = site.jump;
            let owner = j.edge.owner;
            if plan.pinned.contains(&j.edge)
                || plan.bindings.contains_key(&owner)
                || plan.bindings.contains_key(&(owner.0, site.guard))
            {
                trace.count("branch_carry_conflict", 1);
                continue;
            }
            if cuts.distance(j.pc, j.dest).is_none() {
                trace.count("branch_carry_range", 1);
                continue;
            }
            // A taken branch ties JMP at three cycles only on the same page.
            // Both ends precede this cut, but earlier cuts can move either.
            if let Some(origin) = self.same_page_origin
                && branch_crosses_page(origin, cuts.project(j.pc)?, cuts.project(j.dest)?)
            {
                trace.count("branch_carry_page", 1);
                continue;
            }
            cuts.shortened.push(j.pc.checked_add(2)?);
            plan.carries.insert(owner, site);
        }
        for site in plan.carries.values() {
            cuts.distance(site.jump.pc, site.jump.dest)?;
        }
        for b in plan.bindings.values() {
            if cuts.removed.binary_search(&b.kept.pc).is_ok() {
                return None;
            }
            cuts.distance(b.source.pc, b.kept.pc)?;
        }
        (!plan.bindings.is_empty() || !plan.carries.is_empty()).then_some(plan)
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
    pub fn carry_opcode(
        &self,
        owner: Block,
        edge: &MirEdge,
        next: Option<MirBlockId>,
    ) -> Result<Option<u8>, &'static str> {
        let Some(site) = self.carries.get(&owner) else {
            return Ok(None);
        };
        if !edge.args.is_empty()
            || edge.target != site.jump.edge.to
            || next == Some(edge.target)
            || !matches!(site.opcode, 0x90 | 0xb0)
        {
            return Err("changed carry branch edge");
        }
        Ok(Some(site.opcode))
    }

    pub fn protects(&self, r: RoutineId, blocks: [MirBlockId; 3]) -> bool {
        blocks
            .iter()
            .any(|&b| self.bindings.contains_key(&(r, b)) || self.carries.contains_key(&(r, b)))
            || self
                .carries
                .iter()
                .any(|(&(owner, _), s)| owner == r && blocks.contains(&s.guard))
            || self
                .pinned
                .iter()
                .any(|e| e.owner.0 == r && blocks.contains(&e.owner.1))
    }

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

mod validation;
use super::{FinalImage, Mir6502Config, trace::Trace};
use crate::{compiler::OptimizationGoal, nir::NirProgram, runtime::Runtime};
use std::sync::Arc;

pub(super) fn enabled(config: &Mir6502Config) -> bool {
    config.enable_peepholes
        && (config.optimization_goal == OptimizationGoal::Size
            || config.enable_same_page_carry_branches)
}

pub(super) fn potential(config: &Mir6502Config, program: &MirProgram) -> bool {
    enabled(config)
        && program.routines.iter().any(|r| {
            if r.blocks.windows(2).any(carry::possible) {
                return true;
            }
            if config.optimization_goal != OptimizationGoal::Size {
                return false;
            }
            let mut seen = BTreeSet::new();
            let mut conditional = false;
            let mut repeated = false;
            for b in &r.blocks {
                match &b.terminator {
                    MirTerminator::Branch {
                        cond,
                        then_edge,
                        else_edge,
                    } if emit::branch_cond_opcode(cond).is_some() => {
                        conditional = true;
                        repeated |= !seen.insert(then_edge.target);
                        repeated |= !seen.insert(else_edge.target);
                    }
                    MirTerminator::Jump(e) => repeated |= !seen.insert(e.target),
                    _ => {}
                }
                if conditional && repeated {
                    return true;
                }
            }
            false
        })
}

pub(super) struct Selected {
    pub plan: Arc<Plan>,
    proof: Arc<outline::Proof>,
}

impl Selected {
    pub fn final_image<'a>(&'a self, outline: Option<&'a outline::Selected>) -> FinalImage<'a> {
        FinalImage::Branches {
            plan: &self.plan,
            outline,
            references: self.proof.references().expect("checked branch history"),
        }
    }
}

pub(super) fn select(
    control: Executable,
    outline: Option<&outline::Selected>,
    nir: &NirProgram,
    config: &Mir6502Config,
    runtime: Runtime,
    trace: &Trace,
) -> (Executable, Option<Selected>) {
    if !enabled(config) {
        return (control, None);
    }
    let Some(proof) = outline.map(|o| &o.proof).or(control.outline_proof.as_ref()) else {
        return (control, None);
    };
    let scan = if config.optimization_goal == OptimizationGoal::Size {
        Scan::Size
    } else {
        Scan::SamePage
    };
    let Some(inventory) = Inventory::inspect(&control, outline.map(|o| o.plan.as_ref()), scan)
    else {
        return (control, None);
    };
    trace.count("branch_sharing_candidates", inventory.sources.len());
    trace.count("branch_carry_candidates", inventory.carries.len());
    trace.count("branch_carry_protected", inventory.protected);
    let Some(plan) = inventory.select_traced(trace) else {
        return (control, None);
    };
    if proof.references().is_none() {
        trace.skipped("branch-sharing", "missing-history");
        return (control, None);
    }
    let choice = Selected {
        plan: Arc::new(plan),
        proof: Arc::clone(proof),
    };
    use super::selection::transaction::{Edit, Proposal};
    trace.discovered(Edit::Sharing);
    if !trace.permit(|| Proposal::routines(Edit::Sharing, &control.program,
        control.program.routines.iter().map(|r| r.id).collect())) {
        return (control, None);
    }
    trace.count("branch_sharing_trials", 1);
    let attempt = trace.child("branch-sharing", "grouped-finalization");
    let result = super::finalize_image(
        nir,
        control.program.clone(),
        control.output.origin,
        runtime,
        &attempt,
        choice.final_image(outline),
    )
    .map_err(|_| "finalization")
    .and_then(|image| {
        choice.plan.realized(&control, &image)?;
        if let Some(o) = outline {
            o.plan.check_image(&image)?
        }
        proof.recheck(&control, &image, nir, config, &attempt)?;
        Ok(image)
    });
    let outcome = if result.is_ok() {
        "accepted"
    } else {
        "rejected"
    };
    attempt.event("branch-sharing-group",||serde_json::json!({
        "outcome":outcome,"reason":result.as_ref().err(),"pinned":choice.plan.pinned.len(),
        "carry":choice.plan.carries.iter().map(|(&(r,b),s)|serde_json::json!({
            "routine":r.0,"block":b.0,"guard":s.guard.0,"target":s.jump.edge.to.0,"opcode":s.opcode,
        })).collect::<Vec<_>>(),
        "sites":choice.plan.bindings.iter().map(|(&(r,b),s)|serde_json::json!({
            "routine":r.0,"block":b.0,"target":s.kept.edge.to.0,"jump_block":s.kept.edge.owner.1.0,
            "form":format!("{:?}",s.source.form),
        })).collect::<Vec<_>>(),
    }));
    attempt.event(
        "attempt-end",
        || serde_json::json!({"scope":"attempt","status":outcome}),
    );
    match result {
        Ok(image) => {
            trace.count("branch_sharing_bytes", choice.plan.bindings.len() * 3);
            trace.count("branch_carry_bytes", choice.plan.carries.len());
            trace.count("branch_carry_accepted", choice.plan.carries.len());
            trace.count("branch_sharing_pinned", choice.plan.pinned.len());
            for b in choice.plan.bindings.values() {
                trace.count(
                    match b.source.form {
                        Form::Single => "branch_sharing_single",
                        Form::First => "branch_sharing_first",
                        Form::Second => "branch_sharing_second",
                    },
                    1,
                );
            }
            (image, Some(choice))
        }
        Err(_) => (control, None),
    }
}
