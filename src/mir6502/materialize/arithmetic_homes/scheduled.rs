//! Keep source sites for liveness. After rewriting, match helpers in order
//! within each block, independently of layout, and recheck the provider.
use super::*;
use crate::mir6502::{
    MirMulFactor,
    analysis::{sites::MirSite, use_def::MirTempUseDefIndex},
    runtime_contracts::{helper_invocation, pending_helper},
};

#[derive(Debug, PartialEq, Eq)]
pub(in crate::mir6502) struct Call {
    helper: MirRuntimeHelper,
    factor: Option<MirMulFactor>,
    result: Option<MirResultHome>,
    pub setup: BTreeSet<u8>,
    pub writes: BTreeSet<u8>,
    pub results: BTreeSet<u8>,
}

impl Call {
    fn read(p: &MirProgram, op: &MirOp, resolved: bool) -> Option<Self> {
        let MirOp::RuntimeHelper {
            helper,
            factor,
            result,
            ..
        } = op
        else {
            return None;
        };
        let invocation = if resolved {
            let mut ds = p.runtime_helpers.iter().filter(|d| d.helper == *helper);
            if !matches!(
                ds.next()?.target,
                crate::mir6502::ir::MirRuntimeHelperTarget::Routine(_)
            ) || ds.next().is_some()
            {
                return None;
            }
            helper_invocation(p, op)?
        } else {
            pending_helper(p, op)?
        };
        let byte = |m| match m {
            MirMem::FixedZeroPage(slot) => Some(slot.0),
            _ => None,
        };
        Some(Self {
            helper: *helper,
            factor: *factor,
            result: result.clone(),
            setup: invocation
                .inputs
                .iter()
                .filter_map(|input| match input {
                    MirArgHome::FixedZeroPage(slot) => Some(slot.0),
                    _ => None,
                })
                .collect(),
            writes: invocation
                .writes
                .into_iter()
                .map(byte)
                .collect::<Option<_>>()?,
            results: invocation
                .definitions
                .into_iter()
                .map(byte)
                .collect::<Option<_>>()?,
        })
    }
}

// None means native, or the second operation of an adjacent fused pair.
#[derive(Default)]
pub(in crate::mir6502) struct Plan {
    sites: BTreeMap<MirSite, Option<Call>>,
    choices: BTreeMap<(MirBlockId, MirTempId), Choice>,
    linked: Vec<MirRuntimeHelper>,
}

struct Choice {
    binary: MirOp,
    second: Option<Box<MirOp>>,
    bytes: [bool; 2],
    earlier: usize,
    selection: runtime::MirRuntimeBinarySelection,
}

fn relevant(op: &MirOp) -> bool {
    matches!(
        op,
        MirOp::RuntimeHelper { .. }
            | MirOp::Binary {
                op: MirBinaryOp::Mul
                    | MirBinaryOp::Div
                    | MirBinaryOp::UDiv
                    | MirBinaryOp::Mod
                    | MirBinaryOp::UMod
                    | MirBinaryOp::Rsh
                    | MirBinaryOp::Lsh,
                ..
            }
    )
}

impl Plan {
    // Explicit wide calls must already own all four word stores and both
    // captures. Check the original sequence before it is split into bytes.
    fn wide_site(ops: &[MirOp], at: usize) -> bool {
        let MirOp::RuntimeHelper {
            helper,
            result: Some(result),
            ..
        } = &ops[at]
        else {
            return false;
        };
        if !helper.is_wide() || helper_abi_for(*helper).result.as_ref() != Some(result) || at < 4 {
            return false;
        }
        let word = |op: Option<&MirOp>, read: bool| match op {
            Some(MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
                width: MirWidth::Word,
                ..
            }) if !read => Some(slot.0),
            Some(MirOp::Load {
                src: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
                width: MirWidth::Word,
                ..
            }) if read => Some(slot.0),
            _ => None,
        };
        [0x82, 0x84, 0xc0, 0xc2]
            .into_iter()
            .enumerate()
            .all(|(offset, byte)| word(ops.get(at - 4 + offset), false) == Some(byte))
            && [0xc4, 0xc6]
                .into_iter()
                .enumerate()
                .all(|(offset, byte)| word(ops.get(at + 1 + offset), true) == Some(byte))
    }

    // A rewritten producer or a different prefix of link requests invalidates
    // a decision. Fall through to the normal selector and compare the ABI.
    fn choice(
        &self,
        block: MirBlockId,
        op: &MirOp,
        widths: &BTreeMap<MirTempId, MirWidth>,
        linked: &[MirRuntimeHelper],
    ) -> Option<&Choice> {
        let MirOp::Binary {
            dst: MirDef::VTemp(temp),
            left,
            right,
            ..
        } = op
        else {
            return None;
        };
        let choice = self.choices.get(&(block, *temp))?;
        (choice.binary == *op
            && choice.bytes == [left, right].map(|v| runtime::value_is_known_byte(v, widths))
            && (!crate::mir6502::runtime::is_division(choice.selection.helper)
                || self.linked[..choice.earlier] == *linked))
            .then_some(choice)
    }

    pub fn selection(
        &self,
        block: MirBlockId,
        op: &MirOp,
        widths: &BTreeMap<MirTempId, MirWidth>,
        linked: &[MirRuntimeHelper],
    ) -> Option<runtime::MirRuntimeBinarySelection> {
        let c = self.choice(block, op, widths, linked)?;
        c.second.is_none().then_some(c.selection)
    }

    pub(in crate::mir6502::materialize) fn fused(
        &self,
        block: MirBlockId,
        ops: &[MirOp],
        widths: &BTreeMap<MirTempId, MirWidth>,
        linked: &[MirRuntimeHelper],
    ) -> Option<MirRuntimeHelper> {
        let [
            first @ MirOp::Binary {
                op: MirBinaryOp::Div | MirBinaryOp::UDiv | MirBinaryOp::Mod | MirBinaryOp::UMod,
                ..
            },
            second,
            ..,
        ] = ops
        else {
            return None;
        };
        let c = self.choice(block, first, widths, linked)?;
        (c.second.as_deref() == Some(second)).then_some(c.selection.helper)
    }

    /// Binary expansion writes fixed bytes first and A/X last. Check the
    /// actual stores before cleanup can fold producers into these writes.
    pub fn staged(&self, ops: &[MirOp]) -> bool {
        for (i, op) in ops.iter().enumerate() {
            let MirOp::RuntimeHelper { args, .. } = op else {
                continue;
            };
            let Some(start) = i.checked_sub(args.len()) else {
                return false;
            };
            let mut staged = ops[start..i].iter();
            for arg in args
                .iter()
                .filter(|h| matches!(h, MirArgHome::FixedZeroPage(_)))
            {
                if !matches!(staged.next(),Some(MirOp::Store{dst:MirAddr::Direct(MirMem::FixedZeroPage(s)), width:MirWidth::Byte,..})
                    if *arg==MirArgHome::FixedZeroPage(*s))
                {
                    return false;
                }
            }
            for arg in args.iter().filter(|h| matches!(h, MirArgHome::Reg(_))) {
                if !matches!(staged.next(),Some(MirOp::Move{dst:MirDef::Reg(r),width:MirWidth::Byte,..})
                    if *arg==MirArgHome::Reg(*r))
                {
                    return false;
                }
            }
        }
        true
    }

    /// Discard operand trees as soon as the one permitted lowering finishes.
    pub fn finish(mut self) -> Self {
        self.choices.clear();
        self.linked = Vec::new();
        self.sites.retain(|_, call| call.is_some());
        self
    }

    pub fn count(&self, trace: &trace::Trace) {
        trace.count("scheduled_arithmetic_sites", self.sites.len());
        trace.count("scheduled_arithmetic_calls", self.calls().count());
    }

    pub fn covers(&self, site: MirSite) -> bool {
        self.sites.contains_key(&site)
    }
    pub fn call(&self, site: MirSite) -> Option<&Call> {
        self.sites.get(&site)?.as_ref()
    }

    // MirSite::Op keys sort by block ID and then by original operation index.
    fn calls(&self) -> impl Iterator<Item = (MirSite, &Call)> {
        self.sites
            .iter()
            .filter_map(|(&site, call)| Some((site, call.as_ref()?)))
    }

    fn remember(
        &mut self,
        site: MirSite,
        op: MirOp,
        second: Option<Box<MirOp>>,
        selection: runtime::MirRuntimeBinarySelection,
        widths: &BTreeMap<MirTempId, MirWidth>,
        earlier: usize,
    ) -> Option<()> {
        let MirSite::Op { block, .. } = site else {
            unreachable!()
        };
        let MirOp::Binary {
            dst: MirDef::VTemp(id),
            left,
            right,
            ..
        } = &op
        else {
            return None;
        };
        let bytes = [left, right].map(|v| runtime::value_is_known_byte(v, widths));
        if self
            .choices
            .insert(
                (block, *id),
                Choice {
                    binary: op,
                    second,
                    bytes,
                    earlier: earlier,
                    selection,
                },
            )
            .is_some()
        {
            return None;
        }
        Some(())
    }

    pub fn collect(p: &MirProgram, r: &MirRoutine, cfg: &Mir6502Config) -> Option<Self> {
        if !cfg.select_runtime_helpers || !r.blocks.iter().flat_map(|b| &b.ops).any(relevant) {
            return None;
        }
        // Exposing captured bytes can remove extends. It preserves the
        // order of binaries. Never use projected indices for liveness.
        let mut projected;
        let source = if r.blocks.iter().flat_map(|b| &b.ops).any(|op| {
            matches!(
                op,
                MirOp::Binary {
                    op: MirBinaryOp::UDiv | MirBinaryOp::UMod,
                    width: MirWidth::Word,
                    ..
                }
            ) || (cfg.enable_widened_byte_products
                && cfg.enable_peepholes
                && cfg.select_widening_byte_multiply
                && matches!(
                    op,
                    MirOp::Binary {
                        op: MirBinaryOp::Mul,
                        ..
                    }
                ))
        }) {
            projected = r.clone();
            runtime::expose_zero_extended_binary_inputs(&mut projected, cfg);
            &projected
        } else {
            r
        };
        let widths = collect_routine_temp_widths(source);
        let mut plan = Plan::default();
        let mut linked = Vec::new();
        let index = std::cell::LazyCell::new(|| MirTempUseDefIndex::from_routine(source));
        let mut singles = Vec::new();
        for (original, b) in r.blocks.iter().zip(&source.blocks) {
            let mut retained = original
                .ops
                .iter()
                .enumerate()
                .filter(|(_, op)| relevant(op))
                .map(|(op_index, _)| MirSite::Op {
                    block: b.id,
                    op_index,
                });
            let mut skip = false;
            for (i, op) in b.ops.iter().enumerate().filter(|(_, op)| relevant(op)) {
                let site = retained.next()?;
                if skip {
                    plan.sites.insert(site, None);
                    skip = false;
                    continue;
                }
                if let MirOp::RuntimeHelper { .. } = op {
                    if !Self::wide_site(&b.ops, i) {
                        return None;
                    }
                    plan.sites.insert(site, Some(Call::read(p, op, false)?));
                    continue;
                }
                let MirOp::Binary {
                    op: kind,
                    dst: MirDef::VTemp(_),
                    left,
                    right,
                    width,
                    carry_in: None,
                    carry_out: MirCarryOut::Ignore,
                } = op
                else {
                    return None;
                };
                if value_contains_pointer_cell(left) || value_contains_pointer_cell(right) {
                    return None;
                }
                if *kind == MirBinaryOp::Mul
                    && constant_multiply_parts(left.clone(), right.clone()).is_some()
                {
                    plan.sites.insert(site, None);
                    continue;
                }
                let mut binary = op.clone();
                if matches!(kind, MirBinaryOp::UDiv | MirBinaryOp::UMod)
                    && let Some(n) = constant_value_u16(right).filter(|n| n.is_power_of_two())
                {
                    if *kind == MirBinaryOp::UMod {
                        plan.sites.insert(site, None);
                        continue;
                    }
                    let MirOp::Binary { op, right, .. } = &mut binary else {
                        unreachable!()
                    };
                    *op = MirBinaryOp::Rsh;
                    *right = MirValue::ConstU8(n.trailing_zeros() as u8);
                }
                if native_word_shift(&binary).is_some()
                    || (*width == MirWidth::Byte
                        && matches!(&binary,
                    MirOp::Binary{op:MirBinaryOp::Lsh|MirBinaryOp::Rsh,right,..} if constant_value_u16(right).is_some()))
                {
                    plan.sites.insert(site, None);
                    continue;
                }
                // All fusions request their helpers before ordinary selection.
                if cfg.enable_peepholes
                    && matches!(
                        kind,
                        MirBinaryOp::UDiv | MirBinaryOp::UMod | MirBinaryOp::Div | MirBinaryOp::Mod
                    )
                    && binary == *op
                    && b.ops.get(i + 1).is_some_and(relevant)
                    && let Some((helper, _, _)) =
                        runtime::select_divmod(&b.ops, i, &index, &widths, &linked, None)
                {
                    plan.sites.insert(
                        site,
                        Some(Call::read(p, &runtime::binary_call(helper, None), false)?),
                    );
                    let selection = runtime::MirRuntimeBinarySelection {
                        helper,
                        input_widths: [*width; 2],
                        result_width: *width,
                    };
                    plan.remember(
                        site,
                        binary,
                        Some(Box::new(b.ops[i + 1].clone())),
                        selection,
                        &widths,
                        linked.len(),
                    )?;
                    linked.push(helper);
                    skip = true;
                } else {
                    singles.push((site, binary));
                }
            }
            if skip || retained.next().is_some() {
                return None;
            }
        }
        for (site, op) in singles {
            let selection = runtime::select_binary(&op, cfg, &widths, &linked)?;
            let helper = selection.helper;
            let factor = if let MirRuntimeHelper::MulByteShiftAdd { shift } = helper {
                let MirOp::Binary { left, right, .. } = &op else {
                    unreachable!()
                };
                Some(crate::mir6502::byte_products::factors::arguments(left, right, shift)?.1)
            } else {
                None
            };
            plan.sites.insert(
                site,
                Some(Call::read(p, &runtime::binary_call(helper, factor), false)?),
            );
            plan.remember(site, op, None, selection, &widths, linked.len())?;
            linked.push(helper);
        }
        plan.linked = linked;
        Some(plan)
    }

    pub fn matches(&self, p: &MirProgram, r: &MirRoutine, resolved: bool) -> bool {
        // Layout can permute whole blocks. Keep one cursor per helper-bearing
        // block so a missing call cannot be supplied by a different block.
        let mut remaining = BTreeMap::new();
        for block in &r.blocks {
            let mut calls = block
                .ops
                .iter()
                .filter(|op| matches!(op, MirOp::RuntimeHelper { .. }))
                .peekable();
            if calls.peek().is_some() && remaining.insert(block.id, calls).is_some() {
                return false;
            }
        }
        for (site, expected) in self.calls() {
            let Some(op) = remaining.get_mut(&site.block()).and_then(Iterator::next) else {
                return false;
            };
            if Call::read(p, op, resolved).as_ref() != Some(expected) {
                return false;
            }
        }
        remaining.values_mut().all(|calls| calls.next().is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502 as mir;

    #[atari_test::case]
    fn standalone_callee_first_wide_helper_contract() {
        let p = mir::lower_program(&mir::selection::transaction_tests::source(
            "LONGCARD w,v,y PROC Probe(CARD x) w=v*y RETURN",
        ))
        .unwrap();
        let cfg = Mir6502Config::optimized();
        let mut r = p.routines[0].clone();
        let plan = Plan::collect(&p, &r, &cfg).unwrap();
        let (_, call) = plan.calls().next().unwrap();
        assert_eq!(
            call.setup,
            [0x82, 0x83, 0x84, 0x85, 0xc0, 0xc1, 0xc2, 0xc3].into()
        );
        assert_eq!(call.results, [0xc4, 0xc5, 0xc6, 0xc7].into());
        let i = r.blocks[0]
            .ops
            .iter()
            .position(|op| matches!(op, MirOp::RuntimeHelper { .. }))
            .unwrap();
        for index in [i - 4, i - 1, i + 1, i + 2] {
            let removed = r.blocks[0].ops.remove(index);
            assert!(Plan::collect(&p, &r, &cfg).is_none());
            r.blocks[0].ops.insert(index, removed);
        }
        let MirOp::RuntimeHelper { result, .. } = &mut r.blocks[0].ops[i] else {
            unreachable!()
        };
        *result = None;
        assert!(Plan::collect(&p, &r, &cfg).is_none());
    }

    #[atari_test::case]
    fn standalone_callee_first_helpers_follow_block_ids_across_layout() {
        let p = mir::lower_program(&mir::selection::transaction_tests::source(
            "CARD w,v BYTE gate PROC Probe(CARD x)
             IF gate THEN w=x*v ELSE w=x RSH 6 FI RETURN",
        ))
        .unwrap();
        let cfg = Mir6502Config::optimized();
        let plan = Plan::collect(&p, &p.routines[0], &cfg).unwrap();
        let image = mir::materialize_program_with_origin_and_runtime(
            p.clone(),
            &cfg,
            0x3000,
            crate::runtime::Runtime::Standalone,
        )
        .unwrap();
        let mut r = image.routines[0].clone();
        let helpers = r
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| {
                b.ops
                    .iter()
                    .position(|op| matches!(op, MirOp::RuntimeHelper { .. }))
                    .map(|j| (i, j))
            })
            .collect::<Vec<_>>();
        let &[(a, op), (b, _)] = helpers.as_slice() else {
            panic!("expected two helper blocks");
        };
        assert!(plan.matches(&p, &r, false));
        assert!(plan.matches(&image, &r, true));
        r.blocks.swap(a, b);
        assert!(plan.matches(&p, &r, false));
        let plan = plan.finish();
        assert!(plan.matches(&image, &r, true));

        // Keep both calls, but move one across the branch.
        let mut moved = r.clone();
        let call = moved.blocks[b].ops.remove(op);
        moved.blocks[a].ops.push(call);
        assert!(!plan.matches(&image, &moved, true));
        r.blocks.push(r.blocks[b].clone());
        assert!(!plan.matches(&image, &r, true));
    }

    #[atari_test::case]
    fn standalone_callee_first_planned_helpers() {
        let p = mir::lower_program(&mir::selection::transaction_tests::source(
            "CARD w,v,y PROC Probe(CARD x) w=x*v v=x RSH 6 y=x/8 RETURN",
        ))
        .unwrap();
        let cfg = Mir6502Config::optimized();
        let plan = Plan::collect(&p, &p.routines[0], &cfg).unwrap();
        let mut calls = plan.calls();
        let (site, product) = calls.next().unwrap();
        assert!(plan.covers(site));
        assert_eq!(product.setup, BTreeSet::from([0x84, 0x85]));
        assert_eq!(calls.next().unwrap().1.setup, BTreeSet::from([0x84]));
        assert!(calls.next().is_none());
        let mut staging = Vec::new();
        runtime::materialize_runtime_helper_binary(
            MirRuntimeHelper::Mul,
            None,
            MirValue::ConstU16(33),
            MirValue::ConstU16(5),
            [MirWidth::Word; 2],
            MirWidth::Word,
            &MaterializeLayout::new(&p, 0x3000),
            &BTreeMap::new(),
            &mut staging,
        );
        assert!(plan.staged(&staging));
        let MirOp::Store { dst, .. } = &mut staging[0] else {
            unreachable!()
        };
        *dst = MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xe0)));
        assert!(!plan.staged(&staging));
        let mut pending = p.clone();
        let decl = runtime::deferred_helper_decl(MirRuntimeHelper::Mul);
        pending.runtime_helpers.push(decl.clone());
        assert!(Plan::collect(&pending, &p.routines[0], &cfg).is_some());
        assert!(
            helper_invocation(&pending, &runtime::binary_call(MirRuntimeHelper::Mul, None))
                .is_none()
        );
        pending.runtime_helpers.push(decl);
        assert!(Plan::collect(&pending, &p.routines[0], &cfg).is_none());
        pending.runtime_helpers.pop();
        pending.runtime_helpers[0].target = mir::ir::MirRuntimeHelperTarget::KnownAbsolute(0x7000);
        assert!(Plan::collect(&pending, &p.routines[0], &cfg).is_none());
        let mut image = mir::materialize_program_with_origin_and_runtime(
            p,
            &cfg,
            0x3000,
            crate::runtime::Runtime::Standalone,
        )
        .unwrap();
        let r = &image.routines[0];
        assert!(plan.matches(&image, r, true));
        let mut changed = r.clone();
        let ops = &mut changed.blocks[0].ops;
        let sites = ops
            .iter()
            .enumerate()
            .filter_map(|(i, op)| matches!(op, MirOp::RuntimeHelper { .. }).then_some(i))
            .collect::<Vec<_>>();
        let (a, b) = (sites[0], sites[1]);
        ops.swap(a, b);
        assert!(!plan.matches(&image, &changed, true));
        let mut changed = r.clone();
        let op = changed.blocks[0].ops.remove(a);
        assert!(!plan.matches(&image, &changed, true));
        changed.blocks[0].ops.insert(a, op.clone());
        changed.blocks[0].ops.push(op);
        assert!(!plan.matches(&image, &changed, true));
        let mut changed = r.clone();
        let MirOp::RuntimeHelper { args, .. } = &mut changed.blocks[0].ops[a] else {
            unreachable!()
        };
        args.pop();
        assert!(!plan.matches(&image, &changed, true));
        let mut changed = r.clone();
        let MirOp::RuntimeHelper { effects, .. } = &mut changed.blocks[0].ops[a] else {
            unreachable!()
        };
        effects.memory_writes = MirMemoryEffect::None;
        assert!(!plan.matches(&image, &changed, true));
        image
            .runtime_helpers
            .iter_mut()
            .find(|d| d.helper == MirRuntimeHelper::Mul)
            .unwrap()
            .binding = None;
        assert!(!plan.matches(&image, &image.routines[0], true));
    }
}
