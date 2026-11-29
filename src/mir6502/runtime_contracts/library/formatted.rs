//! Returning effects for reviewed numeric and formatted CIO output.
use super::cio::{checked_entry, cio_footprint};
use super::*;
use crate::callee6502::{
    sys_cio::CioRoutine, sys_decimal::FORMAT_WORKSPACE, sys_formatted::FormattedOutput,
};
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
    let (review, runtime, _) = checked_entry(program, call)?;
    if let SysReview::Cio(kind @ CioRoutine::NumericPrint(_)) = review {
        let mut workspace = FORMAT_WORKSPACE.to_vec();
        workspace.push((0x05c0, 0x05cf));
        if workspace.iter().any(|&(_, end)| end >= origin.unwrap_or(0)) {
            return None;
        }
        let transfer = kind.transfer(runtime);
        let scratch = std::iter::once(0x11).chain(transfer.scratch.iter().copied());
        return Some(cio_footprint(scratch, &workspace, vec![]));
    }
    let SysReview::Formatted(format) = review else {
        return None;
    };
    let origin = origin?;
    let mut scratch: Vec<_> = std::iter::once(0x11).chain(0xa0..=0xa6).collect();
    let mut workspace = vec![(0x05c0, 0x05cf)];
    if format == FormattedOutput::PrintF {
        let literal = super::super::buffers::literal_counted_argument(
            program, caller, site, call, 0, known,
        )?;
        let MirOp::Call { args, .. } = call else {
            return None;
        };
        let bytes: u16 = args
            .iter()
            .map(|a| u16::from(crate::mir6502::abi::action_arg_width_bytes(a.width)))
            .sum();
        let values = std::cell::LazyCell::new(|| super::super::buffers::argument_values(program, caller));
        let bounded_string = |offset| {
            super::super::buffers::literal_counted_argument(program, caller, site, call, offset, known).is_some()
                || super::super::buffers::argument_word(
                    program, call, offset, values.as_ref().map(|v| (v, site)),
                ).is_some_and(|start| {
                    start >= 0x0600 && start.checked_add(255).is_some_and(|end| end < origin.min(0x8000))
                })
        };
        let decimal = format_uses_decimal(literal, bytes, bounded_string)?;
        if decimal {
            workspace.extend(FORMAT_WORKSPACE);
        }
        scratch.extend([0x8a, 0x8b, 0xc0, 0xc1, 0xc2]);
        workspace.push((0x05f0, 0x05fd));
    }
    workspace
        .iter()
        .all(|&(_, end)| end < origin)
        .then(|| cio_footprint(scratch, &workspace, vec![]))
}

/// PF2 advances the argument cursor by one word per conversion, except for
/// the two directives handled before it loads the next argument.
fn format_uses_decimal(
    payload: &[u8],
    supplied_bytes: u16,
    bounded_string: impl Fn(u16) -> bool,
) -> Option<bool> {
    if payload.len() == 255 {
        return None;
    }
    let mut bytes = payload.iter();
    let mut offset = 2;
    let mut decimal = false;
    while let Some(&byte) = bytes.next() {
        if byte != b'%' {
            continue;
        }
        let directive = *bytes.next()?;
        if matches!(directive, b'E' | b'%') {
            continue;
        }
        if offset + 2 > supplied_bytes {
            return None;
        }
        match directive {
            b'C' | b'H' => {}
            b'I' | b'U' => decimal = true,
            // The conservative FPP window overlaps the argument staging
            // page. A string pointer fetched afterwards is unproven.
            b'S' if !decimal && bounded_string(offset) => {}
            _ => return None,
        }
        offset += 2;
    }
    Some(decimal)
}
