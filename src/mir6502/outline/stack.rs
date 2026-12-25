//! Stack capacity belongs to a particular original direct call. Its PC is
//! specific to one physical layout, while its operation and target are stable.
use super::*;
use crate::mir6502::preparation::LinkedLayout;

#[derive(Clone, Debug, Default)]
pub(in crate::mir6502) struct CallLayout {
    pub entries: BTreeMap<RoutineId, usize>,
    pub direct: BTreeMap<Key, (RoutineId, Range<usize>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Prior,
    Later,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Witness {
    pub kind: Kind,
    pub site: MirSite,
    pub target: RoutineId,
}

pub(super) struct Owner {
    dom: MirDominance,
    calls: Vec<Witness>,
    following: BTreeMap<MirSite, Witness>,
}

impl Owner {
    pub fn new(r: &MirRoutine, nir: &crate::nir::NirProgram, image: &Executable) -> Option<Self> {
        if !matches!(r.abi, MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry)
            && !(entry::command(nir, r) && entry::references(image, r.id).is_some())
        {
            return None;
        }
        let mut calls = Vec::new();
        let cfg = MirCfg::from_routine(r).ok()?;
        let mut following = BTreeMap::new();
        for block in &r.blocks {
            let first = calls.len();
            let mut next = None;
            for (op_index, op) in block.ops.iter().enumerate().rev() {
                let site = MirSite::Op {
                    block: block.id,
                    op_index,
                };
                match op {
                    MirOp::MachineBlock { .. }
                    | MirOp::Barrier { .. }
                    | MirOp::Call {
                        target: MirCallTarget::Indirect { .. },
                        ..
                    } => return None,
                    // Ordinary Action calls have a balanced return ABI even
                    // when the instruction-level stack delta is unspecified.
                    MirOp::Call { effects, .. }
                    | MirOp::RuntimeHelper { effects, .. }
                    | MirOp::SArgsCapture { effects, .. }
                        if effects.clobbers.sp
                            || effects.stack_depth_delta.is_some_and(|d| d != 0) =>
                    {
                        return None;
                    }
                    MirOp::Call {
                        target: MirCallTarget::Routine(target),
                        ..
                    } if op_index + 1 != block.ops.len() || !emit::is_tail_call(r, block) => {
                        let call = Witness {
                            kind: Kind::Prior,
                            site,
                            target: *target,
                        };
                        calls.push(call);
                        next = Some(Witness {
                            kind: Kind::Later,
                            ..call
                        });
                    }
                    MirOp::Call { .. }
                    | MirOp::RuntimeHelper { .. }
                    | MirOp::SArgsCapture { .. } => next = None,
                    _ => {
                        if let Some(call) = next
                            && cfg.reachable().contains(&block.id)
                            && (scalar(op) || Recipe::at(&block.ops, op_index).is_some())
                        {
                            following.insert(site, call);
                        }
                    }
                }
            }
            // Retain the original forward preference for dominating calls.
            calls[first..].reverse();
        }
        Some(Self {
            dom: MirDominance::from_cfg(&cfg),
            calls,
            following,
        })
    }

    pub fn witness(&self, here: MirSite) -> Option<Witness> {
        self.calls
            .iter()
            .copied()
            .find(|c| self.dom.site_dominates(c.site, here))
            .or_else(|| self.following.get(&here).copied())
    }
}

fn inside(
    layout: &LinkedLayout,
    owner: RoutineId,
    block: MirBlockId,
    range: &Range<usize>,
) -> bool {
    layout.blocks.iter().any(|(r, b, extent)| {
        *r == owner
            && *b == block
            && extent.start <= range.start
            && range.start < range.end
            && range.end <= extent.end
    })
}

// Both discovery and replay visit sites in reverse operation order. When
// several arguments feed one call, resume at the last verified boundary.
#[derive(Default)]
pub(super) struct Fallthrough {
    suffix: Option<(Key, usize)>,
}

impl Fallthrough {
    fn verify(
        &mut self,
        call: Key,
        bytes: &[u8],
        range: Range<usize>,
        helpers: &BTreeSet<usize>,
    ) -> bool {
        use crate::codegen::{decode_6502_opcode, opcode::*};
        let end = match self.suffix {
            Some((other, start)) if call == other => start,
            _ => range.end,
        };
        let mut pc = range.start;
        if pc > end || end > range.end || range.end > bytes.len() {
            return false;
        }
        while pc < end {
            let op = bytes[pc];
            // Only the audited straight-line addressing modes. The sole
            // allowed JSR is a sibling replacement with a checked leaf body.
            match op {
                ASL_A | TAY | TAX | INY | DEY | CLC | ADC_ABS | ADC_IMM | ADC_ZP | LDA_ABS
                | LDA_ZP | LDA_IZY | LDA_IMM | STA_ZP | STA_ABS | LDX_ZP | LDX_ABS | LDX_IMM
                | LDY_ABS | LDY_ZP | LDY_IMM => {}
                JSR_ABS if helpers.contains(&(pc + 1)) => {}
                _ => return false,
            }
            let Some((_, _, width)) = decode_6502_opcode(op) else {
                return false;
            };
            if width == 0 || width > end - pc {
                return false;
            }
            pc += width;
        }
        self.suffix = Some((call, range.start));
        true
    }
}

impl Witness {
    pub fn linked(
        self,
        image: &Executable,
        key: Key,
        path: &mut Fallthrough,
        helpers: &BTreeSet<usize>,
    ) -> bool {
        let Some(extent) = image
            .layout
            .as_ref()
            .and_then(|l| l.outline_sites.get(&key))
        else {
            return false;
        };
        self.linked_span(image, key, &extent.full, path, helpers)
    }

    pub fn linked_span(
        self,
        image: &Executable,
        key: Key,
        span: &Range<usize>,
        path: &mut Fallthrough,
        helpers: &BTreeSet<usize>,
    ) -> bool {
        let Some(layout) = &image.layout else {
            return false;
        };
        let MirSite::Op { block, op_index } = self.site else {
            return false;
        };
        let call = (key.0, block, op_index);
        let Some((target, range)) = layout.calls.direct.get(&call) else {
            return false;
        };
        let Some(&entry) = layout.calls.entries.get(target) else {
            return false;
        };
        let out = &image.output;
        if *target != self.target
            || entry >= out.bytes.len()
            || !inside(layout, key.0, block, range)
            || !inside(layout, key.0, key.1, span)
            || range.len() != 3
            || range.end > out.bytes.len()
        {
            return false;
        }
        let Some(address) = u16::try_from(entry)
            .ok()
            .and_then(|offset| out.origin.checked_add(offset))
        else {
            return false;
        };
        let [lo, hi] = address.to_le_bytes();
        if out.bytes[range.clone()] != [0x20, lo, hi] {
            return false;
        }
        let ordered = match self.kind {
            Kind::Prior => block != key.1 || (op_index < key.2 && range.end <= span.start),
            Kind::Later => {
                block == key.1
                    && key.2 < op_index
                    && path.verify(call, &out.bytes, span.end..range.start, helpers)
            }
        };
        if !ordered {
            return false;
        }
        let mut overlaps = out.relocations.iter().filter(|fix| {
            let at = usize::from(fix.value_offset);
            at < range.end && at + usize::from(fix.kind.width()) > range.start
        });
        overlaps.next().is_some_and(|fix| {
            fix.kind == CodegenRelocationKind::Word16
                && usize::from(fix.value_offset) == range.start + 1
                && usize::from(fix.target_offset) == entry
                && fix.addend == 0
        }) && overlaps.next().is_none()
    }
}
