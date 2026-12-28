use super::*;
use crate::{
    codegen::{AddressingMode, decode_6502_opcode},
    mir6502::{
        goal::{Change, Timing},
        preparation::Executable,
        trace::Trace,
    },
};

fn occupied(p: &MirProgram) -> BTreeSet<u8> {
    let mut bytes = BTreeSet::new();
    for r in &p.routines {
        bytes.extend(r.frame.fixed_zero_page.iter().map(|s| s.0));
        bytes.extend(r.frame.resident_bytes().iter().map(|(_, s)| s.0));
        for a in &r.frame.zero_page_allocations {
            bytes.extend((0..a.size).map(|i| a.start.0.wrapping_add(i)));
        }
    }
    bytes
}

fn homes(p: &MirProgram, id: RoutineId) -> Option<usize> {
    let frame = &p.routines.iter().find(|r| r.id == id)?.frame;
    let locals = frame
        .locals
        .iter()
        .filter(|s| matches!(s.base,MirStorageBase::Local(id) if frame.inline_local(id)));
    let params = frame
        .params
        .iter()
        .filter(|s| matches!(s.base,MirStorageBase::Param(id) if frame.inline_parameter(id)));
    Some(
        frame.spills.len()
            + locals
                .chain(params)
                .map(|s| usize::from(s.storage_size))
                .sum::<usize>(),
    )
}

/// Compare straight-line portions of the same block in the final payload.
/// Include the worst possible indexed-read penalty on the trial side only.
/// Internal branches and unknown transfers cannot establish a speed win.
fn bounds(image: &Executable, id: RoutineId, block: MirBlockId, upper: bool) -> Option<u32> {
    let layout = image.layout.as_ref()?;
    let (index, (_, _, range)) = layout
        .blocks
        .iter()
        .enumerate()
        .find(|(_, (r, b, _))| (*r, *b) == (id, block))?;
    let end = layout.terminators.get(index)?.unwrap_or(range.end);
    if end < range.start || end > range.end {
        return None;
    }
    let bytes = &image.output.bytes;
    let mut cycles = 0;
    let mut pc = range.start;
    while pc < end {
        let (name, mode, len) = decode_6502_opcode(*bytes.get(pc)?)?;
        let mut cost = super::super::inlining_cost::instruction_cycles(name, mode)?;
        if !upper
            && matches!(
                mode,
                AddressingMode::AbsoluteX
                    | AddressingMode::AbsoluteY
                    | AddressingMode::IndirectIndexedY
            )
            && matches!(
                name,
                "LDA" | "LDX" | "LDY" | "ADC" | "SBC" | "AND" | "ORA" | "EOR" | "CMP"
            )
        {
            cost -= 1;
        }
        cycles += cost;
        pc += len;
    }
    if pc != end {
        return None;
    }
    // Terminal edges may relax or change page in either direction. Bound
    // both outcomes, including the possible long branch sequence.
    let term = bytes.get(end..range.end)?;
    cycles += match term {
        [] => 0,
        [0x60] => 6,
        [0x4c, _, _] => 3,
        [op, _] if op & 0x1f == 0x10 => {
            if upper {
                4
            } else {
                2
            }
        }
        [op, 3, 0x4c, _, _] if op & 0x1f == 0x10 => {
            if upper {
                5
            } else {
                3
            }
        }
        _ => return None,
    };
    Some(cycles)
}

pub(super) fn decide(
    batch: &Batch,
    old: &Executable,
    new: &Executable,
    config: &Mir6502Config,
    trace: &Trace,
) -> Result<(), &'static str> {
    let layout = old.layout.as_ref().ok_or("missing-control-layout")?;
    let proposed = new.layout.as_ref().ok_or("missing-trial-layout")?;
    let delta = Change::between(
        (old.output.bytes.len(), layout.occupied_end),
        (new.output.bytes.len(), proposed.occupied_end),
    );
    if delta.bytes >= 0 {
        return Err("image-not-smaller");
    }
    if !occupied(&new.program).is_subset(&occupied(&old.program)) {
        return Err("additional-zp");
    }
    let mut timing = Timing::NoWorse;
    for (&id, change) in &batch.changes {
        let code = |l: &crate::mir6502::preparation::LinkedLayout| {
            l.blocks
                .iter()
                .filter(|(r, _, _)| *r == id)
                .map(|(_, _, range)| range.len())
                .sum::<usize>()
        };
        if code(proposed) > code(layout)
            || homes(&new.program, id).ok_or("missing-trial-frame")?
                > homes(&old.program, id).ok_or("missing-control-frame")?
        {
            return Err("routine-growth");
        }
        for &block in &change.blocks {
            let before = bounds(old, id, block, false);
            let after = bounds(new, id, block, true);
            if !matches!((before,after),(Some(a),Some(b)) if a>=b) {
                timing = Timing::Uncertain;
            }
            trace.event("aggregate-block-cost",||serde_json::json!({"routine":id.0,"block":block.0,"minimum_before":before,"maximum_after":after}));
        }
    }
    let goal = config.optimization_goal;
    let result = delta.decide(goal, timing, true, true);
    delta.report(trace, goal, "direct-aggregate", Some(timing), 0, result);
    result
}
