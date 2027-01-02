use super::*;

pub fn generate(program: &Program) -> Result<CodegenOutput, Vec<Diagnostic>> {
    generate_with_origin(program, program_code_origin(program).unwrap_or(CODE_ORIGIN))
}

pub fn generate_with_origin(
    program: &Program,
    origin: u16,
) -> Result<CodegenOutput, Vec<Diagnostic>> {
    let static_initializers = ast_static_initializer_facts(program)?;
    generate_with_options_and_projection_facts(
        program,
        &super::native_real::ClassicNativeRealFacts::default(),
        &super::record_copy::ClassicRecordCopyFacts::default(),
        &super::compound::ClassicCompoundFacts::default(),
        &static_initializers,
        &ClassicCalleeReviews::default(),
        None,
        origin,
        false,
        CodegenProfile::Compat,
        RuntimeTarget::StandaloneSlots,
    )
}

pub fn generate_compatible_with_origin(
    program: &Program,
    origin: u16,
) -> Result<CodegenOutput, Vec<Diagnostic>> {
    generate_profile_with_origin(program, origin, CodegenProfile::Compat)
}

pub fn generate_profile_with_origin(
    program: &Program,
    origin: u16,
    profile: CodegenProfile,
) -> Result<CodegenOutput, Vec<Diagnostic>> {
    let origin = if origin == CODE_ORIGIN {
        program_code_origin(program).unwrap_or(origin)
    } else {
        origin
    };
    let static_initializers = ast_static_initializer_facts(program)?;
    generate_with_options_and_projection_facts(
        program,
        &super::native_real::ClassicNativeRealFacts::default(),
        &super::record_copy::ClassicRecordCopyFacts::default(),
        &super::compound::ClassicCompoundFacts::default(),
        &static_initializers,
        &ClassicCalleeReviews::default(),
        None,
        origin,
        true,
        profile,
        RuntimeTarget::Cartridge,
    )
}

pub fn generate_profile_at_origin(
    program: &Program,
    origin: u16,
    profile: CodegenProfile,
) -> Result<CodegenOutput, Vec<Diagnostic>> {
    let static_initializers = ast_static_initializer_facts(program)?;
    generate_with_options_and_projection_facts(
        program,
        &super::native_real::ClassicNativeRealFacts::default(),
        &super::record_copy::ClassicRecordCopyFacts::default(),
        &super::compound::ClassicCompoundFacts::default(),
        &static_initializers,
        &ClassicCalleeReviews::default(),
        None,
        origin,
        true,
        profile,
        RuntimeTarget::Cartridge,
    )
}

pub(crate) fn generate_profile_with_origin_and_semir_facts(
    program: &Program,
    semir: &crate::semantic::ir::SemProgram,
    origin: Option<CodeOrigin>,
    profile: CodegenProfile,
) -> Result<CodegenOutput, Vec<Diagnostic>> {
    let origin =
        origin.unwrap_or_else(|| program_code_origin(program).unwrap_or(CODE_ORIGIN).into());
    let projection = super::semir::semir_to_cart_projection(semir)?;
    let codegen_program = if projection.record_copies.is_empty() {
        program
    } else {
        &projection.program
    };
    generate_with_options_and_projection_facts(
        codegen_program,
        &projection.native_real,
        &projection.record_copies,
        &projection.compound_operations,
        &projection.static_initializers,
        &projection.callee_reviews,
        Some(&projection.record_layouts),
        origin,
        true,
        profile,
        RuntimeTarget::Cartridge,
    )
}

pub fn generate_semir_profile_with_origin(
    program: &crate::semantic::ir::SemProgram,
    origin: u16,
    profile: CodegenProfile,
) -> Result<CodegenOutput, Vec<Diagnostic>> {
    let source_origin = program.origin.map(|origin| origin.address);
    if super::standalone::has_cart_runtime_extensions(program)? {
        let projection = super::semir::semir_to_cart_projection(program)?;
        let origin = if origin == CODE_ORIGIN {
            source_origin
                .or_else(|| program_code_origin(&projection.program))
                .unwrap_or(origin)
        } else {
            origin
        };
        return super::standalone::generate_semir_cart_profile_at_origin(program, origin, profile);
    }
    let projection = super::semir::semir_to_cart_projection(program)?;
    let origin = if origin == CODE_ORIGIN {
        source_origin
            .or_else(|| program_code_origin(&projection.program))
            .unwrap_or(origin)
    } else {
        origin
    };
    let mut output = generate_with_options_and_projection_facts(
        &projection.program,
        &projection.native_real,
        &projection.record_copies,
        &projection.compound_operations,
        &projection.static_initializers,
        &projection.callee_reviews,
        Some(&projection.record_layouts),
        origin,
        true,
        profile,
        RuntimeTarget::Cartridge,
    )?;
    super::semir::apply_storage_display_names(&mut output, &projection.storage_display_names);
    Ok(output)
}

/// Generate classic code from validated SemIR at an exact origin, selecting the
/// existing runtime linker without re-analyzing source or changing capabilities.
pub fn generate_semir_profile_at_origin_with_runtime(
    program: &crate::semantic::ir::SemProgram,
    origin: u16,
    profile: CodegenProfile,
    runtime: crate::compiler::Runtime,
) -> Result<CodegenOutput, Vec<Diagnostic>> {
    match runtime {
        crate::compiler::Runtime::ActionCart => {
            generate_semir_profile_at_origin(program, origin, profile)
        }
        crate::compiler::Runtime::Standalone => {
            super::standalone::generate_semir_standalone_profile_at_origin(program, origin, profile)
        }
    }
}

pub(crate) fn generate_semir_profile_at_origin(
    program: &crate::semantic::ir::SemProgram,
    origin: impl Into<CodeOrigin>,
    profile: CodegenProfile,
) -> Result<CodegenOutput, Vec<Diagnostic>> {
    if super::standalone::has_cart_runtime_extensions(program)? {
        return super::standalone::generate_semir_cart_profile_at_origin(program, origin, profile);
    }
    let projection = super::semir::semir_to_cart_projection(program)?;
    let mut output = generate_with_options_and_projection_facts(
        &projection.program,
        &projection.native_real,
        &projection.record_copies,
        &projection.compound_operations,
        &projection.static_initializers,
        &projection.callee_reviews,
        Some(&projection.record_layouts),
        origin,
        true,
        profile,
        RuntimeTarget::Cartridge,
    )?;
    super::semir::apply_storage_display_names(&mut output, &projection.storage_display_names);
    Ok(output)
}

pub(super) fn generate_with_options_and_projection_facts(
    program: &Program,
    native_real: &super::native_real::ClassicNativeRealFacts,
    record_copies: &super::record_copy::ClassicRecordCopyFacts,
    compound_operations: &super::compound::ClassicCompoundFacts,
    static_initializers: &ClassicStaticInitializerFacts,
    callee_reviews: &ClassicCalleeReviews,
    record_layouts: Option<&RecordLayouts>,
    origin: impl Into<CodeOrigin>,
    segment_storage: bool,
    profile: CodegenProfile,
    runtime_target: RuntimeTarget,
) -> Result<CodegenOutput, Vec<Diagnostic>> {
    generate_with_options_and_requirements_with_projection_facts(
        program,
        native_real,
        record_copies,
        compound_operations,
        static_initializers,
        callee_reviews,
        record_layouts,
        origin,
        segment_storage,
        profile,
        runtime_target,
        None,
    )
    .map(|(output, _)| output)
}

pub(super) fn generate_with_options_and_requirements_with_projection_facts(
    program: &Program,
    native_real: &super::native_real::ClassicNativeRealFacts,
    record_copies: &super::record_copy::ClassicRecordCopyFacts,
    compound_operations: &super::compound::ClassicCompoundFacts,
    static_initializers: &ClassicStaticInitializerFacts,
    callee_reviews: &ClassicCalleeReviews,
    record_layouts: Option<&RecordLayouts>,
    origin: impl Into<CodeOrigin>,
    segment_storage: bool,
    profile: CodegenProfile,
    runtime_target: RuntimeTarget,
    runtime_error: Option<&str>,
) -> Result<(CodegenOutput, Vec<String>), Vec<Diagnostic>> {
    let CodeOrigin {
        load,
        program: origin,
    } = origin.into();
    let storage_base = if segment_storage { origin } else { DATA_BASE };
    let record_layouts = record_layouts
        .cloned()
        .unwrap_or_else(|| collect_record_layouts(program));
    validate_aggregate_static_initializer_facts(program, &record_layouts, static_initializers)?;
    let mut routines = collect_routine_info(program, &record_layouts, runtime_target)?;
    for (name, facts) in &callee_reviews.contracts {
        if let Some(info) = routines.get_mut(name) {
            info.facts.returns_a_equals_a0 = facts.returns_a_equals_a0;
            info.effects = super::reviewed::classic_call_effects(facts);
        }
    }
    let runtime_error_target = match runtime_error {
        Some(name) => RuntimeHelperTarget::Label(
            routines
                .get(&normalize_name(name))
                .expect("selected Error routine is part of the runtime projection")
                .label
                .clone(),
        ),
        None => RuntimeHelperTarget::Absolute(Absolute::new(crate::integer6502::CARTRIDGE_ERROR)),
    };
    let routine_assignment_targets = collect_routine_assignment_targets(program, &routines);
    let numeric_defines = collect_numeric_defines(program);
    match profile {
        CodegenProfile::Compat => validate_compatible_source_surface(program, &routines)?,
        CodegenProfile::Modern => validate_modern_source_surface(program, &routines)?,
    }
    let layout = if segment_storage {
        StorageLayout::empty(storage_base)
    } else {
        StorageLayout::from_program(
            program,
            storage_base,
            segment_storage,
            &record_layouts,
            &numeric_defines,
            static_initializers,
        )
    };
    let callable_pointers = collect_global_callable_pointers(program);
    let machine_defines = collect_machine_defines(program);
    let mut generator = Generator {
        emitter: Emitter::with_origin(origin),
        layout,
        record_layouts,
        routines,
        callable_pointers,
        numeric_defines,
        machine_defines,
        runtime_helpers: RuntimeHelperTargets::default_for_target(runtime_target),
        runtime_error_target,
        uses_runtime_fault: false,
        used_default_runtime_helpers: BTreeSet::new(),
        used_sargs_overrides: Vec::new(),
        used_wide_helpers: BTreeSet::new(),
        routine_assignment_targets,
        local_symbols: HashMap::new(),
        local_callable_pointers: HashMap::new(),
        storage_symbols: Vec::new(),
        source_ranges: Vec::new(),
        current_return_slot: None,
        diagnostics: Vec::new(),
        label_counter: 0,
        exit_labels: Vec::new(),
        profile,
        segment_storage,
        processor: ProcessorState::default(),
        straight_line_store_y: None,
        y_constant_store_lookahead: None,
        label_store_y_hints: HashMap::new(),
        label_byte_values: HashMap::new(),
        last_label_position: None,
        compatible_cursor: segment_storage.then_some(origin),
        skipped_ranges: Vec::new(),
        last_routine_label: None,
        program_entry_label: None,
        last_routine_ended_with_rts: false,
        routine_addresses: Vec::new(),
        routine_ranges: Vec::new(),
        routine_signatures: Vec::new(),
        current_routine_effects: None,
        current_routine_has_effect_contract: false,
        current_inferred_routine_facts: None,
        current_modern_routine_layout: ModernRoutineLayout::default(),
        preserve_modern_routine_layout: false,
        machine_blocks: Vec::new(),
        optimizations: Vec::new(),
        proofs: Vec::new(),
        proof_attempts: Vec::new(),
        branch_inversion_candidates: Vec::new(),
        deferred_output_cursor: origin,
        suppress_implicit_rts_once: false,
        inline_byte_constant_shift: false,
        native_real: native_real.clone(),
        record_copies: record_copies.clone(),
        compound_operations: compound_operations.clone(),
        callee_reviews: callee_reviews.clone(),
        static_initializers: static_initializers.clone(),
        native_real_literal_pool: BTreeMap::new(),
        current_native_real_scope: None,
        current_record_copy_scope: None,
        native_real_fact_suppression: 0,
        used_atari_fpp_services: BTreeSet::new(),
    };
    generator.generate_program(program, load);
    generator.finish_with_runtime_requirements()
}

fn ast_static_initializer_facts(
    program: &Program,
) -> Result<ClassicStaticInitializerFacts, Vec<Diagnostic>> {
    if let Some(span) = unprojected_type_span(program) {
        return Err(vec![Diagnostic::new(span,
            "this type construct requires semantic lowering; use the compiler entry point or SemIR code generation")]);
    }
    let record_layouts = collect_record_layouts(program);
    if !program.modules.iter().any(|module| {
        module.items.iter().any(|item| match item {
            Item::Declaration(Decl::Var(decl)) => {
                var_decl_has_aggregate_initializer(decl, &record_layouts)
            }
            Item::Routine(routine) => routine.locals.iter().any(|decl| match decl {
                Decl::Var(decl) => var_decl_has_aggregate_initializer(decl, &record_layouts),
                _ => false,
            }),
            _ => false,
        })
    }) {
        return Ok(ClassicStaticInitializerFacts::default());
    }

    let model = crate::semantic::analyze(program)?;
    let semir = crate::semantic::ir::lower_program(program, &model);
    Ok(super::semir::semir_to_projection(&semir)?.static_initializers)
}

fn validate_aggregate_static_initializer_facts(
    program: &Program,
    record_layouts: &RecordLayouts,
    static_initializers: &ClassicStaticInitializerFacts,
) -> Result<(), Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();
    for module in &program.modules {
        for item in &module.items {
            match item {
                Item::Generator(generator) => diagnostics.push(Diagnostic::new(generator.span,
                    "GENERATOR requires semantic lowering through the compiler or SemIR entry point")),
                Item::Declaration(Decl::Var(decl)) => validate_var_decl_static_initializer_facts(
                    decl,
                    record_layouts,
                    static_initializers,
                    &mut diagnostics,
                ),
                Item::Routine(routine) => {
                    for declaration in &routine.locals {
                        if let Decl::Var(decl) = declaration {
                            validate_var_decl_static_initializer_facts(
                                decl,
                                record_layouts,
                                static_initializers,
                                &mut diagnostics,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(diagnostics)
    }
}

fn validate_var_decl_static_initializer_facts(
    decl: &VarDecl,
    record_layouts: &RecordLayouts,
    static_initializers: &ClassicStaticInitializerFacts,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let aggregate = record_id_for_type(&decl.ty, record_layouts).is_some();
    for entry in &decl.entries {
        if decl.qualifiers.is_const_array || entry.placement.is_some() {
            diagnostics.push(Diagnostic::new(entry.span,
                "CONST and AT arrays require semantic lowering through the compiler or SemIR entry point"));
            continue;
        }
        let Some(ExprKind::InitializerList(elements)) =
            entry.initializer.as_ref().map(|value| &value.kind)
        else { continue };
        if let Some(call) = elements.iter().find(|element|
            matches!(element.kind, InitializerElementKind::Invocation { .. }))
        {
            diagnostics.push(Diagnostic::new(call.span,
                "unexpanded initializer call requires semantic lowering"));
        } else if aggregate && static_initializers.get(entry).is_none() {
            diagnostics.push(Diagnostic::new(
                entry.span,
                format!(
                    "aggregate initializer for `{}` is missing resolved semantic layout facts",
                    entry.name
                ),
            ));
        }
    }
}

fn var_decl_has_aggregate_initializer(decl: &VarDecl, record_layouts: &RecordLayouts) -> bool {
    record_id_for_type(&decl.ty, record_layouts).is_some()
        && decl.entries.iter().any(|entry| {
            matches!(
                entry
                    .initializer
                    .as_ref()
                    .map(|initializer| &initializer.kind),
                Some(ExprKind::InitializerList(_))
            )
        })
}

// This legacy entry point has no semantic type facts. Never guess an enum's
// layout or a named FUNC result from unresolved AST spelling.
fn unprojected_type_span(program: &Program) -> Option<Span> {
    fn named_result(kind: &RoutineKind) -> bool {
        matches!(kind, RoutineKind::Func { return_type } if matches!(return_type.base, TypeBase::Named(_)))
    }
    fn declaration(decl: &Decl) -> Option<Span> {
        match decl {
            Decl::Type(decl) => match &decl.definition {
                TypeDefinition::Alias(_) | TypeDefinition::Enum(_) | TypeDefinition::Variant(_) | TypeDefinition::Union(_) => Some(decl.span),
                TypeDefinition::Record(fields) => fields.iter().find_map(variable),
            },
            Decl::Record(decl) => decl.fields.iter().find_map(variable),
            Decl::Var(decl) => variable(decl),
            Decl::Const(decl) if matches!(decl.declared_type, Some(ConstDeclaredType::Named(_))) => Some(decl.span),
            _ => None,
        }
    }
    fn variable(decl: &VarDecl) -> Option<Span> {
        matches!(&decl.ty.base, TypeBase::Callable(callable) if named_result(&callable.kind)).then_some(decl.span)
    }
    fn statement(stmt: &Stmt) -> Option<Span> {
        match stmt {
            Stmt::LexicalBlock { declarations, body, .. } => declarations.iter().find_map(declaration).or_else(|| body.iter().find_map(statement)),
            Stmt::Case { arms, .. } => arms.iter().flat_map(|arm| &arm.body).find_map(statement),
            Stmt::If { branches, else_body, .. } => branches.iter().flat_map(|branch| &branch.body).chain(else_body).find_map(statement),
            Stmt::While { body, .. } | Stmt::DoUntil { body, .. } | Stmt::For { body, .. } => body.iter().find_map(statement),
            _ => None,
        }
    }
    program.modules.iter().flat_map(|m| &m.items).find_map(|item| match item {
        Item::Declaration(decl) => declaration(decl),
        Item::Routine(routine) => named_result(&routine.kind).then_some(routine.span)
            .or_else(|| routine.params.iter().find_map(variable))
            .or_else(|| routine.locals.iter().find_map(declaration))
            .or_else(|| routine.body.iter().find_map(statement)),
        Item::Statement(stmt) => statement(stmt),
        _ => None,
    })
}

fn program_code_origin(program: &Program) -> Option<u16> {
    if let Some(origin) = &program.origin
        && let Some(address) = constant_u16(&origin.address)
    {
        return Some(address);
    }

    let mut appmhi_low = None;
    let mut appmhi_high = None;
    let mut codebase_low = None;
    let mut codebase_high = None;

    for module in &program.modules {
        for item in &module.items {
            let Item::Set(set) = item else {
                continue;
            };
            let Some(address) = constant_u16(&set.address) else {
                continue;
            };
            let Some(value) = constant_u16(&set.value) else {
                continue;
            };
            match address {
                0x000E => {
                    appmhi_low = Some(value & 0x00FF);
                    appmhi_high = Some(value >> 8);
                }
                0x000F => appmhi_high = Some(value & 0x00FF),
                0x0491 => {
                    codebase_low = Some(value & 0x00FF);
                    codebase_high = Some(value >> 8);
                }
                0x0492 => codebase_high = Some(value & 0x00FF),
                _ => {}
            }
        }
    }

    let appmhi = appmhi_low
        .zip(appmhi_high)
        .map(|(low, high)| low | (high << 8));
    let codebase = codebase_low
        .zip(codebase_high)
        .map(|(low, high)| low | (high << 8));

    match (appmhi, codebase) {
        (Some(appmhi), Some(codebase)) if appmhi == codebase => Some(appmhi),
        (Some(appmhi), None) => Some(appmhi),
        (None, Some(codebase)) => Some(codebase),
        _ => None,
    }
}
