//! The optional proposal must realize exactly the priced permutation.
//! No projected bytes or offsets are ever used to emit the program.
use super::{
    super::{emit, preparation::Executable},
    cost::{self, Change, Image},
};
use crate::codegen::{CodegenRelocationKind as Kind, format_load_file};
use std::collections::BTreeMap;

pub(super) fn check(
    old: &Image<'_>,
    trial: &Executable,
    changes: &[Change],
) -> Result<(), &'static str> {
    let new = Image::new(trial).ok_or("missing-layout")?;
    let control = old.exe;
    let a = &control.output;
    let b = &trial.output;
    if a.bytes.len() != b.bytes.len() || format_load_file(a).len() != format_load_file(b).len() {
        return Err("size");
    }
    if a.origin != b.origin
        || a.run_address != b.run_address
        || a.skipped_ranges != b.skipped_ranges
        || a.routine_addresses != b.routine_addresses
        || a.map != b.map
        || control.costs != trial.costs
        || control.layout.as_ref().map(|l| &l.storage) != trial.layout.as_ref().map(|l| &l.storage)
        || !control.memory.same_layout(&trial.memory)
    {
        return Err("placement");
    }

    // Only the order of the specified blocks may differ. The trial starts
    // with an exact copy of the selected program and changes no declarations.
    let before = &control.program;
    let after = &trial.program;
    if before.routines.len() != after.routines.len()
        || before.runtime_helpers != after.runtime_helpers
        || before.globals != after.globals
        || before.statics != after.statics
        || before.machine_blocks != after.machine_blocks
    {
        return Err("declarations");
    }
    for (r, t) in before.routines.iter().zip(&after.routines) {
        if r.id != t.id || r.frame != t.frame || r.abi != t.abi {
            return Err("routine");
        }
        let mut blocks: Vec<_> = r.blocks.iter().collect();
        for change in changes.iter().filter(|c| c.plan.routine == r.id) {
            let p = &change.plan;
            blocks[p.start..p.start + p.original.len()].rotate_left(p.split);
        }
        if !blocks.into_iter().eq(t.blocks.iter()) {
            return Err("block-identity");
        }
    }
    if matching_code(old, &new, changes).is_none() {
        return Err("bytes-or-fixups");
    }
    for change in changes {
        if realized(old, &new, change).is_none() {
            return Err("actual-cost");
        }
    }
    Ok(())
}

fn matching_code(old: &Image<'_>, new: &Image<'_>, changes: &[Change]) -> Option<()> {
    let a = &old.exe.output;
    let b = &new.exe.output;
    let mut bytes = a.bytes.clone();
    let mut relocations = a.relocations.clone();
    for change in changes {
        let rot = &change.rotation;
        bytes[rot.head..rot.jump].rotate_left(rot.body - rot.head);
        bytes[rot.head..rot.jump + 3].rotate_right(3);
        if rot.invert {
            let opcode = &mut bytes[rot.position(rot.test)];
            *opcode = emit::invert_branch_opcode(*opcode)?;
        }
    }
    // Remap the source of every relocation (including references to
    // stationary data). Only verified control edges may change target.
    for fix in &mut relocations {
        let pos = usize::from(fix.value_offset);
        for change in changes {
            let rot = &change.rotation;
            if rot.contains(pos) {
                fix.value_offset = u16::try_from(rot.position(pos)).ok()?;
            }
            let Some(pc) = pos.checked_sub(1).filter(|pc| change.edges.contains(pc)) else {
                continue;
            };
            let dest = rot.target(pc, usize::from(fix.target_offset));
            fix.target_offset = u16::try_from(dest).ok()?;
            let at = usize::from(fix.value_offset);
            match fix.kind {
                Kind::Relative8 => bytes[at] = cost::displacement(at - 1, dest)?,
                Kind::Word16 => bytes
                    .get_mut(at..at + 2)?
                    .copy_from_slice(&a.origin.checked_add(fix.target_offset)?.to_le_bytes()),
                _ => return None,
            }
        }
    }
    relocations.sort_by_key(|r| r.value_offset);
    (bytes == b.bytes && relocations == b.relocations).then_some(())
}

/// Reprice using actual relaxed PCs and the two emitted successor paths.
fn realized(old: &Image<'_>, new: &Image<'_>, change: &Change) -> Option<()> {
    let p = &change.plan;
    let rot = &change.rotation;
    let block = |b| new.blocks.get(&(p.routine, b));
    let pre = block(p.entry)?;
    let h = block(p.header)?;
    let l = block(p.latch)?;
    let b = block(p.body)?;
    let test = h.term?;
    if pre.term? != rot.head
        || pre.end != b.start
        || b.start != rot.head + 3
        || !new.jumps.contains(&rot.head)
        || l.term? != h.start
        || l.end != h.start
        || test != rot.position(rot.test)
        || h.end != test + 2
        || h.end != block(p.exit)?.start
        || new.branches.get(&test) != Some(&b.start)
    {
        return None;
    }

    let origin = old.exe.output.origin;
    let mut delta = BTreeMap::new();
    let mut bypass = change.bypass;
    for &pc in &change.edges {
        if pc == rot.test {
            continue;
        }
        let Some(&to) = old.branches.get(&pc) else {
            continue;
        };
        let moved = rot.position(pc);
        let target = *new.branches.get(&moved)?;
        let diff = cost::taken(origin, moved, target) - cost::taken(origin, pc, to);
        if (rot.body..rot.jump).contains(&pc) {
            delta.insert(pc, diff);
        } else if diff > 0 && bypass.take() != Some(pc) {
            return None;
        }
    }
    if bypass.is_some() {
        return None;
    }
    let old_taken = cost::taken(origin, rot.test, old.branches[&rot.test]);
    let (old_exit, old_body) = if rot.invert {
        (old_taken, 2)
    } else {
        (2, old_taken)
    };
    let entry = 3 + 2 - old_exit;
    let saving = 3 + old_body
        - cost::taken(origin, test, b.start)
        - cost::body_penalty(old, rot, &delta)?.worst;
    (entry == change.cost.entry && saving == change.cost.saving && change.cost.profitable())
        .then_some(())
}
