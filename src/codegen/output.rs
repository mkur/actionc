use super::*;

fn codegen_symbol_scope_key(scope: &CodegenSymbolScope) -> (&str, &str) {
    match scope {
        CodegenSymbolScope::Global => ("", ""),
        CodegenSymbolScope::Routine(name) => ("routine", name.as_str()),
    }
}

impl Generator {
    pub(super) fn finish_with_runtime_requirements(
        mut self,
    ) -> Result<(CodegenOutput, Vec<String>), Vec<Diagnostic>> {
        if !self.diagnostics.is_empty() {
            return Err(self.diagnostics);
        }

        for helper in self.used_default_runtime_helpers.iter().copied().filter(|helper| helper.is_owned_division()) {
            let start = self.current_absolute_address();
            self.emitter.bind_label(helper.owned_label(), Span::new(0, 0))
                .map_err(|error| vec![error])?;
            let body = crate::integer6502::division_body(
                matches!(helper, RuntimeHelperSlot::Div | RuntimeHelperSlot::Mod),
                matches!(helper, RuntimeHelperSlot::Mod | RuntimeHelperSlot::UMod),
            );
            for (offset, byte) in body.bytes.into_iter().enumerate() {
                if offset == body.error_operand {
                    match &self.runtime_error_target {
                        RuntimeHelperTarget::Absolute(address) => {
                            self.emitter.emit_u16_le(address.address());
                        }
                        RuntimeHelperTarget::Label(label) => {
                            self.emitter.emit_u16_label(label, Span::new(0, 0));
                        }
                    }
                } else if offset != body.error_operand + 1 {
                    self.emitter.emit_u8(byte);
                }
            }
            self.emitter.emit_u8(0x60);
            self.routine_addresses.push(RoutineAddress {
                name: helper.owned_label(),
                address: start,
            });
            self.routine_ranges.push(RoutineRange {
                name: helper.owned_label(),
                start,
                end: self.current_absolute_address(),
            });
        }

        let copy = RuntimeHelperSlot::SArgs;
        let copy_used = self.profile.enables_modern_optimizations()
            && self.used_default_runtime_helpers.contains(&copy);
        if copy_used {
            let start = self.current_absolute_address();
            let name = copy.owned_label();
            self.emitter.bind_label(name.clone(), Span::new(0, 0)).map_err(|e| vec![e])?;
            for &byte in crate::capture6502::COPY_BODY {
                self.emitter.emit_u8(byte);
            }
            self.emitter.emit_u8(0x60);
            self.routine_addresses.push(RoutineAddress { name: name.clone(), address: start });
            self.routine_ranges.push(RoutineRange { name, start, end: self.current_absolute_address() });
        }

        for helper in &self.used_wide_helpers {
            let start = self.current_absolute_address();
            self.emitter.bind_label(helper.label(), Span::new(0, 0)).map_err(|error| vec![error])?;
            let (bytes, error_operand) = helper.body();
            for (offset, byte) in bytes.into_iter().enumerate() {
                if Some(offset) == error_operand {
                    match &self.runtime_error_target {
                        RuntimeHelperTarget::Absolute(address) => self.emitter.emit_u16_le(address.address()),
                        RuntimeHelperTarget::Label(label) => self.emitter.emit_u16_label(label, Span::new(0, 0)),
                    }
                } else if !error_operand.is_some_and(|operand| offset == operand + 1) {
                    self.emitter.emit_u8(byte);
                }
            }
            self.emitter.emit_u8(0x60);
            self.routine_addresses.push(RoutineAddress {
                name: helper.label(),
                address: start,
            });
            self.routine_ranges.push(RoutineRange {
                name: helper.label(),
                start,
                end: self.current_absolute_address(),
            });
        }

        // Uninitialized array homes follow every executable helper. Binding
        // them before helper emission makes input buffers overwrite helper code.
        if self.segment_storage { self.emit_array_backing_storage(); }
        self.emit_placed_images();
        if !self.diagnostics.is_empty() { return Err(self.diagnostics); }

        let origin = self.emitter.origin;
        let run_address = self
            .program_entry_label
            .as_ref()
            .and_then(|label| self.emitter.labels.get(label))
            .map_or(origin, |offset| origin.wrapping_add(*offset as u16));
        let skipped_ranges = self.skipped_ranges;
        let routine_addresses = self.routine_addresses;
        let routine_ranges = self.routine_ranges;
        let routine_signatures = self.routine_signatures;
        let source_ranges = self.source_ranges;
        let routine_effects = routine_ranges
            .iter()
            .filter_map(|range| {
                self.routines
                    .get(&normalize_name(&range.name))
                    .and_then(|info| format_trusted_routine_effect_summary(info.effects))
                    .map(|summary| CodegenRoutineEffect {
                        routine: range.name.clone(),
                        summary,
                    })
            })
            .collect::<Vec<_>>();
        let machine_blocks = self.machine_blocks;
        let optimizations = self.optimizations;
        let proofs = self.proofs;
        let proof_attempts = self.proof_attempts;
        let mut runtime_bindings = self
            .used_atari_fpp_services
            .iter()
            .copied()
            .map(|service| CodegenRuntimeBinding {
                helper: format!("ATARI_FPP_{}", service.name()),
                implementation: format!("Atari OS FPP {}", service.name()),
                address: Some(service.address()),
                reason: "native REAL arithmetic/conversion".to_string(),
                origin: "Atari OS ROM".to_string(),
                suppressed_default: None,
                kind: CodegenRuntimeBindingKind::AtariFpp,
                license: None,
            })
            .collect::<Vec<_>>();
        runtime_bindings.extend(self.used_default_runtime_helpers.iter().copied()
            .filter(|helper| helper.is_owned_division() || (copy_used && *helper == copy))
            .map(|helper| CodegenRuntimeBinding {
                helper: helper.name().to_string(),
                implementation: helper.owned_label(),
                address: self.emitter.labels.get(&helper.owned_label())
                    .map(|offset| origin.wrapping_add(*offset as u16)),
                reason: if helper == copy { "parameter-frame capture" }
                    else { "modern integer division/remainder" }.to_string(),
                origin: if helper == copy { "compiler-generated runtime" }
                    else { "compiler-owned 6502 arithmetic" }.to_string(),
                suppressed_default: None,
                kind: CodegenRuntimeBindingKind::CompilerHelper,
                license: None,
            }));
        runtime_bindings.extend(self.used_wide_helpers.iter().map(|helper| CodegenRuntimeBinding {
            helper: format!("{helper:?}32"), implementation: helper.label(),
            address: self.emitter.labels.get(&helper.label()).map(|offset| origin.wrapping_add(*offset as u16)),
            reason: "32-bit integer legalization".into(), origin: "compiler-owned 6502 arithmetic".into(),
            suppressed_default: None, kind: CodegenRuntimeBindingKind::CompilerHelper, license: None,
        }));
        runtime_bindings.extend(self.used_sargs_overrides.iter().map(|target| {
            let (implementation, address) = match target {
                RuntimeHelperTarget::Absolute(address) => (
                    format!("${:04X}", address.address()),
                    Some(address.address()),
                ),
                RuntimeHelperTarget::Label(label) => (
                    label.strip_prefix("routine:").unwrap_or(label).to_string(),
                    self.emitter.labels.get(label)
                        .map(|offset| origin.wrapping_add(*offset as u16)),
                ),
            };
            CodegenRuntimeBinding {
                helper: "SArgs".to_string(),
                implementation,
                address,
                reason: "parameter-frame capture".to_string(),
                origin: "application".to_string(),
                suppressed_default: Some(if self.profile.enables_modern_optimizations() {
                    copy.owned_label()
                } else {
                    "Action! cartridge SArgs".to_string()
                }),
                kind: CodegenRuntimeBindingKind::LocalOverride,
                license: None,
            }
        }));
        let mut classic_runtime_requirements: Vec<String> = self.used_default_runtime_helpers
            .iter()
            .filter(|helper| !copy_used || **helper != copy)
            .map(|helper| {
                if helper.is_owned_division() { "Error" } else { helper.name() }.to_string()
            })
            .collect();
        if self.uses_runtime_fault && !classic_runtime_requirements.iter().any(|name| name == "Error") {
            classic_runtime_requirements.push("Error".into());
        }
        let mut storage_symbols = self.layout.codegen_storage_symbols();
        storage_symbols.extend(self.storage_symbols);
        storage_symbols.sort_by(|left, right| {
            codegen_symbol_scope_key(&left.scope)
                .cmp(&codegen_symbol_scope_key(&right.scope))
                .then_with(|| left.name.cmp(&right.name))
        });
        let map = CodegenMap {
            runtime: crate::runtime::Runtime::ActionCart,
            runtime_bindings,
            runtime_routine_names: BTreeMap::new(),
            declaration_names: Default::default(),
            origin,
            run_address,
            skipped_ranges: skipped_ranges.clone(),
            routine_addresses: routine_addresses.clone(),
            routine_ranges,
            routine_signatures,
            storage_symbols,
            source_ranges,
            routine_effects,
            machine_blocks,
            optimizations: optimizations.clone(),
            proofs: proofs.clone(),
            proof_attempts: proof_attempts.clone(),
        };
        self.emitter.finish_with_relocations().and_then(|emission| {
            let output = CodegenOutput {
                additional: emission.additional,
                bytes: emission.bytes,
                origin,
                run_address,
                relocations: emission.relocations,
                skipped_ranges,
                routine_addresses,
                optimizations,
                proofs,
                proof_attempts,
                map,
            };
            output.validate_load_ranges().map_err(|e| vec![Diagnostic::new(Span::new(0,0),e)])?;
            Ok((output, classic_runtime_requirements))
        })
    }
}

fn format_trusted_routine_effect_summary(effects: RoutineEffects) -> Option<String> {
    if !effects.known {
        return None;
    }
    let mut parts = Vec::new();
    let mut clobbered_registers = Vec::new();
    if !effects.preserves_a {
        clobbered_registers.push("A");
    }
    if !effects.preserves_x {
        clobbered_registers.push("X");
    }
    if !effects.preserves_y {
        clobbered_registers.push("Y");
    }
    if clobbered_registers.len() < 3 {
        let preserved = [
            effects.preserves_a.then_some("A"),
            effects.preserves_x.then_some("X"),
            effects.preserves_y.then_some("Y"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        if !preserved.is_empty() {
            parts.push(format!("preserves {}", preserved.join(",")));
        }
    }
    if !clobbered_registers.is_empty() {
        parts.push(format!("clobbers {}", clobbered_registers.join(",")));
    }
    let zero_page_writes = format_zero_page_writes(effects);
    if !zero_page_writes.is_empty() {
        parts.push(format!("writes zp {}", zero_page_writes.join(",")));
    }
    let absolute_writes = format_absolute_writes(effects);
    if !absolute_writes.is_empty() {
        parts.push(format!("writes abs {}", absolute_writes.join(",")));
    }
    if effects.writes_unknown_absolute {
        parts.push("writes unknown-abs".to_string());
    }
    if parts.is_empty() {
        parts.push("no memory writes; clobbers A,X,Y".to_string());
    }
    Some(parts.join("; "))
}

fn format_absolute_writes(effects: RoutineEffects) -> Vec<String> {
    effects
        .absolute_writes
        .iter()
        .flatten()
        .map(|range| {
            if range.size <= 1 {
                format!("${:04X}", range.address)
            } else {
                format!(
                    "${:04X}-${:04X}",
                    range.address,
                    range.address.wrapping_add(range.size - 1)
                )
            }
        })
        .collect()
}

pub(super) fn format_zero_page_writes(effects: RoutineEffects) -> Vec<String> {
    let mut writes = Vec::new();
    for address in 0u16..=0xFF {
        if effects.writes_zero_page(ZeroPage::new(address as u8)) {
            writes.push(format!("${address:02X}"));
        }
    }
    writes
}

pub fn format_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The application starts after any launcher reserved at the load address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CodeOrigin {
    pub(crate) load: u16,
    pub(crate) program: u16,
}

impl From<u16> for CodeOrigin {
    fn from(address: u16) -> Self {
        Self {
            load: address,
            program: address,
        }
    }
}

/// Reserve the launcher before layout. Uninitialized arrays can occupy the
/// addresses immediately following the last byte of the emitted program.
pub(crate) struct WaitForKey(Emitter);

impl WaitForKey {
    const CH: u16 = 0x02FC;
    const OVERFLOW: &'static str = "--wait-for-key and program exceed the 16-bit address space";

    pub(crate) fn new(origin: u16) -> Self {
        const NO_KEY: u8 = 0xFF;
        let span = Span::new(0, 0);
        let mut code = Emitter::with_origin(origin);
        code.emit_jsr_label("entry", span);
        code.emit_lda_imm(NO_KEY);
        code.emit_sta_abs(Self::CH); // Discard input left by the program.
        code.bind_label("poll", span).expect("unique poll label");
        code.emit_cmp_abs(Self::CH);
        code.emit_branch_label(opcode::BEQ_REL, "poll", span);
        code.emit_sta_abs(Self::CH); // Consume the keystroke before returning to DOS.
        code.emit_rts();
        Self(code)
    }

    pub(crate) fn program_origin(&self) -> Result<CodeOrigin, &'static str> {
        let load = self.0.origin;
        let program = load
            .checked_add(self.0.position() as u16)
            .ok_or(Self::OVERFLOW)?;
        Ok(CodeOrigin { load, program })
    }

    pub(crate) fn prepend(self, output: &mut CodegenOutput) -> Result<(), &'static str> {
        let mut code = self.0;
        let origin = code.origin;
        let size = code.position() as u16;
        let end = usize::from(output.origin) + output.bytes.len();
        if end > 0x10000
            || output
                .skipped_ranges
                .iter()
                .any(|r| usize::from(r.start) + usize::from(r.len) > 0x10000)
        {
            return Err(Self::OVERFLOW);
        }
        let segment = usize::from(origin)..end;
        if [RUNAD, RUNAD + 1, Self::CH]
            .iter()
            .any(|&addr| segment.contains(&usize::from(addr)))
            || output.additional.segments.iter().any(|s| {
                Self::CH >= s.origin && usize::from(Self::CH - s.origin) < s.bytes.len()
            })
        {
            return Err(
                "--wait-for-key load segment overlaps the Atari run vector or keyboard register",
            );
        }
        let entry = output
            .run_address
            .checked_sub(origin)
            .ok_or(Self::OVERFLOW)?;
        code.bind_label_at_position("entry", usize::from(entry), Span::new(0, 0))
            .expect("unique entry label");
        let prefix = code.finish_with_relocations().map_err(|_| Self::OVERFLOW)?;

        // The backends already used the final absolute addresses. Only offsets
        // relative to the beginning of the load segment need adjustment.
        for relocation in &mut output.relocations {
            relocation.value_offset = relocation
                .value_offset
                .checked_add(size)
                .ok_or(Self::OVERFLOW)?;
            relocation.target_offset = relocation
                .target_offset
                .checked_add(size)
                .ok_or(Self::OVERFLOW)?;
        }
        output.additional.prepend(size)?;
        output.relocations.splice(..0, prefix.relocations);
        output.bytes.splice(..0, prefix.bytes);
        let routine = RoutineAddress {
            name: "__actionc::wait_for_key".into(),
            address: origin,
        };
        output.map.routine_ranges.insert(
            0,
            RoutineRange {
                name: routine.name.clone(),
                start: origin,
                end: output.origin,
            },
        );
        output.routine_addresses.insert(0, routine.clone());
        output.map.routine_addresses.insert(0, routine);
        output.origin = origin;
        output.run_address = origin;
        output.map.origin = origin;
        output.map.run_address = origin;
        Ok(())
    }
}

/// One segment (marker, start and end) followed by the RUNAD segment.
pub(crate) fn load_file_len(payload_len: usize) -> usize {
    6 + payload_len + 6
}

pub fn format_load_file(output: &CodegenOutput) -> Vec<u8> {
    let mut load = Vec::with_capacity(output.load_file_len());
    let end = output
        .origin
        .wrapping_add(output.bytes.len().saturating_sub(1) as u16);

    load.extend([0xFF, 0xFF]);
    load.extend(output.origin.to_le_bytes());
    load.extend(end.to_le_bytes());
    load.extend(&output.bytes);
    for segment in &output.additional.segments {
        let end = (usize::from(segment.origin) + segment.bytes.len() - 1) as u16;
        load.extend(segment.origin.to_le_bytes());
        load.extend(end.to_le_bytes());
        load.extend(&segment.bytes);
    }
    load.extend(RUNAD.to_le_bytes());
    load.extend(RUNAD.wrapping_add(1).to_le_bytes());
    load.extend(output.run_address.to_le_bytes());
    load
}
