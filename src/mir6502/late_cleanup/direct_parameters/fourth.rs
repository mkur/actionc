//! Direct Action's fourth byte arrives in memory. An identity placement
//! has no expanded LDA/STA pair and needs no special handling.
use super::*;

pub(super) struct Copy {
    pub(super) load: usize,
    pub(super) slot: MirFixedZpSlot,
    source: MirFixedZpSlot,
    index: usize,
}

impl Copy {
    pub(super) fn erase(&self, r: &mut MirRoutine) {
        entry::erase_block(
            &mut r.blocks[0],
            &BTreeSet::from([self.load, self.load + 1]),
        );
    }

    pub(super) fn apply(&self, r: &mut MirRoutine, trace: &Trace) {
        let MirOp::MaterializeIndexedAddress {
            index: MirValue::Word { hi, .. },
            ..
        } = &mut r.blocks[0].ops[self.index]
        else {
            unreachable!()
        };
        **hi = MirValue::PointerCell(MirMem::FixedZeroPage(self.source));
        self.erase(r);
        trace.event("direct-parameter-copy",||serde_json::json!({
            "owner":r.id.0,"source":self.source.0,"byte":self.slot.0,"op":self.index,"outcome":"proposed"
        }));
    }
}

// The prefix has already matched direct_param_capture byte for byte.
// The very next operation must overwrite A and N/Z without observing
// them. Its low operand is still a memory read at this point.
pub(super) fn find(r: &MirRoutine, prefix: usize, memory: &MirPhysicalMemory) -> Option<Copy> {
    let ops = &r.blocks[0].ops;
    let load = prefix.checked_sub(2)?;
    let [
        MirOp::Load {
            src: MirAddr::Direct(MirMem::FixedZeroPage(source)),
            ..
        },
        MirOp::Store {
            dst: MirAddr::Direct(dest @ MirMem::Param { offset: 1, .. }),
            ..
        },
    ] = &ops[load..prefix]
    else {
        return None;
    };
    let MirParamLane::ZeroPage(slot) = r.frame.object_lane(dest, 0)? else {
        return None;
    };
    if abi::action_arg_home(3, MirWidth::Byte) != MirArgHome::FixedZeroPage(*source)
        || slot == *source
        || !entry::owns_byte(r, dest, slot, memory.source_storage()?)
        || !memory.execution_disjoint(source.0.into())
    {
        return None;
    }
    let protected = [u16::from(slot.0), u16::from(source.0)];
    let disjoint = |mem: &MirMem| {
        memory
            .address(r.id, mem)
            .is_some_and(|a| !protected.contains(&a))
    };
    for op in &ops[..load] {
        let MirOp::Store {
            dst: MirAddr::Direct(m),
            ..
        } = op
        else {
            return None;
        };
        if !disjoint(m) {
            return None;
        }
    }
    for (index, op) in ops.iter().enumerate().skip(prefix) {
        if let Some((pair, base, lo, hi)) = index_parts(op) {
            if !direct_inputs(r, memory, pair, base, lo, hi)
                || protected.iter().any(|a| a.wrapping_sub(pair.into()) < 2)
            {
                return None;
            }
            if hi == dest {
                // Further reads of the saved destination still have to pass
                // the joint capture proof. Leave outgoing argument setup alone.
                return Some(Copy {
                    load,
                    slot,
                    source: *source,
                    index,
                });
            }
        } else if index == prefix {
            return None;
        } else {
            match op {
                MirOp::LoadIndirect {
                    dst: MirDef::Reg(_),
                    ..
                } => {}
                MirOp::Store {
                    dst: MirAddr::Direct(m),
                    src: MirValue::Def(MirDef::Reg(_)),
                    width: MirWidth::Byte,
                } if disjoint(m) => {}
                _ => return None,
            }
        }
    }
    None
}
