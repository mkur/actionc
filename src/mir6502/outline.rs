//! Share address calculations, scalar sequences and exits in one linked size trial.
use super::{
    analysis::{cfg::MirCfg, dominance::MirDominance, sites::MirSite},
    emit,
    ir::*,
    preparation::Executable,
    trace::Trace,
};
use crate::codegen::CodegenRelocationKind;
use crate::nir::SymbolId;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

mod entry;
mod sequence;
mod sharing;
pub(super) use sequence::Index as TransferIndex;
pub(super) use sequence::{Operations, candidate, scalar};
pub(super) use sharing::Transfer;
mod stack;
pub(super) use stack::CallLayout;

type Key = (RoutineId, MirBlockId, usize);
pub(super) type Sites = BTreeMap<Key, Extent>;

#[derive(Clone, Debug)]
pub(super) struct Extent {
    full: Range<usize>,
    replaced: Option<Range<usize>>,
}

impl Extent {
    pub(super) fn shifted(mut self, by: usize) -> Self {
        let shift = |r: Range<usize>| by + r.start..by + r.end;
        self.full = shift(self.full);
        self.replaced = self.replaced.map(shift);
        self
    }

    pub fn copy(full: Range<usize>) -> Self {
        Self {
            replaced: Some(full.clone()),
            full,
        }
    }

    pub fn indexed(full: Range<usize>, outlined: bool) -> Self {
        let len = if outlined { 3 } else { SUFFIX };
        let replaced = full
            .end
            .checked_sub(len)
            .filter(|&start| start >= full.start)
            .map(|start| start..full.end);
        Self { full, replaced }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Pattern {
    Scale2,
    Copy,
}
impl Pattern {
    pub fn operations(self) -> usize {
        match self {
            Self::Scale2 => 1,
            Self::Copy => 4,
        }
    }

    fn width(self) -> usize {
        match self {
            Self::Scale2 => SUFFIX,
            Self::Copy => 10,
        }
    }

    fn savings(self, n: usize) -> Option<usize> {
        n.checked_mul(self.width() - 3)?
            .checked_sub(self.width() + 1)
            .filter(|s| *s > 0)
    }
}

const SUFFIX: usize = 14;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Recipe {
    pub kind: Pattern,
    pub id: SymbolId,
    pub pair: u8,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Plan {
    pub bodies: Vec<Body>,
    sites: BTreeMap<Key, Site>,
    estimated: usize,
    extra: sharing::Sharing,
}

#[derive(Clone, Debug)]
pub(super) struct Body {
    pub recipe: Recipe,
    pub first: Key,
    pub label: String,
    sites: usize,
    saving: usize,
}

#[derive(Clone, Debug)]
struct Site {
    body: usize,
    count: usize,
    witness: stack::Witness,
}

impl Recipe {
    pub fn at(ops: &[MirOp], index: usize) -> Option<Self> {
        let ops = ops.get(index..)?;
        let op = ops.first()?;
        if let [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::Global { id, offset: 0 }),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                dst: MirAddr::Direct(MirMem::FixedZeroPage(lo)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src:
                    MirAddr::Direct(MirMem::Global {
                        id: other,
                        offset: 1,
                    }),
                width: MirWidth::Byte,
            },
            MirOp::Store {
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                dst: MirAddr::Direct(MirMem::FixedZeroPage(hi)),
                width: MirWidth::Byte,
            },
            ..,
        ] = ops
            && id == other
            && matches!(lo.0, 0xac | 0xae)
            && hi.0 == lo.0 + 1
        {
            return Some(Self {
                kind: Pattern::Copy,
                id: *id,
                pair: lo.0,
            });
        }
        let MirOp::MaterializeIndexedAddress {
            consumer: MirAddressConsumer::ScaledIndirectIndexedY(MirPointerPair::Fixed { lo }),
            base: MirValue::Word { lo: low, hi: high },
            scale: 2,
            ..
        } = op
        else {
            return None;
        };
        let MirValue::PointerCell(MirMem::Global { id, offset: 0 }) = **low else {
            return None;
        };
        if **high != MirValue::PointerCell(MirMem::Global { id, offset: 1 })
            || !matches!(lo.0, 0xac | 0xae)
        {
            return None;
        }
        Some(Self {
            kind: Pattern::Scale2,
            id,
            pair: lo.0,
        })
    }

    // Exact relocatable absolute reads and fixed private ZP stores. The
    // producer of the low index stays at the call site, even when it emits
    // no bytes because A is already live.
    fn matches(&self, image: &Executable, owner: RoutineId, start: usize) -> bool {
        let low = MirMem::Global {
            id: self.id,
            offset: 0,
        };
        let high = MirMem::Global {
            id: self.id,
            offset: 1,
        };
        let m = &image.memory;
        let Some(address) = m.address(owner, &low) else {
            return false;
        };
        if !m.ordinary(owner, &low)
            || !m.ordinary(owner, &high)
            || !m.contains_ordinary_global_range(&low, address, 2)
        {
            return false;
        }
        let [l, h] = address.to_le_bytes();
        let [l1, h1] = (address + 1).to_le_bytes();
        let (bytes, first_operand): (&[u8], usize) = match self.kind {
            Pattern::Scale2 => (
                &[
                    0x0a,
                    0xa8,
                    0xad,
                    l,
                    h,
                    0x85,
                    self.pair,
                    0xad,
                    l1,
                    h1,
                    0x69,
                    0,
                    0x85,
                    self.pair + 1,
                ],
                3,
            ),
            Pattern::Copy => (
                &[
                    0xad,
                    l,
                    h,
                    0x85,
                    self.pair,
                    0xad,
                    l1,
                    h1,
                    0x85,
                    self.pair + 1,
                ],
                1,
            ),
        };
        let Some(end) = start.checked_add(bytes.len()) else {
            return false;
        };
        let out = &image.output;
        if out.bytes.get(start..end) != Some(bytes) {
            return false;
        }
        let mut fixups = 0;
        for r in &out.relocations {
            let at = usize::from(r.value_offset);
            let target = i64::from(r.target_offset) + i64::from(r.addend);
            if target > start as i64 && target < end as i64 {
                return false;
            }
            if at >= end || at + usize::from(r.kind.width()) <= start {
                continue;
            }
            if r.kind != CodegenRelocationKind::Word16 || r.addend != 0 {
                return false;
            }
            let lane = if at == start + first_operand {
                0
            } else if at == start + first_operand + 5 {
                1
            } else {
                return false;
            };
            if out.origin.checked_add(r.target_offset) != Some(address + lane) {
                return false;
            }
            if fixups & (1 << lane) != 0 {
                return false;
            }
            fixups |= 1 << lane;
        }
        fixups == 3
    }
}

// A retained suffix needs no space at the end of code. Rule out
// appended bodies before ranking so an open end cannot displace it.
fn closed(image: &Executable) -> bool {
    image
        .program
        .routines
        .last()
        .and_then(|r| r.blocks.last())
        .is_some_and(|b| matches!(b.terminator, MirTerminator::Return | MirTerminator::Exit))
}

fn discover(image: &Executable, nir: &crate::nir::NirProgram, trace: &Trace) -> Option<Plan> {
    let mut plan = if closed(image) {
        discover_addresses(image, nir, trace).unwrap_or_default()
    } else {
        Plan::default()
    };
    if let Some(extra) = sharing::Sharing::discover(image, nir, &plan) {
        for g in &extra.groups {
            plan.estimated = plan.estimated.checked_add(g.saving)?;
        }
        trace.event("outline-sharing", || {
            serde_json::json!({
                "conflicts":extra.conflicts,"estimated_saving":plan.estimated,
                "operations":extra.operations, "windows":extra.windows,
                "unprofitable":extra.unprofitable, "unsupported_owners":extra.unsupported_owners,
                "closed":closed(image), "stack_observed":extra.stack_observed,"missing_witness":extra.missing_witness,
                "bindings":extra.sites.iter().map(|(&(r,b,i),s)|serde_json::json!({
                    "site":[r.0,b.0,i],"group":s.group,
                    "witness":s.witness.map(|w|format!("{:?}",w))
                })).collect::<Vec<_>>(),
                "groups":extra.groups.iter().map(|g|serde_json::json!({
                    "label":g.label,"end":format!("{:?}",g.sequence.end),
                    "first":[g.first.0.0,g.first.1.0,g.first.2],"sites":g.count,
                    "redirects":g.count-usize::from(g.sequence.end.tail()),
                    "estimated_saving":g.saving
                })).collect::<Vec<_>>(),
            })
        });
        plan.extra = extra;
    }
    (!plan.bodies.is_empty() || !plan.extra.groups.is_empty()).then_some(plan)
}

fn discover_addresses(
    image: &Executable,
    nir: &crate::nir::NirProgram,
    trace: &Trace,
) -> Option<Plan> {
    let layout = image.layout.as_ref()?;
    if layout.outline_sites.len() < 2 {
        return None;
    }
    if !super::parameter_homes::unobserved_stack_page(&image.program, &image.memory) {
        trace.skipped("address-outlining", "stack-observation");
        return None;
    }
    let mut groups = BTreeMap::<Recipe, BTreeMap<Key, stack::Witness>>::new();
    let (mut unsupported, mut stack, mut physical) = (0usize, 0usize, 0usize);
    let (mut owner_rejected, mut missing, mut invalid) = (0usize, 0usize, 0usize);
    let mut covered = BTreeSet::new();
    let mut operations = BTreeSet::new();
    for r in &image.program.routines {
        if layout
            .outline_sites
            .range((r.id, MirBlockId(0), 0)..=(r.id, MirBlockId(u32::MAX), usize::MAX))
            .next()
            .is_none()
        {
            continue;
        }
        let witnesses = stack::Owner::new(r, nir, image);
        for b in &r.blocks {
            let mut path = stack::Fallthrough::default();
            for i in (0..b.ops.len()).rev() {
                let key = (r.id, b.id, i);
                let Some(range) = layout.outline_sites.get(&key) else {
                    continue;
                };
                let Some(recipe) = Recipe::at(&b.ops, i) else {
                    unsupported += 1;
                    continue;
                };
                let here = MirSite::Op {
                    block: b.id,
                    op_index: i,
                };
                let Some(owner) = &witnesses else {
                    owner_rejected += 1;
                    stack += 1;
                    continue;
                };
                let Some(call) = owner.witness(here) else {
                    missing += 1;
                    stack += 1;
                    continue;
                };
                if !call.linked(image, key, &mut path, &BTreeSet::new()) {
                    invalid += 1;
                    stack += 1;
                    continue;
                }
                let Some(replaced) = range.replaced.clone() else {
                    physical += 1;
                    continue;
                };
                if replaced.end != range.full.end
                    || replaced.start < range.full.start
                    || (recipe.kind == Pattern::Copy && replaced.start != range.full.start)
                    || replaced.len() != recipe.kind.width()
                    || !recipe.matches(image, r.id, replaced.start)
                {
                    physical += 1;
                    continue;
                }
                let end = i.checked_add(recipe.kind.operations())?;
                if !(i..end).all(|op| operations.insert((r.id, b.id, op)))
                    || !replaced.into_iter().all(|pc| covered.insert(pc))
                {
                    trace.skipped("address-outlining", "conflicting-sites");
                    return None;
                }
                groups.entry(recipe).or_default().insert(key, call);
            }
        }
    }
    let eligible = groups.values().map(BTreeMap::len).sum::<usize>();
    let plan = Plan::build(groups);
    trace.event("outline-discovery", || serde_json::json!({
        "unsupported_recipe":unsupported, "no_stack_witness":stack,
        "owner_rejected":owner_rejected, "missing_call":missing, "invalid_linked_call":invalid,
        "physical_mismatch":physical, "eligible":eligible,
        "candidates":layout.outline_sites.len(), "sites":plan.as_ref().map(|p|p.sites.len()).unwrap_or(0),
        "later_sites":plan.as_ref().map_or(0, |p| p.sites.values().filter(|w| w.witness.kind == stack::Kind::Later).count()),
        "estimated_saving":plan.as_ref().map(|p|p.estimated),
        "groups":plan.as_ref().map_or(0, |p|p.bodies.len()),
        "bodies":plan.iter().flat_map(|p|&p.bodies).map(|body|serde_json::json!({
            "kind":format!("{:?}",body.recipe.kind), "label":body.label,
            "global":body.recipe.id.0, "pair":body.recipe.pair, "sites":body.sites,
            "estimated_saving":body.saving
        })).collect::<Vec<_>>(),
    }));
    plan
}

use super::{
    Mir6502Config,
    goal::{Change, Timing},
    late_cleanup::{self, preservation::Preservation},
};
use crate::compiler::OptimizationGoal;
use std::sync::Arc;

pub(super) const COPY_LABEL: &str = "ACTIONC.OUTLINE.Copy";
pub(super) const LABEL: &str = "ACTIONC.OUTLINE.Scale2";

pub(super) fn enabled(config: &Mir6502Config) -> bool {
    config.enable_peepholes
        && config.enable_address_outlining
        && config.optimization_goal == OptimizationGoal::Size
}

// Only the winner of the outer home and product trials can supply evidence.
pub(super) struct Proof {
    pub collect_operations: bool,
    history: Preservation,
    lowered: Option<MirProgram>,
    input: Option<Arc<MirProgram>>,
    shared_shift: Option<u8>,
    inline_products: bool,
}

impl Proof {
    pub fn retain(
        config: &Mir6502Config,
        program: &MirProgram,
        history: Preservation,
        lowered: &Option<MirProgram>,
    ) -> Option<Arc<Self>> {
        let collect_operations = enabled(config)
            && (program.routines.iter().any(candidate)
                || program.routines.iter().flat_map(|r| &r.blocks)
                    .flat_map(|b| (0..b.ops.len()).filter_map(|i| Recipe::at(&b.ops, i)))
                    .nth(1).is_some());
        if !collect_operations && !super::branch_sharing::potential(config, program) {
            return None;
        }
        let lowered = history.range_input().and_then(|_| lowered.clone());
        Some(Arc::new(Self {
            collect_operations,
            history,
            lowered,
            input: None,
            shared_shift: config.byte_product_shift,
            inline_products: false,
        }))
    }

    pub(super) fn placement(image: &mut Executable, input: Arc<MirProgram>, inline_products: bool) {
        let Some(proof) = &mut image.outline_proof else {
            return;
        };
        let Some(proof) = Arc::get_mut(proof) else {
            // A shared witness cannot be rebound to a different placement.
            image.outline_proof = None;
            return;
        };
        proof.input = Some(input);
        proof.inline_products = inline_products;
    }

    pub fn references(&self) -> Option<Vec<&MirProgram>> {
        let mut sources = self.history.references(self.history.selected()?);
        sources.extend(self.input.as_deref());
        Some(sources)
    }

    pub fn recheck(
        &self, before: &Executable, after: &Executable, nir: &crate::nir::NirProgram,
        config: &Mir6502Config, trace: &Trace,
    ) -> Result<(), &'static str> {
        let placement = self.input.as_deref().unwrap_or(&before.program);
        trace.work("sharing_relocation_replays");
        super::parameter_homes::verify_relocation(before, after, placement, placement)
            .map_err(|_| "placement")?;
        self.validate(after, nir, config, trace)
    }

    fn validate(
        &self,
        image: &Executable,
        nir: &crate::nir::NirProgram,
        config: &Mir6502Config,
        trace: &Trace,
    ) -> Result<(), &'static str> {
        let origin = image.output.origin;
        let ranges = match self.history.range_input() {
            Some(input) => Some(
                super::analysis::address_ranges::MirAddressRanges::project(
                    nir,
                    self.lowered.as_ref().ok_or("missing-range-input")?,
                    input,
                )
                .map_err(|_| "range-projection")?,
            ),
            None => None,
        };
        let mut memory = image.memory.clone();
        memory.protect_execution_ranges(
            image
                .output
                .map
                .routine_ranges
                .iter()
                .map(|r| (r.start, r.end))
                .collect(),
        );
        use super::byte_products::Check;
        if let Some(shift) = self.shared_shift {
            Check::Shared(MirRuntimeHelper::MulByteShiftAdd { shift }).prove(
                &image.program,
                &memory,
                trace,
            )?;
        }
        if self.inline_products {
            // Recheck the superset of scratch lanes for both product widths.
            Check::Inline { word: true }.prove(&image.program, &memory, trace)?;
        }
        self.history
            .validate(&memory, ranges.as_ref(), config, origin, trace)
            .map_err(|_| "late-decision")?;
        if !self
            .history
            .captures_preserved(&image.program, &memory, config)
            || !late_cleanup::replay_cleanup(
                &image.program,
                &self.history,
                &memory,
                config,
                origin,
                trace,
            )
        {
            return Err("cleanup-replay");
        }
        Ok(())
    }
}

impl Plan {
    fn build(groups: BTreeMap<Recipe, BTreeMap<Key, stack::Witness>>) -> Option<Self> {
        // The input order already breaks ties by kind, global ID and pair.
        let mut ranked = Vec::new();
        let mut estimated = 0usize;
        for (recipe, group) in groups {
            if group.len() < 2 {
                continue;
            }
            let saving = recipe.kind.savings(group.len())?;
            estimated = estimated.checked_add(saving)?;
            ranked.push((saving, recipe, group));
        }
        ranked.sort_by_key(|(saving, _, _)| std::cmp::Reverse(*saving));
        let mut bodies = Vec::new();
        let mut sites = BTreeMap::new();
        let mut labels = BTreeMap::<Pattern, usize>::new();
        for (saving, recipe, group) in ranked {
            let size = group.len();
            let first = *group.keys().next()?;
            let body = bodies.len();
            let count = recipe.kind.operations();
            let ordinal = labels.entry(recipe.kind).or_default();
            *ordinal += 1;
            let base = match recipe.kind {
                Pattern::Scale2 => LABEL,
                Pattern::Copy => COPY_LABEL,
            };
            let label = if *ordinal == 1 {
                base.to_owned()
            } else {
                format!("{base}.{ordinal}")
            };
            for (key, witness) in group {
                if sites
                    .insert(
                        key,
                        Site {
                            body,
                            count,
                            witness,
                        },
                    )
                    .is_some()
                {
                    return None;
                }
            }
            bodies.push(Body {
                recipe,
                first,
                label,
                sites: size,
                saving,
            });
        }
        (!bodies.is_empty()).then_some(Self {
            bodies,
            sites,
            estimated,
            extra: Default::default(),
        })
    }

    pub fn binding(&self, key: &Key, ops: &[MirOp]) -> Result<Option<&Body>, &'static str> {
        let Some(site) = self.sites.get(key) else {
            return Ok(None);
        };
        let body = self.bodies.get(site.body).ok_or("missing-body")?;
        if site.count != body.recipe.kind.operations()
            || Recipe::at(ops, key.2).as_ref() != Some(&body.recipe)
        {
            return Err("stale outlined address site");
        }
        Ok(Some(body))
    }

    fn check_calls(
        &self,
        image: &Executable,
        helpers: &BTreeSet<usize>,
    ) -> Result<(), &'static str> {
        // The only allowed MIR change after discovery is a block permutation.
        // Recheck the retained operation, never search for an alternative call.
        let mut path = stack::Fallthrough::default();
        for (&key, site) in self.sites.iter().rev() {
            let call = site.witness;
            let MirSite::Op { block, op_index } = call.site else {
                return Err("invalid-call-site");
            };
            let r = image
                .program
                .routines
                .iter()
                .find(|r| r.id == key.0)
                .ok_or("missing-owner")?;
            let b = r
                .blocks
                .iter()
                .find(|b| b.id == block)
                .ok_or("missing-call-block")?;
            if !matches!(b.ops.get(op_index),Some(MirOp::Call {target: MirCallTarget::Routine(id),..}) if *id == call.target)
                || (op_index + 1 == b.ops.len() && emit::is_tail_call(r, b))
                || !call.linked(image, key, &mut path, helpers)
            {
                return Err("invalid-linked-call");
            }
        }
        Ok(())
    }

    fn realized(&self, before: &Executable, after: &Executable) -> Result<(), &'static str> {
        let old = before.layout.as_ref().ok_or("missing-control")?;
        let new = after.layout.as_ref().ok_or("missing-layout")?;
        let output = &after.output;
        if before.program != after.program
            || before.output.origin != output.origin
            || old.outline_sites.keys().ne(new.outline_sites.keys())
        {
            return Err("changed-sites");
        }
        if !old.storage.matches_after_code_resize(
            &new.storage,
            output.origin,
            before.output.bytes.len(),
            output.bytes.len(),
        ) {
            return Err("changed-storage");
        }
        let split = output
            .routine_addresses
            .len()
            .checked_sub(self.bodies.len() + self.helpers().count())
            .ok_or("missing-helper")?;
        let retained = &output.routine_addresses[..split];
        if retained.len() != before.output.routine_addresses.len()
            || before
                .output
                .routine_addresses
                .iter()
                .zip(retained)
                .any(|(a, b)| {
                    a.name != b.name
                        || (a.address == before.output.run_address)
                            != (b.address == output.run_address)
                })
            || before.output.map.runtime != output.map.runtime
            || before.output.map.routine_signatures != output.map.routine_signatures
        {
            return Err("changed-interface");
        }
        for r in &before.program.routines {
            if r.abi == MirRoutineAbi::ActionObservable
                && self
                    .sites
                    .keys()
                    .chain(self.extra.sites.keys())
                    .any(|k| k.0 == r.id)
            {
                let refs = entry::references(before, r.id).ok_or("invalid-entry")?;
                if entry::references(after, r.id).as_ref() != Some(&refs) {
                    return Err("changed-entry-references");
                }
            }
        }
        self.extra.check(before, false)?;
        self.extra.witnesses(before, false, &BTreeSet::new())?;
        self.check_calls(before, &BTreeSet::new())?;
        self.check_image(after)?;
        for key in self.sites.keys() {
            let from = old.outline_sites.get(key).ok_or("missing-site")?.clone();
            let to = new.outline_sites.get(key).ok_or("missing-site")?.clone();
            let jsr = to.replaced.ok_or("missing-jsr")?.start;
            if before
                .output
                .bytes
                .get(from.full.start..from.replaced.ok_or("short-site")?.start)
                .ok_or("short-site")?
                != output
                    .bytes
                    .get(to.full.start..jsr)
                    .ok_or("missing-prefix")?
            {
                return Err("changed-index");
            }
        }
        // A biased absolute-indexed operand can name the first deferred
        // array with a negative addend. Require the exact same data
        // references relative to the old and new ends of code.
        let deferred = |out: &crate::codegen::CodegenOutput| {
            out.relocations
                .iter()
                .filter_map(|r| {
                    let offset = usize::from(r.target_offset).checked_sub(out.bytes.len())?;
                    Some((offset, r.kind, r.addend))
                })
                .collect::<Vec<_>>()
        };
        if deferred(&before.output) != deferred(output) {
            return Err("changed-deferred-references");
        }
        Ok(())
    }

    pub fn check_image(&self, after: &Executable) -> Result<(), &'static str> {
        let new = after.layout.as_ref().ok_or("missing-layout")?;
        let output = &after.output;
        let count = self.bodies.len();
        if (count > 0 || self.helpers().next().is_some()) && !closed(after) {
            return Err("unverified-boundary");
        }
        self.extra.check(after, true)?;
        if (count == 0 && self.extra.groups.is_empty())
            || ((count != 0 || self.helpers().next().is_some())
                && !super::parameter_homes::unobserved_stack_page(&after.program, &after.memory))
        {
            return Err("stack-observation");
        }
        let addresses = &output.routine_addresses;
        let ranges = &output.map.routine_ranges;
        if output.map.routine_addresses != *addresses || addresses.len() != ranges.len() {
            return Err("changed-helper-map");
        }
        let split = addresses.len().checked_sub(count).ok_or("missing-helper")?;
        let mut start = output.bytes.len();
        let mut destinations = Vec::with_capacity(count);
        let mut returns = BTreeSet::new();
        for (index, body) in self.bodies.iter().enumerate().rev() {
            let end = start;
            start = end
                .checked_sub(body.recipe.kind.width() + 1)
                .ok_or("missing-helper")?;
            let address = |offset| {
                u16::try_from(offset)
                    .ok()
                    .and_then(|pc| output.origin.checked_add(pc))
                    .ok_or("helper-overflow")
            };
            let dest = address(start)?;
            let entry = &addresses[split + index];
            let range = &ranges[split + index];
            if entry.name != body.label
                || entry.address != dest
                || range.name != body.label
                || range.start != dest
                || range.end != address(end)?
            {
                return Err("changed-helper");
            }
            if !body.recipe.matches(after, body.first.0, start) || output.bytes[end - 1] != 0x60 {
                return Err("helper-body");
            }
            returns.insert(end - 1);
            destinations.push((start, dest));
        }
        destinations.reverse();

        // The target must belong to this particular operation, even when
        // another body has the same width and a valid relocation of its own.
        let mut calls = BTreeMap::new();
        for (key, site) in &self.sites {
            let &(target, dest) = destinations.get(site.body).ok_or("missing-body")?;
            let extent = new.outline_sites.get(key).ok_or("missing-site")?;
            let call = extent.replaced.as_ref().ok_or("missing-jsr")?;
            let [lo, hi] = dest.to_le_bytes();
            if (self.bodies[site.body].recipe.kind == Pattern::Copy
                && call.start != extent.full.start)
                || call.start < extent.full.start
                || call.end != extent.full.end
                || call.end > start
                || output.bytes.get(call.clone()) != Some(&[0x20, lo, hi])
                || calls.insert(call.start + 1, target).is_some()
            {
                return Err("invalid-jsr");
            }
        }
        start = self.extra.verify_helpers(after, start, split, &mut calls)?;
        let mut checked = BTreeSet::new();
        for fix in &output.relocations {
            let at = usize::from(fix.value_offset);
            let target = usize::from(fix.target_offset);
            if let Some(&dest) = calls.get(&at) {
                if fix.kind != CodegenRelocationKind::Word16
                    || fix.addend != 0
                    || target != dest
                    || !checked.insert(at)
                {
                    return Err("invalid-helper-fixup");
                }
                continue;
            }
            // No other operand may touch a planned JSR, even if it points
            // outside the appended region.
            let end = at + usize::from(fix.kind.width());
            if returns.range(at..end).next().is_some()
                || calls.range(at.saturating_sub(1)..=end).next().is_some()
            {
                return Err("overlapping-helper-fixup");
            }
            let helpers = start..output.bytes.len();
            if !helpers.contains(&target)
                && !target
                    .checked_add_signed(fix.addend as isize)
                    .is_some_and(|t| helpers.contains(&t))
            {
                continue;
            }
            // An indexed data bias can put the encoded base in helper code.
            if target >= output.bytes.len()
                && fix.kind == CodegenRelocationKind::Word16
                && matches!(
                    at.checked_sub(1).and_then(|i| output.bytes.get(i)),
                    Some(0x99 | 0x9d | 0xb9 | 0xbd)
                )
            {
                continue;
            }
            return Err("invalid-helper-fixup");
        }
        if checked.len() != calls.len() {
            return Err("missing-jsr-fixup");
        }
        // A later original call may be reached through verified siblings.
        // A helper ending in JMP executes an original call and cannot
        // witness straight-line fallthrough to a later call.
        for (key, s) in &self.extra.sites {
            if matches!(
                self.extra.groups[s.group].sequence.end,
                sharing::End::Call(_)
            ) {
                let pc = new
                    .sharing
                    .as_ref()
                    .and_then(|ops| ops.get(key))
                    .ok_or("missing-call-site")?
                    .start;
                checked.remove(&(pc + 1));
            }
        }
        self.extra.witnesses(after, true, &checked)?;
        self.check_calls(after, &checked)
    }
}

/// Keep the accepted evidence for subsequent size-neutral block rotations.
pub(super) struct Selected {
    pub plan: Arc<Plan>,
    pub proof: Arc<Proof>,
}

pub(super) fn select(
    control: Executable,
    nir: &crate::nir::NirProgram,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    trace: &Trace,
) -> (Executable, Option<Selected>) {
    if !enabled(config) {
        return (control, None);
    }
    if !control.outline_proof.as_ref().is_some_and(|p| p.collect_operations) {
        return (control, None);
    }
    let Some(plan) = discover(&control, nir, trace).map(Arc::new) else {
        return (control, None);
    };
    try_plan(control, nir, config, runtime, trace, plan)
}

fn try_plan(
    control: Executable,
    nir: &crate::nir::NirProgram,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    trace: &Trace,
    plan: Arc<Plan>,
) -> (Executable, Option<Selected>) {
    let Some(proof) = control.outline_proof.as_ref() else {
        return (control, None);
    };
    if (!closed(&control) && (!plan.bodies.is_empty() || plan.helpers().next().is_some()))
        || !crate::compiler::artifacts::available_routine_labels(
            &control.output,
            plan.bodies
                .iter()
                .map(|b| b.label.as_str())
                .chain(plan.extra.groups.iter().map(|g| g.label.as_str())),
        )
        || proof.history.selected().is_none()
    {
        trace.skipped("address-outlining", "unverified-boundary");
        return (control, None);
    }
    use super::selection::transaction::{Edit, Proposal};
    trace.discovered(Edit::Outline);
    if !trace.permit(|| Proposal::routines(Edit::Outline, &control.program,
        control.program.routines.iter().map(|r| r.id).collect())) {
        return (control, None);
    }
    trace.count("outline_trials", 1);
    let attempt = trace.child("address-outlining", "grouped-finalization");
    let selection = Selected {
        plan,
        proof: Arc::clone(proof),
    };

    let trial = super::finalize_image(
        nir,
        control.program.clone(),
        control.output.origin,
        runtime,
        &attempt,
        super::FinalImage::Outlined(&selection),
    );
    let reason = match trial {
        Err(_) => "finalization",
        Ok(image) => {
            let cost = |e: &Executable| {
                (
                    e.output.bytes.len(),
                    e.layout.as_ref().and_then(|l| l.occupied_end),
                )
            };
            let change = Change::between(cost(&control), cost(&image));
            let checked = (|| {
                selection.plan.realized(&control, &image)?;
                if crate::codegen::format_load_file(&image.output).len()
                    >= crate::codegen::format_load_file(&control.output).len()
                {
                    return Err("load-file-size");
                }
                proof.recheck(&control, &image, nir, config, &attempt)?;
                change.decide(config.optimization_goal, Timing::Slower, false, true)
            })();
            change.report(
                &attempt,
                config.optimization_goal,
                "address-outlining",
                Some(Timing::Slower),
                0,
                checked,
            );
            match checked {
                Ok(()) => {
                    attempt.event(
                        "attempt-end",
                        || serde_json::json!({"scope":"attempt","status":"accepted"}),
                    );
                    return (image, Some(selection));
                }
                Err(reason) => reason,
            }
        }
    };
    attempt.event(
        "attempt-end",
        || serde_json::json!({"scope":"attempt","status":"rejected","reason":reason}),
    );
    (control, None)
}

#[cfg(test)]
mod tests;
