//! Finite nominal generic instances. Source names resolve to definition IDs;
//! the instance cache compares those IDs and canonical concrete ValueTypes.
use super::*;

pub const MAX_GENERIC_DEPTH: usize = 64;
pub const MAX_GENERIC_INSTANCES: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GenericDefinition {
    pub(super) scope: ScopeId,
    pub(super) declaration: TypeDecl,
    validated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoundArgument {
    Type(ValueType),
    Constant(ConstValue),
}

/// Hash only the semantic parts of a value. In particular a callable's
/// source result type can contain aliases and spans.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ArgumentKey {
    Scalar(FundType),
    CString,
    Real,
    Nominal(SymbolId),
    Pointer(Box<Self>),
    Callable {
        params: Vec<Self>,
        variadic: Option<Box<Self>>,
        result: Option<Box<Self>>,
    },
    Constant(ScalarType, u64),
}

impl ArgumentKey {
    fn ty(ty: &ValueType) -> Option<Self> {
        let base = match &ty.base {
            ValueTypeBase::Fund(t) => Self::Scalar(*t),
            ValueTypeBase::CString => Self::CString,
            ValueTypeBase::Real => Self::Real,
            ValueTypeBase::Enum(e) => Self::Nominal(e.symbol),
            ValueTypeBase::Named(a) => Self::Nominal(a.symbol?),
            ValueTypeBase::Error => return None,
            ValueTypeBase::Callable(c) => {
                let key = |ty: &Option<ValueType>| match ty {
                    Some(v) => Some(Some(Box::new(Self::ty(v)?))),
                    None => Some(None),
                };
                Self::Callable {
                    params: c.params.iter().map(Self::ty).collect::<Option<_>>()?,
                    variadic: key(&c.variadic)?,
                    result: key(&c.return_type)?,
                }
            }
        };
        Some(if ty.pointer {
            Self::Pointer(Box::new(base))
        } else {
            base
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct InstanceKey(SymbolId, Vec<ArgumentKey>);

impl InstanceKey {
    pub(super) fn new(definition: SymbolId, args: &[BoundArgument]) -> Option<Self> {
        let keys = args
            .iter()
            .map(|arg| match arg {
                BoundArgument::Type(t) => ArgumentKey::ty(t),
                BoundArgument::Constant(c) => Some(ArgumentKey::Constant(c.ty, c.bits)),
            })
            .collect::<Option<_>>()?;
        Some(Self(definition, keys))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericTypeInstance {
    pub definition: SymbolId,
    pub arguments: Vec<BoundArgument>,
    pub owner: SymbolId,
    pub scope: ScopeId,
    weight: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GenericTypeFacts {
    pub routines: Vec<routine_instances::RoutineInstance>,
    pub(super) routine_keys: HashMap<InstanceKey, usize>,
    pub(super) selected: HashMap<ExpressionSite, SymbolId>,
    pub(super) checking: Option<usize>,
    pub checked_bodies: usize,
    pub(super) templates: HashMap<SymbolId, routine_instances::RoutineTemplate>,
    pub instances: Vec<GenericTypeInstance>,
    pub(super) definitions: HashMap<SymbolId, GenericDefinition>,
    pub(super) bindings: HashMap<SymbolId, ValueType>,
    // Alias applications cache their target. Only nominal definitions own
    // concrete layouts and entries in instances.
    aliases: HashMap<InstanceKey, ValueType>,
    active_aliases: Vec<SymbolId>,
    by_key: HashMap<InstanceKey, usize>,
    by_owner: HashMap<SymbolId, usize>,
    constants: HashMap<ExpressionSite, ConstValue>,
    active: Vec<usize>,
}

impl GenericTypeFacts {
    pub(super) fn resolved_application(
        &self,
        symbols: &SymbolTable,
        scope: ScopeId,
        definition: SymbolId,
        arguments: &[GenericArgument],
        resolve: impl Fn(&TypeRef) -> ValueType,
    ) -> Option<ValueType> {
        let template = self.definitions.get(&definition)?;
        if template.declaration.parameters.len() != arguments.len() {
            return None;
        }
        let args = template
            .declaration
            .parameters
            .iter()
            .zip(arguments)
            .map(|(formal, arg)| {
                if formal.constant.is_some() {
                    let mut at = scope;
                    loop {
                        if let Some(value) = self.constants.get(&ExpressionSite::new(at, arg.span))
                        {
                            return Some(BoundArgument::Constant(*value));
                        }
                        at = symbols.scopes[at.0].parent?;
                    }
                }
                let GenericArgumentKind::Type(ty) = &arg.kind else {
                    return None;
                };
                Some(BoundArgument::Type(resolve(ty)))
            })
            .collect::<Option<Vec<_>>>()?;
        let key = InstanceKey::new(definition, &args)?;
        if let Some(value) = self.aliases.get(&key) {
            return Some(value.clone());
        }
        let owner = self.instances[*self.by_key.get(&key)?].owner;
        Some(ValueType::aggregate(symbols.symbols[owner.0].aggregate_identity(owner)))
    }

    pub(super) fn by_owner(&self, owner: SymbolId) -> Option<&GenericTypeInstance> {
        self.by_owner.get(&owner).map(|i| &self.instances[*i])
    }

    fn weight(&self, ty: &ValueType) -> usize {
        let base = ty
            .as_aggregate_identity()
            .and_then(|id| id.symbol)
            .and_then(|id| self.by_owner(id))
            .map_or(1, |i| i.weight);
        base.saturating_add(usize::from(ty.pointer))
    }
}

pub(super) fn argument_name(ty: &ValueType) -> String {
    let name = match &ty.base {
        ValueTypeBase::Fund(fund) => format!("{fund:?}").to_ascii_uppercase(),
        ValueTypeBase::Enum(identity) => identity.name.clone(),
        ValueTypeBase::Named(identity) => identity.name.clone(),
        ValueTypeBase::CString => "SYS.CSTRING".into(),
        ValueTypeBase::Real => "REAL".into(),
        ValueTypeBase::Callable(callable) => {
            let head = callable
                .return_type
                .as_ref()
                .map_or_else(|| "PROC".into(), |ty| format!("{} FUNC", argument_name(ty)));
            format!(
                "{head} POINTER({})",
                callable
                    .params
                    .iter()
                    .map(argument_name)
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
        ValueTypeBase::Error => "<error>".into(),
    };
    if ty.pointer {
        format!("{name} POINTER")
    } else {
        name
    }
}

impl Analyzer {
    pub(super) fn prepare_type_applications(&mut self, scope: ScopeId, ty: &TypeRef, span: Span) {
        match &ty.base {
            TypeBase::Applied { .. } => self.validate_type_ref(scope, ty, span),
            TypeBase::Callable(callable) => {
                for param in &callable.params {
                    self.prepare_type_applications(scope, &param.ty, span);
                }
                if let RoutineKind::Func { return_type } = &callable.kind {
                    self.prepare_type_applications(scope, return_type, span);
                }
            }
            _ => {}
        }
    }

    pub(super) fn register_generic_definition(&mut self, scope: ScopeId, declaration: &TypeDecl) {
        if matches!(declaration.definition, TypeDefinition::Union(_))
            && !self.options.algebraic_types.unions
        {
            self.diagnostics.push(Diagnostic::new(
                declaration.span,
                "UNION definitions are not enabled in this profile",
            ));
            return;
        }
        if !self.options.generic_parameters
            && let Some(p) = declaration.parameters.iter().find(|p| p.constant.is_some())
        {
            self.diagnostics.push(Diagnostic::new(
                p.span,
                "constant parameters require modern Atari MIR6502",
            ));
            return;
        }
        if !self.options.algebraic_types.generic_types {
            self.diagnostics.push(Diagnostic::new(
                declaration.span,
                "generic TYPE definitions require the modern generic-types capability",
            ));
            return;
        }
        let Some(id) = self.symbols.lookup_exact(scope, &declaration.name) else {
            return;
        };
        if self.generics.definitions.contains_key(&id) {
            return;
        }
        let mut names = HashSet::new();
        for parameter in &declaration.parameters {
            if !names.insert(normalize_name(&parameter.name)) {
                self.diagnostics.push(Diagnostic::new(
                    declaration.span,
                    "duplicate generic TYPE parameter",
                ));
            }
        }
        if matches!(declaration.definition, TypeDefinition::Enum(_)) {
            self.diagnostics.push(Diagnostic::new(
                declaration.span,
                "generic TYPE definitions must be records, unions or variants",
            ));
        }
        self.generics.definitions.insert(
            id,
            GenericDefinition {
                scope,
                declaration: declaration.clone(),
                validated: false,
            },
        );
    }

    pub(super) fn validate_generic_template(&mut self, id: SymbolId) {
        let Some(template) = self.generics.definitions.get_mut(&id) else {
            return;
        };
        if template.validated {
            return;
        }
        template.validated = true;
        let template = template.clone();
        let parameters: HashSet<_> = template
            .declaration
            .parameters
            .iter()
            .filter(|n| n.constant.is_none())
            .map(|n| normalize_name(&n.name))
            .collect();
        let fields: Vec<_> = match &template.declaration.definition {
            TypeDefinition::Record(fields) | TypeDefinition::Union(fields) => {
                fields.iter().collect()
            }
            TypeDefinition::Variant(alternatives) => {
                alternatives.iter().flat_map(|a| &a.fields).collect()
            }
            TypeDefinition::Alias(target) => {
                self.generics.active_aliases.push(id);
                self.validate_template_type(template.scope, &parameters, target, template.declaration.span);
                self.generics.active_aliases.pop();
                return;
            }
            TypeDefinition::Enum(_) => Vec::new(),
        };
        for field in fields {
            self.validate_template_type(template.scope, &parameters, &field.ty, field.span);
        }
    }

    pub(super) fn validate_template_type(
        &mut self,
        scope: ScopeId,
        parameters: &HashSet<String>,
        ty: &TypeRef,
        span: Span,
    ) {
        match &ty.base {
            TypeBase::Named(name)
                if name
                    .simple_name()
                    .is_some_and(|n| parameters.contains(&normalize_name(n))) => {}
            TypeBase::Named(_) => self.validate_type_ref(scope, ty, span),
            TypeBase::Applied {
                definition,
                arguments,
            } => {
                let Some(id) = self.resolve_qualified_symbol(scope, definition, span) else {
                    return;
                };
                if self.generics.definitions.get(&id).is_some_and(|d| matches!(d.declaration.definition, TypeDefinition::Alias(_))) {
                    if !self.check_alias_depth(id, span) { return; }
                    self.validate_generic_template(id);
                }
                match self.generics.definitions.get(&id) {
                    Some(template) if template.declaration.parameters.len() == arguments.len() => {}
                    Some(_) => self.diagnostics.push(Diagnostic::new(
                        span,
                        "generic template application has the wrong number of type arguments",
                    )),
                    None => self.diagnostics.push(Diagnostic::new(
                        span,
                        "template application requires a generic TYPE definition",
                    )),
                }
                for (i, argument) in arguments.iter().enumerate() {
                    let is_const = self
                        .generics
                        .definitions
                        .get(&id)
                        .and_then(|d| d.declaration.parameters.get(i))
                        .is_some_and(|p| p.constant.is_some());
                    match (&argument.kind, is_const) {
                        (GenericArgumentKind::Type(ty), false) => {
                            self.validate_template_type(scope, parameters, ty, argument.span)
                        }
                        (GenericArgumentKind::Constant(_), true) => {}
                        (
                            GenericArgumentKind::Type(TypeRef {
                                base: TypeBase::Named(name),
                                pointer: false,
                            }),
                            true,
                        ) if !name
                            .simple_name()
                            .is_some_and(|s| parameters.contains(&normalize_name(s))) => {}
                        _ => self.diagnostics.push(Diagnostic::new(
                            argument.span,
                            "wrong generic argument kind",
                        )),
                    }
                }
            }
            TypeBase::Callable(callable) => {
                for param in &callable.params {
                    self.validate_template_type(scope, parameters, &param.ty, span);
                }
                if let RoutineKind::Func { return_type } = &callable.kind {
                    self.validate_template_type(scope, parameters, return_type, span);
                }
            }
            _ => {}
        }
    }

    pub(super) fn generic_application_type(
        &self,
        scope: ScopeId,
        definition: &QualifiedName,
        arguments: &[GenericArgument],
    ) -> ValueType {
        let SemanticNameResolution::Symbol(definition) =
            resolve_semantic_name(&self.symbols, &self.modules, scope, definition)
        else {
            return ValueType::error();
        };
        self.generics
            .resolved_application(&self.symbols, scope, definition, arguments, |ty| {
                self.value_type_from_type_ref(scope, ty)
            })
            .unwrap_or_else(ValueType::error)
    }

    pub(super) fn bind_arguments(
        &mut self,
        scope: ScopeId,
        params: &[GenericParameter],
        args: &[GenericArgument],
    ) -> Option<Vec<BoundArgument>> {
        debug_assert_eq!(params.len(), args.len());
        let mut values = Vec::with_capacity(args.len());
        for (param, arg) in params.iter().zip(args) {
            let span = arg.span;
            if let Some(fund) = param.constant {
                let value = match &arg.kind {
                    GenericArgumentKind::Constant(expr) => {
                        let expression = self.lower_expr(scope, expr);
                        self.evaluate_const_expr(&expression).and_then(|v| {
                            if expression.ty.as_enum().is_some() {
                                Err("expected an integer constant".into())
                            } else {
                                Ok(v)
                            }
                        })
                    }
                    GenericArgumentKind::Type(TypeRef {
                        base: TypeBase::Named(name),
                        pointer: false,
                    }) => {
                        let id = self.resolve_qualified_symbol(scope, name, span)?;
                        if !self.ensure_named_constant(id, span) {
                            return None;
                        }
                        self.constants
                            .get(&id)
                            .copied()
                            .ok_or_else(|| format!("expected an integer constant, found `{name}`"))
                    }
                    _ => Err("expected a constant integer argument".into()),
                };
                let value = match value {
                    Ok(c) => exact_const_value(c),
                    Err(message) => {
                        self.diagnostics.push(Diagnostic::new(span, message));
                        return None;
                    }
                };
                let max = if fund == FundType::Byte { 255 } else { 65535 };
                if !(0..=max).contains(&value) {
                    self.diagnostics.push(Diagnostic::new(
                        span,
                        format!(
                            "constant argument for `{}` is outside 0..={max}",
                            param.name
                        ),
                    ));
                    return None;
                }
                let c = ConstValue {
                    ty: ScalarType::from_fund(fund),
                    bits: value as u64,
                };
                self.generics
                    .constants
                    .insert(ExpressionSite::new(scope, span), c);
                values.push(BoundArgument::Constant(c));
            } else {
                let GenericArgumentKind::Type(ty) = &arg.kind else {
                    self.diagnostics
                        .push(Diagnostic::new(span, "expected a type argument"));
                    return None;
                };
                self.validate_type_ref(scope, ty, span);
                let value = self.value_type_from_type_ref(scope, ty);
                if value.is_error()
                    || (!value.pointer && !self.ensure_named_record_layout(&value, span))
                {
                    return None;
                }
                if self.value_storage_width(&value).is_none()
                    || matches!(&ty.base, TypeBase::Named(name) if is_string_type_name(name))
                {
                    self.diagnostics.push(Diagnostic::new(span,"generic type arguments must be complete value types, not ARRAY/STRING storage or routines"));
                    return None;
                }
                values.push(BoundArgument::Type(value));
            }
        }
        Some(values)
    }

    pub(super) fn install_bindings(
        &mut self,
        scope: ScopeId,
        parameters: &[GenericParameter],
        values: &[BoundArgument],
    ) {
        for (parameter, value) in parameters.iter().zip(values) {
            let (class, ty) = match value {
                BoundArgument::Type(ty) => (SymbolClass::Type, ty.clone()),
                BoundArgument::Constant(c) => (SymbolClass::Const, c.value_type()),
            };
            match self.symbols.declare(
                scope,
                parameter.name.clone(),
                class,
                Some(ty),
                parameter.span,
            ) {
                Ok(id) => match value {
                    BoundArgument::Type(ty) => {
                        self.generics.bindings.insert(id, ty.clone());
                    }
                    BoundArgument::Constant(c) => {
                        self.constants.insert(id, *c);
                    }
                },
                Err(_) => self.diagnostics.push(Diagnostic::new(
                    parameter.span,
                    "generic parameter conflicts with its instance identity",
                )),
            }
        }
    }

    fn check_alias_depth(&mut self, id: SymbolId, span: Span) -> bool {
        let active = &self.generics.active_aliases;
        if active.contains(&id) || active.len() >= MAX_GENERIC_DEPTH {
            let chain = active.iter().chain([&id])
                .map(|id| self.symbols.symbols[id.0].qualified_name.as_str())
                .collect::<Vec<_>>().join(" -> ");
            self.diagnostics.push(Diagnostic::new(span, format!("cyclic or excessively deep type alias: {chain}")));
            return false;
        }
        true
    }

    pub(super) fn instantiate_generic(
        &mut self,
        scope: ScopeId,
        definition: &QualifiedName,
        arguments: &[GenericArgument],
        span: Span,
    ) -> ValueType {
        if !self.options.algebraic_types.generic_types {
            self.diagnostics.push(Diagnostic::new(
                span,
                "generic type applications require the modern generic-types capability",
            ));
            return ValueType::error();
        }
        let Some(definition_id) = self.resolve_qualified_symbol(scope, definition, span) else {
            return ValueType::error();
        };
        let Some(template) = self.generics.definitions.get(&definition_id).cloned() else {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!("`{definition}` is not a generic TYPE"),
            ));
            return ValueType::error();
        };
        self.validate_generic_template(definition_id);
        if arguments.len() != template.declaration.parameters.len() {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!(
                    "generic TYPE `{definition}` expects {} type arguments, got {}",
                    template.declaration.parameters.len(),
                    arguments.len()
                ),
            ));
            return ValueType::error();
        }
        let Some(types) = self.bind_arguments(scope, &template.declaration.parameters, arguments)
        else {
            return ValueType::error();
        };
        let Some(key) = InstanceKey::new(definition_id, &types) else {
            return ValueType::error();
        };
        if let TypeDefinition::Alias(target) = &template.declaration.definition {
            if let Some(value) = self.generics.aliases.get(&key) {
                return value.clone();
            }
            if !self.check_alias_depth(definition_id, span) { return ValueType::error(); }
            let child = self.symbols.add_scope(ScopeKind::LexicalBlock, Some(template.scope));
            self.install_bindings(child, &template.declaration.parameters, &types);
            self.generics.active_aliases.push(definition_id);
            self.validate_type_ref(child, target, template.declaration.span);
            let value = self.value_type_from_type_ref(child, target);
            self.generics.active_aliases.pop();
            self.generics.aliases.insert(key, value.clone());
            return value;
        }
        if let Some(index) = self.generics.by_key.get(&key) {
            let id = self.generics.instances[*index].owner;
            return ValueType::aggregate(self.symbols.symbols[id.0].aggregate_identity(id));
        }
        let weight = types.iter().fold(1usize, |w, ty| {
            w.saturating_add(match ty {
                BoundArgument::Type(t) => self.generics.weight(t),
                BoundArgument::Constant(_) => 1,
            })
        });
        if self.generics.active.iter().any(|i| {
            let previous = &self.generics.instances[*i];
            previous.definition == definition_id && weight > previous.weight
        }) {
            self.diagnostics.push(Diagnostic::new(
                span,
                "expanding recursive generic specialization is not supported",
            ));
            return ValueType::error();
        }
        if self.generics.active.len() + self.generics.routine_depth() >= MAX_GENERIC_DEPTH
            || self.generics.instances.len() >= MAX_GENERIC_INSTANCES
        {
            self.diagnostics.push(Diagnostic::new(
                span,
                "generic instantiation budget exceeded (depth 64, instances 1024)",
            ));
            return ValueType::error();
        }
        let instance_scope = self
            .symbols
            .add_scope(ScopeKind::LexicalBlock, Some(template.scope));
        let index = self.generics.instances.len();
        let name = format!("__actionc_type_instance_{index}");
        let source = self.symbols.symbols[definition_id.0].clone();
        let display_name = format!(
            "{}<{}>",
            source.qualified_name,
            types
                .iter()
                .map(|arg| match arg {
                    BoundArgument::Type(t) => argument_name(t),
                    BoundArgument::Constant(c) => c.bits.to_string(),
                })
                .collect::<Vec<_>>()
                .join(",")
        );
        let owner = self
            .symbols
            .declare_with_identity(
                instance_scope,
                name.clone(),
                SymbolClass::Type,
                None,
                span,
                source.defining_module,
                Visibility::Private,
                format!("{}::instance::{index}", source.canonical_qualified_key),
                display_name,
            )
            .expect("fresh generic instance scope");
        let value = ValueType::aggregate(self.symbols.symbols[owner.0].aggregate_identity(owner));
        self.symbols.symbols[owner.0].ty = Some(value.clone());
        self.install_bindings(instance_scope, &template.declaration.parameters, &types);
        // Publish the placeholder before resolving any field, including pointer
        // pointees. Regular recursive and mutually recursive instances share it.
        self.generics.by_key.insert(key, index);
        self.generics.by_owner.insert(owner, index);
        self.generics.instances.push(GenericTypeInstance {
            definition: definition_id,
            arguments: types,
            owner,
            scope: instance_scope,
            weight,
        });
        self.generics.active.push(index);
        self.register_generic_layout(
            instance_scope,
            &name,
            &template.declaration.definition,
            span,
        );
        self.ensure_named_record_layout(&value, span);
        self.generics.active.pop();
        self.finish_generic_layout(owner);
        value
    }
}

impl GenericTypeFacts {
    // Replace a parameter used as a callback result, keeping ordinary
    // scalar spellings (and their established signature IDs) unchanged.
    pub(super) fn callable_kind(
        &self,
        symbols: &SymbolTable,
        scope: ScopeId,
        kind: &RoutineKind,
        result: Option<&ValueType>,
    ) -> RoutineKind {
        if let RoutineKind::Func { return_type } = kind
            && let TypeBase::Named(name) = &return_type.base
            && let Some(id) = name.simple_name().and_then(|n| symbols.lookup(scope, n))
            && self.bindings.contains_key(&id)
            && let Some(return_type) = result.and_then(ValueType::routine_result_type)
        {
            return RoutineKind::Func { return_type };
        }
        kind.clone()
    }
}
