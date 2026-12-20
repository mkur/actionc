//! Normal-return facts for reviewed graphics sequences that dispatch CIO.
use super::cio::{checked_entry, cio_footprint};
use super::*;
use crate::callee6502::sys_graphics::GraphicsRoutine;
use crate::mir6502::analysis::known_callees::MirKnownMemoryWrites;
use crate::runtime::Runtime;

/// Stock E:/S: display allocation after a successful screen open, in any mode.
/// The application limit is inclusive and the RAM ceiling is page-aligned
/// and exclusive. The updated free-memory boundary is below the screen base.
/// A consumer must establish that the call uses the stock display handlers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::mir6502) struct DisplayAllocation {
    pub floor_word: u8,
    pub ceiling_page: u8,
    pub base_word: u16,
    pub free_limit_word: u16,
}

pub(super) const DISPLAY_ALLOCATION: DisplayAllocation = DisplayAllocation {
    floor_word: 0x0e,       // APPMHI
    ceiling_page: 0x6a,     // RAMTOP
    base_word: 0x0058,      // SAVMSC
    free_limit_word: 0x02e5, // MEMTOP
};

pub(in crate::mir6502) struct GraphicsReturn {
    routine: GraphicsRoutine,
    runtime: Runtime,
    pub stock_display: Option<DisplayAllocation>,
}

pub(in crate::mir6502) fn graphics_normal_return(
    program: &MirProgram,
    call: &MirOp,
) -> Option<GraphicsReturn> {
    if !super::super::error::fixed_default_call(call) {
        return None;
    }
    let (SysReview::Graphics(routine), runtime, _) = checked_entry(program, call)? else {
        return None;
    };
    Some(GraphicsReturn {
        routine,
        runtime,
        stock_display: (routine == GraphicsRoutine::Graphics).then_some(DISPLAY_ALLOCATION),
    })
}

const CIO_WORKSPACE: (u16, u16) = (0x05c0, 0x05cf);
const FILENAME_PAGE: (u16, u16) = (0x0500, 0x05ff);

/// The reviewed Graphics wrapper closes and opens E: and S: through CIO.
/// For either mode path the stock display allocation is outside the vector.
/// This checks the wrapper before status dispatch. The caller must handle
/// the error path separately, without assuming a fixed-default return summary.
pub(in crate::mir6502::runtime_contracts) fn graphics_preserves_vector(
    program: &MirProgram,
    call: &MirOp,
    runtime: Runtime,
    origin: u16,
) -> bool {
    matches!(checked_entry(program, call),
        Some((SysReview::Graphics(GraphicsRoutine::Graphics), selected, _)) if selected == runtime)
        && CIO_WORKSPACE.1 < origin
        && (runtime != Runtime::Standalone || FILENAME_PAGE.1 < origin)
}

pub(in crate::mir6502) fn graphics_return_writes(
    program: &MirProgram,
    call: &MirOp,
    origin: Option<u16>,
) -> Option<MirKnownMemoryWrites> {
    let graphics = graphics_normal_return(program, call)?;
    let origin = origin?;
    let mut workspace = vec![CIO_WORKSPACE];
    if let Some(display) = graphics.stock_display {
        workspace.extend([
            (display.base_word, display.base_word + 1),
            (display.free_limit_word, display.free_limit_word + 1),
        ]);
    }
    let scratch: &[u8] = match graphics.routine {
        GraphicsRoutine::Locate => {
            workspace.extend([(0x54, 0x56), (0x5a, 0x5c)]);
            &[0xa0, 0xa4]
        }
        GraphicsRoutine::DrawTo | GraphicsRoutine::Fill => {
            workspace.extend([(0x54, 0x56), (0x02fb, 0x02fb)]);
            &[0xa3, 0xa4, 0xa5, 0xa6]
        }
        GraphicsRoutine::Graphics => {
            if graphics.runtime == Runtime::Standalone {
                // The linked public Open copies the device name in an
                // indexed page. The cartridge takes the internal ROM path.
                workspace.push(FILENAME_PAGE);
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
