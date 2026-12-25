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
pub(super) struct Witness {
    pub site: MirSite,
    pub target: RoutineId,
}

pub(super) struct Owner {
    dom: MirDominance,
    calls: Vec<Witness>,
}

impl Owner {
    pub fn new(r: &MirRoutine, nir: &crate::nir::NirProgram, image: &Executable) -> Option<Self> {
        if !matches!(r.abi, MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry)
            && !(entry::command(nir, r) && entry::references(image, r.id).is_some())
        {
            return None;
        }
        let mut calls = Vec::new();
        for block in &r.blocks {
            for (op_index, op) in block.ops.iter().enumerate() {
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
                        if effects.clobbers.sp
                            || effects.stack_depth_delta.is_some_and(|d| d != 0) =>
                    {
                        return None;
                    }
                    MirOp::Call {
                        target: MirCallTarget::Routine(target),
                        ..
                    } if op_index + 1 != block.ops.len() || !emit::is_tail_call(r, block) => {
                        calls.push(Witness {
                            site: MirSite::Op {
                                block: block.id,
                                op_index,
                            },
                            target: *target,
                        });
                    }
                    _ => {}
                }
            }
        }
        let dom = MirDominance::from_cfg(&MirCfg::from_routine(r).ok()?);
        Some(Self { dom, calls })
    }

    pub fn witness(&self, here: MirSite) -> Option<Witness> {
        self.calls
            .iter()
            .copied()
            .find(|c| self.dom.site_dominates(c.site, here))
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

impl Witness {
    pub fn linked(self, image: &Executable, key: Key) -> bool {
        let Some(layout) = &image.layout else {
            return false;
        };
        let MirSite::Op { block, op_index } = self.site else {
            return false;
        };
        let Some((target, range)) = layout.calls.direct.get(&(key.0, block, op_index)) else {
            return false;
        };
        let Some(&entry) = layout.calls.entries.get(target) else {
            return false;
        };
        let Some(scaled) = layout.scaled_sites.get(&key) else {
            return false;
        };
        let out = &image.output;
        if *target != self.target
            || entry >= out.bytes.len()
            || !inside(layout, key.0, block, range)
            || !inside(layout, key.0, key.1, scaled)
            || (block == key.1 && range.end > scaled.start)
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
