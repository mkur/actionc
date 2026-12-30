//! Bounded path costs over final emitted code, including allocation, relaxed
//! branches, tail calls and retained callee bodies. Unknown code rejects a trial.
use std::collections::{BTreeMap, BTreeSet};

use crate::codegen::{AddressingMode, decode_6502_opcode, tracked_emitter::TrackedEmitter};
use crate::mir6502::{emit, goal::Timing, ir::*};

#[path = "inlining_balance.rs"]
mod balance;
#[path = "inlining_pairs.rs"]
mod pairs;

pub(super) const MIN_CYCLES_PER_SITE: u32 = 4;

pub(super) struct Image {
    pub bytes: Vec<u8>,
    forms: Option<crate::codegen::tracked_emitter::FormReader>,
    pub occupied_end: Option<u32>,
    pub blocks: Vec<(RoutineId, MirBlockId, std::ops::Range<usize>)>,
    entries: BTreeMap<usize, RoutineId>,
    helpers: BTreeMap<RoutineId, MirRuntimeHelperDecl>,
    nested_arithmetic: BTreeMap<RoutineId, BTreeSet<RoutineId>>,
    origin: u16,
}

impl Image {
    pub fn len(&self) -> usize {
        self.forms.as_ref().map_or_else(||self.bytes.len(), |f| f.len())
    }

    fn byte(&self, pc: usize) -> Option<u8> {
        match &self.forms {
            Some(forms) => forms.byte(pc),
            None => self.bytes.get(pc).copied(),
        }
    }

    fn window(&self, range:std::ops::Range<usize>) -> Option<Vec<u8>> {
        range.map(|pc|self.byte(pc)).collect()
    }

#[allow(dead_code)]
    pub fn build(program: &MirProgram, origin: u16) -> Option<Self> {
    Self::build_traced(program, origin, &crate::mir6502::trace::Trace::disabled())
}

    pub fn build_traced(
        program: &MirProgram,
        origin: u16,
        trace: &crate::mir6502::trace::Trace,
    ) -> Option<Self> {
        let invocation = trace.child("emission-request", "inline-image");
        let trace = &invocation;
        let mut emitter = TrackedEmitter::with_origin(origin);
        let summary = emit::emit_program_traced(program, origin, &mut emitter, trace).ok()?;
        let (bytes, forms) = if trace.planned {
            trace.work("inline_plan_readers");
            (Vec::new(), Some(emitter.reader().ok()?))
        } else {
            (emitter.finish_with_relocations().ok()?.bytes, None)
        };
        let mut entries = BTreeMap::new();
        for routine in &program.routines {
            let first = routine.blocks.first()?;
            let (_, _, range) = summary
                .block_ranges
                .iter()
                .find(|(r, b, _)| *r == routine.id && *b == first.id)?;
            entries.insert(range.start, routine.id);
        }
        let helpers: BTreeMap<_, _> = program
            .runtime_helpers
            .iter()
            .filter_map(|decl| match decl.target {
                MirRuntimeHelperTarget::Routine(id) => Some((decl.helper, id)),
                _ => None,
            })
            .collect();
        let edges: BTreeMap<_, BTreeSet<_>> = program
            .routines
            .iter()
            .map(|routine| {
                let targets = routine
                    .blocks
                    .iter()
                    .flat_map(|b| &b.ops)
                    .filter_map(|op| match op {
                        MirOp::RuntimeHelper { helper, .. } => helpers.get(helper).copied(),
                        MirOp::Call {
                            target: MirCallTarget::Routine(id),
                            ..
                        } => Some(*id),
                        _ => None,
                    })
                    .collect();
                (routine.id, targets)
            })
            .collect();
        let arithmetic: BTreeSet<_> = helpers
            .iter()
            .filter(|(helper, _)| helper.is_wide())
            .map(|(_, id)| *id)
            .collect();
        let mut nested_arithmetic: BTreeMap<_, BTreeSet<_>> = edges
            .iter()
            .map(|(id, targets)| (*id, targets.intersection(&arithmetic).copied().collect()))
            .collect();
        loop {
            let previous = nested_arithmetic.clone();
            for (id, targets) in &mut nested_arithmetic {
                for called in &edges[id] {
                    targets.extend(previous.get(called).into_iter().flatten());
                }
            }
            if nested_arithmetic == previous {
                break;
            }
        }
        Some(Self {
            nested_arithmetic,
            bytes, forms,
            occupied_end: summary.occupied_end,
            blocks: summary.block_ranges,
            entries,
            helpers: program
                .runtime_helpers
                .iter()
                .filter_map(|decl| match decl.target {
                    MirRuntimeHelperTarget::Routine(id) => Some((id, decl.clone())),
                    _ => None,
                })
                .collect(),
            origin,
        })
    }

    fn target(&self, pc: usize) -> Option<usize> {
        let address = u16::from_le_bytes([self.byte(pc + 1)?, self.byte(pc + 2)?]);
        usize::from(address).checked_sub(usize::from(self.origin))
    }

    /// Estimate only automatic groups whose actuals are runtime bytes already
    /// loaded for A. Constants, computed arguments and tail transfers can
    /// simplify substantially when the call disappears.
    pub(super) fn estimate_growth(
        &self,
        caller: &MirRoutine,
        leaf: &crate::mir6502::analysis::leaf_routines::LeafRoutine,
        sites: usize,
        boolean_values: bool,
        direct: Option<&super::inlining::direct::Plan<'_>>,
    ) -> Option<usize> {
        use crate::mir6502::analysis::boolean_returns;
        let template = &leaf.routine;
        let callee = template.id;
        for block in &caller.blocks {
            for (index, op) in block.ops.iter().enumerate() {
                let MirOp::Call { target: MirCallTarget::Routine(id), args, result, .. } = op else {
                    continue;
                };
                if *id != callee {
                    continue;
                }
                let [MirCallArg {
                    value: MirValue::Def(MirDef::VTemp(temp)),
                    width: MirWidth::Byte,
                    home: MirArgHome::Reg(MirReg::A),
                }] = args.as_slice() else { return None };
                let MirOp::Load {
                    dst: MirDef::VTemp(input),
                    src: MirAddr::Direct(MirMem::Global { .. }),
                    width: MirWidth::Byte,
                } = block.ops.get(index.checked_sub(1)?)? else { return None };
                if input != temp || result.is_none() {
                    return None;
                }
            }
        }

        let mut body = 0usize;
        let mut returns = 0;
        let mut calls = 0;
        for (owner, _, range) in &self.blocks {
            if *owner != callee && *owner != caller.id {
                continue;
            }
            let mut pc = range.start;
            while pc < range.end {
                let (name, mode, size) = decode_6502_opcode(self.byte(pc)?)?;
                if pc + size > range.end {
                    return None;
                }
                if *owner == callee {
                    match name {
                        "JSR" => return None,
                        "RTS" => returns += 1,
                        "STA" if self.entries.get(&pc) == Some(&callee) => {}
                        _ => body += size,
                    }
                } else if matches!(name, "JSR" | "JMP") && mode == AddressingMode::Absolute
                    && self.target(pc).and_then(|target| self.entries.get(&target)) == Some(&callee)
                {
                    if name != "JSR" {
                        return None;
                    }
                    calls += 1;
                }
                pc += size;
            }
        }
        if let Some(plan) = direct {
            if returns == 0 || calls != sites || plan.sites.len() != sites {
                return None;
            }
            // The linked constant body already includes its internal CFG
            // and result writes. A tree has one immediate test per leaf and
            // two shared LDA/STA outcomes. Count a possible capture spill
            // and the transfers out. Credit only the identified JSR.
            let capture = 3;
            let bytes = plan.tree.as_ref().map_or(body, |(_, n)| 4 * n + 2 * 4);
            return Some(plan.sites.values().map(|site| {
                let writes = site.exits.iter().filter(|exit| exit.omit()).count();
                let bypassed = if plan.tree.is_some() {
                    writes
                } else {
                    template.blocks.iter().filter(|b| site.bypass(b).is_some()).count()
                };
                // Remove the immediate and its STA, and a transfer only
                // when the entire publication block disappears.
                (capture + bytes + 3 * (site.exits.len() - bypassed)).saturating_sub(3 + 4 * writes)
            }).sum());
        }
        // A terminal Boolean tree can retain its shared outcomes in a
        // clone only when every site supplies the proved byte capture.
        if returns == 2
            && let [block] = template.blocks.as_slice()
            && boolean_returns::return_candidate(block)
        {
            if boolean_values && let Some(leaves) = boolean_returns::clone_leaf_count(leaf, caller) {
                const CAPTURE: usize = 3;
                const TEST: usize = 2 + 2; // CMP #k and branch
                const OUTCOMES: usize = 2 * 2 + 3; // two LDA # and one JMP
                const RESULT: usize = 2 + 3 + 3; // STA $A0 and continuation transport
                body = body.max(CAPTURE + leaves * TEST + OUTCOMES + RESULT);
            } else {
                // Keep the eager estimate when capture or result delivery is uncertain.
                let leaves = block.ops.iter().filter(|op| matches!(op, MirOp::Compare { .. })).count();
                if leaves >= 2 && block.ops.len() == 3 * leaves {
                    // CMP #k, branch, two LDA # / STA abs arms and a JMP.
                    const TEST: usize = 2 + 2 + 2 * (2 + 3) + 3;
                    // Reload the parameter, combine the two spill bytes, store.
                    const COMBINE: usize = 2 + 3 + 3 + 2;
                    body = body.max(leaves * TEST + (leaves - 1) * COMBINE);
                }
            }
        }
        // Credit each removed JSR and up to one absolute store/reload pair
        // for result transport. Public return-slot stores stay in the body.
        (returns > 0 && calls == sites).then(|| sites * body.saturating_sub(3 + 6))
    }

    pub fn routine_bytes(&self, id: RoutineId) -> usize {
        self.blocks
            .iter()
            .filter(|(r, _, _)| *r == id)
            .map(|(_, _, range)| range.len())
            .sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Exit {
    block: Option<MirBlockId>,
    /// Opaque calls may cancel only against the same calls in the same order.
    calls: Vec<RoutineId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bounds {
    min: u32,
    max: u32,
}
type Paths = BTreeMap<Exit, Bounds>;

fn merge(into: &mut Paths, paths: Paths, cost: Bounds, calls: &[RoutineId]) -> Option<()> {
    for (mut exit, bound) in paths {
        exit.calls.splice(0..0, calls.iter().copied());
        let bound = Bounds {
            min: bound.min.checked_add(cost.min)?,
            max: bound.max.checked_add(cost.max)?,
        };
        into.entry(exit)
            .and_modify(|old| {
                old.min = old.min.min(bound.min);
                old.max = old.max.max(bound.max);
            })
            .or_insert(bound);
    }
    (into.len() <= 128).then_some(())
}

fn terminal(block: Option<MirBlockId>) -> Paths {
    BTreeMap::from([(
        Exit {
            block,
            calls: vec![],
        },
        Bounds { min: 0, max: 0 },
    )])
}

struct Walk<'a> {
    image: &'a Image,
    boundaries: BTreeMap<usize, MirBlockId>,
    allowed: Vec<std::ops::Range<usize>>,
    leaf: Option<(RoutineId, Paths)>,
    visiting: BTreeSet<usize>,
    memo: BTreeMap<usize, Paths>,
    fuel: usize,
}

impl<'a> Walk<'a> {
    fn region(image: &'a Image, caller: RoutineId, starts: &BTreeMap<MirBlockId, usize>,
              leaf: Option<(RoutineId, Paths)>) -> Self {
        Self {
            image,
            boundaries: starts.iter().map(|(b, p)| (*p, *b)).collect(),
            allowed: image.blocks.iter().filter(|(r, _, _)| *r == caller)
                .map(|(_, _, range)| range.clone()).collect(),
            leaf,
            visiting: BTreeSet::new(),
            memo: BTreeMap::new(),
            fuel: 16384,
        }
    }

    fn next(&mut self, pc: usize) -> Option<Paths> {
        if let Some(block) = self.boundaries.get(&pc) {
            return Some(terminal(Some(*block)));
        }
        self.at(pc)
    }

    fn at(&mut self, pc: usize) -> Option<Paths> {
        if let Some(paths) = self.memo.get(&pc) {
            return Some(paths.clone());
        }
        self.fuel = self.fuel.checked_sub(1)?;
        if !self.allowed.iter().any(|r| r.contains(&pc))
            || !self.visiting.insert(pc)
            || self.visiting.len() > 1024
        {
            return None;
        }
        let opcode = self.image.byte(pc)?;
        let (name, mode, len) = decode_6502_opcode(opcode)?;
        let mut result = Paths::new();
        let fixed = |n| Bounds { min: n, max: n };
        match name {
            "RTS" => {
                merge(&mut result, terminal(None), fixed(6), &[])?;
            }
            "JSR" | "JMP" if mode == AddressingMode::Absolute => {
                let target = self.image.target(pc)?;
                if name == "JMP"
                    && (self.boundaries.contains_key(&target)
                        || self.allowed.iter().any(|r| r.contains(&target)))
                {
                    let paths = self.next(target)?;
                    merge(&mut result, paths, fixed(3), &[])?;
                } else if let Some(id) = self.image.entries.get(&target).copied() {
                    let paths = if name == "JSR" {
                        self.next(pc + len)?
                    } else {
                        terminal(None)
                    };
                    if let Some((_, summaries)) = self.leaf.as_ref().filter(|(leaf, _)| *leaf == id)
                    {
                        for (exit, cost) in summaries {
                            if exit.block.is_some() {
                                return None;
                            }
                            let overhead = if name == "JSR" { 6 } else { 3 };
                            merge(
                                &mut result,
                                paths.clone(),
                                Bounds {
                                    min: cost.min.checked_add(overhead)?,
                                    max: cost.max.checked_add(overhead)?,
                                },
                                &exit.calls,
                            )?;
                        }
                    } else {
                        // Equivalent opaque work cancels, including its normal
                        // return; a tail call supplies this region's RTS as well.
                        merge(
                            &mut result,
                            paths,
                            fixed(if name == "JSR" { 6 } else { 3 + 6 }),
                            &[id],
                        )?;
                    }
                } else if name == "JMP" {
                    let paths = self.next(target)?;
                    merge(&mut result, paths, fixed(3), &[])?;
                } else {
                    return None;
                }
            }
            _ if mode == AddressingMode::Relative => {
                let next = pc + len;
                let delta = self.image.byte(pc + 1)? as i8;
                let target = next.checked_add_signed(isize::from(delta))?;
                let paths = self.next(next)?;
                merge(&mut result, paths, fixed(2), &[])?;
                let paths = self.next(target)?;
                merge(&mut result, paths, fixed(3), &[])?;
            }
            _ => {
                let cost = instruction_cycles(name, mode)?;
                let paths = self.next(pc + len)?;
                merge(&mut result, paths, fixed(cost), &[])?;
            }
        }
        self.visiting.remove(&pc);
        self.memo.insert(pc, result.clone());
        Some(result)
    }
}

/// Indexed reads are charged their page-crossing maximum in both versions.
/// This is an estimate, not a prediction of input-dependent emulator timings.
pub(super) fn instruction_cycles(name: &str, mode: AddressingMode) -> Option<u32> {
    use AddressingMode::*;
    Some(match (name, mode) {
        (
            "LDA" | "LDX" | "LDY" | "ADC" | "SBC" | "AND" | "ORA" | "EOR" | "CMP" | "CPX" | "CPY",
            Immediate,
        ) => 2,
        (
            "LDA" | "LDX" | "LDY" | "ADC" | "SBC" | "AND" | "ORA" | "EOR" | "CMP" | "CPX" | "CPY"
            | "BIT" | "STA" | "STX" | "STY",
            ZeroPage,
        ) => 3,
        (
            "LDA" | "LDX" | "LDY" | "ADC" | "SBC" | "AND" | "ORA" | "EOR" | "CMP" | "STA" | "STX"
            | "STY",
            ZeroPageX | ZeroPageY,
        ) => 4,
        (
            "LDA" | "LDX" | "LDY" | "ADC" | "SBC" | "AND" | "ORA" | "EOR" | "CMP" | "CPX" | "CPY"
            | "BIT" | "STA" | "STX" | "STY",
            Absolute,
        ) => 4,
        (
            "LDA" | "LDX" | "LDY" | "ADC" | "SBC" | "AND" | "ORA" | "EOR" | "CMP" | "STA",
            AbsoluteX | AbsoluteY,
        ) => 5,
        (
            "LDA" | "ADC" | "SBC" | "AND" | "ORA" | "EOR" | "CMP" | "STA",
            IndirectIndexedY | IndexedIndirectX,
        ) => 6,
        ("ASL" | "LSR" | "ROL" | "ROR", Accumulator) => 2,
        ("ASL" | "LSR" | "ROL" | "ROR" | "INC" | "DEC", ZeroPage) => 5,
        ("ASL" | "LSR" | "ROL" | "ROR" | "INC" | "DEC", ZeroPageX | Absolute) => 6,
        ("ASL" | "LSR" | "ROL" | "ROR" | "INC" | "DEC", AbsoluteX) => 7,
        (
            "TAX" | "TAY" | "TXA" | "TYA" | "TSX" | "TXS" | "INX" | "INY" | "DEX" | "DEY" | "CLC"
            | "SEC" | "CLD" | "SED" | "CLV" | "NOP",
            Implied,
        ) => 2,
        ("PHA" | "PHP", Implied) => 3,
        ("PLA" | "PLP", Implied) => 4,
        _ => return None,
    })
}

/// Equivalent wide helpers cancel as opaque events. Validate their identity,
/// ABI, complete kernel and fault destination, including transitive invocations.
/// Branch alignment is deliberately outside the inliner's timing model.
fn check_helpers(before: &Image, after: &Image, calls: &[RoutineId]) -> Option<()> {
    for id in calls {
        if before.helpers.get(id) != after.helpers.get(id) {
            return None;
        }
        let Some(decl) = before.helpers.get(id).filter(|d| d.helper.is_wide()) else {
            let nested = before.nested_arithmetic.get(id)?;
            if after.nested_arithmetic.get(id) != Some(nested) {
                return None;
            }
            for helper in nested {
                if !before.helpers.get(helper)?.helper.is_wide() {
                    return None;
                }
                check_helpers(before, after, &[*helper])?;
            }
            continue;
        };
        let (expected, error) = match decl.helper {
            MirRuntimeHelper::Mul32 => (crate::integer6502::wide::multiply(), None),
            MirRuntimeHelper::Lsh32 | MirRuntimeHelper::Rsh32 => (
                crate::integer6502::wide::shift_body(decl.helper == MirRuntimeHelper::Lsh32),
                None,
            ),
            helper => {
                let body = crate::integer6502::wide::division(
                    matches!(helper, MirRuntimeHelper::Div32 | MirRuntimeHelper::Mod32),
                    matches!(helper, MirRuntimeHelper::Mod32 | MirRuntimeHelper::UMod32),
                );
                (body.bytes, Some(body.error_operand))
            }
        };
        let range = |image: &Image| {
            let ranges: Vec<_> = image.blocks.iter().filter(|(r, _, _)| r == id).collect();
            (ranges.len() == 1).then(|| ranges[0].2.clone())
        };
        let old_range = range(before)?;
        let new_range = range(after)?;
        if old_range.len() != expected.len() + 1 || new_range.len() != old_range.len() {
            return None;
        }
        let old = before.window(old_range.clone())?;
        let new = after.window(new_range.clone())?;
        for (offset, expected) in expected.iter().chain(std::iter::once(&0x60)).enumerate() {
            if error.is_some_and(|e| (e..e + 2).contains(&offset)) {
                continue;
            }
            if old[offset] != *expected || new[offset] != *expected {
                return None;
            }
        }
        if let Some(operand) = error {
            let target = |image: &Image, start: usize| {
                let address = u16::from_le_bytes([
                    image.byte(start + operand)?,
                    image.byte(start + operand + 1)?,
                ]);
                let routine = usize::from(address)
                    .checked_sub(usize::from(image.origin))
                    .and_then(|p| image.entries.get(&p))
                    .copied();
                Some((routine, routine.is_none().then_some(address)))
            };
            if target(before, old_range.start)? != target(after, new_range.start)? {
                return None;
            }
        }
    }
    Some(())
}

/// Match exactly one missing, single-instruction return against exactly
/// one extra terminal path. Preserve the ordered calls and all other keys.
fn align_return(image: &Image, caller: &MirRoutine, reference: &Paths, folded: &mut Paths) {
    let mut missing = reference.keys().filter(|e| !folded.contains_key(e));
    let Some(exit) = missing.next() else { return };
    let Some(id) = exit.block else { return };
    let terminal = Exit { block: None, calls: exit.calls.clone() };
    if missing.next().is_some() || reference.contains_key(&terminal)
        || folded.len() != reference.len()
        || !caller.blocks.iter().any(|b| b.id == id && b.params.is_empty() && b.ops.is_empty()
            && matches!(b.terminator, MirTerminator::Return | MirTerminator::Exit))
        || !image.blocks.iter().any(|(r,b,range)| *r == caller.id && *b == id
            && range.len()==1 && image.byte(range.start)==Some(0x60))
    {
        return;
    }
    // The folded path already includes the six cycles of RTS. Compare at
    // entry to that exact instruction, as the unfused walk does.
    if let Some(cost) = folded.get(&terminal).copied() && cost.min >= 6 {
        folded.remove(&terminal);
        folded.insert(exit.clone(), Bounds { min: cost.min - 6, max: cost.max - 6 });
    }
}


/// Renumbered block-local virtual ZP bytes do not change an unchanged region's
/// computation. Require no incoming/outgoing value, address escape or indirect
/// access for every renamed byte; all other operations and control stay exact.
fn equivalent_private_block(old: &MirRoutine, new: &MirRoutine, id: MirBlockId) -> bool {
    use crate::mir6502::analysis::{
        cfg::MirCfg, effects::MirHomeByte, home_liveness::MirHomeLiveness,
    };
    fn normalized(routine: &MirRoutine, id: MirBlockId) -> Option<MirBlock> {
        let cfg = MirCfg::from_routine(routine).ok()?;
        let live = MirHomeLiveness::analyze(routine, &cfg);
        let facts = live.block_by_id(id)?;
        let mut block = routine.blocks.iter().find(|b| b.id == id)?.clone();
        let mut slots = BTreeMap::new();
        for op in &block.ops {
            super::spills::visit_op_mems(op, &mut |mem| {
                if let MirMem::ZeroPage(slot) = mem {
                    let next = MirZpSlot(slots.len() as u32);
                    slots.entry(*slot).or_insert(next);
                }
            });
        }
        for &slot in slots.keys() {
            if facts.live_in.iter().chain(facts.live_out.iter()).any(|home|
                matches!(home, MirHomeByte::VirtualZeroPage { slot: live, .. } if live == slot)) {
                return None;
            }
        }
        fn mem(mem: &mut MirMem, slots: &BTreeMap<MirZpSlot, MirZpSlot>) {
            if let MirMem::ZeroPage(slot) = mem {
                *slot = slots[slot];
            }
        }
        fn value(v: &mut MirValue, slots: &BTreeMap<MirZpSlot, MirZpSlot>) -> Option<()> {
            match v {
                MirValue::PointerCell(m) => mem(m, slots),
                MirValue::Word { lo, hi } => {
                    value(lo, slots)?;
                    value(hi, slots)?;
                }
                MirValue::StorageAddrByte {
                    mem: MirMem::ZeroPage(_),
                    ..
                } => return None,
                _ => {}
            }
            Some(())
        }
        for op in &mut block.ops {
            match op {
                MirOp::Load {
                    src: MirAddr::Direct(m),
                    width: MirWidth::Byte,
                    ..
                } => mem(m, &slots),
                MirOp::Store {
                    dst: MirAddr::Direct(m),
                    src,
                    width: MirWidth::Byte,
                } => {
                    value(src, &slots)?;
                    mem(m, &slots);
                }
                MirOp::Move {
                    src,
                    width: MirWidth::Byte,
                    ..
                }
                | MirOp::Unary {
                    src,
                    width: MirWidth::Byte,
                    ..
                } => value(src, &slots)?,
                MirOp::Binary {
                    left,
                    right,
                    width: MirWidth::Byte,
                    ..
                }
                | MirOp::Compare {
                    left,
                    right,
                    width: MirWidth::Byte,
                    ..
                } => {
                    value(left, &slots)?;
                    value(right, &slots)?;
                }
                _ => {
                    let mut unsupported = false;
                    super::spills::visit_op_mems(op, &mut |m| {
                        unsupported |= matches!(m, MirMem::ZeroPage(_))
                    });
                    if unsupported {
                        return None;
                    }
                }
            }
        }
        if crate::mir6502::analysis::effects::classify_terminator(&block.terminator)
            .homes
            .reads
            .iter()
            .any(|home| matches!(home, MirHomeByte::VirtualZeroPage { .. }))
        {
            return None;
        }
        Some(block)
    }
    let old_block = old.blocks.iter().find(|b| b.id == id);
    let new_block = new.blocks.iter().find(|b| b.id == id);
    old_block.is_some() && old_block == new_block
        || normalized(old, id)
            .zip(normalized(new, id))
            .is_some_and(|(a, b)| a == b)
}

/// Bound signed savings by exit and ordered opaque calls. Allow a local
/// miss only with a complete path proof. Cycles and unsupported
/// code inside a region are unknown (never guessed or assigned zero cost).
pub(super) fn saving(
    before: &Image,
    after: &Image,
    old_caller: &MirRoutine,
    new_caller: &MirRoutine,
    leaf: RoutineId,
    origins: &BTreeMap<MirBlockId, MirBlockId>,
    sites: &BTreeMap<MirBlockId, usize>,
    direct: bool,
    balanced: bool,
    trace: &crate::mir6502::trace::Trace,
) -> Option<Timing> {
    match inspect(before, after, old_caller, new_caller, leaf, origins, sites,
                  direct, Some(balanced), trace)? {
        Evidence::Priced(cost) => Some(cost),
        Evidence::Corresponding => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Evidence {
    Corresponding,
    Priced(Timing),
}

// None still requires a complete walk. Only the comparison of cycle
// ranges may be omitted. Exits, helper kernels and call order are shared.
pub(super) fn inspect(
    before: &Image,
    after: &Image,
    old_caller: &MirRoutine,
    new_caller: &MirRoutine,
    leaf: RoutineId,
    origins: &BTreeMap<MirBlockId, MirBlockId>,
    sites: &BTreeMap<MirBlockId, usize>,
    direct: bool,
    pricing: Option<bool>,
    trace: &crate::mir6502::trace::Trace,
) -> Option<Evidence> {
    let blocked = |reason: &str, block: Option<MirBlockId>, exit: Option<&Exit>| {
        trace.event("inline-timing-blocked", || serde_json::json!({
            "caller":old_caller.id.0, "callee":leaf.0, "reason":reason,
            "block":block.map(|b| b.0), "exit":exit.and_then(|e|e.block).map(|b|b.0),
            "calls":exit.map(|e|e.calls.iter().map(|r|r.0).collect::<Vec<_>>())
        }));
    };
    let leaf_ranges = before
        .blocks
        .iter()
        .filter(|(r, _, _)| *r == leaf)
        .map(|(_, _, range)| range.clone())
        .collect::<Vec<_>>();
    let leaf_entry = before
        .entries
        .iter()
        .find_map(|(pc, r)| (*r == leaf).then_some(*pc))
        .or_else(|| { blocked("leaf-entry", None, None); None })?;
    let mut walker = Walk {
        image: before,
        boundaries: BTreeMap::new(),
        allowed: leaf_ranges,
        leaf: None,
        visiting: BTreeSet::new(),
        memo: BTreeMap::new(),
        fuel: 4096,
    };
    let leaf_paths = walker.at(leaf_entry).or_else(|| { blocked("leaf-walk",None,None); None })?;
    // A helper-bearing leaf is admitted only with a separate typed input
    // witness from expansion. Its ordered events, ABI and effects must also
    // survive final materialization. Ordinary nested calls remain unsupported.
    if leaf_paths.keys().any(|exit| {
        exit.block.is_some()
            || exit.calls.iter().any(|id| {
                before
                    .helpers
                    .get(id)
                    .is_none_or(|decl| !decl.helper.is_wide())
            })
    }) {
        blocked("leaf-effects",None,None);
        return None;
    }
    let starts = |image: &Image| -> BTreeMap<_, _> {
        image
            .blocks
            .iter()
            .filter(|(r, b, _)| *r == old_caller.id && origins.get(b) == Some(b))
            .map(|(_, b, range)| (*b, range.start))
            .collect()
    };
    let old_starts = starts(before);
    let new_starts = starts(after);
    if let Some(id) = old_starts.keys().chain(new_starts.keys()).chain(sites.keys())
        .find(|b| !old_starts.contains_key(b) || !new_starts.contains_key(b)) {
        blocked("region-correspondence",Some(*id),None);
        return None;
    }
    let mut graph = balance::Graph::default();
    let mut local_site = None;
    let mut missed = false;
    let mut pairing = pairs::Pairing::new(old_caller, new_caller, trace);
    for (id, start) in &old_starts {
        let mut left = Walk::region(before, old_caller.id, &old_starts, Some((leaf, leaf_paths.clone())));
        let mut right = Walk::region(after, new_caller.id, &new_starts, None);
        let mut old = left.at(*start).or_else(|| { blocked("old-walk", Some(*id), None); None })?;
        let mut new = right.at(new_starts[id]).or_else(|| { blocked("new-walk", Some(*id), None); None })?;
        let folded = direct && old.keys().ne(new.keys());
        if folded {
            // emit_jump_or_return can put the RTS on an earlier exit instead
            // of transferring to the original pure return. Compare both
            // paths at RTS and keep the original destination identity.
            align_return(before, old_caller, &old, &mut new);
            align_return(after, new_caller, &new, &mut old);
        }
        if let Some(exit) = old.keys().chain(new.keys())
            .find(|e| !old.contains_key(e) || !new.contains_key(e)) {
            blocked(if old.contains_key(exit) {"missing-exit-or-call"} else {"extra-exit-or-call"},
                Some(*id),Some(exit));
            return None;
        }
        let count = sites.get(id).copied().unwrap_or(0) as u32;
        for exit in old.keys() {
            if check_helpers(before, after, &exit.calls).is_none() {
                blocked("helper-mismatch", Some(*id), Some(exit));
                return None;
            }
        }
        if old.is_empty() {
            blocked("empty-region", Some(*id), None);
            return None;
        }
        let Some(balanced) = pricing else { continue };
        // A singleton range needs no correlation. Equal variable ranges
        // alone say nothing about which outcome the same input will take.
        let unchanged = count == 0 && old == new && old.values().any(|b| b.min != b.max)
            && pairing.unchanged(*id, &left, &right).is_some();
        let paired = if count > 0 && !folded {
            pairing.masked_prefix(*id, &left, &right)
        } else {
            None
        };
        let required = if balanced { count * MIN_CYCLES_PER_SITE } else { 0 };
        let mut worst = None;
        for (exit, bounds) in &old {
            let independent = i64::from(bounds.min) - i64::from(new[exit].max);
            let (proof, saved) = if unchanged {
                ("unchanged", 0)
            } else if let Some(&saving) = paired.as_ref().and_then(|p| p.get(exit)) {
                ("masked-prefix", saving)
            } else {
                ("independent", independent)
            };
            trace.event("inline-path-cost", || serde_json::json!({
                "caller":old_caller.id.0, "callee":leaf.0, "block":id.0,
                "exit":exit.block.map(|b|b.0), "calls":exit.calls.iter().map(|r|r.0).collect::<Vec<_>>(),
                "sites":count, "old_min":bounds.min, "old_max":bounds.max,
                "new_min":new[exit].min, "new_max":new[exit].max,"penalty":0,
                "required":required,"independent":independent,"proof":proof,"saved":saved
            }));
            graph.record(*id, exit.block, saved, count);
            worst = Some(worst.map_or(saved, |n:i64| n.min(saved)));
        }
        let saved = worst.or_else(|| { blocked("empty-region",Some(*id),None); None })?;
        missed |= saved < i64::from(required);
        if count > 0 {
            local_site = Some(local_site.map_or(saved, |n: i64| n.min(saved)));
        }
    }
    let Some(balanced) = pricing else {
        return (!sites.is_empty()).then_some(Evidence::Corresponding);
    };
    // A positive saving on every site and no local loss suffice, even in
    // loops. Report a lower bound, without adding mutually exclusive wins.
    let minimum = local_site?;
    if !missed && minimum > 0 {
        return Some(Evidence::Priced(Timing::Faster(u32::try_from(minimum).ok()?)));
    }
    let entry = old_caller.blocks.first()?.id;
    let timing = graph.timing(entry, balanced, old_caller.id, leaf, trace);
    if timing.is_none() {
        trace.event("inline-balance-unavailable", || serde_json::json!({
            "caller":old_caller.id.0, "callee":leaf.0, "entry":entry.0,
        }));
    }
    Some(Evidence::Priced(timing.unwrap_or(if missed { Timing::Uncertain } else { Timing::NoWorse })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn costs(
        bytes: &[u8],
        origin: u16,
        entries: BTreeMap<usize, RoutineId>,
        leaf: Option<(RoutineId, Paths)>,
    ) -> Option<Paths> {
        let image = Image {
            forms: None,
            bytes: bytes.to_vec(),
            occupied_end: None,
            blocks: vec![],
            entries,
            helpers: BTreeMap::new(),
            nested_arithmetic: BTreeMap::new(),
            origin,
        };
        Walk {
            image: &image,
            boundaries: BTreeMap::new(),
            allowed: vec![0..bytes.len()],
            leaf,
            visiting: BTreeSet::new(),
            memo: BTreeMap::new(),
            fuel: 4096,
        }
        .at(0)
    }

    #[test]
    fn branch_direction_and_relaxation_count_but_page_alignment_does_not() {
        let bytes = [0xd0, 1, 0xea, 0x60]; // BNE +1; NOP; RTS
        let plain = costs(&bytes, 0x2000, BTreeMap::new(), None).unwrap();
        assert_eq!(
            plain[&Exit {
                block: None,
                calls: vec![]
            }],
            Bounds { min: 9, max: 10 }
        );
        let crossing = costs(&bytes, 0x20fd, BTreeMap::new(), None).unwrap();
        assert_eq!(crossing, plain);
        // Inverted short branch around a JMP. The taken path still costs
        // three, while the other route now pays for an extra transfer.
        let relaxed = costs(
            &[0xf0, 3, 0x4c, 5, 0x20, 0x60],
            0x2000,
            BTreeMap::new(),
            None,
        );
        assert_eq!(
            relaxed.unwrap()[&Exit {
                block: None,
                calls: vec![]
            }],
            Bounds { min: 9, max: 11 }
        );
    }

    #[test]
    fn call_cost_includes_the_executed_leaf_not_just_jsr() {
        let entries = BTreeMap::from([(0x100, RoutineId(1))]);
        let paths = costs(
            &[0x20, 0x00, 0x21, 0x60],
            0x2000,
            entries,
            Some((
                RoutineId(1),
                BTreeMap::from([(
                    Exit {
                        block: None,
                        calls: vec![],
                    },
                    Bounds { min: 10, max: 12 },
                )]),
            )),
        )
        .unwrap();
        assert_eq!(
            paths[&Exit {
                block: None,
                calls: vec![]
            }],
            Bounds { min: 22, max: 24 }
        );
    }

    #[test]
    fn missed_threshold_cannot_hide_a_later_unmatched_call() {
        let ast = crate::parser::parse(&crate::lexer::tokenize("PROC Main() RETURN").unwrap()).unwrap();
        let sem = crate::semantic::ir::lower_program(&ast, &crate::semantic::analyze(&ast).unwrap());
        let caller = crate::mir6502::lower_program(&crate::nir::lower_program(&sem))
            .unwrap().routines.remove(0);
        let (a, b) = (MirBlockId(0), MirBlockId(1));
        let leaf = RoutineId(10);
        let image = |target| Image {
            forms: None,
            bytes: vec![0x60, 0x20, target, 0x30, 0x60, 0x60, 0x60, 0x60],
            blocks: vec![(caller.id, a, 0..1), (caller.id, b, 1..5), (leaf, a, 5..6)],
            entries: BTreeMap::from([(5, leaf), (6, RoutineId(11)), (7, RoutineId(12))]),
            helpers: BTreeMap::new(),
            nested_arithmetic: BTreeMap::from([(RoutineId(11), BTreeSet::new())]),
            origin: 0x3000,
            occupied_end: Some(0x3010),
        };
        let walk = |target, balanced| saving(
            &image(6), &image(target), &caller, &caller, leaf,
            &BTreeMap::from([(a,a), (b,b)]), &BTreeMap::from([(a,1), (b,1)]), false, balanced, &crate::mir6502::trace::Trace::disabled(),
        );
        assert_eq!(walk(7, true), None);
        assert_eq!(walk(7, false), None);
        assert_eq!(walk(6, false), Some(Timing::NoWorse));
        let validate = |candidate: Image| inspect(
            &image(6), &candidate, &caller, &caller, leaf,
            &BTreeMap::from([(a,a), (b,b)]), &BTreeMap::from([(a,1), (b,1)]),
            false, None, &crate::mir6502::trace::Trace::disabled(),
        );
        assert_eq!(validate(image(6)), Some(Evidence::Corresponding));
        assert_eq!(validate(image(7)), None);
        let mut missing = image(6);
        missing.blocks.remove(1);
        assert_eq!(validate(missing), None);
        let mut helper = image(6);
        helper.nested_arithmetic.clear();
        assert_eq!(validate(helper), None);
    }

    #[test]
    fn only_private_block_local_zero_page_renaming_preserves_correspondence() {
        let ast =
            crate::parser::parse(&crate::lexer::tokenize("PROC Main() RETURN").unwrap()).unwrap();
        let sem =
            crate::semantic::ir::lower_program(&ast, &crate::semantic::analyze(&ast).unwrap());
        let nir = crate::nir::lower_program(&sem);
        let mut old = crate::mir6502::lower_program(&nir)
            .unwrap()
            .routines
            .remove(0);
        let id = old.blocks[0].id;
        old.blocks[0].ops = vec![
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 7,
                width: MirWidth::Byte,
            },
            MirOp::Store {
                dst: MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(4))),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(4))),
                width: MirWidth::Byte,
            },
        ];
        let mut new = old.clone();
        if let MirOp::Store { dst, .. } = &mut new.blocks[0].ops[1] {
            *dst = MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(2)));
        }
        if let MirOp::Load { src, .. } = &mut new.blocks[0].ops[2] {
            *src = MirAddr::Direct(MirMem::ZeroPage(MirZpSlot(2)));
        }
        assert!(equivalent_private_block(&old, &new, id));
        if let MirOp::LoadImm { value, .. } = &mut new.blocks[0].ops[0] {
            *value = 8;
        }
        assert!(!equivalent_private_block(&old, &new, id));
        old.blocks[0].ops.remove(1);
        new.blocks[0].ops.remove(1);
        new.blocks[0].ops[0] = old.blocks[0].ops[0].clone();
        assert!(
            !equivalent_private_block(&old, &new, id),
            "live incoming homes cannot be renamed"
        );
    }

    #[test]
    fn retained_kernels_require_identical_code_abi_and_error_targets_at_any_origin() {
        let id = RoutineId(7);
        let kernel = |helper, mut bytes: Vec<u8>, origin| {
            let mut decl = super::super::runtime::deferred_helper_decl(helper);
            decl.target = MirRuntimeHelperTarget::Routine(id);
            bytes.push(0x60);
            Image {
                forms: None,
                blocks: vec![(id, MirBlockId(0), 0..bytes.len())],
                entries: BTreeMap::from([(0, id)]),
                helpers: BTreeMap::from([(id, decl)]),
                nested_arithmetic: BTreeMap::from([(RoutineId(8), BTreeSet::from([id]))]),
                bytes,
                occupied_end: None,
                origin,
            }
        };
        let multiply = |origin| {
            kernel(
                MirRuntimeHelper::Mul32,
                crate::integer6502::wide::multiply(),
                origin,
            )
        };
        let old = multiply(0x2000);
        let mut moved = multiply(0x20ed);
        for (a, b) in [(&old, &moved), (&moved, &old)] {
            assert_eq!(check_helpers(a, b, &[id, RoutineId(8)]), Some(()));
        }
        moved.bytes[1] ^= 1;
        assert_eq!(check_helpers(&old, &moved, &[RoutineId(8)]), None);
        let mut missing = multiply(0x2000);
        missing.helpers.remove(&id);
        assert_eq!(check_helpers(&old, &missing, &[id]), None);
        let div = crate::integer6502::wide::division(true, false);
        let make_div = |target: u16| {
            let mut bytes = div.bytes.clone();
            bytes[div.error_operand..div.error_operand + 2].copy_from_slice(&target.to_le_bytes());
            kernel(MirRuntimeHelper::Div32, bytes, 0x3000)
        };
        assert_eq!(
            check_helpers(&make_div(0xf000), &make_div(0xf000), &[id]),
            Some(())
        );
        assert_eq!(
            check_helpers(&make_div(0xf000), &make_div(0xf001), &[id]),
            None
        );
    }

    #[test]
    fn terminal_tail_transfer_keeps_its_ordered_call_and_return_cost() {
        let id = RoutineId(2);
        let exits = costs(&[0x4c, 0x10, 0x30], 0x3000, BTreeMap::from([(16, id)]), None).unwrap();
        let exit = Exit { block: None, calls: vec![id] };
        assert_eq!(exits, BTreeMap::from([(exit, Bounds { min: 9, max: 9 })]));
    }

    #[test]
    fn reordered_calls_have_different_exit_keys() {
        let calls = |a,b| costs(&[0x20,a,0x21,0x20,b,0x21,0x60],0x2000,
            BTreeMap::from([(256,RoutineId(1)),(257,RoutineId(2))]),None).unwrap();
        assert_ne!(calls(0,1),calls(1,0));
    }

    #[test]
    fn unknown_control_and_internal_cycles_are_not_free() {
        for bytes in [
            &[0x00, 0x60][..],
            &[0x6c, 0x00, 0x20][..],
            &[0x4c, 0x00, 0x20][..],
        ] {
            assert!(costs(bytes, 0x2000, BTreeMap::new(), None).is_none());
        }
        assert_eq!(
            instruction_cycles("LDA", AddressingMode::AbsoluteX),
            Some(5)
        );
        assert_eq!(
            instruction_cycles("STA", AddressingMode::IndirectIndexedY),
            Some(6)
        );
        assert_eq!(instruction_cycles("BRK", AddressingMode::Implied), None);
    }
}
