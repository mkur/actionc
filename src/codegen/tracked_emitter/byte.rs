//! Byte instruction selection shared with MIR6502 sizing. Only choose() consults
//! tracked facts. write() always encodes exactly the selected instruction.
use super::{Absolute, Emitter, NativeProcessorState, direct_zero_page};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    ZeroPage(u8),
    Absolute(Absolute),
}

impl From<Absolute> for Access {
    fn from(a: Absolute) -> Self {
        if !a.is_output_relative()
            && let Some(zp) = direct_zero_page(a.address())
        {
            Self::ZeroPage(zp.address())
        } else {
            Self::Absolute(a)
        }
    }
}

impl Access {
    fn address(self) -> u16 {
        match self {
            Self::ZeroPage(a) => u16::from(a),
            Self::Absolute(a) => a.address(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Byte {
    LdaImm(u8),
    LdxImm(u8),
    LdyImm(u8),
    Lda(Access),
    Ldx(Access),
    Sta(Access),
    Stx(Access),
    Tax,
    Iny,
    Dey,
    Omit,
}

impl Byte {
    #[inline]
    pub(super) fn choose(self, state: &mut NativeProcessorState) -> Self {
        match self {
            Self::LdaImm(v) => state.load_a_immediate(v),
            Self::LdxImm(v) => state.load_x_immediate(v),
            Self::LdyImm(v) => {
                if state.can_skip_load_y_immediate(v) {
                    return Self::Omit;
                }
                if let Some(y) = state.y_immediate() {
                    if y.wrapping_add(1) == v {
                        return Self::Iny.choose(state);
                    }
                    if y.wrapping_sub(1) == v {
                        return Self::Dey.choose(state);
                    }
                }
                state.load_y_immediate(v);
            }
            // Fixed addresses may be hardware or ROM. Only ordinary image
            // storage can justify suppressing a real memory access.
            Self::Lda(Access::Absolute(a)) if !a.is_output_relative() => state.load_a_unknown(),
            Self::Lda(a) => {
                if matches!(a, Access::Absolute(_))
                    && state.can_skip_load_a_memory(a.address())
                    && state.flags_match_a_value()
                {
                    return Self::Omit;
                }
                state.load_a_memory(a.address());
            }
            Self::Ldx(a) => state.load_x_memory(a.address()),
            Self::Sta(a) => state.store_a_memory(a.address()),
            Self::Stx(a) => state.store_x_memory(a.address()),
            Self::Tax => state.transfer_a_to_x(),
            Self::Iny => state.increment_y(),
            Self::Dey => state.decrement_y(),
            Self::Omit => {}
        }
        self
    }

    #[inline]
    pub(crate) fn write(self, out: &mut Emitter) {
        use Access::*;
        match self {
            Self::LdaImm(v) => out.emit_lda_imm(v),
            Self::LdxImm(v) => out.emit_ldx_imm(v),
            Self::LdyImm(v) => out.emit_ldy_imm(v),
            Self::Lda(Absolute(a)) => out.emit_lda_absolute(a),
            Self::Lda(ZeroPage(a)) => out.emit_lda_zero_page(super::ZeroPage::new(a)),
            Self::Ldx(Absolute(a)) => out.emit_ldx_absolute(a),
            Self::Ldx(ZeroPage(a)) => out.emit_ldx_zero_page(super::ZeroPage::new(a)),
            Self::Sta(Absolute(a)) => out.emit_sta_absolute(a),
            Self::Sta(ZeroPage(a)) => out.emit_sta_zero_page(super::ZeroPage::new(a)),
            Self::Stx(Absolute(a)) => out.emit_stx_absolute(a),
            Self::Stx(ZeroPage(a)) => out.emit_stx_zero_page(super::ZeroPage::new(a)),
            Self::Tax => out.emit_tax(),
            Self::Iny => out.emit_iny(),
            Self::Dey => out.emit_dey(),
            Self::Omit => {}
        }
    }
}

/// Fresh at every bound block label, just like TrackedEmitter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FormState(pub(super) NativeProcessorState);

impl FormState {
    pub(crate) fn select(&mut self, op: Byte) -> Byte {
        op.choose(&mut self.0)
    }

    #[cfg(test)]
    pub(crate) fn matches(&self, emitter: &super::TrackedEmitter) -> bool {
        self.0 == emitter.state
    }
}
