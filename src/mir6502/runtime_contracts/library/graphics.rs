//! Returning footprints for reviewed graphics sequences that dispatch CIO.
use super::cio::{checked_entry, cio_footprint};
use super::*;
use crate::callee6502::sys_graphics::GraphicsRoutine;
use crate::mir6502::analysis::known_callees::MirKnownMemoryWrites;
use crate::runtime::Runtime;

pub(in crate::mir6502) fn graphics_return_writes(
    program: &MirProgram,
    call: &MirOp,
    origin: Option<u16>,
) -> Option<MirKnownMemoryWrites> {
    if !super::super::error::fixed_default_call(call) {
        return None;
    }
    let (SysReview::Graphics(graphics), runtime, _) = checked_entry(program, call)? else {
        return None;
    };
    let origin = origin?;
    let mut workspace = vec![(0x05c0, 0x05cf)];
    let scratch: &[u8] = match graphics {
        GraphicsRoutine::Locate => {
            workspace.extend([(0x54, 0x56), (0x5a, 0x5c)]);
            &[0xa0, 0xa4]
        }
        GraphicsRoutine::DrawTo | GraphicsRoutine::Fill => {
            workspace.extend([(0x54, 0x56), (0x02fb, 0x02fb)]);
            &[0xa3, 0xa4, 0xa5, 0xa6]
        }
        GraphicsRoutine::Graphics => {
            if runtime == Runtime::Standalone {
                // The linked public Open copies the device name in an
                // indexed page. The cartridge takes the internal ROM path.
                workspace.push((0x0500, 0x05ff));
            }
            &[0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6]
        }
        _ => return None,
    };
    workspace
        .iter()
        .all(|&(_, end)| end < origin)
        .then(|| cio_footprint(std::iter::once(0x11).chain(scratch.iter().copied()), &workspace, vec![]))
}
