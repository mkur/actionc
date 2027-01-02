//! The continuation is reached only from the successful alternative.
use super::*;
use crate::semantic::{ExpressionSite, FieldId, VariantConstructorId, propagation::Destination};

impl IrBuilder<'_> {
    fn snapshot_field(&self, target: SemLValue, source: SemLValue, span: Span) -> SemStmt {
        if target.ty.is_record() {
            self.copy_value(target, source, span)
        } else {
            SemStmt::Assign {
                target,
                value: Self::value_expr(&source),
                span,
            }
        }
    }

    fn return_failure(
        &mut self,
        scope: ScopeId,
        destination: VariantConstructorId,
        payload: Option<(FieldId, SemLValue)>,
        span: Span,
    ) -> Vec<SemStmt> {
        let variant = &self.model.variants.types[&destination.owner];
        let ty = ValueType::aggregate(variant.identity.clone());
        let tag = variant.tag_field;
        let result = self.private_value_place(scope, ty, span);
        let mut body = Vec::new();
        let field = payload.map(|(field, error)| {
            body.push(self.snapshot_field(self.canonical_field_place(&result, field), error, span));
            field
        });
        for range in
            self.constructor_transfer_gaps(&result, tag, field.as_slice(), Construction::Transfer)
        {
            body.extend(self.zero_byte_range(scope, &result, range));
        }
        body.push(SemStmt::Assign {
            target: self.canonical_field_place(&result, tag),
            value: Self::integer_expr(ScalarType::Byte, u64::from(destination.tag), span),
            span,
        });
        body.push(SemStmt::Return {
            value: Some(Self::value_expr(&result)),
            span,
        });
        body
    }

    pub(in crate::semantic::ir) fn lower_check(
        &mut self,
        scope: ScopeId,
        check: &Expr,
    ) -> (Vec<SemStmt>, Option<SemLValue>) {
        let ExprKind::Check { expr, operator } = &check.kind else {
            unreachable!()
        };
        let span = *operator;
        let shape = self.model.variants.checks[&ExpressionSite::new(scope, check.span)];
        let variant = &self.model.variants.types[&shape.ok.owner];
        let ty = ValueType::aggregate(variant.identity.clone());
        let tag = variant.tag_field;
        let AggregateValue {
            place,
            mut preparation,
        } = self.capture_aggregate_value_with_validation(
            scope,
            &ty,
            expr,
            AggregateValidation::CaseDispatch,
        );
        // Each checked arm identifies exactly one constructor. Its own
        // payload must be valid before a binding, return or handler runs.
        let success = shape.value.map(|id| self.canonical_field_place(&place, id));
        let validate_success = self.validate_active_fields(scope, &place, shape.value.as_slice());
        let mut failure = Vec::new();
        let mut read_error = |id| {
            failure.extend(self.validate_active_fields(scope, &place, &[id]));
            self.canonical_field_place(&place, id)
        };
        match shape.destination {
            Destination::Return {
                constructor,
                transfer,
            } => {
                let payload = transfer.map(|(src, dst)| (dst, read_error(src)));
                failure.extend(self.return_failure(scope, constructor, payload, span));
            }
            Destination::Handler { scope, error } => {
                let error = read_error(error);
                let (binding, body) = &self.handlers[&scope];
                failure.push(self.snapshot_field(binding.clone(), error, span));
                failure.extend_from_slice(body);
            }
        }
        let arm = |tag: u8, body| SemCaseArm {
            labels: Some(vec![crate::semantic::CaseRange {
                low: tag.into(),
                high: tag.into(),
                span,
            }]),
            guard: None,
            tests: vec![],
            body,
            span,
        };
        preparation.push(SemStmt::Case {
            selector: Self::value_expr(&self.canonical_field_place(&place, tag)),
            arms: vec![
                arm(shape.ok.tag, validate_success),
                arm(shape.failed.tag, failure),
                SemCaseArm {
                    labels: None,
                    guard: None,
                    tests: vec![],
                    span,
                    body: vec![SemStmt::Fault {
                        kind: crate::runtime_fault::RuntimeFault::InvalidVariantTag,
                        span,
                    }],
                },
            ],
            span,
        });
        (preparation, success)
    }

    pub(in crate::semantic::ir) fn checked_binding(
        &mut self,
        scope: ScopeId,
        check: &Expr,
        target: SemLValue,
    ) -> Vec<SemStmt> {
        let (mut steps, success) = self.lower_check(scope, check);
        let success = success.expect("checked initializer carries a payload");
        if target.ty.is_record() {
            steps.push(self.copy_value(target, success, check.span));
            return steps;
        }
        let value =
            self.coerce_scalar_expr_for_expected_type(Self::value_expr(&success), &target.ty);
        steps.push(SemStmt::Assign {
            target,
            value,
            span: check.span,
        });
        steps
    }
}
