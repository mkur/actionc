//! Check *all* potential readers of each changed lane, including callers.
//! A fresh definition must reach a read on every path without crossing a
//! call. Consequently a removed argument setup cannot kill another edit.
use super::*;
use crate::mir6502::runtime_contracts as rt;

type Proof = Result<(), &'static str>;
pub(super) struct Scratch<'a> {
    program: &'a MirProgram,
    byte: Proof,
    word: Proof,
}
const BYTE_LANES: &[u16] = &[0x82, 0x83, 0x84, 0x86, 0x87];
const EXTRA: &[u16] = &[0x85, 0xc0, 0xc1, 0xc2, 0xc6, 0xc7, 0xd3];

// This proof also runs when the last multiply has disappeared.
pub(in crate::mir6502) fn prove_product(reads: &RowReads<'_>, word: bool) -> Proof {
    reads.prove_lanes(BYTE_LANES)?;
    if word {
        reads.prove_lanes(EXTRA)?;
    }
    Ok(())
}

impl<'a> Scratch<'a> {
    pub fn new(reads: &RowReads<'a>) -> Self {
        let program = reads.program;
        let byte = reads.prove_lanes(BYTE_LANES);
        let word = byte.and_then(|_| reads.prove_lanes(EXTRA));
        Self {
            program,
            byte,
            word,
        }
    }

    pub fn check(&self, before: &[MirOp]) -> Proof {
        let Some(op @ MirOp::RuntimeHelper { helper, .. }) = before.last() else {
            return Err("no-helper");
        };
        let binding = rt::selected_helper(self.program, *helper).ok_or("binding")?;
        rt::helper_invocation(self.program, op).ok_or("invocation")?;
        match (helper, &binding.target) {
            (MirRuntimeHelper::MulByte, MirRuntimeHelperTarget::Routine(_)) => self.byte,
            (
                MirRuntimeHelper::Mul,
                MirRuntimeHelperTarget::Routine(_) | MirRuntimeHelperTarget::KnownAbsolute(_),
            ) => self.word,
            _ => Err("other-helper"),
        }
    }
}
