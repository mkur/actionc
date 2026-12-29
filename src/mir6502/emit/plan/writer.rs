//! Differential writer for the covered forms. Ordinary final emission remains
//! authoritative during the measurement migration.
use super::*;
use crate::{codegen::CodegenOutput, compiler::Runtime};

impl Label {
    fn name(self, layout: &MirObjectLayout) -> String {
        match self {
            Self::Routine(id) => layout.routine_label(id),
            Self::Block(id, b) => layout.block_label(id, b),
            Self::Bridge(id, b) => format!("__plan_bridge_{}_{}", id.0, b.0),
        }
    }
}

impl Resolved<'_> {
    pub(super) fn encode(&self, trace: &Trace) -> Result<CodegenOutput, Vec<MirDiagnostic>> {
        let mut ctx = MirEmitContext::with_layout(
            self.mir,
            self.origin,
            self.layout.clone(),
            Default::default(),
        );
        let mut out = TrackedEmitter::with_origin(self.origin);
        trace.count("plan_encodings", 1);
        emit_storage(&mut ctx, &mut out);
        if !ctx.diagnostics.is_empty() {
            return Err(ctx.diagnostics);
        }
        for (i, region) in self.regions.iter().enumerate() {
            let r = region.routine;
            let block = region.block.id;
            let error = |msg: &str| {
                vec![MirDiagnostic::block(
                    &r.name,
                    &region.block.label,
                    format!("internal MIR6502 plan disagreement: {msg}"),
                )]
            };
            let entry = Label::Routine(r.id);
            let start = self.positions.labels[&entry];
            if i == 0 || self.regions[i - 1].routine.id != r.id {
                if start != out.position() {
                    return Err(error("routine address"));
                }
                bind_label(&mut ctx, &mut out, r.id, None, entry.name(&self.layout));
                ctx.summary.routine_addresses.push(RoutineAddress {
                    name: r.name.clone(),
                    address: self.origin + start as u16,
                });
                ctx.summary
                    .routine_signatures
                    .push(mir_routine_signature(r));
            }
            let key = Label::Block(r.id, block);
            if self.positions.labels[&key] != out.position()
                || self.positions.ranges[i].2.start != out.position()
            {
                return Err(error("block start"));
            }
            bind_label(
                &mut ctx,
                &mut out,
                r.id,
                Some(block),
                key.name(&self.layout),
            );
            let stream = region
                .items
                .iter()
                .map(|item| (item.form, item.site.op))
                .chain(self.positions.ends[i].iter().map(|&form| (form, None)));
            for (form, op) in stream {
                let before = out.position();
                match form {
                    Form::Byte(op) => out.write_selected(op),
                    Form::Barrier => out.compiler_barrier(),
                    Form::Machine(_, _) => {
                        let op = op
                            .and_then(|index| region.block.ops.get(index))
                            .ok_or_else(|| error("machine site"))?;
                        emit_op(&mut ctx, r.id, block, op, &mut out);
                    }
                    Form::Branch(code, dest) => {
                        out.emit_branch_label(code, dest.name(&self.layout), SYNTHETIC_SPAN)
                    }
                    Form::Jump(dest) => out.emit_jmp_label(dest.name(&self.layout), SYNTHETIC_SPAN),
                    Form::Call(dest) => out.emit_jsr_label(dest.name(&self.layout), SYNTHETIC_SPAN),
                    Form::Return => out.emit_rts(),
                    Form::Bind(label) => {
                        if self.positions.labels[&label] != before {
                            return Err(error("local label"));
                        }
                        bind_label(
                            &mut ctx,
                            &mut out,
                            r.id,
                            Some(block),
                            label.name(&self.layout),
                        );
                    }
                }
                if out.position() - before != usize::from(form.size_and_cycles().0) {
                    return Err(error("instruction length"));
                }
            }
            if out.position() != self.positions.ranges[i].2.end {
                return Err(error("block length"));
            }
            if self
                .regions
                .get(i + 1)
                .is_none_or(|next| next.routine.id != r.id)
            {
                record_routine_end(
                    &mut ctx,
                    r,
                    self.origin + start as u16,
                    self.origin + out.position() as u16,
                );
            }
        }
        if !ctx.diagnostics.is_empty() {
            return Err(ctx.diagnostics);
        }
        let emission = out.finish_with_relocations().map_err(|errors| {
            errors
                .into_iter()
                .map(|d| MirDiagnostic {
                    routine: None,
                    block: None,
                    message: d.message,
                })
                .collect::<Vec<_>>()
        })?;
        if emission.bytes.len() != self.positions.payload
            || emission.relocations != self.relocations
        {
            return Err(vec![MirDiagnostic {
                routine: None,
                block: None,
                message: "internal MIR6502 plan disagreement: payload or relocation".into(),
            }]);
        }
        Ok(crate::mir6502::codegen_output(
            emission,
            self.origin,
            ctx.summary,
            Runtime::Standalone,
            self.mir,
        ))
    }
}
