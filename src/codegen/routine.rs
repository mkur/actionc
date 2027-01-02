use super::*;

impl Generator {
    pub(super) fn generate_routine(&mut self, routine: &Routine) {
        if routine_absolute_system_address(routine).is_some() {
            return;
        }
        let previous_profile = self.profile;
        let debug_compat_profile =
            self.profile == CodegenProfile::Modern && routine_uses_debug_compat_profile(routine);
        let routine_start = self.current_absolute_address();
        self.last_routine_label = Some(format!("routine:{}", routine.name));
        if matches!(routine.kind, RoutineKind::Proc) {
            self.program_entry_label = self.last_routine_label.clone();
        }
        self.processor.invalidate_after_call();
        self.straight_line_store_y = None;
        self.label_store_y_hints.clear();
        self.label_byte_values.clear();

        let previous_locals = std::mem::take(&mut self.local_symbols);
        let previous_local_callable_pointers = std::mem::take(&mut self.local_callable_pointers);
        let previous_return_slot = self.current_return_slot;
        let previous_machine_defines = self.machine_defines.clone();
        let previous_routine_effects = self.current_routine_effects;
        let previous_routine_has_effect_contract = self.current_routine_has_effect_contract;
        let previous_inferred_routine_facts = self.current_inferred_routine_facts;
        let previous_modern_routine_layout =
            std::mem::take(&mut self.current_modern_routine_layout);
        let previous_preserve_modern_routine_layout = self.preserve_modern_routine_layout;
        let previous_native_real_scope = self.current_native_real_scope.take();
        let previous_record_copy_scope = self.current_record_copy_scope.take();
        self.current_native_real_scope = Some(routine.name.to_ascii_uppercase());
        self.current_record_copy_scope = Some(routine.name.to_ascii_uppercase());
        self.current_routine_effects = Some(RoutineEffects::known_empty());
        self.current_routine_has_effect_contract = routine_has_effect_contract(routine);
        self.current_inferred_routine_facts = None;
        self.preserve_modern_routine_layout = false;
        let pool_current_location_strings =
            self.current_location_routine_needs_hidden_storage(routine);

        self.local_symbols = if routine_is_current_location(routine) {
            let symbols = self.allocate_routine_storage(routine, false);
            if pool_current_location_strings {
                let body_label = format!("routine:{}:body", routine.name);
                self.emit_routine_entry_trampoline(routine, &body_label);
                self.emit_modern_routine_hidden_storage(routine, &symbols);
                self.bind_codegen_label(body_label, routine.span);
            } else {
                if let Err(diagnostic) = self
                    .emitter
                    .bind_label(format!("routine:{}", routine.name), routine.span)
                {
                    self.diagnostics.push(diagnostic);
                }
                self.record_routine_address(&routine.name);
            }
            self.record_routine_storage_symbols(routine, &symbols);
            symbols
        } else if self.segment_storage {
            if !debug_compat_profile && self.is_modern_abs_return_routine(routine) {
                if let Err(diagnostic) = self
                    .emitter
                    .bind_label(format!("routine:{}", routine.name), routine.span)
                {
                    self.diagnostics.push(diagnostic);
                }
                self.record_routine_address(&routine.name);
                HashMap::new()
            } else {
                let symbols = self.emit_compatible_routine_preamble(routine);
                self.record_routine_storage_symbols(routine, &symbols);
                symbols
            }
        } else {
            if let Err(diagnostic) = self
                .emitter
                .bind_label(format!("routine:{}", routine.name), routine.span)
            {
                self.diagnostics.push(diagnostic);
            }
            self.record_routine_address(&routine.name);
            let symbols = self.allocate_routine_storage(routine, true);
            self.record_routine_storage_symbols(routine, &symbols);
            symbols
        };
        self.local_callable_pointers = collect_routine_callable_pointers(routine);
        self.current_return_slot = self
            .routines
            .get(&normalize_name(&routine.name))
            .and_then(|info| info.return_slot);
        if let Some(info) = self.routines.get(&normalize_name(&routine.name)) {
            self.routine_signatures
                .push(codegen_routine_signature_from_ast(
                    routine,
                    &info.params,
                    info.return_slot,
                ));
        }
        if let Some(return_slot) = self.current_return_slot.filter(|slot| {
            slot.space == AddressSpace::ZeroPage
                && slot.address == u16::from(runtime_zp::ARGS.address())
                && matches!(slot.size, 1 | 2)
        }) {
            self.current_inferred_routine_facts = Some(InferredRoutineFacts {
                returns_a_equals_a0_candidate: true,
                returns_a_equals_a1_candidate: return_slot.size == 2,
                saw_value_return: false,
            });
        }

        let mut emitted_specialized_body =
            !routine_is_current_location(routine) && self.emit_modern_abs_return_routine(routine);

        let parameter_captures =
            if !routine_is_current_location(routine) && !emitted_specialized_body {
                self.emit_routine_parameter_prologue(routine)
            } else {
                Vec::new()
            };
        if debug_compat_profile {
            self.profile = CodegenProfile::Compat;
            self.preserve_modern_routine_layout = true;
        }
        if !emitted_specialized_body {
            emitted_specialized_body = self.emit_modern_tail_call_routine_body(routine);
        }
        if !emitted_specialized_body {
            self.generate_stmt_list(&routine.body);
        }
        let suppress_implicit_rts = self.suppress_implicit_rts_once;
        self.suppress_implicit_rts_once = false;
        let should_emit_implicit_rts = !(suppress_implicit_rts
            || emitted_specialized_body
            || routine_is_current_location(routine)
            || self.segment_storage && routine.body.is_empty()
            || self.profile.enables_modern_optimizations()
                && stmt_list_ends_with_terminal_flow(&routine.body)
            || routine_body_ends_explicitly(routine));
        if should_emit_implicit_rts {
            self.emit_return_rts(routine.span);
        }
        let routine_start_position = routine_start.wrapping_sub(self.emitter.origin) as usize;
        self.finalize_modern_branch_inversions(routine_start_position);
        if !debug_compat_profile {
            self.elide_internal_parameter_storage(
                routine,
                routine_start_position,
                &parameter_captures,
            );
        }
        self.last_routine_ended_with_rts =
            !routine.body.is_empty() && self.emitter.bytes.last() == Some(&opcode::RTS);
        self.routine_ranges.push(RoutineRange {
            name: routine.name.clone(),
            start: routine_start,
            end: self.current_absolute_address(),
        });
        self.record_source_range(
            CodegenSourceRangeKind::Routine,
            Some(routine.name.clone()),
            routine.span,
            routine_start,
            self.current_absolute_address(),
        );
        let routine_effects = self
            .current_routine_effects
            .take()
            .unwrap_or_else(RoutineEffects::unknown);
        let (routine_effects, mut routine_facts) = if source_assembly_routine(routine) {
            let matched = self.callee_reviews.contracts.get(&normalize_name(&routine.name));
            (matched.map(super::reviewed::classic_call_effects).unwrap_or_else(RoutineEffects::unknown),
                RoutineFacts { returns_a_equals_a0: matched.is_some_and(|f| f.returns_a_equals_a0), ..Default::default() })
        } else {
            (self.routine_effects_from_annotations(routine_effects, &routine.annotations, &routine.name, routine.span),
                routine_facts_from_annotations(&routine.annotations))
        };
        if !debug_compat_profile && !source_assembly_routine(routine) {
            if self
                .current_inferred_routine_facts
                .is_some_and(|facts| facts.returns_a_equals_a0_candidate && facts.saw_value_return)
                && stmt_list_ends_with_value_return(&routine.body)
            {
                routine_facts.returns_a_equals_a0 = true;
            }
            if self
                .current_inferred_routine_facts
                .is_some_and(|facts| facts.returns_a_equals_a1_candidate && facts.saw_value_return)
                && stmt_list_ends_with_value_return(&routine.body)
            {
                routine_facts.returns_a_equals_a1 = true;
            }
        }
        if let Some(info) = self.routines.get_mut(&normalize_name(&routine.name)) {
            info.facts = routine_facts;
            info.effects = routine_effects;
        }

        self.local_symbols = previous_locals;
        self.local_callable_pointers = previous_local_callable_pointers;
        self.current_return_slot = previous_return_slot;
        self.machine_defines = previous_machine_defines;
        self.current_routine_effects = previous_routine_effects;
        self.current_routine_has_effect_contract = previous_routine_has_effect_contract;
        self.current_inferred_routine_facts = previous_inferred_routine_facts;
        self.current_modern_routine_layout = previous_modern_routine_layout;
        self.preserve_modern_routine_layout = previous_preserve_modern_routine_layout;
        self.current_native_real_scope = previous_native_real_scope;
        self.current_record_copy_scope = previous_record_copy_scope;
        self.profile = previous_profile;
    }

    fn emit_modern_abs_return_routine(&mut self, routine: &Routine) -> bool {
        if !self.is_modern_abs_return_routine(routine) {
            return false;
        }
        let Some(return_slot) = self.current_return_slot else {
            return false;
        };
        if return_slot.space != AddressSpace::ZeroPage
            || return_slot.address != u16::from(runtime_zp::ARGS.address())
            || return_slot.size != 2
            || !return_slot.signed
        {
            return false;
        }

        let done_label = self.next_label("abs:done");
        self.emit_sta_zero_page(runtime_zp::ARGS);
        self.emit_stx_zero_page(runtime_zp::ARGS.offset(1));
        self.emit_txa();
        self.emit_compare_branch_label(
            opcode::BPL_REL,
            CompareBranchFlags::SignedOrder,
            &done_label,
            routine.span,
        );
        self.emit_sec();
        self.emit_lda_imm(0);
        self.emit_sbc_zero_page(runtime_zp::ARGS);
        self.emit_sta_zero_page(runtime_zp::ARGS);
        self.emit_lda_imm(0);
        self.emit_sbc_zero_page(runtime_zp::ARGS.offset(1));
        self.emit_sta_zero_page(runtime_zp::ARGS.offset(1));
        self.bind_codegen_label(done_label, routine.span);
        self.emit_return_rts(routine.span);
        true
    }

    fn is_modern_abs_return_routine(&self, routine: &Routine) -> bool {
        if !self.profile.enables_modern_optimizations() {
            return false;
        }
        let Some(param_name) = single_int_scalar_param_name(routine) else {
            return false;
        };
        routine_body_is_abs_return(&routine.body, param_name)
    }

    fn record_routine_address(&mut self, name: &str) {
        self.routine_addresses.push(RoutineAddress {
            name: name.to_string(),
            address: self.current_absolute_address(),
        });
    }

    fn record_routine_storage_symbols(
        &mut self,
        routine: &Routine,
        symbols: &HashMap<String, StorageSlot>,
    ) {
        let mut parameter_names = std::collections::HashSet::new();
        for param in &routine.params {
            for entry in &param.entries {
                parameter_names.insert(normalize_name(&entry.name));
            }
        }

        self.storage_symbols
            .extend(symbols.iter().filter_map(|(name, slot)| {
                if native_real::is_native_real_hidden_name(name) {
                    return None;
                }
                let kind = if parameter_names.contains(name) {
                    CodegenSymbolKind::Parameter
                } else {
                    CodegenSymbolKind::Local
                };
                Some(codegen_storage_symbol(
                    name.clone(),
                    CodegenSymbolScope::Routine(routine.name.clone()),
                    kind,
                    *slot,
                ))
            }));
    }

    fn elide_internal_parameter_storage(
        &mut self,
        routine: &Routine,
        routine_start: usize,
        captures: &[RoutineParameterCapture],
    ) {
        if self.profile != CodegenProfile::Modern || !self.segment_storage {
            return;
        }
        if captures.is_empty() {
            if self.routine_sargs_frame(routine).is_some() {
                self.record_codegen_proof_rejection(
                    "parameter-storage",
                    routine.span,
                    "SARGS parameter frames require addressable storage",
                );
            }
            return;
        }
        if captures.len() > 2 {
            self.record_codegen_proof_rejection(
                "parameter-storage",
                routine.span,
                "direct parameter-storage elision is limited to the A/X ABI frame",
            );
            return;
        }
        if self.current_routine_has_effect_contract {
            self.record_codegen_proof_rejection(
                "parameter-storage",
                routine.span,
                "routine effect annotations make its physical entry contract observable",
            );
            return;
        }
        if stmt_list_contains_machine_block(&routine.body) {
            self.record_codegen_proof_rejection(
                "parameter-storage",
                routine.span,
                "machine blocks may observe routine parameter storage",
            );
            return;
        }
        if stmt_list_contains_current_location(&routine.body) {
            self.record_codegen_proof_rejection(
                "parameter-storage",
                routine.span,
                "current-location expressions make post-emission relocation unsafe",
            );
            return;
        }
        if routine
            .locals
            .iter()
            .any(|declaration| matches!(declaration, Decl::Var(_)))
        {
            self.record_codegen_proof_rejection(
                "parameter-storage",
                routine.span,
                "routine declares local storage",
            );
            return;
        }
        let Some(boundary) = self.routine_boundary_proof(&routine.name) else {
            self.record_codegen_proof_rejection(
                "parameter-storage",
                routine.span,
                "routine boundary facts are unavailable",
            );
            return;
        };
        if !boundary.internal_abi_candidate {
            self.record_codegen_proof_rejection(
                "parameter-storage",
                routine.span,
                "routine boundary requires an externally observable ABI entry",
            );
            return;
        }

        let parameter_names = routine_parameter_names(routine);
        if stmt_list_takes_address_of_names(&routine.body, &parameter_names) {
            self.record_codegen_proof_rejection(
                "parameter-storage",
                routine.span,
                "a parameter address escapes the routine storage block",
            );
            return;
        }

        let entry_label = format!("routine:{}", routine.name);
        let Some(entry) = self.emitter.labels.get(&entry_label).copied() else {
            self.record_codegen_proof_rejection(
                "parameter-storage",
                routine.span,
                "routine entry label is unavailable",
            );
            return;
        };
        let parameter_bytes = captures.len();
        if entry != routine_start.saturating_add(parameter_bytes) {
            // Modern hidden storage follows the parameter cells. Removing the
            // cells would require retargeting already-emitted absolute operands.
            self.record_codegen_proof_rejection(
                "parameter-storage",
                routine.span,
                "hidden storage shares the routine storage block",
            );
            return;
        }

        let body_start = captures
            .iter()
            .map(|capture| capture.store_start.saturating_add(capture.store_len))
            .max()
            .unwrap_or(entry);
        let body = &self.emitter.bytes[body_start..];
        if captures.iter().any(|capture| {
            let address = capture.slot.byte_address(capture.byte_index).to_le_bytes();
            body.windows(2).any(|bytes| bytes == address)
        }) {
            self.record_codegen_proof_rejection(
                "parameter-storage",
                routine.span,
                "generated body still reads or writes a parameter storage address",
            );
            return;
        }

        let capture_bytes = captures
            .iter()
            .map(|capture| capture.store_len)
            .sum::<usize>();
        if let Some(effects) = &mut self.current_routine_effects {
            for capture in captures {
                effects.clear_absolute_write(capture.slot.byte_address(capture.byte_index), 1);
            }
        }
        for capture in captures.iter().rev() {
            self.delete_emitted_bytes(capture.store_start, capture.store_len);
        }

        let scope = CodegenSymbolScope::Routine(routine.name.clone());
        self.storage_symbols
            .retain(|symbol| symbol.scope != scope || symbol.kind != CodegenSymbolKind::Parameter);
        self.delete_emitted_bytes(routine_start, parameter_bytes);
        let storage_range_name = format!("{} storage", routine.name);
        self.source_ranges.retain(|range| {
            !matches!(
                range.kind,
                CodegenSourceRangeKind::Declaration | CodegenSourceRangeKind::StorageInitializer
            ) || range.name.as_deref() != Some(storage_range_name.as_str())
                || range.start != range.end
        });

        self.record_codegen_proof(
            "parameter-storage",
            routine.span,
            format!(
                "proved all {} incoming parameter byte{} {} consumed from A/X without storage references",
                parameter_bytes,
                if parameter_bytes == 1 { "" } else { "s" },
                if parameter_bytes == 1 { "is" } else { "are" },
            ),
        );
        self.record_modern_optimization(
            CodegenOptimizationKind::ParameterStorageElided,
            (capture_bytes + parameter_bytes) as i16,
            Some(routine.span),
            format!(
                "elided {} internal parameter byte{} and its ABI capture in {}",
                parameter_bytes,
                if parameter_bytes == 1 { "" } else { "s" },
                routine.name
            ),
        );
    }

    fn emit_compatible_routine_preamble(
        &mut self,
        routine: &Routine,
    ) -> HashMap<String, StorageSlot> {
        let storage_base = self
            .emitter
            .origin
            .wrapping_add(self.emitter.position() as u16);
        let mut allocation = allocate_routine_symbols(
            routine,
            storage_base,
            &self.record_layouts,
            !self.profile.enables_modern_optimizations(),
            &self.numeric_defines,
            &self.layout.symbols,
            &self.static_initializers,
        );
        resolve_storage_initializer_targets(
            &mut allocation.initializers,
            &allocation.symbols,
            &allocation.machine_symbol_addresses,
        );
        self.emit_storage_initializers_with_source(
            &allocation.initializers,
            Some(format!("{} storage", routine.name)),
            routine.span,
        );
        self.emit_modern_routine_hidden_storage(routine, &allocation.symbols);
        self.layout
            .machine_symbol_addresses
            .extend(allocation.machine_symbol_addresses.clone());
        self.layout
            .fixed_array_base_targets
            .extend(allocation.fixed_array_base_targets);

        let entry_plan = self.routine_entry_plan(routine);
        self.layout
            .array_backings
            .splice(0..0, allocation.array_backings.into_iter().rev());
        if entry_plan.is_direct() {
            self.bind_routine_entry(routine);
            self.record_modern_optimization(
                CodegenOptimizationKind::TrampolineElided,
                3,
                Some(routine.span),
                format!("elided entry trampoline for {}", routine.name),
            );
            return allocation.symbols;
        }

        let body_label = format!("routine:{}:body", routine.name);
        self.emit_routine_entry_trampoline(routine, &body_label);
        self.bind_codegen_label(body_label, routine.span);

        allocation.symbols
    }

    fn bind_routine_entry(&mut self, routine: &Routine) {
        if let Err(diagnostic) = self
            .emitter
            .bind_label(format!("routine:{}", routine.name), routine.span)
        {
            self.diagnostics.push(diagnostic);
        }
        self.record_routine_address(&routine.name);
    }

    fn emit_routine_entry_trampoline(&mut self, routine: &Routine, body_label: &str) {
        self.bind_routine_entry(routine);
        let trampoline_operand = self.emitter.position().saturating_add(1);
        if let Err(diagnostic) = self.emitter.bind_label_at_position(
            routine_trampoline_operand_label(&routine.name, 0),
            trampoline_operand,
            routine.span,
        ) {
            self.diagnostics.push(diagnostic);
        }
        if let Err(diagnostic) = self.emitter.bind_label_at_position(
            routine_trampoline_operand_label(&routine.name, 1),
            trampoline_operand.saturating_add(1),
            routine.span,
        ) {
            self.diagnostics.push(diagnostic);
        }
        self.emit_jmp_label(body_label, routine.span);
    }

    fn emit_modern_routine_hidden_storage(
        &mut self,
        routine: &Routine,
        symbols: &HashMap<String, StorageSlot>,
    ) {
        if !self.profile.enables_modern_optimizations() || !self.segment_storage {
            return;
        }

        let previous_locals = std::mem::replace(&mut self.local_symbols, symbols.clone());
        self.collect_modern_hidden_stmt_list(&routine.body);
        self.local_symbols = previous_locals;
    }

    fn current_location_routine_needs_hidden_storage(&self, routine: &Routine) -> bool {
        routine_is_current_location(routine)
            && self.profile.enables_modern_optimizations()
            && self.segment_storage
            && stmt_list_contains_string_literal(&routine.body)
    }

    fn collect_modern_hidden_stmt_list(&mut self, body: &[Stmt]) {
        for stmt in body {
            self.collect_modern_hidden_stmt(stmt);
        }
    }

    fn collect_modern_hidden_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let { value, .. } => self.collect_modern_hidden_expr(value),
            Stmt::Case { selector, arms, .. } => {
                self.collect_modern_hidden_expr(selector);
                for arm in arms { if let Some(guard) = &arm.guard { self.collect_modern_hidden_expr(guard); } self.collect_modern_hidden_stmt_list(&arm.body); }
            }
            Stmt::Handler { body, .. } => self.collect_modern_hidden_stmt_list(std::slice::from_ref(body)),
            Stmt::LexicalBlock { body, .. } => self.collect_modern_hidden_stmt_list(body),
            Stmt::Assign { target, value, .. } => {
                self.collect_modern_hidden_expr(target);
                self.collect_modern_hidden_expr(value);
            }
            Stmt::CompoundAssign { target, value, .. } => {
                self.collect_modern_hidden_expr(target);
                self.collect_modern_hidden_expr(value);
            }
            Stmt::UseVariant { .. } | Stmt::Define(_) | Stmt::Unsupported { .. } | Stmt::RuntimeFault { .. } => {}
            Stmt::Return { value: Some(expr), .. } => self.collect_modern_hidden_expr(expr),
            Stmt::Return { value: None, .. }
            | Stmt::Exit { .. }
            | Stmt::MachineBlock { .. }
            | Stmt::InlineAsm { .. } => {}
            Stmt::Check { expr, .. } | Stmt::Call { expr, .. } => self.collect_modern_hidden_expr(expr),
            Stmt::If {
                branches,
                else_body,
                ..
            } => {
                for branch in branches {
                    self.collect_modern_hidden_expr(&branch.condition);
                    self.collect_modern_hidden_stmt_list(&branch.body);
                }
                self.collect_modern_hidden_stmt_list(else_body);
            }
            Stmt::While {
                condition, body, ..
            } => {
                self.collect_modern_hidden_expr(condition);
                self.collect_modern_hidden_stmt_list(body);
            }
            Stmt::DoUntil {
                condition, body, ..
            } => {
                if let Some(condition) = condition {
                    self.collect_modern_hidden_expr(condition);
                }
                self.collect_modern_hidden_stmt_list(body);
            }
            Stmt::For {
                target,
                start,
                end,
                step,
                body,
                span,
            } => {
                self.collect_modern_for_end_cache(target, end, *span);
                self.collect_modern_hidden_expr(target);
                self.collect_modern_hidden_expr(start);
                self.collect_modern_hidden_expr(end);
                if let Some(step) = step {
                    self.collect_modern_hidden_expr(step);
                }
                self.collect_modern_hidden_stmt_list(body);
            }
        }
    }

    fn collect_modern_hidden_expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Selection(selection) => { for expr in selection.expressions() { self.collect_modern_hidden_expr(expr); } }
            ExprKind::Prepared { statements, value } => { self.collect_modern_hidden_stmt_list(statements); self.collect_modern_hidden_expr(value); }
            ExprKind::String(text) => {
                let key = StringLiteralKey::new(expr.span, text);
                if self
                    .current_modern_routine_layout
                    .string_literals
                    .contains_key(&key)
                {
                    return;
                }
                let address = self.emit_modern_hidden_string_literal(text, expr.span);
                self.current_modern_routine_layout
                    .string_literals
                    .insert(key, address);
            }
            ExprKind::Check { expr, .. } | ExprKind::Unary { expr, .. } => self.collect_modern_hidden_expr(expr),
            ExprKind::Cast { expr, .. } => self.collect_modern_hidden_expr(expr),
            ExprKind::Binary { left, right, .. } => {
                self.collect_modern_hidden_expr(left);
                self.collect_modern_hidden_expr(right);
            }
            ExprKind::Call { callee, args } => {
                self.collect_modern_hidden_expr(callee);
                for arg in args {
                    self.collect_modern_hidden_expr(arg);
                }
            }
            ExprKind::Field { base: inner, .. } => self.collect_modern_hidden_expr(inner),
            ExprKind::Index { base, index } => {
                self.collect_modern_hidden_expr(base);
                self.collect_modern_hidden_expr(index);
            }
            ExprKind::CString(_)
            | ExprKind::Number(_)
            | ExprKind::ContextualMember(_) | ExprKind::RoutineInstance { .. } | ExprKind::TypeRef(_)
            | ExprKind::Char(_)
            | ExprKind::Name(_)
            | ExprKind::CurrentLocation
            | ExprKind::Missing
            | ExprKind::Raw
            | ExprKind::InitializerList(_) => {}
        }
    }

    fn collect_modern_for_end_cache(&mut self, target: &Expr, end: &Expr, span: Span) {
        let key = SpanKey::from(span);
        if !self.for_limit_needs_storage(end)
            || self
                .current_modern_routine_layout
                .for_end_caches
                .contains_key(&key)
        {
            return;
        }
        let Some(width) = self.expr_size(target) else {
            return;
        };
        let cache = match width {
            1 | 4 => self.emit_hidden_slot(width, "modern hidden FOR end cache", span),
            2 => {
                // Keep the individual byte ranges visible in the source map.
                let low = self.emit_hidden_slot(1, "modern hidden FOR end cache low", span);
                self.emit_hidden_slot(1, "modern hidden FOR end cache high", span);
                low.with_size(2)
            }
            _ => return,
        };
        self.current_modern_routine_layout
            .for_end_caches
            .insert(key, cache);
    }

    pub(super) fn emit_hidden_slot(&mut self, size: u16, name: &str, span: Span) -> StorageSlot {
        let start = self.current_absolute_address();
        self.emitter.emit_zeroes(size);
        let end = self.current_absolute_address();
        self.record_source_range(
            CodegenSourceRangeKind::StorageInitializer,
            Some(name.to_string()),
            span,
            start,
            end,
        );
        StorageSlot::absolute(start, size).emitted()
    }

    fn emit_modern_hidden_string_literal(&mut self, text: &str, span: Span) -> Absolute {
        let start = self.current_absolute_address();
        for byte in string_literal_storage(text) {
            self.emitter.emit_u8(byte);
        }
        let end = self.current_absolute_address();
        self.record_source_range(
            CodegenSourceRangeKind::StorageInitializer,
            Some("modern hidden string literal".to_string()),
            span,
            start,
            end,
        );
        Absolute::output_relative(start)
    }

    pub(super) fn record_inferred_return_facts(&mut self, slot: StorageSlot) {
        let Some(facts) = &mut self.current_inferred_routine_facts else {
            return;
        };
        facts.saw_value_return = true;
        if slot.space != AddressSpace::ZeroPage
            || slot.address != u16::from(runtime_zp::ARGS.address())
            || !matches!(slot.size, 1 | 2)
        {
            facts.returns_a_equals_a0_candidate = false;
            facts.returns_a_equals_a1_candidate = false;
            return;
        }
        // Raw fact equality is not an equality proof: distinct untracked
        // computations can both be Unknown. Reuse the tracker's conservative
        // register/value proof for memory-content aliases as well as slots.
        if slot.size == 1 {
            let value = ValueFact::SlotByte {
                slot,
                byte_index: 0,
            };
            let memory = self.processor.memory_value(slot, 0);
            if !self.processor.accumulator_matches_load_result(value)
                && !memory.is_some_and(|value| self.processor.accumulator_value_matches(value))
            {
                facts.returns_a_equals_a0_candidate = false;
            }
            facts.returns_a_equals_a1_candidate = false;
            return;
        }

        let high = ValueFact::SlotByte {
            slot,
            byte_index: 1,
        };
        let high_memory = self.processor.memory_value(slot, 1);
        if !self.processor.accumulator_matches_load_result(high)
            && !high_memory.is_some_and(|value| self.processor.accumulator_value_matches(value))
        {
            facts.returns_a_equals_a1_candidate = false;
        }
        let low = ValueFact::SlotByte {
            slot,
            byte_index: 0,
        };
        let low_memory = self.processor.memory_value(slot, 0);
        if !self.processor.accumulator_matches_load_result(low)
            && !low_memory.is_some_and(|value| self.processor.accumulator_value_matches(value))
        {
            facts.returns_a_equals_a0_candidate = false;
        }
    }

    fn allocate_routine_storage(
        &mut self,
        routine: &Routine,
        include_params: bool,
    ) -> HashMap<String, StorageSlot> {
        // Use globals to resolve local address aliases, but do not expose them
        // as routine locals after allocation.
        let mut symbols = self.layout.symbols.clone();
        let mut routine_names = std::collections::HashSet::new();
        if include_params {
            for param in &routine.params {
                let Some(element_size) = type_size_with_records(&param.ty, &self.record_layouts)
                else {
                    continue;
                };
                let slot_size = if decl_is_array_like(param) {
                    2
                } else if let Some(slot_size) =
                    storage_size_with_records(&param.ty, &self.record_layouts)
                {
                    slot_size
                } else {
                    continue;
                };
                let pointee_size = pointee_size_with_records(&param.ty, &self.record_layouts);
                for entry in &param.entries {
                    let address = self.layout.allocate(slot_size);
                    let slot = if decl_is_array_like(param) {
                        StorageSlot::array(address, element_size, ArrayStorage::Pointer)
                    } else if let Some(pointee_size) = pointee_size {
                        StorageSlot::pointer(address, pointee_size)
                    } else {
                        StorageSlot::absolute(address, slot_size)
                    }
                    .record(record_id_for_type(&param.ty, &self.record_layouts))
                    .signed(slot_signed_for_type(&param.ty));
                    let name = normalize_name(&entry.name);
                    routine_names.insert(name.clone());
                    symbols.insert(name, slot);
                }
            }
        }

        for local in &routine.locals {
            if let Decl::Var(decl) = local {
                routine_names.extend(decl.entries.iter().map(|entry| normalize_name(&entry.name)));
                add_var_decl_to_symbols(
                    &mut symbols,
                    decl,
                    &self.record_layouts,
                    &self.numeric_defines,
                    routine_is_current_location(routine),
                    |size| self.layout.allocate(size),
                );
            }
        }

        symbols
            .into_iter()
            .filter(|(name, _)| routine_names.contains(name))
            .collect()
    }
}

fn stmt_list_contains_string_literal(body: &[Stmt]) -> bool {
    body.iter().any(stmt_contains_string_literal)
}

fn stmt_contains_string_literal(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Let { value, .. } => expr_contains_string_literal(value),
        Stmt::Case { selector, arms, .. } => expr_contains_string_literal(selector)
            || arms.iter().any(|arm| arm.guard.as_ref().is_some_and(expr_contains_string_literal) || stmt_list_contains_string_literal(&arm.body)),
        Stmt::Handler { body, .. } => stmt_list_contains_string_literal(std::slice::from_ref(body)),
        Stmt::LexicalBlock { body, .. } => stmt_list_contains_string_literal(body),
        Stmt::Assign { target, value, .. } | Stmt::CompoundAssign { target, value, .. } => {
            expr_contains_string_literal(target) || expr_contains_string_literal(value)
        }
        Stmt::Return { value: Some(expr), .. } | Stmt::Check { expr, .. } | Stmt::Call { expr, .. } => expr_contains_string_literal(expr),
        Stmt::If {
            branches,
            else_body,
            ..
        } => {
            branches.iter().any(|branch| {
                expr_contains_string_literal(&branch.condition)
                    || stmt_list_contains_string_literal(&branch.body)
            }) || stmt_list_contains_string_literal(else_body)
        }
        Stmt::While {
            condition, body, ..
        } => expr_contains_string_literal(condition) || stmt_list_contains_string_literal(body),
        Stmt::DoUntil {
            body, condition, ..
        } => {
            condition.as_ref().is_some_and(expr_contains_string_literal)
                || stmt_list_contains_string_literal(body)
        }
        Stmt::For {
            target,
            start,
            end,
            step,
            body,
            ..
        } => {
            expr_contains_string_literal(target)
                || expr_contains_string_literal(start)
                || expr_contains_string_literal(end)
                || step.as_ref().is_some_and(expr_contains_string_literal)
                || stmt_list_contains_string_literal(body)
        }
        Stmt::UseVariant { .. } | Stmt::Define(_)
        | Stmt::Return { value: None, .. }
        | Stmt::Exit { .. }
        | Stmt::MachineBlock { .. }
        | Stmt::InlineAsm { .. }
        | Stmt::Unsupported { .. } | Stmt::RuntimeFault { .. } => false,
    }
}

fn expr_contains_string_literal(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Selection(selection) => selection.expressions().into_iter().any(expr_contains_string_literal),
        ExprKind::Prepared { statements, value } => stmt_list_contains_string_literal(statements) || expr_contains_string_literal(value),
        ExprKind::String(_) | ExprKind::CString(_) => true,
        ExprKind::Check { expr, .. } | ExprKind::Unary { expr, .. } => expr_contains_string_literal(expr),
        ExprKind::Cast { expr, .. } => expr_contains_string_literal(expr),
        ExprKind::Binary { left, right, .. } => {
            expr_contains_string_literal(left) || expr_contains_string_literal(right)
        }
        ExprKind::Call { callee, args } => {
            expr_contains_string_literal(callee) || args.iter().any(expr_contains_string_literal)
        }
        ExprKind::Field { base, .. } => expr_contains_string_literal(base),
        ExprKind::Index { base, index } => {
            expr_contains_string_literal(base) || expr_contains_string_literal(index)
        }
        ExprKind::Number(_)
        | ExprKind::ContextualMember(_) | ExprKind::RoutineInstance { .. } | ExprKind::TypeRef(_)
        | ExprKind::Char(_)
        | ExprKind::Name(_)
        | ExprKind::CurrentLocation
        | ExprKind::Missing
        | ExprKind::Raw
        | ExprKind::InitializerList(_) => false,
    }
}
