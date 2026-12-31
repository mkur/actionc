//! Source templates live in their defining scope. Only concrete requests
//! create callable signatures, routine scopes and storage.
mod inference;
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
enum InstanceState {
    Pending,
    Checked,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutineInstance {
    pub definition: SymbolId,
    pub symbol: SymbolId,
    pub arguments: Vec<BoundArgument>,
    pub(super) scope: ScopeId,
    request: Span,
    state: InstanceState,
    parent: Option<usize>,
    depth: usize,
    callers: Vec<usize>,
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
        let key = generics::InstanceKey::new(id, &bound)?;
        let cached = self.generics.routine_keys.get(&key).copied();
        let parent = self.generics.checking;
        if let Some(current) = parent {
            let mut work = vec![current];
            let mut seen = HashSet::new();
            while let Some(i) = work.pop() {
                if !seen.insert(i) {
                    continue;
                }
                let caller = &self.generics.routines[i];
                if caller.definition == id && cached != Some(i) {
                    self.diagnostics.push(Diagnostic::new(
                        span,
                        "recursive routine specialization changes generic arguments",
                    ));
                    return None;
                }
                work.extend_from_slice(&caller.callers);
            }
        }
        if let Some(index) = cached {
            let instance = &mut self.generics.routines[index];
            if let Some(caller) = parent
                && !instance.callers.contains(&caller)
            {
                instance.callers.push(caller);
            }
            return Some(instance.symbol);
        }
        if self.generics.routine_depth() >= generics::MAX_GENERIC_DEPTH {
            self.diagnostics
                .push(Diagnostic::new(span, "generic expansion depth exceeds 64"));
            return None;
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
            state: InstanceState::Pending,
            parent,
            depth: self.generics.routine_depth() + 1,
            callers: parent.into_iter().collect(),
        });
        let before = self.diagnostics.len();
        self.generics.checking = Some(index);
        self.resolve_signature_for(scope, &template.routine, symbol);
        self.generics.checking = parent;
        if self.diagnostics.len() != before {
            self.instance_error(index, before);
        }
        Some(symbol)
    }

    fn instance_error(&mut self, index: usize, before: usize) {
        self.generics.routines[index].state = InstanceState::Failed;
        let mut chain = std::iter::successors(Some(index), |&i| self.generics.routines[i].parent)
            .take(5)
            .map(|i| {
                let r = &self.generics.routines[i];
                format!(
                    "{} at {}",
                    self.symbols.symbols[r.symbol.0].qualified_name, r.request.start
                )
            })
            .collect::<Vec<_>>();
        chain.reverse();
        self.diagnostics.truncate(before + 1);
        self.diagnostics[before]
            .message
            .push_str(&format!(" (requested by {})", chain.join(" -> ")));
    }

    // Drain in request order. No nested analysis can overwrite a caller's
    // handler state, lexical path or active module.
    pub(super) fn check_routine_instances(&mut self) {
        let mut i = 0;
        while i < self.generics.routines.len() {
            let instance = &self.generics.routines[i];
            if instance.state != InstanceState::Pending {
                i += 1;
                continue;
            }
            let before = self.diagnostics.len();
            let template = self.generics.templates[&instance.definition].clone();
            self.generics.checking = Some(i);
            self.check_routine_body(
                instance.scope,
                template.module,
                &template.routine,
                Some(instance.symbol),
            );
            self.generics.checking = None;
            if self.diagnostics.len() == before {
                self.generics.routines[i].state = InstanceState::Checked;
                self.generics.checked_bodies += 1;
            } else {
                self.instance_error(i, before);
            }
            i += 1;
        }
    }
}

impl GenericTypeFacts {
    pub(super) fn routine_depth(&self) -> usize {
        self.checking.map_or(0, |i| self.routines[i].depth)
    }
}

impl Analyzer {
    pub(super) fn resolve_routine_initializer(
        &mut self,
        scope: ScopeId,
        destination: &ValueType,
        element: &InitializerElement,
    ) -> bool {
        let InitializerElementKind::SubobjectAddress {
            target,
            selector,
            addend,
        } = &element.kind
        else {
            if let InitializerElementKind::Address { target, .. } = &element.kind
                && let SemanticNameResolution::Symbol(id) =
                    resolve_semantic_name(&self.symbols, &self.modules, scope, target)
                && self.generics.templates.contains_key(&id)
            {
                self.diagnostics.push(Diagnostic::new(
                    element.span,
                    "generic routine address requires explicit specialization",
                ));
                return true;
            }
            return false;
        };
        let ExprKind::RoutineInstance {
            definition,
            arguments,
        } = &target.kind
        else {
            return false;
        };
        if let Some(id) = self.select_explicit(scope, definition, arguments, target.span) {
            let signature = self.callable_subject(id, target.span).ty;
            if selector.is_some()
                || *addend != 0
                || destination.as_callable_pointer() != Some(&signature)
            {
                self.diagnostics.push(Diagnostic::new(
                    element.span,
                    "specialized routine address requires the exact callback signature",
                ));
            } else {
                self.static_subobject_addresses.insert(
                    ExpressionSite::new(scope, element.span),
                    static_addresses::StaticSubobjectAddress {
                        target: id,
                        addend: 0,
                    },
                );
            }
        }
        true
    }
}
