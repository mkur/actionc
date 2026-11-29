//! Bounded buffer and seek footprints at selected SYS CIO call sites.
use super::cio::{checked_entry, cio_footprint};
use super::*;
use crate::callee6502::sys_cio::{
    CioBuffer, CioPosition, FilenameBuffer, InputDestination, InputMaximum,
};
use crate::mir6502::analysis::known_callees::{MirKnownCalleeSummaries, MirKnownMemoryWrites};

pub(in crate::mir6502) fn file_return_writes(
    program: &MirProgram,
    caller: &MirRoutine,
    site: MirSite,
    call: &MirOp,
    origin: Option<u16>,
    known: &MirKnownCalleeSummaries,
) -> Option<MirKnownMemoryWrites> {
    if !super::super::error::fixed_default_call(call) {
        return None;
    }
    let (SysReview::Cio(kind), runtime, params) = checked_entry(program, call)? else {
        return None;
    };
    let transfer = kind.transfer(runtime);
    let origin = origin?;
    let offset =
        |argument: u8| crate::mir6502::abi::parameter_bytes(params.get(..usize::from(argument))?);
    let staged =
        std::cell::LazyCell::new(|| super::super::buffers::argument_values(program, caller));
    let values = || staged.as_ref().map(|values| (values, site));
    let byte = |argument| {
        super::super::buffers::argument_byte_value(
            program,
            call,
            offset(argument)?,
            MirWidth::Byte,
            values(),
        )
    };
    let word =
        |argument| super::super::buffers::argument_word(program, call, offset(argument)?, values());
    let literal = |argument: u8| {
        super::super::buffers::literal_counted_argument(
            program,
            caller,
            site,
            call,
            usize::from(argument),
            known,
        )
    };
    let mut workspace = vec![(0x05c0, 0x05cf)];
    match transfer.buffer {
        CioBuffer::FilenameCopy {
            argument,
            destination,
        } => {
            let name = literal(argument)?;
            if name.len() == 255 || byte(0)? >= 8 {
                return None;
            }
            let start = match destination {
                FilenameBuffer::Fixed(start) => start,
                FilenameBuffer::PointerCell(cell) => {
                    let (values, site) = values()?;
                    super::super::buffers::fixed_pointer_at(values, site, cell)?
                }
            };
            let end = start.checked_add(name.len() as u16 + 1)?;
            if start < 0x0500 || end >= 0x05c0 {
                return None;
            }
            workspace.push((start, end));
        }
        CioBuffer::CountedString { argument } => {
            // The reviewed XIOstr tests the zero length before dispatch.
            if !literal(argument)?.is_empty() {
                return None;
            }
        }
        CioBuffer::RecordInput {
            destination: InputDestination::Argument(argument),
            maximum,
        } => {
            let cap = match maximum {
                InputMaximum::DestinationHeader => 255,
                InputMaximum::Fixed(n) => n,
                InputMaximum::Argument(index) => byte(index).unwrap_or(255),
            };
            workspace.push(data_range(word(argument)?, u16::from(cap) + 1, origin)?);
        }
        CioBuffer::NoTransfer => match transfer.position? {
            CioPosition::Set { .. } => {}
            CioPosition::ReadBack {
                sector_pointer,
                offset_pointer,
            } => {
                workspace.push(data_range(word(sector_pointer)?, 2, origin)?);
                workspace.push(data_range(word(offset_pointer)?, 1, origin)?);
            }
        },
        _ => return None,
    }
    let scratch = std::iter::once(0x11).chain(transfer.scratch.iter().copied());
    workspace
        .iter()
        .all(|&(_, end)| end < origin)
        .then(|| cio_footprint(scratch, &workspace, vec![]))
}

/// A numeric buffer below the image cannot overwrite the stack, generated
/// code, runtime zero page, or the argument carriers used by the wrapper.
fn data_range(start: u16, bytes: u16, origin: u16) -> Option<(u16, u16)> {
    let end = start.checked_add(bytes.checked_sub(1)?)?;
    (start >= 0x0600 && end < origin.min(0x8000)).then_some((start, end))
}
