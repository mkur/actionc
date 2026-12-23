//! Check *all* potential readers of each changed lane, including callers.
//! A fresh definition must reach a read on every path without crossing a
//! call. Consequently a removed argument setup cannot kill another edit.
use super::*;
use crate::mir6502::{analysis::effects::classify_op, runtime_contracts as rt};

type Proof = Result<(), &'static str>;
pub(super) struct Scratch<'a> {
    program: &'a MirProgram,
    byte: Proof,
    word: Proof,
}
const BYTE_LANES: &[u16] = &[0x82, 0x83, 0x84, 0x86, 0x87];
const EXTRA: &[u16] = &[0x85, 0xc0, 0xc1, 0xc2, 0xc6, 0xc7, 0xd3];

impl<'a> Scratch<'a> {
    pub fn new(reads: &RowReads<'a>) -> Self {
        let program = reads.program;
        let prove = |lanes: &[u16]| -> Proof {
            let bodies = rt::observations::arithmetic_bodies(program).ok_or("unbound-provider")?;
            for r in &program.routines {
                if bodies.contains(&r.id) {
                    continue;
                }
                for op in r.blocks.iter().flat_map(|b| &b.ops) {
                    match op {
                        MirOp::MachineBlock { .. } => return Err("opaque-machine"),
                        MirOp::RuntimeHelper { .. } => {
                            rt::helper_invocation(program, op).ok_or("unbound-helper")?;
                        }
                        MirOp::Call {
                            target: MirCallTarget::Routine(_),
                            abi,
                            ..
                        } if abi.library.is_none() => {}
                        MirOp::SArgsCapture { .. } | MirOp::Call { .. } => {
                            rt::invocation(program, r, op).ok_or("opaque-call")?;
                        }
                        _ => {}
                    }
                    // Ordinary temporary reads are normally covered by local
                    // liveness. Here a caller can have one live across a call.
                    for x in classify_op(op).memory.direct_reads {
                        if matches!(x.base, MirMem::ZeroPage(_) | MirMem::Spill { .. })
                            && reads
                                .memory
                                .address(r.id, &x.base)
                                .is_none_or(|a| lanes.iter().any(|b| b.wrapping_sub(a) < x.bytes))
                        {
                            return Err("temporary");
                        }
                    }
                }
            }
            for &a in lanes {
                reads.arithmetic_lane(a, &bodies)?;
            }
            Ok(())
        };
        let byte = prove(BYTE_LANES);
        let word = byte.and_then(|_| prove(EXTRA));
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
