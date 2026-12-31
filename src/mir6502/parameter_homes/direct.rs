//! A short Action entry can lose its last memory consumer during lowering.
use super::*;
use crate::mir6502::{
    abi,
    analysis::effects::{
        MirHomeByte, MirHomeEffects, MirMemoryEffects, classify_op, classify_terminator,
    },
};
use crate::nir::ParamId;

/// Check ownership on the original input, while address observations and
/// ABI cells are still explicit.
pub(super) fn eligible(addresses: &ObjectAddressControl<'_>, r: &MirRoutine) -> bool {
    let f = &r.frame;
    r.abi == MirRoutineAbi::Action
        && matches!(f.abi_parameter_bytes(), Some(1..=2))
        && f.parameter_homes.is_none()
        && f.parameter_handoff.is_none()
        && f.shared_fixed_parameter_lanes.is_empty()
        && !f.contains_source_asm
        && f.callee_review.is_none()
        && f.abi_inputs_only_review.is_none()
        && abi::direct_parameter_frame_matches(r)
        && f.params.iter().all(|p| eligible_parameter(addresses, r, p))
}

// Terminal effects retain point reads but not every address reference.
// Decline memory conditions and edges carrying values.
fn plain_exits(r: &MirRoutine) -> bool {
    r.blocks.iter().all(|b| {
        crate::mir6502::analysis::indexed_address::has_plain_edges(&b.terminator)
            && !matches!(&b.terminator, MirTerminator::Branch {
                cond: MirCond::BoolValue(v), ..
            } if !crate::mir6502::analysis::effects::classify_value(v).memory.direct_references.is_empty())
    })
}

/// Keep a complete forwarded argument in its incoming registers. Choosing a
/// memory home here would turn the outgoing argument into a physical reload
/// before the ordinary parameter availability analysis can remove it.
pub(super) fn forward(r: &mut MirRoutine) -> bool {
    let [slot] = r.frame.params.as_slice() else {
        return false;
    };
    let Some(entry) = r.blocks.first() else {
        return false;
    };
    let [
        MirOp::Load {
            src: MirAddr::Direct(MirMem::Param { id, offset: 0 }),
            dst: MirDef::VTemp(temp),
            width,
        },
        MirOp::Call {
            target: MirCallTarget::Routine(_),
            args,
            ..
        },
        ..,
    ] = entry.ops.as_slice()
    else {
        return false;
    };
    let Some((arg, rest)) = args.split_first() else {
        return false;
    };
    if slot.base != MirStorageBase::Param(*id)
        || slot.scalar_width != Some(*width)
        || arg.width != *width
        || arg.home != abi::action_arg_home(0, *width)
        || arg.value != MirValue::Def(MirDef::VTemp(*temp))
        || !matches!(rest, [] | [MirCallArg {
            value: MirValue::ConstU8(_), width: MirWidth::Byte, home: MirArgHome::Reg(MirReg::X)
        }] if rest.is_empty() || *width == MirWidth::Byte)
        || !plain_exits(r)
        || !crate::mir6502::materialize::unused_after_entry_load(r, *id)
    {
        return false;
    }
    // A loop back to the first block would not recreate the ABI inputs.
    if !crate::mir6502::analysis::cfg::MirCfg::from_routine(r)
        .is_ok_and(|cfg| cfg.predecessors(entry.id).is_empty())
    {
        return false;
    }
    let regs = match arg.home {
        MirArgHome::Reg(reg) => vec![reg],
        MirArgHome::RegisterPair { lo, hi } => vec![lo, hi],
        _ => return false,
    };
    r.frame.parameter_homes = Some(vec![MirParamBinding {
        param: *id,
        home: MirParamHome::Registers(regs),
    }]);
    true
}

// A staged argument or a pointer pair can already name the physical
// lanes. A scan for Param(id) alone would miss those reads.
fn referenced(r: &MirRoutine, start: MirFixedZpSlot, width: u16) -> bool {
    let overlaps = |s: MirFixedZpSlot| u16::from(s.0.wrapping_sub(start.0)) < width;
    let physical = |h: &MirHomeByte| matches!(h, MirHomeByte::FixedZeroPage(s) if overlaps(*s));
    let touches = |m: &MirMemoryEffects, h: &MirHomeEffects| {
        h.unknown_reads
            || h.reads.iter().any(physical)
            || h.writes.iter().any(|h| {
                matches!(h, MirHomeByte::FixedZeroPage(s)
                if overlaps(*s) && r.frame.named_zp_reservations.contains(s))
            })
            || m.address_references
                .iter()
                .any(|base| logical::physical_slot(base, 0).is_some_and(overlaps))
            || m.direct_writes.iter().any(|range| {
                (0..range.bytes).any(|i| {
                    logical::physical_slot(&range.base, i)
                        .is_some_and(|s| overlaps(s) && r.frame.named_zp_reservations.contains(&s))
                })
            })
            || m.direct_reads.iter().any(|range| {
                (0..range.bytes)
                    .any(|i| logical::physical_slot(&range.base, i).is_some_and(overlaps))
            })
    };
    r.blocks.iter().any(|block| {
        block.ops.iter().any(|op| {
            let e = classify_op(op);
            touches(&e.memory, &e.homes) || e.addresses.pair_reads.iter().any(physical)
        }) || {
            let e = classify_terminator(&block.terminator);
            touches(&e.memory, &e.homes)
        }
    })
}

fn redundant(r: &MirRoutine) -> Vec<ParamId> {
    let Some(bindings) = &r.frame.parameter_homes else {
        return vec![];
    };
    if r.frame.parameter_handoff.is_some() || !r.frame.shared_fixed_parameter_lanes.is_empty() {
        return vec![];
    }
    let capture = abi::direct_param_capture(r);
    if capture.is_empty()
        || !plain_exits(r)
        || !r
            .blocks
            .first()
            .is_some_and(|b| b.ops.starts_with(&capture))
    {
        return vec![];
    }
    bindings
        .iter()
        .filter_map(|b| {
            let MirParamHome::ZeroPage(start) = b.home else {
                return None;
            };
            let width = r
                .frame
                .params
                .iter()
                .find(|p| p.base == MirStorageBase::Param(b.param))?
                .abi_byte_width()?;
            let stores = capture
                .iter()
                .filter(|op| {
                    matches!(op, MirOp::Store {
                        dst: MirAddr::Direct(MirMem::Param { id, .. }), ..
                    } if *id == b.param)
                })
                .count();
            (stores == usize::from(width)
                && absent_parameter(r, b.param)
                && !referenced(r, start, width))
            .then_some(b.param)
        })
        .collect()
}

// A reservation belongs to this placement only if reserve_named_lane
// introduced it. Other parameters and locals can share it by lifetime.
fn release(frame: &mut MirFrame, ids: &[ParamId]) {
    let owned = frame.resident_bytes();
    for b in frame.parameter_homes.iter_mut().flatten() {
        if ids.contains(&b.param) {
            b.home = MirParamHome::Absent;
        }
    }
    let remaining = frame.resident_bytes();
    for (mem, slot) in owned {
        if matches!(mem, MirMem::Param { id, .. } if ids.contains(&id))
            && frame.named_zp_reservations.contains(&slot)
            && !remaining.iter().any(|(_, s)| *s == slot)
        {
            frame.named_zp_reservations.retain(|s| *s != slot);
            frame.fixed_zero_page.retain(|s| *s != slot);
        }
    }
}

pub(in crate::mir6502) fn elide(
    r: &mut MirRoutine,
    expected: Option<&mut MirFrame>,
    trace: &crate::mir6502::trace::Trace,
) {
    let ids = redundant(r);
    if ids.is_empty() {
        return;
    }
    for b in r.frame.parameter_homes.iter().flatten() {
        if ids.contains(&b.param) {
            trace.event("direct-capture-elided", || {
                serde_json::json!({
                    "routine": r.name, "param": b.param.0, "home": format!("{:?}", b.home),
                })
            });
        }
    }
    trace.count("scheduled_direct_elisions", ids.len());
    // Apply just the proved delta to both contracts. Do not copy any
    // unrelated changes from the lowered body to the expected frame.
    if let Some(frame) = expected {
        release(frame, &ids);
    }
    release(&mut r.frame, &ids);
    let bindings = r.frame.parameter_homes.take().unwrap();
    install_bindings(r, bindings);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{lower_program, selection::transaction_tests::source};

    fn input(text: &str) -> MirProgram {
        lower_program(&source(text)).unwrap()
    }

    fn captured(text: &str) -> MirRoutine {
        let p = input(text);
        let mut r = p.routines[0].clone();
        assert!(eligible(&ObjectAddressControl::for_home_placement(&p), &r));
        let bindings = r
            .frame
            .params
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let MirStorageBase::Param(param) = slot.base else {
                    panic!()
                };
                MirParamBinding {
                    param,
                    home: MirParamHome::ZeroPage(MirFixedZpSlot(0xe0 + i as u8)),
                }
            })
            .collect();
        install_bindings(&mut r, bindings);
        let prologue = abi::direct_param_capture(&r);
        r.blocks[0].ops.splice(..0, prologue);
        r
    }

    #[atari_test::case]
    fn standalone_direct_capture_ownership() {
        for text in [
            "PROC F(BYTE a,b,c) RETURN PROC Main() F(1,2,3) RETURN",
            "CARD z PROC F(BYTE a) z=@a RETURN PROC Main() F(1) RETURN",
        ] {
            let p = input(text);
            assert!(!eligible(
                &ObjectAddressControl::for_home_placement(&p),
                &p.routines[0]
            ));
        }
    }

    #[atari_test::case]
    fn standalone_direct_capture_whole_cell_and_order() {
        for text in [
            "PROC F(BYTE a) a=9 RETURN PROC Main() F(1) RETURN",
            "PROC F(CARD a) RETURN PROC Main() F(1) RETURN",
            "PROC F(BYTE a,b) RETURN PROC Main() F(1,2) RETURN",
        ] {
            let mut r = captured(text);
            assert_eq!(redundant(&r).len(), r.frame.params.len());
            r.blocks[0].ops.remove(0);
            assert!(redundant(&r).is_empty());
        }
    }

    #[atari_test::case]
    fn standalone_direct_capture_mixed_pair() {
        let mut r = captured("BYTE z PROC F(BYTE a,b) z=b RETURN PROC Main() F(1,2) RETURN");
        let body = r.blocks[0].ops[2..].to_vec();
        let signature = r.frame.direct_parameter_abi.clone();
        elide(&mut r, None, &crate::mir6502::trace::Trace::disabled());
        let bindings = r.frame.parameter_homes.as_ref().unwrap();
        assert_eq!(bindings[0].home, MirParamHome::Absent);
        assert_eq!(
            bindings[1].home,
            MirParamHome::ZeroPage(MirFixedZpSlot(0xe1))
        );
        assert_eq!(r.frame.direct_parameter_abi, signature);
        assert_eq!(r.frame.abi_parameter_bytes(), Some(2));
        assert_eq!(r.blocks[0].ops[..1], abi::direct_param_capture(&r));
        assert_eq!(r.blocks[0].ops[1..], body);
    }

    #[atari_test::case]
    fn standalone_direct_capture_logical_and_physical_reads() {
        let mut r = captured("CARD z PROC F(CARD a) z=a RETURN PROC Main() F(1) RETURN");
        assert!(redundant(&r).is_empty());
        for mem in [
            MirMem::FixedZeroPage(MirFixedZpSlot(0xe1)),
            MirMem::Absolute(0xdf),
            MirMem::Absolute(0xe2),
        ] {
            let MirOp::Load { src, .. } = &mut r.blocks[0].ops[2] else {
                panic!()
            };
            *src = MirAddr::Direct(mem.clone());
            assert_eq!(
                redundant(&r).len(),
                usize::from(mem == MirMem::Absolute(0xe2))
            );
        }
    }
    #[atari_test::case]
    fn standalone_direct_capture_terminal_and_opaque_uses() {
        let mut r = captured("PROC F(BYTE a) RETURN PROC Main() F(1) RETURN");
        let id = r.frame.parameter_homes.as_ref().unwrap()[0].param;
        let target = r.blocks[0].id;
        for mem in [
            MirMem::Param { id, offset: 0 },
            MirMem::FixedZeroPage(MirFixedZpSlot(0xe0)),
        ] {
            r.blocks[0].terminator = MirTerminator::Jump(MirEdge {
                target,
                args: vec![MirEdgeArg {
                    value: MirValue::PointerCell(mem),
                    width: MirWidth::Byte,
                }],
            });
            assert!(redundant(&r).is_empty());
        }
        let mut p = input("PROC F(BYTE a) RETURN PROC Main() F(1) RETURN");
        let mut call = p.routines[1].blocks[0].ops.pop().unwrap();
        let MirOp::Call { effects, .. } = &mut call else {
            panic!()
        };
        effects.opaque = true;
        r.blocks[0].terminator = MirTerminator::Return;
        r.blocks[0].ops.push(call);
        assert!(redundant(&r).is_empty());
    }

    #[atari_test::case]
    fn standalone_direct_capture_preserves_shared_and_preexisting_bytes() {
        let mut r =
            captured("CARD z=$680 PROC F(CARD a) BYTE b z=@b RETURN PROC Main() F(1) RETURN");
        let id = r.frame.parameter_homes.as_ref().unwrap()[0].param;
        let MirStorageBase::Local(local) = r.frame.locals[0].base else {
            panic!()
        };
        let shared = MirFixedZpSlot(0xe0);
        let fixed = MirFixedZpSlot(0xe1);
        r.frame.named_zp_reservations.retain(|s| *s != fixed);
        r.frame.local_homes = Some(vec![MirLocalBinding {
            local,
            home: MirLocalHome::ZeroPage(shared),
        }]);
        release(&mut r.frame, &[id]);
        assert_eq!(r.frame.named_zp_reservations, [shared]);
        assert!(r.frame.fixed_zero_page.contains(&fixed));
        assert!(r.frame.fixed_zero_page.contains(&shared));
    }
}
