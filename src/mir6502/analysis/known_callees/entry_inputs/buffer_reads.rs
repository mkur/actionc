//! Incoming ZP contents possibly observed through a reviewed pointer.
//! These are placement conflicts, independent of the actual machine inputs.
//! Keep an unresolved read compact through native wrappers.
use super::*;
use crate::analysis::dataflow::{DataflowDirection, DataflowProblem, solve_dataflow};
use crate::mir6502::ir::MirBlockId;
use native_writes::ReviewedBuffer;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct BufferReads([u64; 4]);

impl BufferReads {
    pub(super) fn from_buffer(buffer: Option<ReviewedBuffer>) -> Self {
        match buffer {
            Some(ReviewedBuffer::Ordinary(_)) => Self::default(),
            Some(ReviewedBuffer::Physical { start, bytes }) => {
                let mut reads = Self::default();
                for offset in 0..bytes {
                    if let Ok(slot) = u8::try_from(start.wrapping_add(offset)) {
                        *reads.word(slot) |= 1 << (slot % 64);
                    }
                }
                reads
            }
            None => Self([u64::MAX; 4]),
        }
    }

    fn word(&mut self, slot: u8) -> &mut u64 {
        &mut self.0[usize::from(slot / 64)]
    }

    pub(in crate::mir6502) fn bytes(self) -> impl Iterator<Item = u8> {
        self.0.into_iter().enumerate().flat_map(|(i, mut bits)| {
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let slot = i as u8 * 64 + bits.trailing_zeros() as u8;
                bits &= bits - 1;
                Some(slot)
            })
        })
    }
}

/// Apply the same guaranteed definitions as the ABI entry analysis. An
/// operation can observe a byte before it defines that byte at fallthrough.
pub(super) fn at_entry(
    cfg: &MirCfg,
    transfers: &BTreeMap<MirBlockId, MirHomeBlockTransfers>,
    sites: &BTreeMap<(MirBlockId, usize), BufferReads>,
) -> Option<BufferReads> {
    if sites.is_empty() {
        return Some(BufferReads::default());
    }
    let proof = solve_dataflow(cfg, &Observations { transfers, sites });
    proof.in_state(cfg.entry()?).copied()
}

struct Observations<'a> {
    transfers: &'a BTreeMap<MirBlockId, MirHomeBlockTransfers>,
    sites: &'a BTreeMap<(MirBlockId, usize), BufferReads>,
}

impl DataflowProblem<MirCfg> for Observations<'_> {
    type State = BufferReads;
    fn direction(&self) -> DataflowDirection {
        DataflowDirection::Backward
    }
    fn bottom(&self) -> Self::State {
        BufferReads::default()
    }
    fn boundary(&self, _: MirBlockId) -> Option<Self::State> {
        None
    }

    fn join(&self, into: &mut Self::State, other: &Self::State) {
        for (word, added) in into.0.iter_mut().zip(other.0) {
            *word |= added;
        }
    }

    fn transfer(&self, block: MirBlockId, after: &Self::State) -> Self::State {
        let mut reads = *after;
        let transfers = &self.transfers[&block];
        for (index, op) in transfers.ops.iter().enumerate().rev() {
            for home in &op.writes {
                if let MirHomeByte::FixedZeroPage(slot) = home {
                    *reads.word(slot.0) &= !(1 << (slot.0 % 64));
                }
            }
            if let Some(added) = self.sites.get(&(block, index)) {
                self.join(&mut reads, added);
            }
        }
        reads
    }
}
