//! Constants, record layouts and inferred arrays share an explicit dependency
//! lifecycle. Dependencies are requested by semantic consumers, not recovered
//! by a second AST expression evaluator or by speculative diagnostic retries.

use super::*;
use std::rc::Rc;

#[derive(Default)]
pub(super) struct NamedLayoutDeclarations {
    nodes: HashMap<SymbolId, LayoutDeclaration>,
    active: Vec<SymbolId>,
}

struct LayoutDeclaration {
    scope: ScopeId,
    order: usize,
    state: ResolutionState,
    dependency_failed: bool,
    kind: LayoutDeclarationKind,
}

#[derive(Clone)]
enum LayoutDeclarationKind {
    Alias { target: TypeRef, span: Span },
    // Grouped entries share one declaration. Resolving a node only borrows
    // its source, even if a nested layout query re-enters this resolver.
    InferredArray { declaration: Rc<VarDecl>, entry: usize },
    Generator(Rc<Generator>),
    Enum { members: Vec<EnumMember>, span: Span },
    Variant { alternatives: Vec<crate::ast::VariantAlternative>, span: Span },
    Union { fields: Vec<VarDecl>, span: Span },
    Record {
        name: String,
        fields: Vec<VarDecl>,
    },
    Constant {
        declared_type: Option<ConstDeclaredType>,
        entry: ConstEntry,
    },
}

#[derive(Clone, Copy)]
enum ResolutionState {
    Pending,
    Resolving,
    Complete,
    Failed,
}

impl Analyzer {
    /// Staged TYPE-scope visibility. Only type identities are collected here;
    /// constants, variables and routines retain their existing source order.
    /// Layouts are requested lazily by the same dependency resolver used for
    /// named modules, with data pointers acting as layout-cycle barriers.
    pub(super) fn predeclare_aggregate_types<'a>(
        &mut self,
        scope: ScopeId,
        declarations: impl IntoIterator<Item = &'a Decl>,
    ) {
        if !self.options.algebraic_types.aggregate_values { return; }
        for declaration in declarations {
            if let Decl::Type(decl) = declaration && !decl.parameters.is_empty() {
                if self.declare(scope, decl.name.clone(), SymbolClass::Type, None, decl.span).is_some() {
                    self.register_generic_definition(scope, decl);
                }
                continue;
            }
            let (name, class, span, kind) = match declaration {
                Decl::Type(decl) => {
                    let kind = match &decl.definition {
                        TypeDefinition::Alias(target) => LayoutDeclarationKind::Alias {
                            target: target.clone(), span: decl.span,
                        },
                        TypeDefinition::Record(fields) => LayoutDeclarationKind::Record {
                            name: decl.name.clone(), fields: fields.clone(),
                        },
                        TypeDefinition::Union(fields) => LayoutDeclarationKind::Union {
                            fields: fields.clone(), span: decl.span,
                        },
                        TypeDefinition::Enum(members) => LayoutDeclarationKind::Enum {
                            members: members.clone(), span: decl.span,
                        },
                        TypeDefinition::Variant(alternatives) => LayoutDeclarationKind::Variant {
                            alternatives: alternatives.clone(), span: decl.span,
                        },
                    };
                    (&decl.name, SymbolClass::Type, decl.span, kind)
                }
                Decl::Record(decl) => (&decl.name, SymbolClass::Record, decl.span,
                    LayoutDeclarationKind::Record { name: decl.name.clone(), fields: decl.fields.clone() }),
                _ => continue,
            };
            if self.declare(scope, name.clone(), class, None, span).is_some() {
                self.register_named_layout_declaration(scope, name, kind);
            }
        }
    }

    pub(super) fn analyze_predeclared_aggregate_type(&mut self, scope: ScopeId, decl: &Decl) -> bool {
        if !self.options.algebraic_types.aggregate_values { return false; }
        let (name, span) = match decl {
            Decl::Type(decl) => (&decl.name, decl.span),
            Decl::Record(decl) => (&decl.name, decl.span),
            _ => return false,
        };
        let Some(id) = self.symbols.lookup_exact(scope, name) else { return false; };
        if self.generics.definitions.contains_key(&id) { return true; }
        if !self.named_layout_declarations.nodes.contains_key(&id) { return false; }
        self.resolve_named_layout_declaration(id, span);
        true
    }

    pub(super) fn resolve_named_layout_declarations(&mut self, scope: ScopeId, program: &Program) {
        debug_assert!(self.named_layout_declarations.nodes.is_empty());
        let mut records = Vec::new();
        let mut constants = Vec::new();
        let mut generators = Vec::new();
        for region in &program.modules {
            for item in &region.items {
                match item {
                    Item::Generator(generator) => {
                        let kind = LayoutDeclarationKind::Generator(Rc::new(generator.clone()));
                        if let Some(id) = self.register_named_layout_declaration(scope, &generator.name, kind) {
                            generators.push(id);
                        }
                    }
                    Item::Declaration(Decl::Var(decl)) => {
                        self.register_inferred_arrays(scope, decl);
                    }
                    Item::Declaration(Decl::Type(decl)) => {
                        if !decl.parameters.is_empty() {
                            self.register_generic_definition(scope, decl);
                            continue;
                        }
                        if let TypeDefinition::Alias(target) = &decl.definition {
                            if let Some(id) = self.register_named_layout_declaration(scope, &decl.name,
                                LayoutDeclarationKind::Alias { target: target.clone(), span: decl.span }) {
                                records.push(id);
                            }
                            continue;
                        }
                        if let TypeDefinition::Variant(alternatives) = &decl.definition {
                            if let Some(id) = self.register_named_layout_declaration(scope, &decl.name,
                                LayoutDeclarationKind::Variant { alternatives: alternatives.clone(), span: decl.span }) {
                                records.push(id);
                            }
                            continue;
                        }
                        if let TypeDefinition::Union(fields) = &decl.definition {
                            if let Some(id) = self.register_named_layout_declaration(scope, &decl.name,
                                LayoutDeclarationKind::Union { fields: fields.clone(), span: decl.span }) {
                                records.push(id);
                            }
                            continue;
                        }
                        if let TypeDefinition::Enum(members) = &decl.definition {
                            if let Some(id) = self.register_named_layout_declaration(scope, &decl.name, LayoutDeclarationKind::Enum { members: members.clone(), span: decl.span }) {
                                records.push(id);
                            }
                            continue;
                        }
                        let TypeDefinition::Record(fields) = &decl.definition else {
                            self.diagnostics.push(Diagnostic::new(decl.span, "ENUM requires the modern profile (feature not yet enabled)"));
                            continue;
                        };
                        if let Some(id) = self.register_named_layout_declaration(
                            scope,
                            &decl.name,
                            LayoutDeclarationKind::Record {
                                name: decl.name.clone(),
                                fields: fields.clone(),
                            },
                        ) {
                            records.push(id);
                        }
                    }
                    Item::Declaration(Decl::Record(decl)) => {
                        if let Some(id) = self.register_named_layout_declaration(
                            scope,
                            &decl.name,
                            LayoutDeclarationKind::Record {
                                name: decl.name.clone(),
                                fields: decl.fields.clone(),
                            },
                        ) {
                            records.push(id);
                        }
                    }
                    Item::Declaration(Decl::Const(decl)) => {
                        for entry in &decl.entries {
                            if let Some(id) = self.register_named_layout_declaration(
                                scope,
                                &entry.name,
                                LayoutDeclarationKind::Constant {
                                    declared_type: decl.declared_type.clone(),
                                    entry: entry.clone(),
                                },
                            ) {
                                constants.push(id);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // Preserve the old root traversal and field-ID order where no new
        // dependency is needed. Each node is evaluated at most once.
        let mut templates: Vec<_> = self.generics.definitions.iter()
            .filter_map(|(id, definition)| (definition.scope == scope).then_some(*id)).collect();
        templates.sort();
        for id in templates { self.validate_generic_template(id); }
        for id in records.into_iter().chain(constants).chain(generators) {
            self.resolve_named_layout_declaration(id, self.symbols.symbols[id.0].span);
        }
    }

    fn register_inferred_arrays(&mut self, scope: ScopeId, decl: &VarDecl) {
        if !self.options.compile_time_generators
            || decl.storage != VarStorage::Array
            || !matches!(decl.ty.base, TypeBase::Fund(_) | TypeBase::Named(_))
            || is_string_type_ref(&decl.ty)
        {
            return;
        }
        let ty = self.value_type_from_type_ref(scope, &decl.ty);
        if ty.as_scalar().is_none() {
            return;
        }
        let mut shared = None;
        for (index, entry) in decl.entries.iter().enumerate() {
            if !entry.has_unbounded_list() {
                continue;
            }
            let declaration = Rc::clone(shared.get_or_insert_with(|| Rc::new(decl.clone())));
            let kind = LayoutDeclarationKind::InferredArray { declaration, entry: index };
            if let Some(id) = self.register_named_layout_declaration(scope, &entry.name, kind) {
                // SIZEOF can inspect this type before the variable pass resolves
                // contextual names such as LONGCARD.
                self.symbols.symbols[id.0].ty = Some(ty.clone());
            }
        }
    }

    /// An absent node leaves validation to the ordinary variable pass. A
    /// failed node has already reported its error and must not be retried.
    pub(super) fn resolve_inferred_array(&mut self, id: SymbolId, span: Span) -> Option<bool> {
        let node = self.named_layout_declarations.nodes.get(&id)?;
        if !matches!(node.kind, LayoutDeclarationKind::InferredArray { .. }) {
            return None;
        }
        Some(self.resolve_named_layout_declaration(id, span))
    }

    fn register_named_layout_declaration(
        &mut self,
        scope: ScopeId,
        name: &str,
        kind: LayoutDeclarationKind,
    ) -> Option<SymbolId> {
        let id = self.symbols.lookup_exact(scope, name)?;
        let pending = &mut self.named_layout_declarations;
        // Duplicate declarations were diagnosed when identities were collected.
        // Do not replace the defining declaration or its resolution state.
        if pending.nodes.contains_key(&id) {
            return None;
        }
        pending.nodes.insert(
            id,
            LayoutDeclaration {
                scope,
                order: pending.nodes.len(),
                state: ResolutionState::Pending,
                dependency_failed: false,
                kind,
            },
        );
        Some(id)
    }

    pub(super) fn register_generic_layout(&mut self, scope: ScopeId, name: &str, definition: &TypeDefinition, span: Span) {
        let kind = match definition {
            TypeDefinition::Record(fields) => LayoutDeclarationKind::Record { name: name.into(), fields: fields.clone() },
            TypeDefinition::Union(fields) => LayoutDeclarationKind::Union { fields: fields.clone(), span },
            TypeDefinition::Variant(alternatives) => LayoutDeclarationKind::Variant { alternatives: alternatives.clone(), span },
            TypeDefinition::Alias(_) | TypeDefinition::Enum(_) => return,
        };
        self.register_named_layout_declaration(scope, name, kind);
    }

    pub(super) fn finish_generic_layout(&mut self, owner: SymbolId) {
        // Completed instance fields live in the canonical facts/cache. Keep
        // only active instance nodes in the module-local dependency scheduler.
        self.named_layout_declarations.nodes.remove(&owner);
    }

    pub(super) fn ensure_named_constant(&mut self, id: SymbolId, span: Span) -> bool {
        let pending = &self.named_layout_declarations;
        let Some(node) = pending.nodes.get(&id) else {
            return true;
        };
        if let Some(active) = pending.active.last()
            && *active != id
            // Variables and generators already saw the entire constant table
            // before they participated in demand-driven layout resolution.
            && !matches!(pending.nodes[active].kind,
                LayoutDeclarationKind::InferredArray { .. } | LayoutDeclarationKind::Generator(_))
            && node.order >= pending.nodes[active].order
        {
            // Check source visibility even when another layout has already
            // evaluated this constant. Scheduling must not enable forward CONSTs.
            self.diagnostics.push(Diagnostic::new(
                span,
                format!(
                    "constant `{}` is not available before its declaration",
                    self.symbols.symbols[id.0].name
                ),
            ));
            return false;
        }
        self.resolve_named_layout_declaration(id, span)
    }

    pub(super) fn ensure_named_type_identity(&mut self, id: SymbolId, span: Span) -> bool {
        if self.named_layout_declarations.nodes.get(&id)
            .is_some_and(|node| matches!(node.kind, LayoutDeclarationKind::Enum { .. } | LayoutDeclarationKind::Alias { .. }))
        {
            self.resolve_named_layout_declaration(id, span)
        } else { true }
    }

    /// Callers requesting a pointer's own width must skip this method; callers
    /// selecting a field need the pointee record layout as well.
    pub(super) fn ensure_named_record_layout(&mut self, ty: &ValueType, span: Span) -> bool {
        let Some(id) = ty.as_record_identity().and_then(|identity| identity.symbol) else {
            return true;
        };
        self.resolve_named_layout_declaration(id, span)
    }

    pub(super) fn resolve_named_layout_declaration(&mut self, id: SymbolId, span: Span) -> bool {
        let success = self.resolve_named_layout_declaration_node(id, span);
        if !success && let Some(active) = self.named_layout_declarations.active.last().copied() {
            self.named_layout_declarations
                .nodes
                .get_mut(&active)
                .unwrap()
                .dependency_failed = true;
        }
        success
    }

    fn resolve_named_layout_declaration_node(&mut self, id: SymbolId, span: Span) -> bool {
        let Some(node) = self.named_layout_declarations.nodes.get(&id) else {
            return true;
        };
        match node.state {
            ResolutionState::Complete => return true,
            ResolutionState::Failed => return false,
            ResolutionState::Resolving => {
                if node.dependency_failed {
                    return false;
                }
                let active = &self.named_layout_declarations.active;
                let start = active.iter().position(|active| *active == id).unwrap_or(0);
                let category = if active[start..].iter().any(|id| matches!(
                    self.named_layout_declarations.nodes[id].kind,
                    LayoutDeclarationKind::InferredArray { .. }
                )) { "array length" } else if active[start..].iter().any(|id| matches!(
                    self.named_layout_declarations.nodes[id].kind, LayoutDeclarationKind::Alias { .. }
                )) { "type alias" } else { "constant/record layout" };
                let chain = active[start..]
                    .iter()
                    .chain(std::iter::once(&id))
                    .map(|id| self.symbols.symbols[id.0].qualified_name.as_str())
                    .collect::<Vec<_>>()
                    .join(" -> ");
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!("cyclic {category} dependency: {chain}"),
                ));
                self.named_layout_declarations.nodes.get_mut(&id).unwrap().dependency_failed = true;
                return false;
            }
            ResolutionState::Pending => {}
        }
        let scope = node.scope;
        let kind = node.kind.clone();
        self.named_layout_declarations
            .nodes
            .get_mut(&id)
            .unwrap()
            .state = ResolutionState::Resolving;
        self.named_layout_declarations.active.push(id);
        let diagnostic_count = self.diagnostics.len();
        // A dependency has its own expression context, even when requested
        // from an unevaluated layout operand or a generator argument.
        let in_query = std::mem::take(&mut self.in_layout_query);
        let in_generator = std::mem::take(&mut self.in_generator_expression);
        match kind {
            LayoutDeclarationKind::Alias { target, span } => {
                if !self.options.algebraic_types.aggregate_values {
                    self.diagnostics.push(Diagnostic::new(span, "type aliases require the modern profile"));
                } else if is_string_type_ref(&target) {
                    self.diagnostics.push(Diagnostic::new(span, "STRING storage cannot be a type alias"));
                } else {
                    self.validate_type_ref(scope, &target, span);
                    let value = self.value_type_from_type_ref(scope, &target);
                    if !value.is_error() && self.diagnostics.len() == diagnostic_count {
                        self.symbols.symbols[id.0].ty = Some(value.clone());
                        self.generics.bindings.insert(id, value);
                    }
                }
            }
            LayoutDeclarationKind::Generator(generator) => self.bind_generator(scope, &generator),
            LayoutDeclarationKind::InferredArray { declaration, entry } => {
                let ty = self.value_type_from_type_ref(scope, &declaration.ty);
                self.validate_initializer_elements(scope, &declaration, &declaration.entries[entry], ty);
            }
            LayoutDeclarationKind::Enum { members, span } => self.define_enum(scope, id, &members, span),
            LayoutDeclarationKind::Variant { alternatives, span } => self.define_variant(scope, id, &alternatives, span),
            LayoutDeclarationKind::Union { fields, span } => self.define_union(scope, id, &fields, span),
            LayoutDeclarationKind::Record { name, fields } => {
                self.validate_predeclared_record_type(scope, &name, &fields);
            }
            LayoutDeclarationKind::Constant {
                declared_type,
                entry,
            } => {
                self.evaluate_declared_const(scope, id, declared_type, &entry);
            }
        }
        self.in_layout_query = in_query;
        self.in_generator_expression = in_generator;
        let success = self.diagnostics.len() == diagnostic_count
            && !self.named_layout_declarations.nodes[&id].dependency_failed;
        self.named_layout_declarations.active.pop();
        self.named_layout_declarations
            .nodes
            .get_mut(&id)
            .unwrap()
            .state = if success {
            ResolutionState::Complete
        } else {
            ResolutionState::Failed
        };
        success
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::includes::{ModuleLoadOptions, load_compilation_from_provider};
    use crate::source::{InMemorySourceProvider, SourceOrigin};

    fn analyze_named(
        source: &str,
        options: SemanticOptions,
    ) -> Result<SemanticModel, Vec<Diagnostic>> {
        let root = SourceOrigin::host("project/main.act");
        let provider =
            InMemorySourceProvider::default().with_source(root.clone(), source.as_bytes().to_vec());
        let compilation =
            load_compilation_from_provider(root, &provider, &ModuleLoadOptions::default()).unwrap();
        analyze_compilation_with_options(&compilation, options)
    }

    fn array_options(target: TargetId) -> SemanticOptions {
        SemanticOptions {
            embedded_record_arrays: true,
            ..SemanticOptions::modern().with_target(target)
        }
    }

    #[test]
    fn named_record_arrays_resolve_same_module_constant_chains() {
        let model = analyze_named(
            "MODULE Data CONST BYTE Unit=50 CONST Count=Unit*2 \
             PUBLIC TYPE Buffer=[INT ARRAY x(Count),y(Count)] ENDMODULE",
            array_options(TargetId::Atari6502),
        )
        .unwrap();
        let record = model.layout.record_for_name("Data.Buffer").unwrap();
        assert_eq!(record.size, 400);
        assert_eq!(record.fields[1].offset, 200);
        assert_eq!(model.fields.len(), 2);
    }

    #[test]
    fn named_layout_dependencies_compose_bounds_and_later_record_queries() {
        let source = "MODULE Data \
            CONST Count=SIZEOF(Point)+OFFSETOF(Point,word)+ALIGNOF(Point) \
            TYPE Buffer=[BYTE ARRAY values(Count)] \
            TYPE Point=[BYTE tag CARD word] ENDMODULE";
        for (target, size) in [(TargetId::Atari6502, 5), (TargetId::Motorola68000, 8)] {
            let model = analyze_named(source, array_options(target)).unwrap();
            let record = model.layout.record_for_name("Data.Buffer").unwrap();
            assert_eq!(record.size, size, "{target:?}");
            assert_eq!(
                model.fields.len(),
                3,
                "dependencies must not duplicate fields"
            );
        }
    }

    #[test]
    fn named_array_length_cycles_report_one_chain_without_retrying() {
        for (declarations, names) in [
            ("BYTE ARRAY a=[Fill(ELEMENTS(a))]", ["a", "a"]),
            (
                "BYTE ARRAY a=[Fill(SIZEOF(b))], b=[Fill(ELEMENTS(a))]",
                ["a", "b"],
            ),
            (
                "BYTE ARRAY a=[Fill(Count)] CONST Count=ELEMENTS(a)",
                ["a", "Count"],
            ),
        ] {
            let source = format!(
                "MODULE Data BYTE GENERATOR Fill(BYTE n) YIELD(n) RETURN
                 {declarations} ENDMODULE"
            );
            let errors = analyze_named(&source, SemanticOptions::modern()).unwrap_err();
            let chains: Vec<_> = errors.iter()
                .filter_map(|error| error.message.strip_prefix("cyclic array length dependency: "))
                .collect();
            assert_eq!(chains.len(), 1, "{source}: {errors:?}");
            let path: Vec<_> = chains[0].split(" -> ").collect();
            assert_eq!(path.first(), path.last());
            for name in names {
                assert!(path.iter().any(|item| item.ends_with(name)), "{path:?}");
            }
        }
    }

    #[test]
    fn named_layout_dependencies_keep_forward_constants_rejected_even_if_cached() {
        for source in [
            "MODULE Data CONST Bad=Later CONST Later=4 TYPE Buffer=[BYTE ARRAY values(Later)] ENDMODULE",
            "MODULE Data TYPE Buffer=[BYTE ARRAY values(Count)] CONST Count=4 ENDMODULE",
            "MODULE Data CONST First=Second, Second=4 ENDMODULE",
        ] {
            let errors = analyze_named(source, array_options(TargetId::Atari6502)).unwrap_err();
            assert!(
                errors.iter().any(|error| error
                    .message
                    .contains("not available before its declaration")),
                "{source}: {errors:?}"
            );
        }
    }

    #[test]
    fn named_layout_dependencies_diagnose_cycles_without_retrying() {
        for source in [
            "MODULE Data CONST Count=SIZEOF(Buffer) TYPE Buffer=[BYTE ARRAY values(Count)] ENDMODULE",
            "MODULE Data TYPE First=[Second next] TYPE Second=[First next] ENDMODULE",
            "MODULE Data CONST Count=Count+1 TYPE Buffer=[BYTE ARRAY values(Count)] ENDMODULE",
        ] {
            let errors = analyze_named(source, array_options(TargetId::Atari6502)).unwrap_err();
            let cycles = errors
                .iter()
                .filter(|error| {
                    error
                        .message
                        .contains("cyclic constant/record layout dependency")
                })
                .count();
            assert_eq!(cycles, 1, "{source}: {errors:?}");
            assert_eq!(
                errors,
                analyze_named(source, array_options(TargetId::Atari6502)).unwrap_err()
            );
        }
    }

    #[test]
    fn named_layout_dependencies_do_not_follow_pointer_widths_into_pointees() {
        let source = "MODULE Data CONST Count=SIZEOF(Node POINTER) \
            TYPE Node=[Node POINTER next BYTE ARRAY data(Count)] ENDMODULE";
        for (target, size) in [
            (TargetId::Atari6502, 4),
            (TargetId::Wdc65816Native, 6),
            (TargetId::Motorola68000, 8),
        ] {
            let model = analyze_named(source, array_options(target)).unwrap();
            assert_eq!(
                model.layout.record_for_name("Data.Node").unwrap().size,
                size
            );
        }
    }

    #[test]
    fn named_layout_dependencies_preserve_public_query_constants() {
        let source = "MODULE Data CONST Width=SIZEOF(Pair), Offset=OFFSETOF(Pair,word) \
            TYPE Pair=[BYTE tag CARD word] ENDMODULE";
        for options in [SemanticOptions::default(), SemanticOptions::modern()] {
            let model = analyze_named(source, options).unwrap();
            let scope = model
                .modules
                .iter()
                .find(|module| module.path.display_name() == "Data")
                .unwrap()
                .scope;
            assert_eq!(
                model.constants[&model.symbols.lookup(scope, "Width").unwrap()].bits,
                3
            );
            assert_eq!(
                model.constants[&model.symbols.lookup(scope, "Offset").unwrap()].bits,
                1
            );
        }
    }

    #[test]
    fn named_layout_dependencies_do_not_re_evaluate_failed_constants() {
        let source = "MODULE Data CONST Count=1/0 \
            TYPE First=[BYTE ARRAY values(Count)] TYPE Second=[BYTE ARRAY values(Count)] ENDMODULE";
        let errors = analyze_named(source, array_options(TargetId::Atari6502)).unwrap_err();
        assert_eq!(
            errors
                .iter()
                .filter(|error| error.message.contains("division by zero"))
                .count(),
            1,
            "{errors:?}"
        );
    }
}
