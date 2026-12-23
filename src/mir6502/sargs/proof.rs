//! Conditions shared by the initial trial and subsequent layout replays.
use super::*;
use crate::mir6502::{
    analysis::record_bases::MirPhysicalMemory,
    late_cleanup::{row_reads::RowReads, scratch_read_aliases},
};

type Proof = Result<(), &'static str>;

fn disjoint(start: u16, count: u16) -> bool {
    start >= 0xa0 + count || start.checked_add(count).is_some_and(|end| end <= 0xa0)
}

fn frame(p: &MirProgram, r: &MirRoutine, op: &MirOp, map: &MirPhysicalMemory) -> Proof {
    let capture = sargs_capture(p, r, op).ok_or("binding")?;
    let n = capture.inputs.len() as u16;
    for (i, input) in capture.inputs.iter().enumerate() {
        let expected = match i {
            0 => MirArgHome::Reg(MirReg::A),
            1 => MirArgHome::Reg(MirReg::X),
            2 => MirArgHome::Reg(MirReg::Y),
            _ => MirArgHome::FixedZeroPage(MirFixedZpSlot(0xa0 + i as u8)),
        };
        if *input != expected {
            return Err("input-order");
        }
    }
    let mut start = None;
    for (offset, slot) in capture.definitions.iter().enumerate() {
        let a = map.assembly_address(r.id, slot).ok_or("frame-address")?;
        let base = *start.get_or_insert(a);
        if base.checked_add(offset as u16) != Some(a) {
            return Err("non-contiguous");
        }
    }
    let a = start.ok_or("empty-frame")?;
    // Stronger than checking just pending inputs. This also protects every
    // staged register byte and allows the same check for reordered stores.
    if !disjoint(a, n) {
        return Err("argument-overlap");
    }
    if r.frame.parameter_homes.is_some() {
        if !(a..a + n).all(|x| {
            u8::try_from(x).is_ok_and(|b| SARGS_HOME_POOL.contains(&b)) && map.execution_disjoint(x)
        }) {
            return Err("zp-frame");
        }
    } else if !map.retention_ram_range(a, u32::from(a) + u32::from(n)) {
        return Err("frame-ram");
    }
    // Both STA (zp),Y and STA abs,Y read the uncorrected high page
    // before writing. The entire base page above is ordinary RAM.
    Ok(())
}

pub(super) fn check(p: &MirProgram, map: &MirPhysicalMemory, trace: &Trace) -> Proof {
    let image = map.program_image.as_ref().ok_or("image")?;
    if image.start < 0x400 || image.end <= image.start {
        return Err("image");
    }
    // A descriptor call pushes two bytes that are dead after RTS. Do not
    // remove it when a source object maps any part of the hardware stack.
    if !(0x100..0x200).all(|a| map.source_storage_disjoint(a)) {
        return Err("stack-alias");
    }
    for r in &p.routines {
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            if matches!(op, MirOp::SArgsCapture { .. }) {
                if let MirOp::SArgsCapture {
                    generated: Some(g), ..
                } = op
                    && !g.restore.supported(image)
                {
                    return Err("descriptor-overflow");
                }
                frame(p, r, op, map)?;
            }
        }
    }
    let aliases = scratch_read_aliases(p, map, trace);
    let reads = RowReads::new(p, map, &aliases);
    reads.prove_lanes(&[0x82, 0x83, 0x84, 0x85])?;
    if p.routines.iter().any(|r| {
        matches!(r.blocks.first().and_then(|b|b.ops.first()),
        Some(MirOp::SArgsCapture{generated:Some(g),..}) if g.form==Form::Direct)
    }) {
        reads.prove_lanes(&[0xa0, 0xa1, 0xa2])?;
    }
    Ok(())
}

pub(super) fn direct(p: &MirProgram, map: &MirPhysicalMemory, trace: &Trace) -> Proof {
    let aliases = scratch_read_aliases(p, map, trace);
    RowReads::new(p, map, &aliases).prove_lanes(&[0xa0, 0xa1, 0xa2])
}

#[test]
fn sargs_last_input_must_also_be_disjoint() {
    assert!(!disjoint(0xa4, 5));
    assert!(disjoint(0xa5, 5));
    assert!(!disjoint(0xff, 96));
    assert!(disjoint(0x100, 96));
}
