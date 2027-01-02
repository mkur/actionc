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
        self.cursor += form.width();
        self.items.push(form);
    }
}

impl Form {
    fn width(self) -> usize {
        match self {
            Form::Opcode(_) | Form::Byte(_) => 1,
            Form::Word(_) => 2,
            Form::Zeroes(n) => usize::from(n),
            Form::Reference(kind) => usize::from(kind.width()),
        }
    }
}

impl Emitter {
    pub(crate) fn planning(origin: u16) -> Self {
        Self {
            forms: Some(Box::default()),
            ..Self::with_origin(origin)
        }
    }

    pub(crate) fn depends_on_deferred(&self, first: u16) -> bool {
        self.resolved_references
            .iter()
            .any(|r| r.target_address >= first)
    }

    /// A block is selected relative to its own label. Moving it changes
    /// location offsets, never resolved storage addresses or signed addends.
    pub(crate) fn append_forms(&mut self, mut block: Self) -> Result<(), Diagnostic> {
        let base = self.position();
        let local = block.forms.take().expect("selected block");
        let all = self.forms.as_mut().expect("selected program");
        all.cursor += local.cursor;
        all.items.extend(local.items);
        for (label, offset) in block.labels {
            self.bind_label_at_position(label, base + offset, Span::new(0, 0))?;
        }
        for mut r in block.additional.relocations {
            if let LoadLocation::Primary(offset) = &mut r.site {
                *offset = u16::try_from(base + usize::from(*offset)).map_err(|_| Diagnostic::new(Span::new(0,0), "fixed reference outside the primary segment"))?;
            }
            self.additional.relocations.push(r);
        }
        self.patches.extend(block.patches.into_iter().map(|mut p| {
            p.offset += base;
            p
        }));
        self.resolved_references
            .extend(block.resolved_references.into_iter().map(|mut r| {
                r.value_offset += base;
                r
            }));
        self.jsr_instruction_offsets
            .extend(block.jsr_instruction_offsets.into_iter().map(|i| i + base));
        Ok(())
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

/// Random access for path proofs. Only the addressed operand is resolved,
/// and looking at a branch does not materialize any other instruction.
pub(crate) struct FormReader {
    origin: u16,
    len: usize,
    items: Vec<(usize, Form)>,
    fixups: Vec<CodegenRelocation>,
}

impl Emitter {
    pub(crate) fn reader(mut self) -> Result<FormReader, Vec<Diagnostic>> {
        let fixups = self.checked_relocations()?;
        let forms = self.forms.take().ok_or_else(Self::mismatch)?;
        let mut start = 0;
        let mut items = Vec::with_capacity(forms.items.len());
        for form in forms.items {
            items.push((start, form));
            start += form.width();
        }
        Ok(FormReader {
            origin: self.origin,
            len: forms.cursor,
            items,
            fixups,
        })
    }
}

impl FormReader {
    pub(crate) fn len(&self) -> usize {
        self.len
    }
    pub(crate) fn byte(&self, pc: usize) -> Option<u8> {
        if pc >= self.len {
            return None;
        }
        let i = self
            .fixups
            .partition_point(|r| usize::from(r.value_offset) <= pc);
        if i != 0 {
            let r = &self.fixups[i - 1];
            let lane = pc - usize::from(r.value_offset);
            if lane < usize::from(r.kind.width()) {
                let value = self
                    .origin
                    .wrapping_add(r.target_offset)
                    .wrapping_add(r.addend as u16);
                return Some(match r.kind {
                    CodegenRelocationKind::Relative8 => {
                        (usize::from(r.target_offset) as isize - (pc + 1) as isize) as u8
                    }
                    CodegenRelocationKind::Word16 => value.to_le_bytes()[lane],
                    CodegenRelocationKind::High8 => (value >> 8) as u8,
                    CodegenRelocationKind::Address8 | CodegenRelocationKind::Low8 => value as u8,
                });
            }
        }
        let idx = self.items.partition_point(|(start, _)| *start <= pc);
        let &(start, form) = self.items.get(idx.checked_sub(1)?)?;
        Some(match form {
            Form::Byte(v) | Form::Opcode(v) => v,
            Form::Word(v) => v.to_le_bytes()[pc - start],
            Form::Zeroes(_) => 0,
            Form::Reference(_) => return None,
        })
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

    #[test]
    fn block_fixups_are_checked_before_writing() {
        let span = Span::new(0, 0);
        let body = |e: &mut Emitter| {
            e.bind_label("start", span).unwrap();
            e.emit_jsr_label("after", span);
            e.emit_u8_label_low_offset("after", -3, span);
            e.emit_u8_label_high_offset("start", 256, span);
            e.emit_output_relative(0x31ff, -256, CodegenRelocationKind::Word16)
                .unwrap();
            e.emit_branch_label(opcode::BNE_REL, "start", span);
            e.bind_label("after", span).unwrap();
            e.emit_rts();
        };
        let mut block = Emitter::planning(0x3000);
        body(&mut block);
        let mut plan = Emitter::planning(0x3000);
        plan.emit_zeroes(260);
        plan.append_forms(block).unwrap();
        let fixups = plan.checked_relocations().unwrap();
        assert!(plan.bytes.is_empty());
        let mut ordinary = Emitter::with_origin(0x3000);
        ordinary.emit_zeroes(260);
        body(&mut ordinary);
        let out = ordinary.finish_with_relocations().unwrap();
        assert_eq!(fixups, out.relocations);
        let mut broken = plan.clone();
        broken.labels.remove("after");
        assert!(broken.checked_relocations().is_err());
        let reader = plan.clone().reader().unwrap();
        assert_eq!(
            (0..reader.len())
                .map(|pc| reader.byte(pc).unwrap())
                .collect::<Vec<_>>(),
            out.bytes
        );
        assert!(reader.byte(reader.len()).is_none());
        let actual = plan.finish_with_relocations().unwrap();
        assert_eq!(actual.bytes, out.bytes);
        assert_eq!(actual.relocations, out.relocations);
    }
}
