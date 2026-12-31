//! Source templates live in their defining scope. Only concrete requests
//! create callable signatures, routine scopes and storage.
use super::*;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RoutineTemplate {
    scope: ScopeId,
    module: Option<ModuleId>,
    routine: Arc<Routine>,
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
