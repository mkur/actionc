//! Concrete writer inputs. Opcodes include the selected addressing mode.
//! Locations in the patch, label and reference tables are payload offsets,
//! independent of the number of records (a zero-fill run uses one record).
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Form {
    Opcode(u8),
    Byte(u8),
    Word(u16),
    Zeroes(u16),
    Reference(CodegenRelocationKind),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Forms {
    pub cursor: usize,
    pub items: Vec<Form>,
}

impl Forms {
    #[inline]
    pub fn push(&mut self, form: Form) {
        self.cursor += match form {
            Form::Opcode(_) | Form::Byte(_) => 1,
            Form::Word(_) => 2,
            Form::Zeroes(n) => usize::from(n),
            Form::Reference(kind) => usize::from(kind.width()),
        };
        self.items.push(form);
    }
}

impl Emitter {
    pub(crate) fn planning(origin: u16) -> Self {
        Self {
            forms: Some(Box::default()),
            ..Self::with_origin(origin)
        }
    }

    fn mismatch() -> Vec<Diagnostic> {
        vec![Diagnostic::new(
            Span::new(0, 0),
            "internal error: planned form length or relocation disagrees with writer",
        )]
    }

    pub(super) fn write_forms(&mut self) -> Result<(), Vec<Diagnostic>> {
        let Some(forms) = self.forms.take() else {
            return Ok(());
        };
        self.bytes.reserve_exact(forms.cursor);
        let mut references = self.resolved_references.iter();
        for form in forms.items {
            match form {
                Form::Opcode(v) | Form::Byte(v) => self.bytes.push(v),
                Form::Word(v) => self.bytes.extend(v.to_le_bytes()),
                Form::Zeroes(n) => self.bytes.resize(self.bytes.len() + usize::from(n), 0),
                Form::Reference(kind) => {
                    let r = references.next().ok_or_else(Self::mismatch)?;
                    if r.value_offset != self.bytes.len() || r.kind != kind {
                        return Err(Self::mismatch());
                    }
                    self.bytes
                        .resize(self.bytes.len() + usize::from(kind.width()), 0);
                    r.encode(&mut self.bytes[r.value_offset..])
                        .map_err(|_| Self::mismatch())?;
                }
            }
        }
        if self.bytes.len() != forms.cursor || references.next().is_some() {
            return Err(Self::mismatch());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_operands_keep_order_and_width_without_writing() {
        let sequence = |mut e: Emitter| {
            e.emit_php();
            e.emit_lda_abs_x(0x33ff);
            e.emit_pha();
            e.emit_clc();
            e.emit_adc_imm(9);
            e.emit_rol_a();
            e.emit_sta_indirect_indexed_y(IndirectIndexedY::new(ZeroPage::new(0xa0)));
            e.emit_pla();
            e.emit_plp();
            e.emit_zeroes(13);
            e.emit_u16_le(0x10ff);
            e
        };
        let plan = sequence(Emitter::planning(0x3000));
        let ordinary = sequence(Emitter::with_origin(0x3000));
        assert!(plan.bytes.is_empty());
        assert_eq!(plan.position(), ordinary.position());
        assert_eq!(plan.finish().unwrap(), ordinary.finish().unwrap());
    }
}
