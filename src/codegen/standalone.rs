use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::runtime_bindings::{BindingTarget, binding_key, parse_bindings};
use crate::runtime_source::{RuntimeUnit, resolve_runtime_unit};

const INTERNAL_SYSLIB_MODULE: &str = "ACTION.RUNTIME.SYSLIB";

pub(crate) fn generate_semir_standalone_profile_at_origin(
    semir: &crate::semantic::ir::SemProgram,
    origin: impl Into<CodeOrigin>,
    profile: CodegenProfile,
) -> Result<CodegenOutput, Vec<Diagnostic>> {
    let origin = origin.into();
    let program_entry = semir
        .program_entry_routine()
        .map(|routine| routine.symbol.name.clone());
    let application_projection = super::semir::semir_to_projection(semir)?;
    let storage_display_names = application_projection.storage_display_names;
    let static_initializers = application_projection.static_initializers;
    let mut application = application_projection.program;
    let mut native_real = application_projection.native_real;
    let record_copies = application_projection.record_copies;
    let mut compound_operations = application_projection.compound_operations;
    let mut record_layouts = application_projection.record_layouts;
    reject_absolute_helper_overrides(&application)?;
    let local_helper_overrides = local_helper_overrides(&application);

    let external_interfaces = external_interfaces(semir);
    let referenced_names = referenced_external_names(&application, &external_interfaces);
    let bindings = parse_bindings(crate::runtime::Runtime::Standalone)?;

    let mut roots_by_unit = BTreeMap::<RuntimeUnit, BTreeSet<String>>::new();
    let mut external_roots = BTreeMap::new();
    for external_name in referenced_names {
        let interface = &external_interfaces[&external_name];
        let target = bindings
            .get(&binding_key(&interface.qualified_name))
            .ok_or_else(|| {
                diagnostic(format!(
                    "standalone runtime has no binding for external `{}`",
                    interface.qualified_name
                ))
            })?;
        let BindingTarget::RuntimeRoutine { unit, routine } = target else {
            return Err(diagnostic(format!(
                "standalone binding for external `{}` is an absolute address",
                interface.qualified_name
            )));
        };
        let unit = resolve_runtime_unit(unit)?;
        roots_by_unit
            .entry(unit.clone())
            .or_default()
            .insert(routine.clone());
        external_roots.insert(
            external_name,
            ExternalRuntimeRoot {
                unit,
                routine: routine.clone(),
            },
        );
    }

    let resident = crate::runtime_source::select_runtime_image(&roots_by_unit)?;
    let mut callee_reviews = application_projection.callee_reviews;
    let sys_reviews = external_roots.iter().filter_map(|(name, root)| {
        let interface = &external_interfaces[name];
        let review = crate::callee6502::sys_review::SysReview::for_interface(&interface.qualified_name)?;
        (review.matches_signature(&interface.signature)
            && review.matches_linked(&resident.image, &root.unit.name, &root.routine))
            .then_some((name.clone(), review))
    }).collect::<Vec<_>>();
    let projection = runtime_image_projection(resident.image.semir)?;
    native_real.extend(projection.native_real.clone());
    compound_operations.extend(projection.compound_operations.clone());
    record_layouts.extend(projection.record_layouts.clone());
    validate_external_signatures(
        &external_roots,
        &external_interfaces,
        &projection,
        &resident.image.routine_units,
    )?;
    let resident_names = projection.routine_names();
    let rename_external = external_roots
        .iter()
        .map(|(external, root)| {
            let implementation = resident_names
                .get(&root.routine.to_ascii_uppercase())
                .ok_or_else(|| {
                    diagnostic(format!(
                        "embedded {} has no implementation routine `{}`",
                        root.unit.name, root.routine
                    ))
                })?;
            Ok((external.clone(), implementation.clone()))
        })
        .collect::<Result<BTreeMap<_, _>, Vec<Diagnostic>>>()?;
    for (name, review) in sys_reviews {
        callee_reviews.sys.insert(normalize_name(&rename_external[&name]), (review, None));
    }
    rewrite_program_names(&mut application, &rename_external);
    remove_external_routines(&mut application);

    let runtime_items = projection
        .ast
        .modules
        .iter()
        .flat_map(|module| module.items.iter().cloned())
        .collect::<Vec<_>>();
    let mut preflight = application.clone();
    // Preflight must respect the same fixed allocation controls as emission.
    // A runtime prefix can otherwise overrun a later application cursor reset.
    preflight.modules =
        insert_runtime_after_application_layout(preflight.modules, runtime_items.clone());
    let (_, classic_runtime_requirements) =
        super::driver::generate_with_options_and_requirements_with_projection_facts(
            &preflight,
            &native_real,
            &record_copies,
            &compound_operations,
            &static_initializers,
            &callee_reviews,
            Some(&record_layouts),
            origin,
            true,
            profile,
            RuntimeTarget::StandaloneSlots,
            None,
        )?;
    let helper_roots = classic_runtime_requirements
        .into_iter()
        .collect::<BTreeSet<_>>();
    let selected_syslib = crate::runtime_source::select_runtime_unit(
        "syslib.act",
        INTERNAL_SYSLIB_MODULE,
        &helper_roots,
    )?;
    let syslib = runtime_image_projection(selected_syslib.semir)?;
    compound_operations.extend(syslib.compound_operations.clone());
    record_layouts.extend(syslib.record_layouts.clone());
    let syslib_names = syslib.routine_names();

    let mut runtime_items = runtime_items;
    let mut helper_sets = Vec::new();
    for item in syslib
        .ast
        .modules
        .iter()
        .flat_map(|module| module.items.iter().cloned())
    {
        if matches!(item, Item::Set(_)) {
            helper_sets.push(item);
        } else {
            runtime_items.push(item);
        }
    }
    let runtime_routine_names = item_routine_names(&runtime_items);
    let runtime_declaration_names = item_declaration_names(&runtime_items);

    let mut modules = Vec::new();
    if !helper_sets.is_empty() {
        modules.push(Module { items: helper_sets });
    }
    modules.extend(insert_runtime_after_application_layout(
        application.modules,
        runtime_items,
    ));
    application.modules = modules;

    let (mut output, _) = super::driver::generate_with_options_and_requirements_with_projection_facts(
        &application,
        &native_real,
        &record_copies,
        &compound_operations,
        &static_initializers,
        &callee_reviews,
        Some(&record_layouts),
        origin,
        true,
        profile,
        RuntimeTarget::StandaloneSlots,
        syslib_names.get("ERROR").map(String::as_str),
    )?;
    append_runtime_binding_metadata(
        &mut output,
        profile,
        &helper_roots,
        &syslib_names,
        &external_roots,
        &resident_names,
        &external_interfaces,
        &local_helper_overrides,
    );
    projection.append_routine_display_names(&mut output);
    syslib.append_routine_display_names(&mut output);
    suppress_source_ranges_for_routines(&mut output, &runtime_routine_names);
    suppress_source_ranges_for_declarations(&mut output, &runtime_declaration_names);
    if let Some(program_entry) = program_entry {
        let address = output
            .routine_addresses
            .iter()
            .find(|routine| routine.name == program_entry)
            .map(|routine| routine.address)
            .ok_or_else(|| {
                diagnostic(format!(
                    "classic standalone output lost application entry `{program_entry}`"
                ))
            })?;
        output.run_address = address;
        output.map.run_address = address;
    }
    output.map.runtime = crate::runtime::Runtime::Standalone;
    super::semir::apply_storage_display_names(&mut output, &storage_display_names);
    Ok(output)
}

pub(crate) fn has_cart_runtime_extensions(
    semir: &crate::semantic::ir::SemProgram,
) -> Result<bool, Vec<Diagnostic>> {
    let bindings = parse_bindings(crate::runtime::Runtime::ActionCart)?;
    let interfaces = external_interfaces(semir);
    let application = super::semir::semir_to_cart_projection(semir)?.program;
    let referenced = referenced_external_names(&application, &interfaces);
    Ok(referenced.iter().any(|name| {
        interfaces.get(name).is_some_and(|interface| {
            matches!(
                bindings.get(&binding_key(&interface.qualified_name)),
                Some(BindingTarget::RuntimeRoutine { .. })
            )
        })
    }))
}

pub(crate) fn generate_semir_cart_profile_at_origin(
    semir: &crate::semantic::ir::SemProgram,
    origin: impl Into<CodeOrigin>,
    profile: CodegenProfile,
) -> Result<CodegenOutput, Vec<Diagnostic>> {
    let program_entry = semir
        .program_entry_routine()
        .map(|routine| routine.symbol.name.clone());
    let application_projection = super::semir::semir_to_cart_projection(semir)?;
    let storage_display_names = application_projection.storage_display_names;
    let static_initializers = application_projection.static_initializers;
    let mut application = application_projection.program;
    let mut native_real = application_projection.native_real;
    let record_copies = application_projection.record_copies;
    let mut compound_operations = application_projection.compound_operations;
    let mut record_layouts = application_projection.record_layouts;

    let external_interfaces = external_interfaces(semir);
    let referenced_names = referenced_external_names(&application, &external_interfaces);
    let bindings = parse_bindings(crate::runtime::Runtime::ActionCart)?;
    let mut roots_by_unit = BTreeMap::<RuntimeUnit, BTreeSet<String>>::new();
    let mut external_roots = BTreeMap::new();
    for external_name in referenced_names {
        let interface = &external_interfaces[&external_name];
        let Some(BindingTarget::RuntimeRoutine { unit, routine }) =
            bindings.get(&binding_key(&interface.qualified_name))
        else {
            continue;
        };
        let unit = resolve_runtime_unit(unit)?;
        roots_by_unit
            .entry(unit.clone())
            .or_default()
            .insert(routine.clone());
        external_roots.insert(
            external_name,
            ExternalRuntimeRoot {
                unit,
                routine: routine.clone(),
            },
        );
    }

    let resident = crate::runtime_source::select_runtime_image(&roots_by_unit)?;
    let projection = runtime_image_projection(resident.image.semir)?;
    native_real.extend(projection.native_real.clone());
    compound_operations.extend(projection.compound_operations.clone());
    record_layouts.extend(projection.record_layouts.clone());
    validate_external_signatures(
        &external_roots,
        &external_interfaces,
        &projection,
        &resident.image.routine_units,
    )?;
    let resident_names = projection.routine_names();
    let rename_external = external_roots
        .iter()
        .map(|(external, root)| {
            let implementation = resident_names
                .get(&root.routine.to_ascii_uppercase())
                .ok_or_else(|| {
                    diagnostic(format!(
                        "embedded {} has no implementation routine `{}`",
                        root.unit.name, root.routine
                    ))
                })?;
            Ok((external.clone(), implementation.clone()))
        })
        .collect::<Result<BTreeMap<_, _>, Vec<Diagnostic>>>()?;
    rewrite_program_names(&mut application, &rename_external);
    remove_external_routines_named(&mut application, external_roots.keys());

    let runtime_items = projection
        .ast
        .modules
        .iter()
        .flat_map(|module| module.items.iter().cloned())
        .collect::<Vec<_>>();
    let runtime_routine_names = item_routine_names(&runtime_items);
    let runtime_declaration_names = item_declaration_names(&runtime_items);
    application.modules =
        insert_runtime_after_application_layout(application.modules, runtime_items);

    let mut output = super::driver::generate_with_options_and_projection_facts(
        &application,
        &native_real,
        &record_copies,
        &compound_operations,
        &static_initializers,
        &application_projection.callee_reviews,
        Some(&record_layouts),
        origin,
        true,
        profile,
        RuntimeTarget::Cartridge,
    )?;
    projection.append_routine_display_names(&mut output);
    suppress_source_ranges_for_routines(&mut output, &runtime_routine_names);
    suppress_source_ranges_for_declarations(&mut output, &runtime_declaration_names);
    if let Some(program_entry) = program_entry {
        let address = output
            .routine_addresses
            .iter()
            .find(|routine| routine.name == program_entry)
            .map(|routine| routine.address)
            .ok_or_else(|| {
                diagnostic(format!(
                    "classic cart output lost application entry `{program_entry}`"
                ))
            })?;
        output.run_address = address;
        output.map.run_address = address;
    }
    output.map.runtime = crate::runtime::Runtime::ActionCart;
    super::semir::apply_storage_display_names(&mut output, &storage_display_names);
    Ok(output)
}

fn insert_runtime_after_application_layout(
    mut application: Vec<Module>,
    runtime_items: Vec<Item>,
) -> Vec<Module> {
    if runtime_items.is_empty() {
        return application;
    }

    let insertion = application
        .iter()
        .enumerate()
        .rev()
        .find_map(|(module_index, module)| {
            module
                .items
                .iter()
                .rposition(|item| matches!(item, Item::Declaration(_) | Item::Routine(_)))
                .map(|item_index| (module_index, item_index + 1))
        });
    let Some((module_index, item_index)) = insertion else {
        application.push(Module {
            items: runtime_items,
        });
        return application;
    };

    let trailing_items = application[module_index].items.split_off(item_index);
    application.insert(
        module_index + 1,
        Module {
            items: runtime_items,
        },
    );
    if !trailing_items.is_empty() {
        application.insert(
            module_index + 2,
            Module {
                items: trailing_items,
            },
        );
    }
    application
}

#[derive(Clone)]
struct ExternalInterface {
    qualified_name: String,
    signature: crate::semantic::ir::SemRoutineSignature,
}

#[derive(Clone)]
struct ExternalRuntimeRoot {
    unit: RuntimeUnit,
    routine: String,
}

fn external_interfaces(
    semir: &crate::semantic::ir::SemProgram,
) -> BTreeMap<String, ExternalInterface> {
    semir
        .modules
        .iter()
        .flat_map(|module| &module.items)
        .filter_map(|item| match item {
            crate::semantic::ir::SemItem::Routine(routine) if routine.is_external => Some((
                routine.symbol.name.clone(),
                ExternalInterface {
                    qualified_name: routine.symbol.qualified_name.clone(),
                    signature: routine.signature.clone(),
                },
            )),
            _ => None,
        })
        .collect()
}

struct RuntimeProjection {
    semir: crate::semantic::ir::SemProgram,
    ast: Program,
    native_real: super::native_real::ClassicNativeRealFacts,
    compound_operations: super::compound::ClassicCompoundFacts,
    record_layouts: RecordLayouts,
}

impl RuntimeProjection {
    fn append_routine_display_names(&self, output: &mut CodegenOutput) {
        output.map.runtime_routine_names.extend(
            crate::runtime_source::routine_declaration_names(&self.semir),
        );
    }

    fn routine_names(&self) -> BTreeMap<String, String> {
        self.semir
            .modules
            .iter()
            .flat_map(|module| &module.items)
            .filter_map(|item| match item {
                crate::semantic::ir::SemItem::Routine(routine) => Some((
                    source_routine_name(&routine.symbol.qualified_name).to_ascii_uppercase(),
                    routine.symbol.name.clone(),
                )),
                _ => None,
            })
            .collect()
    }
}

fn runtime_image_projection(
    semir: crate::semantic::ir::SemProgram,
) -> Result<RuntimeProjection, Vec<Diagnostic>> {
    let projection = super::semir::semir_to_projection(&semir)?;
    Ok(RuntimeProjection {
        semir,
        ast: projection.program,
        native_real: projection.native_real,
        compound_operations: projection.compound_operations,
        record_layouts: projection.record_layouts,
    })
}

fn validate_external_signatures(
    roots: &BTreeMap<String, ExternalRuntimeRoot>,
    interfaces: &BTreeMap<String, ExternalInterface>,
    runtime: &RuntimeProjection,
    routine_units: &BTreeMap<String, RuntimeUnit>,
) -> Result<(), Vec<Diagnostic>> {
    for (external, root) in roots {
        let interface = &interfaces[external];
        if routine_units.get(&root.routine.to_ascii_uppercase()) != Some(&root.unit) {
            return Err(diagnostic(format!(
                "embedded {} has no implementation routine `{}`",
                root.unit.name, root.routine
            )));
        }
        let implementation = runtime
            .semir
            .modules
            .iter()
            .flat_map(|module| &module.items)
            .find_map(|item| match item {
                crate::semantic::ir::SemItem::Routine(routine)
                    if source_routine_name(&routine.symbol.qualified_name)
                        .eq_ignore_ascii_case(&root.routine) =>
                {
                    Some(routine)
                }
                _ => None,
            });
        let Some(implementation) = implementation else {
            return Err(diagnostic(format!(
                "embedded {} has no implementation routine `{}`",
                root.unit.name, root.routine
            )));
        };
        if interface.signature != implementation.signature {
            return Err(diagnostic(format!(
                "ABI mismatch between external `{}` and runtime implementation `{}.{}`",
                interface.qualified_name, root.unit.name, root.routine
            )));
        }
    }
    Ok(())
}

fn source_routine_name(qualified_name: &str) -> &str {
    qualified_name
        .rsplit(['.', ':'])
        .find(|part| !part.is_empty())
        .unwrap_or(qualified_name)
}

fn item_routine_names(items: &[Item]) -> BTreeSet<String> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Routine(routine) => Some(routine.name.clone()),
            _ => None,
        })
        .collect()
}

fn item_declaration_names(items: &[Item]) -> BTreeSet<String> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Declaration(Decl::Var(decl)) => Some(var_decl_source_name(decl)),
            _ => None,
        })
        .collect()
}

fn suppress_source_ranges_for_declarations(output: &mut CodegenOutput, names: &BTreeSet<String>) {
    output.map.source_ranges.retain_mut(|range| {
        if !range.name.as_ref().is_some_and(|name| names.contains(name)) {
            return true;
        }
        match range.kind {
            CodegenSourceRangeKind::Declaration => false,
            CodegenSourceRangeKind::StorageInitializer => {
                range.source_span = Span::new(0, 0);
                true
            }
            _ => true,
        }
    });
}

fn reject_absolute_helper_overrides(program: &Program) -> Result<(), Vec<Diagnostic>> {
    for module in &program.modules {
        for item in &module.items {
            let Item::Set(set) = item else {
                continue;
            };
            let Some(address) = expr_u16(&set.address) else {
                continue;
            };
            let Some(helper) = RuntimeHelperSlot::from_slot_address(address) else {
                continue;
            };
            if let Some(target) = expr_u16(&set.value) {
                return Err(vec![Diagnostic::new(
                    set.span,
                    format!(
                        "standalone runtime rejects absolute override ${target:04X} for `{}`",
                        helper.name()
                    ),
                )]);
            }
        }
    }
    Ok(())
}

fn local_helper_overrides(program: &Program) -> BTreeMap<RuntimeHelperSlot, String> {
    let mut overrides = BTreeMap::new();
    for module in &program.modules {
        for item in &module.items {
            let Item::Set(set) = item else {
                continue;
            };
            let Some(helper) =
                expr_u16(&set.address).and_then(RuntimeHelperSlot::from_slot_address)
            else {
                continue;
            };
            if let ExprKind::Name(name) = &set.value.kind {
                overrides.insert(helper, name.clone());
            }
        }
    }
    overrides
}

fn referenced_external_names(
    program: &Program,
    interfaces: &BTreeMap<String, ExternalInterface>,
) -> BTreeSet<String> {
    let candidates = interfaces.keys().cloned().collect::<BTreeSet<_>>();
    let mut referenced = BTreeSet::new();
    for module in &program.modules {
        for item in &module.items {
            if matches!(item, Item::Routine(routine) if routine.is_external) {
                continue;
            }
            collect_item_names(item, &candidates, &mut referenced);
        }
    }
    referenced
}

fn remove_external_routines(program: &mut Program) {
    for module in &mut program.modules {
        module
            .items
            .retain(|item| !matches!(item, Item::Routine(routine) if routine.is_external));
    }
}

fn remove_external_routines_named<'a>(
    program: &mut Program,
    names: impl Iterator<Item = &'a String>,
) {
    let names = names
        .map(|name| normalize_name(name))
        .collect::<BTreeSet<_>>();
    for module in &mut program.modules {
        module.items.retain(|item| {
            !matches!(
                item,
                Item::Routine(routine)
                    if routine.is_external && names.contains(&normalize_name(&routine.name))
            )
        });
    }
}

fn append_runtime_binding_metadata(
    output: &mut CodegenOutput,
    profile: CodegenProfile,
    helpers: &BTreeSet<String>,
    syslib_names: &BTreeMap<String, String>,
    external_roots: &BTreeMap<String, ExternalRuntimeRoot>,
    resident_names: &BTreeMap<String, String>,
    interfaces: &BTreeMap<String, ExternalInterface>,
    local_overrides: &BTreeMap<RuntimeHelperSlot, String>,
) {
    for helper in helpers {
        let Some(link_name) = syslib_names.get(&helper.to_ascii_uppercase()) else {
            continue;
        };
        let address = routine_address(output, link_name);
        output.map.runtime_bindings.retain(|binding| {
            !(binding.helper.eq_ignore_ascii_case(helper) && binding.address == address)
        });
        output.map.runtime_bindings.push(CodegenRuntimeBinding {
            helper: helper.clone(),
            implementation: format!("{INTERNAL_SYSLIB_MODULE}::{helper}"),
            address,
            reason: "classic code generation requires a runtime helper".to_string(),
            origin: "embedded SYSLIB.ACT (GPL-3.0)".to_string(),
            suppressed_default: None,
            kind: CodegenRuntimeBindingKind::CompilerHelper,
            license: Some(CodegenRuntimeLicense::Gpl3OrLater),
        });
    }
    for (external, root) in external_roots {
        let Some(link_name) = resident_names.get(&root.routine.to_ascii_uppercase()) else {
            continue;
        };
        output.map.runtime_bindings.push(CodegenRuntimeBinding {
            helper: interfaces[external].qualified_name.clone(),
            implementation: format!("ACTION.RUNTIME.RESIDENT::{}", root.routine),
            address: routine_address(output, link_name),
            reason: "referenced external system-library interface".to_string(),
            origin: format!(
                "embedded {} (GPL-3.0)",
                root.unit.file_name.to_ascii_uppercase()
            ),
            suppressed_default: None,
            kind: CodegenRuntimeBindingKind::SystemInterface,
            license: Some(CodegenRuntimeLicense::Gpl3OrLater),
        });
    }
    for (helper, implementation) in local_overrides {
        let address = routine_address(output, implementation);
        output.map.runtime_bindings.retain(|binding| {
            !(binding.helper.eq_ignore_ascii_case(helper.name()) && binding.address == address)
        });
        output.map.runtime_bindings.push(CodegenRuntimeBinding {
            helper: helper.name().to_string(),
            implementation: implementation.clone(),
            address,
            reason: "source-level local helper override".to_string(),
            origin: "application".to_string(),
            suppressed_default: Some(if *helper == RuntimeHelperSlot::SArgs && profile.enables_modern_optimizations() {
                helper.owned_label()
            } else {
                format!("{INTERNAL_SYSLIB_MODULE}::{}", helper.name())
            }),
            kind: CodegenRuntimeBindingKind::LocalOverride,
            license: None,
        });
    }
}

fn routine_address(output: &CodegenOutput, name: &str) -> Option<u16> {
    output
        .routine_addresses
        .iter()
        .find(|routine| routine.name == name)
        .map(|routine| routine.address)
}

fn expr_u16(expr: &Expr) -> Option<u16> {
    match &expr.kind {
        ExprKind::Number(number) => number.value.and_then(|value| u16::try_from(value).ok()),
        ExprKind::Cast { expr, .. } => expr_u16(expr),
        _ => None,
    }
}

fn diagnostic(message: impl Into<String>) -> Vec<Diagnostic> {
    vec![Diagnostic::new(Span::new(0, 0), message)]
}

fn rewrite_program_names(program: &mut Program, replacements: &BTreeMap<String, String>) {
    for module in &mut program.modules {
        for item in &mut module.items {
            rewrite_item_names(item, replacements);
        }
    }
}

fn rewrite_item_names(item: &mut Item, replacements: &BTreeMap<String, String>) {
    match item {
        Item::Set(set) => {
            rewrite_expr_names(&mut set.address, replacements);
            rewrite_expr_names(&mut set.value, replacements);
        }
        Item::Declaration(decl) => rewrite_decl_names(decl, replacements),
        Item::Routine(routine) => {
            if let Some(address) = &mut routine.system_address {
                rewrite_expr_names(address, replacements);
            }
            for param in &mut routine.params {
                rewrite_var_names(param, replacements);
            }
            for local in &mut routine.locals {
                rewrite_decl_names(local, replacements);
            }
            rewrite_stmt_list_names(&mut routine.body, replacements);
        }
        Item::Statement(stmt) => rewrite_stmt_names(stmt, replacements),
        Item::Generator(_) | Item::Data(_) | Item::Define(_) | Item::Include(_) | Item::Unsupported { .. } => {}
    }
}

fn rewrite_decl_names(decl: &mut Decl, replacements: &BTreeMap<String, String>) {
    match decl {
        Decl::Var(var) => rewrite_var_names(var, replacements),
        Decl::Const(constant) => {
            for entry in &mut constant.entries {
                rewrite_expr_names(&mut entry.value, replacements);
            }
        }
        Decl::Type(decl) => {
            match &mut decl.definition {
                TypeDefinition::Record(fields) | TypeDefinition::Union(fields) => for field in fields { rewrite_var_names(field, replacements); },
                TypeDefinition::Variant(alternatives) => for alternative in alternatives {
                    for field in &mut alternative.fields { rewrite_var_names(field, replacements); }
                },
                TypeDefinition::Alias(_) => {},
                TypeDefinition::Enum(members) => for member in members {
                    if let Some(value) = &mut member.value { rewrite_expr_names(value, replacements); }
                },
            }
        }
        Decl::Record(decl) => {
            for field in &mut decl.fields {
                rewrite_var_names(field, replacements);
            }
        }
    }
}

fn rewrite_var_names(var: &mut VarDecl, replacements: &BTreeMap<String, String>) {
    for entry in &mut var.entries {
        if let Some(size) = &mut entry.size {
            rewrite_expr_names(size, replacements);
        }
        if let Some(initializer) = &mut entry.initializer {
            rewrite_expr_names(initializer, replacements);
        }
    }
}

fn rewrite_stmt_list_names(statements: &mut [Stmt], replacements: &BTreeMap<String, String>) {
    for stmt in statements {
        rewrite_stmt_names(stmt, replacements);
    }
}

fn rewrite_stmt_names(stmt: &mut Stmt, replacements: &BTreeMap<String, String>) {
    match stmt {
        Stmt::Handler { body, .. } => rewrite_stmt_names(body, replacements),
        Stmt::Let { value, .. } => rewrite_expr_names(value, replacements),
        Stmt::Case { selector, arms, .. } => {
            rewrite_expr_names(selector, replacements);
            for arm in arms {
                for label in arm.labels.iter_mut().flatten() {
                    rewrite_expr_names(&mut label.low, replacements);
                    if let Some(high) = &mut label.high { rewrite_expr_names(high, replacements); }
                }
                if let Some(guard) = &mut arm.guard { rewrite_expr_names(guard, replacements); }
                rewrite_stmt_list_names(&mut arm.body, replacements);
            }
        }
        Stmt::LexicalBlock {
            declarations, body, ..
        } => {
            for declaration in declarations {
                rewrite_decl_names(declaration, replacements);
            }
            rewrite_stmt_list_names(body, replacements);
        }
        Stmt::Return { value, .. } => {
            if let Some(value) = value {
                rewrite_expr_names(value, replacements);
            }
        }
        Stmt::Assign { target, value, .. } | Stmt::CompoundAssign { target, value, .. } => {
            rewrite_expr_names(target, replacements);
            rewrite_expr_names(value, replacements);
        }
        Stmt::Check { expr, .. } | Stmt::Call { expr, .. } => rewrite_expr_names(expr, replacements),
        Stmt::MachineBlock { items, .. } => rewrite_machine_items(items, replacements),
        Stmt::InlineAsm { program, .. } => {
            rewrite_machine_items(&mut program.items, replacements);
            for relocation in &mut program.relocations {
                if let crate::asm6502::InlineAsmRelocationTarget::Symbol(name) =
                    &mut relocation.target
                    && let Some(replacement) = replacements.get(name)
                {
                    *name = replacement.clone();
                }
            }
        }
        Stmt::If {
            branches,
            else_body,
            ..
        } => {
            for branch in branches {
                rewrite_expr_names(&mut branch.condition, replacements);
                rewrite_stmt_list_names(&mut branch.body, replacements);
            }
            rewrite_stmt_list_names(else_body, replacements);
        }
        Stmt::While {
            condition, body, ..
        } => {
            rewrite_expr_names(condition, replacements);
            rewrite_stmt_list_names(body, replacements);
        }
        Stmt::DoUntil {
            body, condition, ..
        } => {
            rewrite_stmt_list_names(body, replacements);
            if let Some(condition) = condition {
                rewrite_expr_names(condition, replacements);
            }
        }
        Stmt::For {
            target,
            start,
            end,
            step,
            body,
            ..
        } => {
            rewrite_expr_names(target, replacements);
            rewrite_expr_names(start, replacements);
            rewrite_expr_names(end, replacements);
            if let Some(step) = step {
                rewrite_expr_names(step, replacements);
            }
            rewrite_stmt_list_names(body, replacements);
        }
        Stmt::UseVariant { .. } | Stmt::Define(_) | Stmt::Exit { .. } | Stmt::Unsupported { .. } | Stmt::RuntimeFault { .. } => {}
    }
}

fn rewrite_expr_names(expr: &mut Expr, replacements: &BTreeMap<String, String>) {
    match &mut expr.kind {
        ExprKind::Selection(selection) => { for expr in selection.expressions_mut() { rewrite_expr_names(expr, replacements); } }
        ExprKind::Prepared { statements, value } => { rewrite_stmt_list_names(statements, replacements); rewrite_expr_names(value, replacements); }
        ExprKind::Name(name) => {
            if let Some(replacement) = replacements.get(name) {
                *name = replacement.clone();
                expr.text = replacement.clone();
            }
        }
        ExprKind::InitializerList(elements) => {
            for element in elements {
                if let InitializerElementKind::Address { target, .. } = &mut element.kind
                    && let Some(replacement) = replacements.get(target.display_name())
                {
                    *target = QualifiedName::simple(replacement.clone());
                }
            }
        }
        ExprKind::Check { expr, .. } | ExprKind::Unary { expr, .. } | ExprKind::Cast { expr, .. } => {
            rewrite_expr_names(expr, replacements)
        }
        ExprKind::Binary { left, right, .. } => {
            rewrite_expr_names(left, replacements);
            rewrite_expr_names(right, replacements);
        }
        ExprKind::Call { callee, args } => {
            rewrite_expr_names(callee, replacements);
            for arg in args {
                rewrite_expr_names(arg, replacements);
            }
        }
        ExprKind::Index { base, index } => {
            rewrite_expr_names(base, replacements);
            rewrite_expr_names(index, replacements);
        }
        ExprKind::Field { base, .. } => rewrite_expr_names(base, replacements),
        ExprKind::Missing
        | ExprKind::Raw
        | ExprKind::CurrentLocation
        | ExprKind::ContextualMember(_) | ExprKind::RoutineInstance { .. } | ExprKind::TypeRef(_)
        | ExprKind::Number(_)
        | ExprKind::String(_)
            | ExprKind::CString(_)
        | ExprKind::Char(_) => {}
    }
}

fn rewrite_machine_items(items: &mut [MachineItem], replacements: &BTreeMap<String, String>) {
    for item in items {
        let name = match item {
            MachineItem::Name(name) | MachineItem::AddressByte { name, .. } => Some(name),
            MachineItem::AddressExpr(MachineAddressExpr {
                atom: MachineAddressAtom::Name(name),
                ..
            }) => Some(name),
            _ => None,
        };
        if let Some(name) = name
            && let Some(replacement) = replacements.get(name.display_name())
        {
            *name = QualifiedName::simple(replacement.clone());
        }
    }
}

fn collect_item_names(item: &Item, candidates: &BTreeSet<String>, output: &mut BTreeSet<String>) {
    match item {
        Item::Set(set) => {
            collect_expr_names(&set.address, candidates, output);
            collect_expr_names(&set.value, candidates, output);
        }
        Item::Declaration(decl) => collect_decl_names(decl, candidates, output),
        Item::Routine(routine) => {
            if let Some(address) = &routine.system_address {
                collect_expr_names(address, candidates, output);
            }
            for param in &routine.params {
                collect_var_names(param, candidates, output);
            }
            for local in &routine.locals {
                collect_decl_names(local, candidates, output);
            }
            collect_stmt_list_names(&routine.body, candidates, output);
        }
        Item::Statement(stmt) => collect_stmt_names(stmt, candidates, output),
        Item::Generator(_) | Item::Data(_) | Item::Define(_) | Item::Include(_) | Item::Unsupported { .. } => {}
    }
}

fn collect_decl_names(decl: &Decl, candidates: &BTreeSet<String>, output: &mut BTreeSet<String>) {
    match decl {
        Decl::Var(var) => collect_var_names(var, candidates, output),
        Decl::Const(constant) => {
            for entry in &constant.entries {
                collect_expr_names(&entry.value, candidates, output);
            }
        }
        Decl::Type(decl) => {
            match &decl.definition {
                TypeDefinition::Record(fields) | TypeDefinition::Union(fields) => for field in fields { collect_var_names(field, candidates, output); },
                TypeDefinition::Variant(alternatives) => for alternative in alternatives {
                    for field in &alternative.fields { collect_var_names(field, candidates, output); }
                },
                TypeDefinition::Alias(_) => {},
                TypeDefinition::Enum(members) => for member in members {
                    if let Some(value) = &member.value { collect_expr_names(value, candidates, output); }
                },
            }
        }
        Decl::Record(decl) => {
            for field in &decl.fields {
                collect_var_names(field, candidates, output);
            }
        }
    }
}

fn collect_var_names(var: &VarDecl, candidates: &BTreeSet<String>, output: &mut BTreeSet<String>) {
    for entry in &var.entries {
        if let Some(size) = &entry.size {
            collect_expr_names(size, candidates, output);
        }
        if let Some(initializer) = &entry.initializer {
            collect_expr_names(initializer, candidates, output);
        }
    }
}

fn collect_stmt_list_names(
    statements: &[Stmt],
    candidates: &BTreeSet<String>,
    output: &mut BTreeSet<String>,
) {
    for stmt in statements {
        collect_stmt_names(stmt, candidates, output);
    }
}

fn collect_stmt_names(stmt: &Stmt, candidates: &BTreeSet<String>, output: &mut BTreeSet<String>) {
    match stmt {
        Stmt::Handler { body, .. } => collect_stmt_names(body, candidates, output),
        Stmt::Let { value, .. } => collect_expr_names(value, candidates, output),
        Stmt::Case { selector, arms, .. } => {
            collect_expr_names(selector, candidates, output);
            for arm in arms {
                for label in arm.labels.iter().flatten() {
                    collect_expr_names(&label.low, candidates, output);
                    if let Some(high) = &label.high { collect_expr_names(high, candidates, output); }
                }
                if let Some(guard) = &arm.guard { collect_expr_names(guard, candidates, output); }
                collect_stmt_list_names(&arm.body, candidates, output);
            }
        }
        Stmt::LexicalBlock {
            declarations, body, ..
        } => {
            for declaration in declarations {
                collect_decl_names(declaration, candidates, output);
            }
            collect_stmt_list_names(body, candidates, output);
        }
        Stmt::Return { value, .. } => {
            if let Some(value) = value {
                collect_expr_names(value, candidates, output);
            }
        }
        Stmt::Assign { target, value, .. } | Stmt::CompoundAssign { target, value, .. } => {
            collect_expr_names(target, candidates, output);
            collect_expr_names(value, candidates, output);
        }
        Stmt::Check { expr, .. } | Stmt::Call { expr, .. } => collect_expr_names(expr, candidates, output),
        Stmt::MachineBlock { items, .. } => collect_machine_names(items, candidates, output),
        Stmt::InlineAsm { program, .. } => {
            collect_machine_names(&program.items, candidates, output)
        }
        Stmt::If {
            branches,
            else_body,
            ..
        } => {
            for branch in branches {
                collect_expr_names(&branch.condition, candidates, output);
                collect_stmt_list_names(&branch.body, candidates, output);
            }
            collect_stmt_list_names(else_body, candidates, output);
        }
        Stmt::While {
            condition, body, ..
        } => {
            collect_expr_names(condition, candidates, output);
            collect_stmt_list_names(body, candidates, output);
        }
        Stmt::DoUntil {
            body, condition, ..
        } => {
            collect_stmt_list_names(body, candidates, output);
            if let Some(condition) = condition {
                collect_expr_names(condition, candidates, output);
            }
        }
        Stmt::For {
            target,
            start,
            end,
            step,
            body,
            ..
        } => {
            collect_expr_names(target, candidates, output);
            collect_expr_names(start, candidates, output);
            collect_expr_names(end, candidates, output);
            if let Some(step) = step {
                collect_expr_names(step, candidates, output);
            }
            collect_stmt_list_names(body, candidates, output);
        }
        Stmt::UseVariant { .. } | Stmt::Define(_) | Stmt::Exit { .. } | Stmt::Unsupported { .. } | Stmt::RuntimeFault { .. } => {}
    }
}

fn collect_expr_names(expr: &Expr, candidates: &BTreeSet<String>, output: &mut BTreeSet<String>) {
    match &expr.kind {
        ExprKind::Selection(selection) => { for expr in selection.expressions() { collect_expr_names(expr, candidates, output); } }
        ExprKind::Prepared { statements, value } => { collect_stmt_list_names(statements, candidates, output); collect_expr_names(value, candidates, output); }
        ExprKind::Name(name) => {
            if candidates.contains(name) {
                output.insert(name.clone());
            }
        }
        ExprKind::InitializerList(elements) => {
            for element in elements {
                if let InitializerElementKind::Address { target, .. } = &element.kind {
                    let name = target.display_name();
                    if candidates.contains(name) {
                        output.insert(name.to_string());
                    }
                }
            }
        }
        ExprKind::Check { expr, .. } | ExprKind::Unary { expr, .. } | ExprKind::Cast { expr, .. } => {
            collect_expr_names(expr, candidates, output)
        }
        ExprKind::Binary { left, right, .. } => {
            collect_expr_names(left, candidates, output);
            collect_expr_names(right, candidates, output);
        }
        ExprKind::Call { callee, args } => {
            collect_expr_names(callee, candidates, output);
            for arg in args {
                collect_expr_names(arg, candidates, output);
            }
        }
        ExprKind::Index { base, index } => {
            collect_expr_names(base, candidates, output);
            collect_expr_names(index, candidates, output);
        }
        ExprKind::Field { base, .. } => collect_expr_names(base, candidates, output),
        ExprKind::Missing
        | ExprKind::Raw
        | ExprKind::CurrentLocation
        | ExprKind::ContextualMember(_) | ExprKind::RoutineInstance { .. } | ExprKind::TypeRef(_)
        | ExprKind::Number(_)
        | ExprKind::String(_)
            | ExprKind::CString(_)
        | ExprKind::Char(_) => {}
    }
}

fn collect_machine_names(
    items: &[MachineItem],
    candidates: &BTreeSet<String>,
    output: &mut BTreeSet<String>,
) {
    for item in items {
        let name = match item {
            MachineItem::Name(name) | MachineItem::AddressByte { name, .. } => Some(name),
            MachineItem::AddressExpr(MachineAddressExpr {
                atom: MachineAddressAtom::Name(name),
                ..
            }) => Some(name),
            _ => None,
        };
        if let Some(name) = name {
            let name = name.display_name();
            if candidates.contains(name) {
                output.insert(name.to_string());
            }
        }
    }
}
