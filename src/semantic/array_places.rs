//! Array-place queries share field/symbol identity and canonical array types.
//! Inline fields are addressable storage, never implicit scalar loads or stores.

use super::*;

impl SemanticModel {
    pub(crate) fn array_place_type(&self, scope: ScopeId, span: Span) -> Option<&ArrayType> {
        self.array_place_types
            .get(&ExpressionSite::new(scope, span))
    }
}

impl Analyzer {
    // Inspect typed expressions so unevaluated layout queries do not impose
    // static-address restrictions on their discarded operands.
    pub(super) fn expression_uses_inline_array(&self, expr: &subject::SemExpr) -> bool {
        expr.any_place(&|place| self.inline_array_type(place).is_some())
    }

    pub(super) fn inline_array_type(&self, place: &subject::SemPlace) -> Option<ArrayType> {
        let subject::SemPlaceKind::Field { field, .. } = &place.kind else {
            return None;
        };
        let field = self.fields.get(field.id?.0)?;
        match &field.storage {
            RecordFieldStorage::InlineArray { array_type, .. } => Some(array_type.clone()),
            RecordFieldStorage::Value => None,
        }
    }

    pub(super) fn array_place_type(&self, place: &subject::SemPlace) -> Option<ArrayType> {
        if let subject::SemPlaceKind::Symbol(id) = &place.kind {
            self.array_element_type(*id)
                .map(|element| ArrayType::shaped(element, self.array_shapes.get(id).cloned()
                    .unwrap_or_else(|| ArrayShape::linear(self.array_lengths.get(id).copied()))))
        } else {
            self.inline_array_type(place)
        }
    }

    pub(super) fn validate_array_write_target(
        &mut self,
        place: &subject::SemPlace,
        span: Span,
    ) -> bool {
        let message = if self.inline_array_type(place).is_some() {
            "embedded array storage cannot be assigned or rebound; index an element instead"
        } else if let subject::SemPlaceKind::Symbol(id) = place.kind
            && self.symbols.symbols[id.0].class == SymbolClass::Array
        {
            // Cartridge one-dimensional byte arrays up to and including
            // 256 elements have no base cell. Preserve the mutable base for
            // larger arrays, word arrays and unsized initialized arrays.
            if self.array_shapes.contains_key(&id)
                || !place.ty.is_byte_sized_value()
                || self.array_lengths.get(&id).is_none_or(|&len| len > 256)
            {
                self.rebound_arrays.insert(id);
                return true;
            }
            "inline array storage cannot be assigned or rebound; index an element instead"
        } else {
            return true;
        };
        self.diagnostics.push(Diagnostic::new(span, message));
        false
    }

    pub(super) fn place_value(
        &mut self,
        place: subject::SemPlace,
        span: Span,
        expected: Option<&ValueType>,
    ) -> subject::SemExpr {
        if let Some(array_type) = self.contextual_array_value_type(&place) {
            let pointer_type = array_type.pointer_type();
            // Named ARRAYs are pointer cells. Preserve their ordinary decay
            // even without an expected type (for example in array^), but do
            // not confuse the address with the nominal enum element type.
            // Inline fields retain their existing contextual-decay contract.
            if self.inline_array_type(&place).is_none() || expected == Some(&pointer_type) {
                if self.reject_read_only_address(&place, span) {
                    return self.error_expr(span);
                }
                return subject::SemExpr {
                    ty: pointer_type,
                    kind: subject::SemExprKind::AddressOf(Box::new(place)),
                    span,
                };
            }
            self.diagnostics.push(Diagnostic::new(
                span,
                "embedded array field requires indexing or a matching element-pointer context",
            ));
            return self.error_expr(span);
        }
        if place.ty.is_record() && expected.is_some_and(|ty| !ty.is_record())
            && self.reject_read_only_address(&place, span)
        {
            return self.error_expr(span);
        }
        subject::SemExpr {
            ty: place.ty.clone(),
            kind: subject::SemExprKind::Load(Box::new(place)),
            span,
        }
    }

    // Nominal enum arrays must not masquerade as scalar enum values simply
    // because the source place carries its element type. Reuse array-place
    // facts to type their decay; explicit @array remains an address expression.
    pub(super) fn contextual_array_value_type(&self, place: &subject::SemPlace) -> Option<ArrayType> {
        self.inline_array_type(place).or_else(|| {
            self.array_place_type(place)
                .filter(|array| array.element.as_enum().is_some())
        })
    }
}
