//! Correlate instructions only inside a single pair of linked caller regions.
use super::*;
use crate::mir6502::analysis::{cfg::MirCfg, machine_liveness::MirMachineLiveness};
use crate::mir6502::trace::Trace;

const MAX_PAIRS: usize = 1024;

pub(super) struct Pairing<'a> {
    old: &'a MirRoutine,
    new: &'a MirRoutine,
    trace: &'a Trace,
    live: Option<[MirMachineLiveness; 2]>,
    remaining: usize,
}

impl<'a> Pairing<'a> {
    pub(super) fn new(old: &'a MirRoutine, new: &'a MirRoutine, trace: &'a Trace) -> Self {
        Self {
            old,
            new,
            trace,
            live: None,
            remaining: MAX_PAIRS,
        }
    }

    fn charge(&mut self, n: usize) -> Option<()> {
        self.remaining = self.remaining.checked_sub(n)?;
        self.trace.count("inline_paired_states", n);
        Some(())
    }

    /// Cancel one proved byte test. The two arms have distinct costs, so
    /// take the minimum *difference* only after comparing each continuation.
    pub(super) fn masked_prefix(
        &mut self,
        id: MirBlockId,
        left: &Walk,
        right: &Walk,
    ) -> Option<BTreeMap<Exit, i64>> {
        self.charge(3)?;
        let a = self.old.blocks.iter().find(|b| b.id == id)?;
        let b = self.new.blocks.iter().find(|b| b.id == id)?;
        if a.ops != b.ops || a.params != b.params {
            return None;
        }
        let [
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::Global { .. }),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::And,
                dst: MirDef::Reg(MirReg::A),
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(mask),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Ne,
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ] = a.ops.as_slice()
        else {
            return None;
        };
        // Require an ordinary named byte and a fresh Z from AND. A volatile
        // read, indirect address, intervening op or incoming flags cannot match.
        let arms = |r: &MirRoutine, block: &MirBlock, walk: &Walk| {
            let MirTerminator::Branch {
                cond: MirCond::FlagTest(MirFlagTest::ZClear),
                ..
            } = &block.terminator
            else {
                return None;
            };
            let (_, _, range) = walk
                .image
                .blocks
                .iter()
                .find(|(rid, b, _)| *rid == r.id && *b == id)?;
            let operands = walk.image.window(range.clone())?;
            let [0xad, lo, hi, 0x29, imm, 0xd0, _] = operands.as_slice() else {
                return None;
            };
            if imm != mask {
                return None;
            }
            Some((
                [*lo, *hi],
                [range.end, relative(walk.image, range.start + 5)?],
            ))
        };
        let (addr, x) = arms(self.old, a, left)?;
        let (other, y) = arms(self.new, b, right)?;
        if addr != other {
            return None;
        }
        let suffix = |walk: &Walk, pc| {
            if let Some(target) = walk.boundaries.get(&pc) {
                Some(terminal(Some(*target)))
            } else {
                walk.memo.get(&pc).cloned()
            }
        };
        let mut savings = BTreeMap::new();
        for (p, q) in x.into_iter().zip(y) {
            let old = suffix(left, p)?;
            let new = suffix(right, q)?;
            if old.keys().ne(new.keys()) {
                return None;
            }
            for (exit, bounds) in old {
                let saved = i64::from(bounds.min) - i64::from(new[&exit].max);
                savings
                    .entry(exit)
                    .and_modify(|n: &mut i64| *n = (*n).min(saved))
                    .or_insert(saved);
            }
        }
        Some(savings)
    }

    pub(super) fn unchanged(&mut self, id: MirBlockId, left: &Walk, right: &Walk) -> Option<()> {
        self.charge(left.memo.len())?;
        if left.memo.len() != right.memo.len() {
            return None;
        }
        // No incoming register or flag may choose a different route. The
        // balanced stack pointer is live through ordinary returns and calls.
        if self.live.is_none() {
            let analyze = |r: &MirRoutine| {
                Some(MirMachineLiveness::analyze(
                    r,
                    &MirCfg::from_routine(r).ok()?,
                ))
            };
            self.live = Some([analyze(self.old)?, analyze(self.new)?]);
        }
        for facts in self.live.as_ref()? {
            let live = facts.live_in(id)?;
            if live.flags.any()
                || [MirReg::A, MirReg::X, MirReg::Y]
                    .into_iter()
                    .any(|r| live.register_live(r))
            {
                return None;
            }
        }

        // Match typed successors, including generated diamonds and joins.
        // Original IDs stop the traversal, even on an edge back to entry.
        let mut blocks = BTreeMap::new();
        let mut used = BTreeSet::new();
        let mut work = vec![(id, id)];
        while let Some((a, b)) = work.pop() {
            if let Some(previous) = blocks.insert(a, b) {
                if previous != b {
                    return None;
                }
                continue;
            }
            if !used.insert(b) || blocks.len() > MAX_PAIRS {
                return None;
            }
            let x = self.old.blocks.iter().find(|block| block.id == a)?;
            let y = self.new.blocks.iter().find(|block| block.id == b)?;
            if x.params != y.params
                || (x.ops != y.ops && (a != b || !equivalent_private_block(self.old, self.new, a)))
            {
                return None;
            }
            let mut edge = |p: &MirEdge, q: &MirEdge| {
                if p.args != q.args {
                    return None;
                }
                if left.boundaries.values().any(|v| *v == p.target)
                    || right.boundaries.values().any(|v| *v == q.target)
                {
                    return (p.target == q.target).then_some(());
                }
                work.push((p.target, q.target));
                Some(())
            };
            use MirTerminator::*;
            match (&x.terminator, &y.terminator) {
                (Jump(p), Jump(q)) => edge(p, q)?,
                (
                    Branch {
                        cond: c,
                        then_edge: t,
                        else_edge: f,
                    },
                    Branch {
                        cond: d,
                        then_edge: u,
                        else_edge: g,
                    },
                ) if c == d => {
                    edge(t, u)?;
                    edge(f, g)?;
                }
                (Return, Return) | (Exit, Exit) => (),
                _ => return None,
            }
        }

        // The independent walks already visited every reachable instruction.
        // Pair offsets within matched blocks, checking *both* successors of
        // each branch. Do not depend on physical order between blocks.
        let mut addresses = BTreeMap::new();
        for (a, b) in blocks {
            let range = |image: &Image, block| {
                image
                    .blocks
                    .iter()
                    .find(|(r, k, _)| *r == self.old.id && *k == block)
                    .map(|(_, _, r)| r.clone())
            };
            let (x, y) = (range(left.image, a)?, range(right.image, b)?);
            if x.len() != y.len() {
                return None;
            }
            for (&pc, _) in left.memo.range(x.clone()) {
                let other = y.start + (pc - x.start);
                if !right.memo.contains_key(&other) || addresses.insert(pc, other).is_some() {
                    return None;
                }
            }
        }
        if addresses.len() != left.memo.len()
            || addresses.values().collect::<BTreeSet<_>>().len() != right.memo.len()
        {
            return None;
        }
        let matches = |a, b| match (left.boundaries.get(&a), right.boundaries.get(&b)) {
            (None, None) => addresses.get(&a) == Some(&b),
            (x, y) => x == y,
        };
        let (old, new) = (left.image, right.image);
        for (&pc, &other) in &addresses {
            let opcode = old.byte(pc)?;
            if opcode != new.byte(other)? {
                return None;
            }
            let (name, mode, len) = decode_6502_opcode(opcode)?;
            let (next, following) = (pc + len, other + len);
            match name {
                "RTS" => continue,
                "JMP" | "JSR" => {
                    let (p, q) = (old.target(pc)?, new.target(other)?);
                    if name == "JMP" && matches(p, q) {
                        continue;
                    }
                    if old.entries.get(&p)? != new.entries.get(&q)? {
                        return None;
                    }
                    if name == "JMP" {
                        continue;
                    }
                }
                _ if mode == AddressingMode::Relative => {
                    if !matches(relative(old, pc)?, relative(new, other)?) {
                        return None;
                    }
                }
                _ => {
                    if old.window(pc + 1..next)? != new.window(other + 1..following)? {
                        return None;
                    }
                }
            }
            if !matches(next, following) {
                return None;
            }
        }
        Some(())
    }
}

fn relative(image: &Image, pc: usize) -> Option<usize> {
    (pc + 2).checked_add_signed(isize::from(image.byte(pc + 1)? as i8))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn routine() -> MirRoutine {
        let ast =
            crate::parser::parse(&crate::lexer::tokenize("PROC Main() RETURN").unwrap()).unwrap();
        let sem =
            crate::semantic::ir::lower_program(&ast, &crate::semantic::analyze(&ast).unwrap());
        crate::mir6502::lower_program(&crate::nir::lower_program(&sem))
            .unwrap()
            .routines
            .remove(0)
    }

    fn image(r: &MirRoutine, bytes: &[u8], origin: u16) -> Image {
        Image {
            forms: None,
            bytes: bytes.to_vec(),
            blocks: vec![(r.id, r.blocks[0].id, 0..bytes.len())],
            occupied_end: None,
            entries: BTreeMap::new(),
            helpers: BTreeMap::new(),
            nested_arithmetic: BTreeMap::new(),
            origin,
        }
    }

    fn paired(a: &MirRoutine, b: &MirRoutine, x: &Image, y: &Image) -> bool {
        let id = a.blocks[0].id;
        let starts = BTreeMap::from([(id, 0)]);
        let mut left = Walk::region(x, a.id, &starts, None);
        let mut right = Walk::region(y, b.id, &starts, None);
        let paths = left.at(0).unwrap();
        let other = right.at(0).unwrap();
        paths == other
            && Pairing::new(a, b, &Trace::disabled())
                .unchanged(id, &left, &right)
                .is_some()
    }

    #[atari_test::case]
    fn standalone_inline_relocated_bypass_loses_timing_only() {
        let mut caller = routine();
        let leaf = RoutineId(9);
        let entry = caller.blocks[0].id;
        let site = MirBlockId(11);
        let bypass = MirBlockId(12);
        for id in [site, bypass] {
            let mut block = caller.blocks[0].clone();
            block.id = id;
            caller.blocks.push(block);
        }
        caller.blocks[0].terminator = MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::ZClear),
            then_edge: MirEdge::plain(bypass),
            else_edge: MirEdge::plain(site),
        };
        // The call arm saves JSR + RTS. On the other arm an absolute
        // load followed by a variable-cost diamond moves with the frame.
        let build = |inline: bool, address: u16| {
            let mut code = vec![0xd0, if inline { 3 } else { 4 }];
            if inline {
                code.extend([0xa9, 1, 0x60]);
            } else {
                code.extend([0x20, 13, 0x30, 0x60]);
            }
            let split = code.len();
            let [lo, hi] = address.to_le_bytes();
            code.extend([0xad, lo, hi, 0xd0, 1, 0xea, 0x60]);
            let end = code.len();
            code.extend([0xa9, 1, 0x60]);
            let mut img = image(&caller, &code, 0x3000);
            img.blocks = vec![
                (caller.id, entry, 0..2),
                (caller.id, site, 2..split),
                (caller.id, bypass, split..end),
                (leaf, MirBlockId(0), end..code.len()),
            ];
            img.entries.insert(end, leaf);
            img
        };
        let before = build(false, 0x4050);
        let price = |address| saving(
            &before, &build(true, address), &caller, &caller, leaf,
            &BTreeMap::from([(entry, entry), (site, site), (bypass, bypass)]),
            &BTreeMap::from([(site, 1)]), false, true, &Trace::disabled(),
        );
        assert_eq!(price(0x4050), Some(Timing::Faster(12)));
        assert_eq!(price(0x4040), Some(Timing::Uncertain));
    }

    #[test]
    fn word_updates_and_signed_or_short_circuit_diamonds_ignore_relocation() {
        let mut old = routine();
        let mut extra = old.blocks[0].clone();
        extra.id = MirBlockId(91);
        old.blocks.push(extra);
        let mut new = old.clone();
        new.blocks[1].id = MirBlockId(92);
        for bytes in [
            &[0xad, 0, 0x40, 0xd0, 3, 0xce, 1, 0x40, 0xce, 0, 0x40, 0x60][..],
            &[0xee, 0, 0x40, 0xd0, 3, 0xee, 1, 0x40, 0x60],
            &[0x18, 0x69, 3, 0x90, 3, 0xee, 1, 0x40, 0x60],
            &[0x38, 0xe9, 3, 0x50, 2, 0x49, 0x80, 0x30, 1, 0xea, 0x60],
            &[0xa5, 0xa0, 0xf0, 5, 0xa5, 0xa1, 0xd0, 1, 0xea, 0x60],
        ] {
            let a = image(&old, bytes, 0x20fb);
            let b = image(&new, bytes, 0x3010);
            assert!(paired(&old, &new, &a, &b));
        }
    }

    #[test]
    fn equal_ranges_do_not_justify_condition_operand_register_or_call_changes() {
        let mut r = routine();
        let a = image(&r, &[0xa9, 1, 0xd0, 1, 0xea, 0x60], 0x3000);
        for bytes in [
            &[0xa9, 1, 0xf0, 1, 0xea, 0x60][..],
            &[0xa9, 2, 0xd0, 1, 0xea, 0x60],
            &[0xa9, 1, 0xd0, 1, 0xea, 0x4c, 8, 0x30, 0x60],
        ] {
            assert!(!paired(&r, &r, &a, &image(&r, bytes, 0x3000)));
        }
        let mut calls = image(&r, &[0x20, 0x10, 0x30, 0x20, 0x20, 0x30, 0x60], 0x3000);
        calls.entries = BTreeMap::from([(16, RoutineId(8)), (32, RoutineId(9))]);
        let mut changed = image(&r, &calls.bytes, 0x3000);
        changed.entries = BTreeMap::from([(16, RoutineId(9)), (32, RoutineId(8))]);
        assert!(!paired(&r, &r, &calls, &changed));
        r.blocks[0].ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x4100)),
            src: MirValue::Def(MirDef::Reg(MirReg::X)),
            width: MirWidth::Byte,
        });
        assert!(!paired(&r, &r, &a, &a));
    }
    #[test]
    fn only_a_proven_common_mask_pairs_the_two_call_suffix() {
        let mut r = routine();
        let id = r.blocks[0].id;
        let acc = MirDef::Reg(MirReg::A);
        let source = MirMem::Global {
            id: crate::nir::SymbolId(3),
            offset: 0,
        };
        r.blocks[0].ops = vec![
            MirOp::Load {
                dst: acc.clone(),
                src: MirAddr::Direct(source.clone()),
                width: MirWidth::Byte,
            },
            MirOp::Binary {
                op: MirBinaryOp::And,
                dst: acc.clone(),
                left: MirValue::Def(acc.clone()),
                right: MirValue::ConstU8(4),
                width: MirWidth::Byte,
                carry_in: None,
                carry_out: MirCarryOut::Ignore,
            },
            MirOp::Compare {
                dst: MirCondDest::Flags,
                op: MirCompareOp::Ne,
                left: MirValue::Def(acc.clone()),
                right: MirValue::ConstU8(0),
                width: MirWidth::Byte,
                signed: false,
            },
        ];
        r.blocks[0].terminator = MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::ZClear),
            then_edge: MirEdge::plain(MirBlockId(1)),
            else_edge: MirEdge::plain(MirBlockId(2)),
        };
        // False executes LDA #0 and JMP. Taken executes LDA #1.
        let make = |suffix: &[u8]| {
            let mut code = vec![
                0xad, 0, 0x40, 0x29, 4, 0xd0, 5, 0xa9, 0, 0x4c, 14, 0x30, 0xa9, 1,
            ];
            code.extend(suffix);
            code.push(0x60);
            let mut x = image(&r, &code, 0x3000);
            x.blocks[0].2.end = 7;
            x.blocks.push((r.id, MirBlockId(1), 7..code.len()));
            x.entries.insert(32, RoutineId(9));
            x
        };
        let before = make(&[0x20, 32, 0x30, 0x20, 32, 0x30]);
        let after = make(&[0x85, 1, 0x85, 2, 0x85, 3, 0x85, 4, 0x85, 5]);
        let starts = BTreeMap::from([(id, 0)]);
        let leaf = BTreeMap::from([(
            Exit {
                block: None,
                calls: vec![],
            },
            Bounds { min: 6, max: 6 },
        )]);
        let mut left = Walk::region(&before, r.id, &starts, Some((RoutineId(9), leaf)));
        let mut right = Walk::region(&after, r.id, &starts, None);
        let old = left.at(0).unwrap();
        let new = right.at(0).unwrap();
        let exit = old.keys().next().unwrap();
        assert_eq!(old[exit].min - new[exit].max, 7);
        assert_eq!(MIN_CYCLES_PER_SITE * 2, 8);
        let trace = Trace::disabled();
        let mut pair = Pairing::new(&r, &r, &trace);
        assert_eq!(pair.masked_prefix(id, &left, &right).unwrap()[exit], 9);
        pair.remaining = 2;
        assert!(pair.masked_prefix(id, &left, &right).is_none());
        let mut changed = r.clone();
        if let MirOp::Binary { right, .. } = &mut changed.blocks[0].ops[1] {
            *right = MirValue::ConstU8(2);
        }
        assert!(
            Pairing::new(&r, &changed, &trace)
                .masked_prefix(id, &left, &right)
                .is_none()
        );
        for op in [
            MirOp::ReadVolatileByte { source },
            MirOp::LoadImm {
                dst: acc.clone(),
                value: 0,
                width: MirWidth::Byte,
            },
        ] {
            let mut changed = r.clone();
            changed.blocks[0].ops[0] = op;
            assert!(
                Pairing::new(&changed, &changed, &trace)
                    .masked_prefix(id, &left, &right)
                    .is_none()
            );
        }
        let unmatched = make(&[0x20, 32, 0x30]);
        let mut calls = Walk::region(&unmatched, r.id, &starts, None);
        calls.at(0).unwrap();
        assert!(
            Pairing::new(&r, &r, &trace)
                .masked_prefix(id, &left, &calls)
                .is_none()
        );
    }
}
