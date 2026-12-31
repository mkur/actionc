//! Original operation indices are used only for source liveness. After
//! rewriting, compare calls in block order and recheck the resolved provider.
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
    order: Vec<MirSite>,
    choices: BTreeMap<(MirBlockId, MirTempId), Choice>,
    linked: Vec<MirRuntimeHelper>,
}

struct Choice {
    binary: MirOp,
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
    pub fn supported(&self) -> bool {
        self.sites.values().flatten().all(|c| {
            matches!(
                c.helper,
                MirRuntimeHelper::Mul
                    | MirRuntimeHelper::MulByte
                    | MirRuntimeHelper::MulByteShiftAdd { .. }
                    | MirRuntimeHelper::Lsh
                    | MirRuntimeHelper::Rsh
                    | MirRuntimeHelper::Div
                    | MirRuntimeHelper::UDiv
                    | MirRuntimeHelper::Mod
                    | MirRuntimeHelper::UMod
                    | MirRuntimeHelper::DivMod
                    | MirRuntimeHelper::UDivMod
                    | MirRuntimeHelper::DivU8
                    | MirRuntimeHelper::ModU8
                    | MirRuntimeHelper::DivU16U8
                    | MirRuntimeHelper::ModU16U8
            )
        })
    }

    // A rewritten producer or a different prefix of link requests invalidates
    // a decision. Fall through to the normal selector and compare the ABI.
    pub fn selection(
        &self,
        block: MirBlockId,
        op: &MirOp,
        widths: &BTreeMap<MirTempId, MirWidth>,
        linked: &[MirRuntimeHelper],
    ) -> Option<runtime::MirRuntimeBinarySelection> {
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
            .then_some(choice.selection)
    }

    /// Binary expansion writes fixed bytes first and A/X last. Check the
    /// actual stores before cleanup can fold producers into these writes.
    pub fn staged(&self, ops: &[MirOp]) -> bool {
        for (i, op) in ops.iter().enumerate() {
            let MirOp::RuntimeHelper { helper, .. } = op else {
                continue;
            };
            let args = helper_args(helper);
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

    pub fn covers(&self, site: MirSite) -> bool {
        self.sites.contains_key(&site)
    }
    pub fn call(&self, site: MirSite) -> Option<&Call> {
        self.sites.get(&site)?.as_ref()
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
                    op: MirBinaryOp::UDiv | MirBinaryOp::UMod | MirBinaryOp::Mul,
                    ..
                }
            )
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
                    plan.order.push(site);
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
                plan.order.push(site);
                // All fusions request their helpers before ordinary selection.
                if cfg.enable_peepholes
                    && matches!(
                        kind,
                        MirBinaryOp::UDiv | MirBinaryOp::UMod | MirBinaryOp::Div | MirBinaryOp::Mod
                    )
                    && binary == *op
                    && b.ops.get(i + 1).is_some_and(relevant)
                    && let Some((helper, _, _)) =
                        runtime::select_divmod(&b.ops, i, &index, &widths, &linked)
                {
                    plan.sites.insert(
                        site,
                        Some(Call::read(p, &runtime::binary_call(helper, None), false)?),
                    );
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
            let bytes = [left, right].map(|v| runtime::value_is_known_byte(v, &widths));
            if plan
                .choices
                .insert(
                    (block, *id),
                    Choice {
                        binary: op,
                        bytes,
                        earlier: linked.len(),
                        selection,
                    },
                )
                .is_some()
            {
                return None;
            }
            linked.push(helper);
        }
        plan.linked = linked;
        Some(plan)
    }

    pub fn matches(&self, p: &MirProgram, r: &MirRoutine, resolved: bool) -> bool {
        let mut calls = r.blocks.iter().flat_map(|b| {
            b.ops.iter().filter_map(move |op| {
                matches!(op, MirOp::RuntimeHelper { .. }).then_some((b.id, op))
            })
        });
        for site in &self.order {
            let MirSite::Op { block, .. } = site else {
                unreachable!()
            };
            let Some((id, op)) = calls.next() else {
                return false;
            };
            if id != *block || Call::read(p, op, resolved).as_ref() != self.call(*site) {
                return false;
            }
        }
        calls.next().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502 as mir;

    #[test]
    fn standalone_callee_first_planned_helpers() {
        let p = mir::lower_program(&mir::selection::transaction_tests::source(
            "CARD w,v,y PROC Probe(CARD x) w=x*v v=x RSH 6 y=x/8 RETURN",
        ))
        .unwrap();
        let cfg = Mir6502Config::optimized();
        let plan = Plan::collect(&p, &p.routines[0], &cfg).unwrap();
        assert_eq!(plan.order.len(), 2);
        assert!(plan.covers(plan.order[0]));
        assert_eq!(
            plan.call(plan.order[0]).unwrap().setup,
            BTreeSet::from([0x84, 0x85])
        );
        assert_eq!(
            plan.call(plan.order[1]).unwrap().setup,
            BTreeSet::from([0x84])
        );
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
