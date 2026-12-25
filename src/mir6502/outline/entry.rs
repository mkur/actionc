//! An observable entry can retain its callable address while its body shrinks.
//! Check the original signature independently of optimized parameter storage.
use super::*;
use crate::nir::{NirProgram, NirRoutinePlacement};

pub(super) fn command(nir: &NirProgram, r: &MirRoutine) -> bool {
    r.abi == MirRoutineAbi::ActionObservable
        && !r.frame.contains_source_asm
        && r.frame.direct_parameter_abi.as_deref() == Some(&[])
        && r.frame.params.is_empty()
        && !r
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .any(|op| matches!(op, MirOp::SArgsCapture { .. }))
        && nir
            .routines
            .iter()
            .find(|n| n.id.0 == r.id.0)
            .is_some_and(|n| {
                n.entry.placement == NirRoutinePlacement::CurrentLocation
                    && !n.entry.program
                    && !n.entry.external
                    && n.params.is_empty()
                    && n.signature.params.is_empty()
                    && n.signature.variadic.is_none()
            })
}

// Table cells in the data prefix keep their exact locations. Instruction
// operands may slide with their containing code, but must keep the same
// references in order. Internal branches are private to the generated body.
pub(super) fn references(
    image: &Executable,
    id: RoutineId,
) -> Option<Vec<(Option<u16>, CodegenRelocationKind)>> {
    use CodegenRelocationKind::*;
    let layout = image.layout.as_ref()?;
    let out = &image.output;
    let entry = *layout.calls.entries.get(&id)?;
    let end = layout
        .blocks
        .iter()
        .filter(|(r, _, _)| *r == id)
        .map(|(_, _, b)| b.end)
        .max()?;
    if end <= entry || end > out.bytes.len() {
        return None;
    }
    let body = entry..end;
    let code = *layout.calls.entries.values().min()?;
    let [lo, hi] = out
        .origin
        .checked_add(u16::try_from(entry).ok()?)?
        .to_le_bytes();
    let mut refs = vec![];
    for fix in &out.relocations {
        let target = usize::from(fix.target_offset);
        let effective = target.checked_add_signed(fix.addend as isize);
        if !body.contains(&target) && !effective.is_some_and(|pc| body.contains(&pc)) {
            continue;
        }
        if fix.addend != 0 {
            return None;
        }
        let at = usize::from(fix.value_offset);
        if fix.kind == Relative8 {
            if !body.contains(&at.checked_sub(1)?) {
                return None;
            }
            continue;
        }
        if target != entry {
            let pc = at.checked_sub(1)?;
            // Only a jump from a generated terminator to a block entry
            // may name the interior by an absolute relocation.
            if fix.kind != Word16
                || out.bytes.get(pc) != Some(&0x4c)
                || !layout
                    .blocks
                    .iter()
                    .any(|(r, _, b)| *r == id && b.start == target)
                || !layout
                    .blocks
                    .iter()
                    .zip(&layout.terminators)
                    .any(|((r, _, b), term)| {
                        *r == id && term.is_some_and(|t| t <= pc) && pc + 3 <= b.end
                    })
            {
                return None;
            }
            continue;
        }
        let matches = match fix.kind {
            Low8 => out.bytes.get(at) == Some(&lo),
            High8 => out.bytes.get(at) == Some(&hi),
            Word16 => out.bytes.get(at..at + 2) == Some([lo, hi].as_slice()),
            _ => false,
        };
        if !matches {
            return None;
        }
        refs.push(((at < code).then_some(fix.value_offset), fix.kind));
    }
    Some(refs)
}
