//! Source templates live in their defining scope. Only concrete requests
//! create callable signatures, routine scopes and storage.
use super::*;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RoutineTemplate {
    scope: ScopeId,
    pub(super) module: Option<ModuleId>,
    pub(super) routine: Arc<Routine>,
}

impl Analyzer {
    pub(super) fn register_template(
        &mut self,
        scope: ScopeId,
        module: Option<ModuleId>,
        id: SymbolId,
        routine: &Routine,
    ) {
        if !self.options.generic_parameters {
            self.diagnostics.push(Diagnostic::new(
                routine.span,
                "generic routines require modern Atari MIR6502",
            ));
        }
        if routine.is_external
            || routine_uses_machine_return(routine)
            || !routine.annotations.is_empty()
        {
            self.diagnostics.push(Diagnostic::new(
                routine.span,
                "generic routines require an Action! body without machine or ABI annotations",
            ));
        }
        self.generics.templates.insert(
            id,
            RoutineTemplate {
                scope,
                module,
                routine: Arc::new(routine.clone()),
            },
        );
    }
    pub(super) fn validate_routine_template(&mut self, scope: ScopeId, routine: &Routine) {
        let mut names = HashSet::new();
        let mut types = HashSet::new();
        for p in &routine.parameters {
            if !names.insert(normalize_name(&p.name)) {
                self.diagnostics.push(Diagnostic::new(
                    p.span,
                    "duplicate generic routine parameter",
                ));
            }
            if p.constant.is_none() {
                types.insert(normalize_name(&p.name));
            }
        }
        if let RoutineKind::Func { return_type } = &routine.kind {
            self.validate_template_type(scope, &types, return_type, routine.span);
        }
        for var in routine.params.iter().chain(
            routine
                .locals
                .iter()
                .filter_map(|d| if let Decl::Var(v) = d { Some(v) } else { None }),
        ) {
            self.validate_template_type(scope, &types, &var.ty, var.span);
            for entry in &var.entries {
                if !names.insert(normalize_name(&entry.name)) {
                    self.diagnostics.push(Diagnostic::new(
                        entry.span,
                        "duplicate name in generic routine",
                    ));
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutineInstance {
    pub definition: SymbolId,
    pub symbol: SymbolId,
    pub arguments: Vec<BoundArgument>,
    pub(super) scope: ScopeId,
    request: Span,
}

impl Analyzer {
    pub(super) fn select_explicit(
        &mut self,
        scope: ScopeId,
        definition: &QualifiedName,
        arguments: &[GenericArgument],
        span: Span,
    ) -> Option<SymbolId> {
        let site = ExpressionSite::new(scope, span);
        if let Some(&symbol) = self.generics.selected.get(&site) {
            return Some(symbol);
        }
        let id = self.resolve_qualified_symbol(scope, definition, span)?;
        let Some(template) = self.generics.templates.get(&id).cloned() else {
            self.diagnostics.push(Diagnostic::new(
                span,
                "specialization requires a generic routine",
            ));
            return None;
        };
        let params = &template.routine.parameters;
        if arguments.len() != params.len() {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!("generic routine expects {} generic arguments", params.len()),
            ));
            return None;
        }
        let bound = self.bind_arguments(scope, params, arguments)?;
        let symbol = self.request_instance(id, &template, bound, span)?;
        self.generics.selected.insert(site, symbol);
        Some(symbol)
    }

    fn request_instance(
        &mut self,
        id: SymbolId,
        template: &RoutineTemplate,
        bound: Vec<BoundArgument>,
        span: Span,
    ) -> Option<SymbolId> {
        if self.generics.checking.is_some() {
            self.diagnostics.push(Diagnostic::new(
                span,
                "nested routine specialization is not supported",
            ));
            return None;
        }
        let key = generics::InstanceKey::new(id, &bound)?;
        if let Some(&index) = self.generics.routine_keys.get(&key) {
            return Some(self.generics.routines[index].symbol);
        }
        let index = self.generics.routines.len();
        if index >= generics::MAX_GENERIC_INSTANCES {
            self.diagnostics.push(Diagnostic::new(
                span,
                "generic routine instance budget exceeded (1024)",
            ));
            return None;
        }
        let scope = self
            .symbols
            .add_scope(ScopeKind::LexicalBlock, Some(template.scope));
        let source = &self.symbols.symbols[id.0];
        let display = format!(
            "{}::<{}>",
            source.qualified_name,
            bound
                .iter()
                .map(|arg| match arg {
                    BoundArgument::Type(t) => generics::argument_name(t),
                    BoundArgument::Constant(c) => c.bits.to_string(),
                })
                .collect::<Vec<_>>()
                .join(",")
        );
        let symbol = self
            .symbols
            .declare_with_identity(
                scope,
                format!("{}__instance_{index}", source.name),
                source.class.clone(),
                None,
                template.routine.span,
                source.defining_module,
                Visibility::Private,
                format!("{}::instance::{index}", source.canonical_qualified_key),
                display,
            )
            .expect("fresh instance scope");
        self.install_bindings(scope, &template.routine.parameters, &bound);
        self.generics.routine_keys.insert(key, index);
        self.generics.routines.push(RoutineInstance {
            definition: id,
            symbol,
            scope,
            arguments: bound,
            request: span,
        });
        self.resolve_signature_for(scope, &template.routine, symbol);
        Some(symbol)
    }

    // Drain in request order. No nested analysis can overwrite a caller's
    // handler state, lexical path or active module.
    pub(super) fn check_routine_instances(&mut self) {
        let mut i = 0;
        while i < self.generics.routines.len() {
            let instance = &self.generics.routines[i];
            let template = self.generics.templates[&instance.definition].clone();
            self.generics.checking = Some(i);
            self.check_routine_body(
                instance.scope,
                template.module,
                &template.routine,
                Some(instance.symbol),
            );
            self.generics.checking = None;
            i += 1;
        }
    }
}
