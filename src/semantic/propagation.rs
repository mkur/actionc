//! Resolve a checked variant once, using the concrete constructor and field identities.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ResultShape {
    pub ok: VariantConstructorId,
    pub value: Option<FieldId>,
    pub failed: VariantConstructorId,
    pub error: FieldId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Check {
    pub ok: VariantConstructorId,
    pub value: Option<FieldId>,
    pub failed: VariantConstructorId,
    pub destination: Destination,
}

impl Analyzer {
    fn option_shape(
        &self,
        ty: &ValueType,
    ) -> Option<(VariantConstructorId, FieldId, VariantConstructorId)> {
        let v = self.variant_for_type(ty)?;
        if v.constructors.len() != 2 {
            return None;
        }
        let some = v
            .constructors
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case("SOME"))?;
        let none = v
            .constructors
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case("NONE"))?;
        let [field] = some.fields.as_slice() else {
            return None;
        };
        none.fields.is_empty().then_some((some.id, *field, none.id))
    }

    fn result_shape(&self, ty: &ValueType) -> Option<ResultShape> {
        let v = self.variant_for_type(ty)?;
        if v.constructors.len() != 2 {
            return None;
        }
        let find = |name| {
            v.constructors
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(name))
        };
        let ok = find("OK")?;
        // Resolve each variant independently so earlier FAILED results can
        // forward to ERROR (and vice versa) using the destination's tag.
        let failed = find("ERROR").or_else(|| find("FAILED"))?;
        let [error] = failed.fields.as_slice() else {
            return None;
        };
        if ok.fields.len() > 1 {
            return None;
        }
        Some(ResultShape {
            ok: ok.id,
            value: ok.fields.first().copied(),
            failed: failed.id,
            error: *error,
        })
    }

    pub(super) fn analyze_check(
        &mut self,
        scope: ScopeId,
        check: &Expr,
        statement: bool,
    ) -> subject::SemSubject {
        let ExprKind::Check { expr, operator } = &check.kind else {
            unreachable!()
        };
        let site = ExpressionSite::new(scope, check.span);
        if self
            .handler_flow
            .as_ref()
            .is_some_and(|flow| flow.reads.is_some())
        {
            self.diagnostics.push(Diagnostic::new(
                *operator,
                "? inside an ON handler is invalid. Use CASE",
            ));
            return self.subject_error(check.span);
        }
        if !self.options.typed_error_propagation
            || self.active_routine_symbol.is_none()
            || self.in_layout_query
        {
            self.reject_check(*operator);
            return self.subject_error(check.span);
        }
        let operand = self.lower_expr(scope, expr);
        let reject = |this: &mut Self, message: String| {
            this.diagnostics.push(Diagnostic::new(*operator, message));
            this.subject_error(check.span)
        };
        if operand.ty.is_error() {
            return self.subject_error(check.span);
        }
        let result = self
            .active_routine_symbol
            .and_then(|id| self.routines_by_symbol.get(&id))
            .and_then(|signature| signature.return_type.as_ref());
        if let Some((ok, field, failed)) = self.option_shape(&operand.ty) {
            if statement {
                return reject(self, "SOME carries a value. Bind it or use CASE".into());
            }
            let Some((_, _, none)) = result.and_then(|ty| self.option_shape(ty)) else {
                return reject(
                    self,
                    "option ? requires an option-returning function. Use CASE".into(),
                );
            };
            self.variants.checks.insert(
                site,
                Check {
                    ok,
                    value: Some(field),
                    failed,
                    destination: Destination::Return {
                        constructor: none,
                        transfer: None,
                    },
                },
            );
            return subject::SemSubject::Expr(subject::SemExpr {
                ty: self.fields[field.0].ty.clone(),
                kind: subject::SemExprKind::Check(Box::new(operand)),
                span: check.span,
            });
        }
        let Some(source) = self.result_shape(&operand.ty) else {
            return reject(
                self,
                format!(
                    "? requires exactly two alternatives: OK (zero or one value) and ERROR or FAILED (one error), or SOME (one value) and NONE, found {}. Use CASE",
                    ir::type_summary(&operand.ty)
                ),
            );
        };
        if statement == source.value.is_some() {
            return reject(
                self,
                if statement {
                    "OK carries a value. Bind it or use CASE"
                } else {
                    "OK carries no value. Use ? as a statement"
                }
                .into(),
            );
        }
        let error = &self.fields[source.error.0].ty;
        let destination = if let Some(flow) = &self.handler_flow
            && let Some(handler) = flow.handlers.iter().find(|h| h.ty == *error)
        {
            for (id, read) in &handler.required {
                if flow.pending.contains(id) && !self.variants.checks.contains_key(&site) {
                    let name = &self.symbols.symbols[id.0].name;
                    self.diagnostics.push(Diagnostic::new(
                        *read,
                        format!("handler may read uninitialized local `{name}`"),
                    ));
                    self.diagnostics.push(Diagnostic::new(
                        *operator,
                        format!("this check can fail before `{name}` is initialized"),
                    ));
                }
            }
            Destination::Handler {
                scope: handler.scope,
                error: source.error,
            }
        } else if let Some(target) = result
            .and_then(|ty| self.result_shape(ty))
            .filter(|target| self.fields[target.error.0].ty == *error)
        {
            Destination::Return {
                constructor: target.failed,
                transfer: Some((source.error, target.error)),
            }
        } else {
            return reject(
                self,
                format!(
                    "cannot forward {} to routine result {}. Use ON or a local CASE",
                    ir::type_summary(error),
                    result
                        .map(ir::type_summary)
                        .unwrap_or_else(|| "PROC".into())
                ),
            );
        };
        self.variants.checks.insert(
            site,
            Check {
                ok: source.ok,
                value: source.value,
                failed: source.failed,
                destination,
            },
        );
        subject::SemSubject::Expr(subject::SemExpr {
            ty: source
                .value
                .map(|field| self.fields[field.0].ty.clone())
                .unwrap_or_else(ValueType::error),
            kind: subject::SemExprKind::Check(Box::new(operand)),
            span: check.span,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Destination {
    /// Only error forwarding transfers a field. Absence returns a tag alone.
    Return {
        constructor: VariantConstructorId,
        transfer: Option<(FieldId, FieldId)>,
    },
    Handler {
        scope: ScopeId,
        error: FieldId,
    },
}

struct Handler {
    scope: ScopeId,
    span: Span,
    ty: ValueType,
    required: BTreeMap<SymbolId, Span>,
}

/// Only routines with ON need to track potentially uninitialized locals.
/// Each handler supplies a set of reads that must be safe at every failure site.
#[derive(Default)]
pub(super) struct HandlerFlow {
    handlers: Vec<Handler>,
    pub pending: HashSet<SymbolId>,
    pub reads: Option<BTreeMap<SymbolId, Span>>,
    pub writing: Option<Span>,
}

impl Analyzer {
    pub(super) fn begin_handlers(&mut self, scope: ScopeId, locals: &[Decl]) {
        let mut flow = HandlerFlow::default();
        for decl in locals {
            if let Decl::Var(var) = decl {
                for entry in &var.entries {
                    if entry.initializer.is_none()
                        && let Some(id) = self.symbols.lookup_exact(scope, &entry.name)
                    {
                        flow.pending.insert(id);
                    }
                }
            }
        }
        self.handler_flow = Some(flow);
    }

    pub(super) fn analyze_branch(
        &mut self,
        scope: ScopeId,
        body: &[Stmt],
        context: ControlContext<'_>,
        pending: &mut HashSet<SymbolId>,
    ) {
        let Some(flow) = &self.handler_flow else {
            return self.analyze_statements(scope, body, context);
        };
        let entry = flow.pending.clone();
        self.analyze_statements(scope, body, context);
        let outgoing = std::mem::replace(&mut self.handler_flow.as_mut().unwrap().pending, entry);
        let facts = statement_list_flow_with_cases(body, context.loop_depth, &|span| {
            self.variants
                .matches
                .keys()
                .any(|s| s.start == span.start && s.end == span.end)
        });
        if facts.may_continue {
            pending.extend(outgoing);
        }
    }

    pub(super) fn analyze_handler(
        &mut self,
        parent: ScopeId,
        stmt: &Stmt,
        context: ControlContext<'_>,
    ) {
        let Stmt::Handler {
            syntax_id,
            error_type,
            name,
            body,
            span,
        } = stmt
        else {
            unreachable!()
        };
        if !self.options.typed_error_propagation {
            return self.reject_check(*span);
        }
        let Some(routine) = self.active_routine_symbol else {
            self.diagnostics
                .push(Diagnostic::new(*span, "ON requires a routine"));
            return;
        };
        self.validate_type_ref(parent, error_type, *span);
        let ty = self.value_type_from_type_ref(parent, error_type);
        if ty.is_error() {
            return;
        }
        let flow = self.handler_flow.as_ref().expect("routine with handler");
        if let Some(existing) = flow.handlers.iter().find(|h| h.ty == ty) {
            self.diagnostics.push(Diagnostic::new(
                *span,
                format!("duplicate ON handler for {}", ir::type_summary(&ty)),
            ));
            self.diagnostics
                .push(Diagnostic::new(existing.span, "first ON handler is here"));
            return;
        }
        let scope = self
            .symbols
            .add_scope(ScopeKind::LexicalBlock, Some(parent));
        self.active_lexical_path.push(syntax_id.0);
        self.lexical_blocks.push(SemanticLexicalBlock {
            syntax_id: *syntax_id,
            scope,
            parent,
            routine,
            module: self.active_module,
            depth: self.active_lexical_path.len(),
            ordinal: syntax_id.0,
            span: *span,
        });
        if let Some(id) = self.declare(
            scope,
            name.clone(),
            SymbolClass::Var,
            Some(ty.clone()),
            *span,
        ) {
            self.symbols.symbols[id.0].is_immutable = true;
        }
        let flow = self.handler_flow.as_mut().unwrap();
        flow.reads = Some(BTreeMap::new());
        let entry = flow.pending.clone();
        self.analyze_stmt(scope, body, context);
        let flow = self.handler_flow.as_mut().unwrap();
        flow.pending = entry;
        let required = flow.reads.take().unwrap();
        flow.handlers.push(Handler {
            scope,
            span: *span,
            ty,
            required,
        });
        self.active_lexical_path.pop();
        let facts = stmt_flow_facts(body, 0, &|s| {
            self.variants
                .matches
                .keys()
                .any(|site| site.start == s.start && site.end == s.end)
        });
        // The handler was analyzed at routine depth. EXIT outside a loop
        // is already diagnosed there. An EXIT inside its own loop is legal.
        if !facts.always_returns {
            self.diagnostics.push(Diagnostic::new(
                *span,
                "every ON handler path must RETURN from this routine",
            ));
        }
    }
}
