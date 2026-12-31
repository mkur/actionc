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
    pub source: ResultShape,
    pub destination: ResultShape,
}

impl Analyzer {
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
        let failed = find("FAILED")?;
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
        if !self.options.typed_error_propagation
            || (!statement && !self.variants.checked_bindings.contains(&site))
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
        let Some(source) = self.result_shape(&operand.ty) else {
            return reject(
                self,
                format!(
                    "? requires exactly OK (zero or one value) and FAILED (one error), found {:?}. Use CASE",
                    operand.ty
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
        let result = self
            .active_routine_symbol
            .and_then(|id| self.routines_by_symbol.get(&id))
            .and_then(|signature| signature.return_type.as_ref());
        let error = &self.fields[source.error.0].ty;
        let Some(destination) = result
            .and_then(|ty| self.result_shape(ty))
            .filter(|target| self.fields[target.error.0].ty == *error)
        else {
            return reject(
                self,
                format!(
                    "cannot forward {:?} to routine result {:?}. Use ON or a local CASE",
                    error, result
                ),
            );
        };
        self.variants.checks.insert(
            site,
            Check {
                source,
                destination,
            },
        );
        subject::SemSubject::Expr(subject::SemExpr {
            ty: source
                .value
                .map(|field| self.fields[field.0].ty.clone())
                .unwrap_or_else(ValueType::error),
            kind: subject::SemExprKind::Selection {
                expressions: vec![operand],
            },
            span: check.span,
        })
    }
}
