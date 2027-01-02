//! Infer only from concrete typed actuals. No conversions, result type,
//! expression inversion or candidate search participate in matching.
use super::*;

struct Evidence<'a> {
    facts: &'a GenericTypeFacts,
    symbols: &'a SymbolTable,
    modules: &'a [SemanticModuleScope],
    template: &'a RoutineTemplate,
    slots: &'a mut [Option<BoundArgument>],
}

impl Evidence<'_> {
    fn bind(&mut self, name: &QualifiedName, value: BoundArgument) -> Result<(), String> {
        let Some(name) = name.simple_name() else {
            return Ok(());
        };
        let Some(i) = self
            .template
            .routine
            .parameters
            .iter()
            .position(|p| normalize_name(&p.name) == normalize_name(name))
        else {
            return Ok(());
        };
        let param = &self.template.routine.parameters[i];
        if let BoundArgument::Constant(c) = &value {
            if param.constant.map(ScalarType::from_fund) != Some(c.ty) {
                return Err(format!("constant parameter type mismatch for {name}"));
            }
        } else if param.constant.is_some() {
            return Err(format!("expected a constant for {name}"));
        }
        let slot = &mut self.slots[i];
        if let Some(previous) = slot {
            if previous != &value {
                return Err(format!("conflicting evidence for generic parameter {name}"));
            }
        } else {
            *slot = Some(value);
        }
        Ok(())
    }

    fn collect(&mut self, formal: &TypeRef, actual: &ValueType) -> Result<(), String> {
        let pointee;
        let actual = if formal.pointer {
            let Some(p) = actual.as_pointer() else {
                return Ok(());
            };
            pointee = p.pointee;
            &*pointee
        } else {
            actual
        };
        match &formal.base {
            TypeBase::Named(name) => self.bind(name, BoundArgument::Type(actual.clone()))?,
            TypeBase::Applied {
                definition,
                arguments,
            } => {
                let Some(instance) = actual
                    .as_aggregate_identity()
                    .and_then(|a| a.symbol)
                    .and_then(|id| self.facts.by_owner(id))
                else {
                    return Ok(());
                };
                if !matches!(resolve_semantic_name(self.symbols,self.modules,self.template.scope,definition),SemanticNameResolution::Symbol(id) if id==instance.definition)
                {
                    return Err(format!("expected an instance of {definition}"));
                }
                for (arg, value) in arguments.iter().zip(&instance.arguments) {
                    match (&arg.kind, value) {
                        (GenericArgumentKind::Type(ty), BoundArgument::Type(v)) => {
                            self.collect(ty, v)?
                        }
                        (
                            GenericArgumentKind::Type(TypeRef {
                                base: TypeBase::Named(name),
                                pointer: false,
                            }),
                            BoundArgument::Constant(_),
                        ) => self.bind(name, value.clone())?,
                        _ => {} // a computed bound is checked after substitution
                    }
                }
            }
            TypeBase::Callable(formal) => {
                let Some(actual) = actual.as_callable_pointer() else {
                    return Ok(());
                };
                for (p, a) in formal.params.iter().zip(&actual.params) {
                    if p.storage != VarStorage::Array {
                        self.collect(&p.ty, a)?;
                    }
                }
                if let (RoutineKind::Func { return_type }, Some(result)) =
                    (&formal.kind, &actual.return_type)
                {
                    self.collect(return_type, result)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl Analyzer {
    fn template_symbol(&self, scope: ScopeId, callee: &Expr) -> Option<SymbolId> {
        if self.generics.templates.is_empty() {
            return None;
        }
        let name = enums::expression_name(callee)?;
        let SemanticNameResolution::Symbol(id) =
            resolve_semantic_name(&self.symbols, &self.modules, scope, &name)
        else {
            return None;
        };
        self.generics.templates.contains_key(&id).then_some(id)
    }

    fn infer_instance(
        &mut self,
        scope: ScopeId,
        id: SymbolId,
        span: Span,
        args: &[Expr],
        checked: &mut [Option<subject::SemExpr>],
    ) -> Option<SymbolId> {
        let template = self.generics.templates[&id].clone();
        let routine = &template.routine;
        let mut slots = vec![None; routine.parameters.len()];
        let params = routine
            .params
            .iter()
            .flat_map(|p| p.entries.iter().map(move |_| p));
        for ((formal, arg), slot) in params.zip(args).zip(checked) {
            if matches!(
                arg.kind,
                ExprKind::Number(_)
                    | ExprKind::String(_)
                    | ExprKind::CString(_)
                    | ExprKind::InitializerList(_)
            ) || matches!(&arg.kind, ExprKind::Unary {op: UnaryOp::Plus | UnaryOp::Neg,expr} if matches!(expr.kind,ExprKind::Number(_)))
                || self.is_builtin_null(scope, arg)
                || formal.storage == VarStorage::Array
            {
                continue;
            }
            let before = self.diagnostics.len();
            let actual = if matches!(formal.ty.base, TypeBase::Callable(_))
                && let Some(callback) = self.named_callback(scope, arg)
            {
                callback
            } else {
                self.lower_expr(scope, arg)
            };
            if actual.ty.is_error() {
                if self.diagnostics.len() == before {
                    self.diagnostics.push(Diagnostic::new(
                        arg.span,
                        "cannot infer from this argument; supply a typed value or an explicit specialization",
                    ));
                }
                return None;
            }
            if !self
                .array_place_types
                .contains_key(&ExpressionSite::new(scope, arg.span))
            {
                let mut evidence = Evidence {
                    facts: &self.generics,
                    symbols: &self.symbols,
                    modules: &self.modules,
                    template: &template,
                    slots: &mut slots,
                };
                if let Err(message) = evidence.collect(&formal.ty, &actual.ty) {
                    self.diagnostics.push(Diagnostic::new(arg.span, message));
                    return None;
                }
            }
            *slot = Some(actual);
        }
        let mut bound = Vec::new();
        for (parameter, value) in routine.parameters.iter().zip(slots) {
            let Some(value) = value else {
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!(
                        "cannot infer {}; use explicit specialization {}::<...>(...)",
                        parameter.name, routine.name
                    ),
                ));
                return None;
            };
            bound.push(value);
        }
        self.request_instance(id, &template, bound, span)
    }

    pub(in crate::semantic) fn generic_call(
        &mut self,
        scope: ScopeId,
        callee: &Expr,
        args: &[Expr],
        span: Span,
    ) -> Option<(subject::SemCallable, Vec<subject::SemExpr>)> {
        let site = ExpressionSite::new(scope, callee.span);
        let explicit = matches!(callee.kind, ExprKind::RoutineInstance { .. });
        let template = if explicit {
            None
        } else {
            Some(self.template_symbol(scope, callee)?)
        };
        let mut checked = vec![None; args.len()];
        let selected = if let Some(&symbol) = self.generics.selected.get(&site) {
            Some(symbol)
        } else if let Some(id) = template {
            let expected = self.generics.templates[&id]
                .routine
                .params
                .iter()
                .map(|p| p.entries.len())
                .sum::<usize>();
            if args.len() != expected {
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!("generic call requires all {expected} arguments"),
                ));
                None
            } else {
                self.infer_instance(scope, id, callee.span, args, &mut checked)
            }
        } else if let ExprKind::RoutineInstance {
            definition,
            arguments,
        } = &callee.kind
        {
            self.select_explicit(scope, definition, arguments, callee.span)
        } else {
            unreachable!()
        };
        let Some(symbol) = selected else {
            return Some((self.error_callable(span), Vec::new()));
        };
        self.generics.selected.insert(site, symbol);
        let subject::SemSubject::Callable(callable) =
            self.classify_symbol_subject(symbol, callee.span)
        else {
            return Some((self.error_callable(span), Vec::new()));
        };
        if args.len() != callable.ty.params.len() {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!(
                    "generic call requires all {} arguments, got {}",
                    callable.ty.params.len(),
                    args.len()
                ),
            ));
        }
        let mut values = Vec::with_capacity(args.len());
        for (i, ((arg, value), expected)) in args
            .iter()
            .zip(checked)
            .zip(&callable.ty.params)
            .enumerate()
        {
            let value = value
                .unwrap_or_else(|| self.expect_argument_expr(scope, arg, arg.span, Some(expected)));
            if !value.ty.is_error() && !self.type_can_pass_arg_expr(scope, expected, arg, &value.ty)
            {
                let name = &self.symbols.symbols[symbol.0].qualified_name;
                self.diagnostics.push(Diagnostic::new(
                    arg.span,
                    format!(
                        "{name} argument {} expects {:?}, got {:?}",
                        i + 1,
                        expected,
                        value.ty
                    ),
                ));
            }
            values.push(value);
        }
        Some((callable, values))
    }
}
