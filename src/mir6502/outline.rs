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
        let Some((dom, calls)) = stack_witnesses(r) else {
            continue;
        };
        for b in &r.blocks {
            for (i, op) in b.ops.iter().enumerate() {
                let Some(recipe) = Recipe::from_op(op) else {
                    continue;
                };
                let key = (r.id, b.id, i);
                let Some(range) = layout.scaled_sites.get(&key) else {
                    continue;
                };
                let here = MirSite::Op {
                    block: b.id,
                    op_index: i,
                };
                if !calls.iter().any(|c| dom.site_dominates(*c, here)) {
                    continue;
                }
                let start = range.end.checked_sub(SUFFIX)?;
                if start < range.start || !recipe.matches(image, r.id, start) {
                    continue;
                }
                if !(start..range.end).all(|pc| covered.insert(pc)) {
                    return None;
                }
                groups.entry(recipe).or_default().insert(key);
            }
        }
    }
    let plan = groups
        .into_iter()
        .filter_map(|(recipe, sites)| {
            let saved = savings(sites.len())?;
            Some((std::cmp::Reverse(saved), Plan { recipe, sites }))
        })
        .min_by_key(|(saving, _)| *saving)
        .map(|(_, plan)| plan);
    trace.event("outline-discovery",||serde_json::json!({
        "candidates":layout.scaled_sites.len(), "sites":plan.as_ref().map(|p|p.sites.len()).unwrap_or(0),
        "estimated_saving":plan.as_ref().and_then(|p|savings(p.sites.len())),
    }));
    plan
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
        recipe.id = SymbolId(1);
        assert!(!recipe.matches(&control, owner, offset));
        control.output.relocations[0].target_offset = offset as u16 + 1;
        assert!(!plan.recipe.matches(&control, owner, offset));
        assert!(discover(&image(&SOURCE.replace("Read() other", "other")), &trace).is_none());
        assert!(discover(&image(&SOURCE.replace("$604", "$17A")), &trace).is_none());
    }
}
