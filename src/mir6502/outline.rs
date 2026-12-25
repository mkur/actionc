//! One shared scaled-Y address calculation, selected from final typed operations.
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

type Key = (RoutineId, MirBlockId, usize);
pub(super) type Sites = BTreeMap<Key, Range<usize>>;
const SUFFIX: usize = 14;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Recipe {
    pub id: SymbolId,
    pub pair: u8,
}

#[derive(Clone, Debug)]
pub(super) struct Plan {
    pub recipe: Recipe,
    pub sites: BTreeSet<Key>,
}

fn savings(n: usize) -> Option<usize> {
    n.checked_mul(SUFFIX - 3)?
        .checked_sub(SUFFIX + 1)
        .filter(|s| *s > 0)
}

impl Recipe {
    pub fn from_op(op: &MirOp) -> Option<Self> {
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
        Some(Self { id, pair: lo.0 })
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
        let bytes = [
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
        ];
        let out = &image.output;
        if out.bytes.get(start..start + SUFFIX) != Some(&bytes) {
            return false;
        }
        let mut fixups = 0;
        for r in &out.relocations {
            let at = usize::from(r.value_offset);
            let target = i64::from(r.target_offset) + i64::from(r.addend);
            if target > start as i64 && target < (start + SUFFIX) as i64 {
                return false;
            }
            if at >= start + SUFFIX || at + usize::from(r.kind.width()) <= start {
                continue;
            }
            if r.kind != CodegenRelocationKind::Word16 || r.addend != 0 {
                return false;
            }
            let lane = if at == start + 3 {
                0
            } else if at == start + 8 {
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

// A preceding ordinary call on every path establishes space for the two
// transient stack bytes at the same ABI depth. A tail transfer never does.
fn stack_witnesses(r: &MirRoutine) -> Option<(MirDominance, Vec<MirSite>)> {
    if !matches!(r.abi, MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry) {
        return None;
    }
    let mut calls = vec![];
    for block in &r.blocks {
        for (i, op) in block.ops.iter().enumerate() {
            match op {
                MirOp::MachineBlock { .. }
                | MirOp::Barrier { .. }
                | MirOp::Call {
                    target: MirCallTarget::Indirect { .. },
                    ..
                } => return None,
                MirOp::Call { effects, .. }
                    if effects.stack_depth_delta.is_some_and(|d| d != 0) =>
                {
                    return None;
                }
                MirOp::Call {
                    target: MirCallTarget::Routine(_),
                    ..
                } if i + 1 != block.ops.len() || !emit::is_tail_call(r, block) => {
                    calls.push(MirSite::Op {
                        block: block.id,
                        op_index: i,
                    })
                }
                _ => {}
            }
        }
    }
    if calls.is_empty() {
        return None;
    }
    Some((
        MirDominance::from_cfg(&MirCfg::from_routine(r).ok()?),
        calls,
    ))
}

pub(super) fn discover(image: &Executable, trace: &Trace) -> Option<Plan> {
    let layout = image.layout.as_ref()?;
    if layout.scaled_sites.len() < 2 {
        return None;
    }
    if !super::parameter_homes::unobserved_stack_page(&image.program, &image.memory) {
        trace.skipped("address-outlining", "stack-observation");
        return None;
    }
    let mut groups = BTreeMap::<Recipe, BTreeSet<Key>>::new();
    let (mut unsupported, mut stack, mut physical) = (0usize, 0usize, 0usize);
    let mut covered = BTreeSet::new();
    for r in &image.program.routines {
        if layout
            .scaled_sites
            .range((r.id, MirBlockId(0), 0)..=(r.id, MirBlockId(u32::MAX), usize::MAX))
            .next()
            .is_none()
        {
            continue;
        }
        let witnesses = stack_witnesses(r);
        for b in &r.blocks {
            for (i, op) in b.ops.iter().enumerate() {
                let key = (r.id, b.id, i);
                let Some(range) = layout.scaled_sites.get(&key) else {
                    continue;
                };
                let Some(recipe) = Recipe::from_op(op) else {
                    unsupported += 1;
                    continue;
                };
                let here = MirSite::Op {
                    block: b.id,
                    op_index: i,
                };
                if !witnesses
                    .as_ref()
                    .is_some_and(|(dom, calls)| calls.iter().any(|c| dom.site_dominates(*c, here)))
                {
                    stack += 1;
                    continue;
                }
                let start = range.end.checked_sub(SUFFIX)?;
                if start < range.start || !recipe.matches(image, r.id, start) {
                    physical += 1;
                    continue;
                }
                if !(start..range.end).all(|pc| covered.insert(pc)) {
                    return None;
                }
                groups.entry(recipe).or_default().insert(key);
            }
        }
    }
    let eligible = groups.values().map(BTreeSet::len).sum::<usize>();
    let plan = groups
        .into_iter()
        .filter_map(|(recipe, sites)| {
            let saved = savings(sites.len())?;
            Some((std::cmp::Reverse(saved), Plan { recipe, sites }))
        })
        .min_by_key(|(saving, _)| *saving)
        .map(|(_, plan)| plan);
    trace.event("outline-discovery", || serde_json::json!({
        "unsupported_recipe":unsupported, "no_stack_witness":stack,
        "physical_mismatch":physical, "eligible":eligible,
        "candidates":layout.scaled_sites.len(), "sites":plan.as_ref().map(|p|p.sites.len()).unwrap_or(0),
        "estimated_saving":plan.as_ref().and_then(|p|savings(p.sites.len())),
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

pub(super) const LABEL: &str = "ACTIONC.OUTLINE.Scale2";

pub(super) fn enabled(config: &Mir6502Config) -> bool {
    config.enable_peepholes
        && config.enable_address_outlining
        && config.optimization_goal == OptimizationGoal::Size
}

// Only the winner of the outer home and product trials can supply evidence.
pub(super) struct Proof {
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
        if !enabled(config)
            || program
                .routines
                .iter()
                .flat_map(|r| &r.blocks)
                .flat_map(|b| &b.ops)
                .filter_map(Recipe::from_op)
                .nth(1)
                .is_none()
        {
            return None;
        }
        let lowered = history.range_input().and_then(|_| lowered.clone());
        Some(Arc::new(Self {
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
    fn realized(&self, before: &Executable, after: &Executable) -> Result<(), &'static str> {
        let old = before.layout.as_ref().ok_or("missing-control")?;
        let new = after.layout.as_ref().ok_or("missing-layout")?;
        let output = &after.output;
        let helper = output
            .bytes
            .len()
            .checked_sub(SUFFIX + 1)
            .ok_or("missing-helper")?;
        let owner = self.sites.first().ok_or("empty-group")?.0;
        if before.program != after.program
            || before.output.origin != output.origin
            || old.scaled_sites.keys().ne(new.scaled_sites.keys())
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
        let dest = output
            .origin
            .checked_add(u16::try_from(helper).map_err(|_| "helper-overflow")?)
            .ok_or("helper-overflow")?;
        let Some((last, retained)) = output.routine_addresses.split_last() else {
            return Err("missing-helper");
        };
        if last.name != LABEL
            || last.address != dest
            || retained.len() != before.output.routine_addresses.len()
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
        if !self.recipe.matches(after, owner, helper) || output.bytes.last() != Some(&0x60) {
            return Err("helper-body");
        }
        if !super::parameter_homes::unobserved_stack_page(&after.program, &after.memory) {
            return Err("stack-observation");
        }
        let mut calls = BTreeSet::new();
        for key in &self.sites {
            let from = old.scaled_sites.get(key).ok_or("missing-site")?.clone();
            let to = new.scaled_sites.get(key).ok_or("missing-site")?.clone();
            let jsr = to.end.checked_sub(3).ok_or("missing-jsr")?;
            if to.start > jsr
                || output.bytes.get(jsr) != Some(&0x20)
                || output.bytes.get(jsr + 1..to.end) != Some(dest.to_le_bytes().as_slice())
                || !calls.insert(jsr + 1)
            {
                return Err("invalid-jsr");
            }
            if before
                .output
                .bytes
                .get(from.start..from.end.checked_sub(SUFFIX).ok_or("short-site")?)
                .ok_or("short-site")?
                != output.bytes.get(to.start..jsr).ok_or("missing-prefix")?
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
        for r in &output.relocations {
            let target = i64::from(r.target_offset) + i64::from(r.addend);
            if target < helper as i64 || target >= output.bytes.len() as i64 {
                continue;
            }
            if usize::from(r.target_offset) >= output.bytes.len()
                && r.kind == CodegenRelocationKind::Word16
                && matches!(
                    usize::from(r.value_offset)
                        .checked_sub(1)
                        .and_then(|i| output.bytes.get(i)),
                    Some(0x99 | 0x9d | 0xb9 | 0xbd)
                )
            {
                continue;
            }
            if r.kind != CodegenRelocationKind::Word16
                || r.addend != 0
                || target != helper as i64
                || !calls.remove(&usize::from(r.value_offset))
            {
                return Err("invalid-helper-fixup");
            }
        }
        calls.is_empty().then_some(()).ok_or("missing-jsr-fixup")
    }
}

/// Keep the accepted evidence for subsequent size-neutral block rotations.
pub(super) struct Selected {
    pub plan: Arc<Plan>,
    proof: Arc<Proof>,
}

impl Selected {
    pub fn references(&self) -> Vec<&MirProgram> {
        let baseline = self
            .proof
            .history
            .selected()
            .expect("checked outline history");
        let mut references = self.proof.history.references(baseline);
        references.extend(self.proof.input.as_deref());
        references
    }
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
    let Some(proof) = control.outline_proof.as_ref() else {
        return (control, None);
    };
    let Some(plan) = discover(&control, trace).map(Arc::new) else {
        return (control, None);
    };
    let closed = control
        .program
        .routines
        .last()
        .and_then(|r| r.blocks.last())
        .is_some_and(|b| matches!(b.terminator, MirTerminator::Return | MirTerminator::Exit));
    if !closed
        || control
            .program
            .routines
            .iter()
            .any(|r| r.name.eq_ignore_ascii_case(LABEL))
        || proof.history.selected().is_none()
    {
        trace.skipped("address-outlining", "unverified-boundary");
        return (control, None);
    }
    trace.count("outline_trials", 1);
    let attempt = trace.child("address-outlining", "grouped-finalization");
    let selection = Selected {
        plan,
        proof: Arc::clone(proof),
    };
    let placement = proof.input.as_deref().unwrap_or(&control.program);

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
                super::parameter_homes::verify_relocation(&control, &image, placement, placement)
                    .map_err(|_| "placement")?;
                proof.validate(&image, nir, config, &attempt)?;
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
mod tests {
    use super::*;
    use crate::mir6502::{Mir6502Config, select_image};
    use crate::runtime::Runtime;
    const SOURCE: &str = "CARD POINTER table
        BYTE k=$600 CARD out=$604, other=$606
        PROC Touch() k==+1 RETURN
        PROC Read() Touch() out=table(k) RETURN
        PROC Main() table=$70F1 Read() other=table(k) table(k)=out+1 RETURN";

    fn nir(src: &str) -> crate::nir::NirProgram {
        let ast = crate::parser::parse(&crate::lexer::tokenize(src).unwrap()).unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        let sem = crate::semantic::ir::lower_program(&ast, &model);
        crate::nir::optimize_program(&crate::nir::lower_program(&sem)).unwrap()
    }
    fn image(src: &str) -> Executable {
        select_image(
            &nir(src),
            0x3000,
            &Mir6502Config::optimized(),
            Runtime::Standalone,
            &Trace::disabled(),
        )
        .unwrap()
    }
    #[test]
    fn typed_group_requires_stack_space_and_valid_relocations() {
        let trace = Trace::disabled();
        let mut control = image(SOURCE);
        let plan = discover(&control, &trace).unwrap();
        assert_eq!(plan.sites.len(), 3);
        assert_eq!(savings(1), None);
        assert_eq!(savings(2), Some(7));
        assert_eq!(savings(21), Some(216));
        let offset = control
            .layout
            .as_ref()
            .unwrap()
            .scaled_sites
            .values()
            .next()
            .unwrap()
            .end
            - SUFFIX;
        let owner = plan.sites.first().unwrap().0;
        let mut recipe = plan.recipe.clone();
        recipe.pair = 0xae;
        assert!(!recipe.matches(&control, owner, offset));
        recipe.pair = plan.recipe.pair;
        recipe.id = SymbolId(recipe.id.0 + 1);
        assert!(!recipe.matches(&control, owner, offset));
        control.output.relocations[0].target_offset = offset as u16 + 1;
        assert!(!plan.recipe.matches(&control, owner, offset));
        assert!(discover(&image(&SOURCE.replace("Read() other", "other")), &trace).is_none());
        assert!(discover(&image(&SOURCE.replace("$604", "$17A")), &trace).is_none());
    }

    #[test]
    fn one_group_reuses_the_selected_baseline() {
        use crate::mir6502::trace::Mir6502Trace;
        let n = nir(SOURCE);
        for runtime in [Runtime::Standalone, Runtime::ActionCart] {
            let mut cfg = Mir6502Config::optimized();
            cfg.optimization_goal = OptimizationGoal::Size;
            let run = |cfg: &Mir6502Config| {
                let mut trace = Mir6502Trace::default();
                let out = crate::mir6502::generate_output_with_trace(
                    &n, 0x3000, cfg, runtime, &mut trace,
                )
                .unwrap();
                (out, trace)
            };
            cfg.enable_address_outlining = false;
            let (old, baseline) = run(&cfg);
            cfg.enable_address_outlining = true;
            let (new, trace) = run(&cfg);
            assert_eq!(trace.manifest()["work"]["outline_trials"], 1);
            let emissions = |t: &Mir6502Trace| {
                t.manifest()["work"]["emission_invocations"]
                    .as_u64()
                    .unwrap()
            };
            assert_eq!(emissions(&trace), emissions(&baseline) + 1);
            assert_eq!(
                old.bytes.len(),
                new.bytes.len() + 18,
                "{:?}",
                trace
                    .events()
                    .iter()
                    .filter(|e| e.kind == "goal-comparison")
                    .collect::<Vec<_>>()
            );
            assert!(new.routine_addresses.iter().any(|r| r.name == LABEL));
            let mut short = Mir6502Trace::new(crate::mir6502::trace::TraceOptions {
                routines: vec!["Read".into()],
                max_bytes: 32,
                ..Default::default()
            });
            assert_eq!(
                crate::mir6502::generate_output_with_trace(&n, 0x3000, &cfg, runtime, &mut short)
                    .unwrap(),
                new
            );
            assert_eq!(short.manifest()["status"], "truncated");
            assert_eq!(short.manifest()["work"], trace.manifest()["work"]);
            assert!(!trace.manifest()["final_snapshot"].is_null());
            for goal in [OptimizationGoal::Balanced, OptimizationGoal::Speed] {
                cfg.optimization_goal = goal;
                let (out, t) = run(&cfg);
                assert_eq!(out, old);
                assert!(t.manifest()["work"]["outline_trials"].is_null());
            }
            cfg.optimization_goal = OptimizationGoal::Size;
            cfg.enable_peepholes = false;
            assert!(run(&cfg).1.manifest()["work"]["outline_trials"].is_null());
        }
    }

    #[test]
    fn failed_replay_keeps_the_control_and_its_trace() {
        let n = nir(SOURCE);
        let runtime = Runtime::ActionCart;
        let cfg = Mir6502Config {
            enable_address_outlining: true,
            optimization_goal: OptimizationGoal::Size,
            ..Mir6502Config::optimized()
        };
        let session = crate::mir6502::trace::Mir6502Trace::default();
        let trace = session.context();
        let control = select_image(&n, 0x3000, &cfg, runtime, &trace).unwrap();
        let (mut trial, selected) = select(control.clone(), &n, &cfg, runtime, &trace);
        let plan = &selected.unwrap().plan;
        let jsr = trial.layout.as_ref().unwrap().scaled_sites[plan.sites.first().unwrap()].end - 2;
        let fix = trial
            .output
            .relocations
            .iter_mut()
            .find(|r| usize::from(r.value_offset) == jsr)
            .unwrap();
        fix.addend = 1;
        assert!(plan.realized(&control, &trial).is_err());
        let mut invalid = select_image(&n, 0x3000, &cfg, runtime, &trace).unwrap();
        // An impossible retained product binding must fail even with a saving.
        Arc::get_mut(invalid.outline_proof.as_mut().unwrap())
            .unwrap()
            .shared_shift = Some(3);
        let (unchanged, rejected) = select(invalid, &n, &cfg, runtime, &trace);
        assert!(rejected.is_none());
        assert_eq!(unchanged.output, control.output);
        let mut bad = select_image(&n, 0x3000, &cfg, runtime, &trace).unwrap();
        Arc::get_mut(bad.layout.as_mut().unwrap())
            .unwrap()
            .occupied_end = None;
        let original = bad.trace_snapshot.unwrap();
        let (retained, accepted) = select(bad, &n, &cfg, runtime, &trace);
        assert!(accepted.is_none());
        assert_eq!(retained.output, control.output);
        assert_eq!(retained.trace_snapshot, Some(original));
        trace.select_final_artifact(retained.trace_snapshot);
        assert_eq!(session.manifest()["final_snapshot"], original);
        assert!(
            session
                .events()
                .iter()
                .any(|e| e.kind == "goal-comparison"
                    && e.data["reason"] == "declined-occupied-extent")
        );
    }

    #[test]
    fn shortening_an_if_arm_relaxes_the_branch_over_the_group() {
        let src = SOURCE.replace(
            "other=table(k) table(k)=out+1",
            &format!("IF k#0 THEN {} FI k==+1", "other=table(k) ".repeat(6)),
        );
        let n = nir(&src);
        let generate = |enabled| {
            let config = Mir6502Config {
                optimization_goal: OptimizationGoal::Size,
                enable_address_outlining: enabled,
                ..Mir6502Config::optimized()
            };
            crate::mir6502::generate_output_with_config_and_runtime(
                &n,
                0x30f7,
                &config,
                Runtime::Standalone,
            )
            .unwrap()
        };
        let (before, after) = (generate(false), generate(true));
        assert!(after.routine_addresses.iter().any(|r| r.name == LABEL));
        assert_eq!(
            before.bytes.len() - after.bytes.len(),
            savings(7).unwrap() + 3
        );
    }

    #[test]
    #[ignore = "requires MADS assembler on PATH or ACTIONC_MADS"]
    fn outlined_mads_reconstruction_relocation_lf_crlf() {
        use crate::runtime::Runtime;
        let dir = std::env::temp_dir().join(format!("actionc-outline-mads-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let n = nir(SOURCE);
            let config = Mir6502Config {
                enable_address_outlining: true,
                optimization_goal: OptimizationGoal::Size,
                ..Mir6502Config::optimized()
            };
            let outputs = [0x3000, 0x41c7].map(|origin| {
                let out = crate::mir6502::generate_output_with_config_and_runtime(
                    &n, origin, &config, runtime,
                )
                .unwrap();
                assert!(out.routine_addresses.iter().any(|r| r.name == LABEL));
                out
            });
            for (index, origin) in [0x3000, 0x41c7].into_iter().enumerate() {
                let listing =
                    crate::compiler::artifacts::format_listing_with_source(&outputs[0], "")
                        .replace("\r\n", "\n")
                        .replace(
                            "ACTIONC_ORIGIN = $3000",
                            &format!("ACTIONC_ORIGIN = ${origin:04X}"),
                        );
                for crlf in [false, true] {
                    let name = format!("{runtime:?}-{origin:x}-{crlf}");
                    let asm = dir.join(format!("{name}.asm"));
                    let xex = dir.join(format!("{name}.xex"));
                    std::fs::write(
                        &asm,
                        if crlf {
                            listing.replace('\n', "\r\n")
                        } else {
                            listing.clone()
                        },
                    )
                    .unwrap();
                    let result = std::process::Command::new(
                        std::env::var_os("ACTIONC_MADS").unwrap_or_else(|| "mads".into()),
                    )
                    .arg(&asm)
                    .arg(format!("-o:{}", xex.display()))
                    .arg("-s")
                    .output()
                    .unwrap();
                    assert!(
                        result.status.success(),
                        "{} {}",
                        String::from_utf8_lossy(&result.stdout),
                        String::from_utf8_lossy(&result.stderr)
                    );
                    assert_eq!(
                        std::fs::read(&xex).unwrap(),
                        crate::codegen::format_load_file(&outputs[index])
                    );
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
