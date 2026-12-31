//! The continuation is reached only from the successful alternative.
use super::*;
use crate::semantic::{ExpressionSite, propagation::ResultShape};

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

    fn forward_error(
        &mut self,
        scope: ScopeId,
        destination: ResultShape,
        error: SemLValue,
        span: Span,
    ) -> Vec<SemStmt> {
        let variant = &self.model.variants.types[&destination.failed.owner];
        let ty = ValueType::aggregate(variant.identity.clone());
        let tag = variant.tag_field;
        let result = self.private_value_place(scope, ty, span);
        let field = self.canonical_field_place(&result, destination.error);
        let mut body = vec![self.snapshot_field(field, error, span)];
        for range in self.constructor_transfer_gaps(
            &result,
            tag,
            &[destination.error],
            Construction::Transfer,
        ) {
            body.extend(self.zero_byte_range(scope, &result, range));
        }
        body.push(SemStmt::Assign {
            target: self.canonical_field_place(&result, tag),
            value: Self::integer_expr(ScalarType::Byte, u64::from(destination.failed.tag), span),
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
        let facts = self.model.variants.checks[&ExpressionSite::new(scope, check.span)];
        let shape = facts.source;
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
            AggregateValidation::CheckedDispatch,
        );
        // Each checked arm identifies exactly one constructor. Its own
        // payload must be valid before a binding, return or handler runs.
        let success = shape.value.map(|id| self.canonical_field_place(&place, id));
        let validate_success = success
            .as_ref()
            .map(|value| self.validate_aggregate_value(scope, value))
            .unwrap_or_default();
        let error = self.canonical_field_place(&place, shape.error);
        let mut validate_failure = self.validate_aggregate_value(scope, &error);
        let failure = match facts.destination {
            crate::semantic::propagation::Destination::Forward(destination) => {
                self.forward_error(scope, destination, error, span)
            }
            crate::semantic::propagation::Destination::Handler(scope) => {
                let (binding, body) = &self.handlers[&scope];
                let mut steps = vec![self.snapshot_field(binding.clone(), error, span)];
                steps.extend_from_slice(body);
                steps
            }
        };
        validate_failure.extend(failure);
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
                arm(shape.failed.tag, validate_failure),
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
