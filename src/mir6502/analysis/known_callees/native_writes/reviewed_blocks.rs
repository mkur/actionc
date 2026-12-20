//! Project authenticated inline operands and buffer claims for source-home analysis.
use super::*;
use crate::mir6502::analysis::effects::MirMemoryRange;

pub(super) fn reviewed_direct_writes(
    program: &MirProgram,
    routine: &MirRoutine,
    review: &block_reviews::ReviewedBlock,
) -> Option<Vec<MirMem>> {
    let mut writes = BTreeSet::new();
    for range in block_reviews::direct_ranges(program, routine, &review.direct.writes)? {
        if let Some(address) = fixed_storage_address(program, &range.base)
            && crate::callee6502::sys_cio::accesses_bank_controls(address, range.bytes)
        {
            return None;
        }
        for byte in 0..range.bytes {
            writes.insert(block_reviews::range_byte(program, &range, byte));
        }
    }
    Some(writes.into_iter().collect())
}

/// Keep the reason for disjointness until the consumer selects its query.
/// Only a proven in-bounds relocation identifies ordinary image storage.
/// A pointer loaded from an arbitrary mutable word can still name raw ZP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::mir6502::analysis::known_callees) enum ReviewedBuffer {
    Ordinary(MirMemoryRange),
    Physical { start: u16, bytes: u16 },
}

impl ReviewedBuffer {
    fn range(self) -> MirMemoryRange {
        match self {
            Self::Ordinary(range) => range,
            Self::Physical { start, bytes } => MirMemoryRange { base: absolute_mem(start), bytes },
        }
    }
}

pub(in crate::mir6502::analysis::known_callees) fn reviewed_buffer_range(
    program: &MirProgram,
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    site: MirSite,
    review: &block_reviews::ReviewedBlock,
    direction: usize,
) -> Option<MirMemoryRange> {
    reviewed_buffer(program, routine, known, site, review, direction).map(ReviewedBuffer::range)
}

/// Project the same pointer and signed-off extent for incoming observations,
/// numeric layout exclusions and returning writes. None leaves the effect open.
pub(in crate::mir6502::analysis::known_callees) fn reviewed_buffer(
    program: &MirProgram,
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    site: MirSite,
    review: &block_reviews::ReviewedBlock,
    direction: usize,
) -> Option<ReviewedBuffer> {
    let source = review.buffers[direction].as_ref()?;
    let direct = reviewed_direct_writes(program, routine, review)?;
    if direct
        .iter()
        .any(|m| fixed_storage_address(program, m).is_some_and(|a| a >= 0x100))
    {
        // A fixed write into image RAM could change the inline pointer cell.
        return None;
    }
    let project = |(cell, bytes): &(MirMem, u16)| {
        let high = offset_mem(cell, 1);
        if direct.contains(cell) || direct.contains(&high) {
            return None;
        }
        let bytes = *bytes;
        match paired_origin(
            TracePurpose::ReviewedBuffer,
            program,
            routine,
            known,
            site,
            [Lane::Cell(cell.clone()), Lane::Cell(high)],
            0,
            bytes,
        )? {
            Base::Numeric(start) => Some(ReviewedBuffer::Physical { start, bytes }),
            Base::Image(base) => Some(ReviewedBuffer::Ordinary(MirMemoryRange { base, bytes })),
            Base::Formal(_) | Base::Object => None,
        }
    };
    let buffer = project(source)?;
    if let ReviewedBuffer::Physical { start, bytes } = &buffer
        && crate::callee6502::sys_cio::accesses_bank_controls(*start, *bytes)
    {
        return None;
    }
    // A write can redirect subsequent reads as well as later writes.
    if let Some(destination) = &review.buffers[1] {
        let other;
        let target = if destination == source { &buffer } else {
            other = project(destination)?;
            &other
        };
        let redirects = match target {
            ReviewedBuffer::Physical { start, bytes } => reviewed_write_may_redirect(review, *start, *bytes),
            ReviewedBuffer::Ordinary(range) => (0..range.bytes).any(|i| {
                let mem = offset_mem(&range.base, i);
                review.buffers.iter().flatten().any(|(cell, _)|
                    mem == *cell || mem == offset_mem(cell, 1))
            }),
        };
        if redirects { return None; }
    }
    Some(buffer)
}

pub(super) fn reviewed_write_may_redirect(
    review: &block_reviews::ReviewedBlock,
    start: u16,
    bytes: u16,
) -> bool {
    let contains = |byte: u16| byte.wrapping_sub(start) < bytes;
    review.carrier.is_none_or(|carrier| {
        [carrier, carrier.wrapping_add(1)]
            .into_iter()
            .any(|byte| contains(u16::from(byte)))
    }) || (0x100..0x200).any(contains)
        || crate::callee6502::sys_cio::accesses_bank_controls(start, bytes)
}

pub(in crate::mir6502::analysis::known_callees) fn reviewed_block_writes(
    program: &MirProgram,
    routine: &MirRoutine,
    known: &MirKnownCalleeSummaries,
    site: MirSite,
    review: &block_reviews::ReviewedBlock,
) -> Option<MirKnownMemoryWrites> {
    if !review.direct.inline_bytes.is_empty() {
        return patched_call_writes(program, routine, &known.fixed_storage, review);
    }
    let fixed = reviewed_direct_writes(program, routine, review)?;
    if review.buffers[1].is_none() {
        return Some(MirKnownMemoryWrites::Exact(fixed));
    }
    match reviewed_buffer(program, routine, known, site, review, 1)? {
        ReviewedBuffer::Physical { start, bytes } => Some(MirKnownMemoryWrites::Pointee {
            fixed,
            numeric: vec![(start, bytes)],
            formals: BTreeSet::new(),
            ordinary: false,
            caller_dependent: false,
            opaque_preserves: None,
        }),
        ReviewedBuffer::Ordinary(range) => {
            let mut writes = MirKnownMemoryWrites::Exact(fixed);
            for byte in 0..range.bytes {
                writes.record(block_reviews::range_byte(program, &range, byte));
            }
            Some(writes)
        }
    }
}

fn patched_call_writes(
    program: &MirProgram,
    routine: &MirRoutine,
    storage: &MirFixedStorage,
    review: &block_reviews::ReviewedBlock,
) -> Option<MirKnownMemoryWrites> {
    if !storage.image_above_zp() {
        return None;
    }
    let mut fixed = Vec::new();
    let mut numeric = Vec::new();
    for range in block_reviews::direct_ranges(program, routine, &review.direct.writes)? {
        if let Some(start) = storage.address(&range.base) {
            let last = start.checked_add(range.bytes.checked_sub(1)?)?;
            if storage.image_may_include(last)
                || (start < 0x200 && last >= 0x100)
                || crate::callee6502::sys_cio::accesses_bank_controls(start, range.bytes)
            {
                return None;
            }
            numeric.push((start, range.bytes));
        } else {
            fixed.extend((0..range.bytes).map(|byte| offset_mem(&range.base, byte)));
        }
    }
    // The operand bytes are in this block's code and are tracked during
    // layout replay. Only the private ZP query can use this summary.
    Some(MirKnownMemoryWrites::Pointee {
        fixed,
        numeric,
        formals: BTreeSet::new(),
        ordinary: true,
        caller_dependent: false,
        opaque_preserves: None,
    })
}
