//! Bounded returning effects for formatted single-character output.
use super::cio::{checked_entry, cio_footprint};
use super::*;
use crate::callee6502::sys_formatted::FormattedOutput;
use crate::mir6502::analysis::known_callees::{MirKnownCalleeSummaries, MirKnownMemoryWrites};

pub(in crate::mir6502) fn reviewed_printf_owner(program: &MirProgram, owner: RoutineId) -> bool {
    program
        .routines
        .iter()
        .flat_map(|r| &r.blocks)
        .flat_map(|b| &b.ops)
        .any(|op| {
            matches!(op, MirOp::Call { target: MirCallTarget::Routine(id), abi, .. }
            if *id == owner && abi.library.as_ref().is_some_and(|binding|
                binding.sys_review == Some(SysReview::Formatted(FormattedOutput::PrintF))))
                && matches!(
                    checked_entry(program, op),
                    Some((
                        SysReview::Formatted(FormattedOutput::PrintF),
                        crate::runtime::Runtime::Standalone,
                        _
                    ))
                )
        })
}

pub(in crate::mir6502) fn formatted_return_writes(
    program: &MirProgram,
    caller: &MirRoutine,
    site: MirSite,
    call: &MirOp,
    origin: Option<u16>,
    known: &MirKnownCalleeSummaries,
) -> Option<MirKnownMemoryWrites> {
    // These wrappers can issue another transfer after a status check. An
    // exiting error path cannot change the next transfer or the format cursor.
    if !super::super::error::fixed_default_call(call) {
        return None;
    }
    let (SysReview::Formatted(format), _, _) = checked_entry(program, call)? else {
        return None;
    };
    let origin = origin?;
    let mut scratch: Vec<_> = std::iter::once(0x11).chain(0xa0..=0xa6).collect();
    let workspace: &[_] = match format {
        FormattedOutput::PrintH => &[(0x05c0, 0x05cf)],
        FormattedOutput::PrintF => {
            let literal = super::super::buffers::literal_counted_argument(
                program, caller, site, call, 0, known,
            )?;
            let MirOp::Call { args, .. } = call else {
                return None;
            };
            let bytes: usize = args
                .iter()
                .map(|a| usize::from(crate::mir6502::abi::action_arg_width_bytes(a.width)))
                .sum();
            let supplied_words = bytes.checked_div(2)?.checked_sub(1)?;
            if literal.len() == 255 || !bounded_hex_format(literal, supplied_words) {
                return None;
            }
            scratch.extend([0x8a, 0x8b, 0xc0, 0xc1, 0xc2]);
            &[(0x05c0, 0x05cf), (0x05f0, 0x05fd)]
        }
    };
    workspace
        .iter()
        .all(|&(_, end)| end < origin)
        .then(|| cio_footprint(scratch, workspace, vec![]))
}

fn bounded_hex_format(payload: &[u8], supplied_words: usize) -> bool {
    let mut bytes = payload.iter();
    let mut words = 0;
    while let Some(&byte) = bytes.next() {
        if byte != b'%' {
            continue;
        }
        match bytes.next() {
            Some(b'H') => words += 1,
            Some(b'E' | b'%') => {}
            _ => return false,
        }
    }
    words <= supplied_words
}
