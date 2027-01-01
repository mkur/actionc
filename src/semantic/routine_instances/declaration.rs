//! Declaration-time checks do not request instances. Keep dependent field
//! selection, overloads, pattern shapes and conversions for the concrete body.
use super::*;

struct Definition<'a> {
    analyzer: &'a mut Analyzer,
    scope: ScopeId,
    types: HashSet<String>,
    names: HashSet<String>,
    open_constructors: bool,
}

impl Analyzer {
    pub(in crate::semantic) fn validate_routine_template(
        &mut self,
        scope: ScopeId,
        routine: &Routine,
    ) {
        let mut d = Definition {
            analyzer: self,
            scope,
            types: HashSet::new(),
            names: HashSet::new(),
            open_constructors: false,
        };
        for p in &routine.parameters {
            let key = normalize_name(&p.name);
            if !d.names.insert(key.clone()) {
                d.error(p.span, "duplicate generic routine parameter");
            }
            if p.constant.is_none() {
                d.types.insert(key);
            }
        }
        if let RoutineKind::Func { return_type } = &routine.kind {
            d.ty(return_type, routine.span);
        }
        for param in &routine.params {
            d.var(param);
        }
        d.declarations(&routine.locals);
        d.body(&routine.body);
    }
}

impl Definition<'_> {
    fn error(&mut self, span: Span, message: impl Into<String>) {
        self.analyzer
            .diagnostics
            .push(Diagnostic::new(span, message));
    }
    fn ty(&mut self, ty: &TypeRef, span: Span) {
        self.analyzer
            .validate_template_type(self.scope, &self.types, ty, span);
    }
    fn declare(&mut self, name: &str, span: Span) {
        if !self.names.insert(normalize_name(name)) {
            self.error(span, "duplicate name in generic routine");
        }
    }
    fn var(&mut self, var: &VarDecl) {
        self.ty(&var.ty, var.span);
        for entry in &var.entries {
            for expr in entry
                .size
                .iter()
                .chain(&entry.dimensions)
                .chain(&entry.initializer)
            {
                self.expr(expr);
            }
            self.declare(&entry.name, entry.span);
        }
    }
    fn declarations(&mut self, decls: &[Decl]) {
        for decl in decls {
            match decl {
                Decl::Var(v) => self.var(v),
                Decl::Const(c) => {
                    for e in &c.entries {
                        self.expr(&e.value);
                        self.declare(&e.name, e.span);
                    }
                }
                Decl::Type(t) => {
                    self.declare(&t.name, t.span);
                    self.types.insert(normalize_name(&t.name));
                }
                Decl::Record(r) => {
                    self.declare(&r.name, r.span);
                    self.types.insert(normalize_name(&r.name));
                }
            }
        }
    }
    fn expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Name(n) => {
                if !self.open_constructors
                    && !self.names.contains(&normalize_name(n))
                    && !self.analyzer.is_builtin_null_name(self.scope, n)
                    && self.analyzer.lookup_symbol(self.scope, n).is_none()
                    && self
                        .analyzer
                        .builtin_scalar_type(self.scope, &QualifiedName::simple(n))
                        .is_none()
                {
                    self.error(
                        expr.span,
                        format!("undefined symbol `{n}` in generic routine"),
                    );
                }
            }
            ExprKind::RoutineInstance {
                definition,
                arguments,
            } => {
                let Some(id) = self
                    .analyzer
                    .resolve_qualified_symbol(self.scope, definition, expr.span)
                else {
                    return;
                };
                let Some(template) = self.analyzer.generics.templates.get(&id).cloned() else {
                    self.error(expr.span, "specialization requires a generic routine");
                    return;
                };
                if arguments.len() != template.routine.parameters.len() {
                    self.error(expr.span, "wrong number of generic arguments");
                    return;
                }
                for (p, arg) in template.routine.parameters.iter().zip(arguments) {
                    match (&arg.kind, p.constant) {
                        (GenericArgumentKind::Type(ty), None) => self.ty(ty, arg.span),
                        (GenericArgumentKind::Constant(e), Some(_)) => self.expr(e),
                        (
                            GenericArgumentKind::Type(TypeRef {
                                base: TypeBase::Named(n),
                                pointer: false,
                            }),
                            Some(_),
                        ) if !n
                            .simple_name()
                            .is_some_and(|s| self.types.contains(&normalize_name(s))) => {}
                        _ => self.error(arg.span, "wrong generic argument kind"),
                    }
                }
            }
            ExprKind::Field { base, .. } => {
                if let ExprKind::Name(alias) = &base.kind
                    && !self.names.contains(&normalize_name(alias))
                    && module_for_scope(&self.analyzer.symbols, self.scope).is_some_and(|m| {
                        self.analyzer.modules[m.0 as usize]
                            .module_alias(alias)
                            .is_some()
                    })
                {
                    self.analyzer.resolve_qualified_symbol(
                        self.scope,
                        &enums::expression_name(expr).unwrap(),
                        expr.span,
                    );
                } else {
                    self.expr(base);
                }
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee);
                for arg in args {
                    self.expr(arg);
                }
            }
            ExprKind::Index { base, index } => {
                self.expr(base);
                self.expr(index);
            }
            ExprKind::Unary { expr, .. }
            | ExprKind::Check { expr, .. }
            | ExprKind::Cast { expr, .. } => self.expr(expr),
            ExprKind::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::TypeRef(ty) => self.ty(ty, expr.span),
            ExprKind::Selection(s) => match s.as_ref() {
                SelectionExpr::If { .. } => {
                    for part in s.expressions() {
                        self.expr(part);
                    }
                }
                SelectionExpr::Case { selector, arms } => {
                    self.expr(selector);
                    for arm in arms {
                        self.arm(&arm.header, Some(&arm.value));
                    }
                }
            },
            _ => {}
        }
    }
    fn arm(&mut self, arm: &CaseArm, value: Option<&Expr>) {
        // A constructor payload may introduce bindings in just this arm.
        fn pattern(names: &mut HashSet<String>, expr: &Expr) {
            match &expr.kind {
                ExprKind::Call { args, .. } => {
                    for arg in args {
                        pattern(names, arg);
                    }
                }
                ExprKind::Name(n) => {
                    names.insert(normalize_name(n));
                }
                _ => {}
            }
        }
        let saved = self.names.clone();
        for label in arm.labels.iter().flatten() {
            pattern(&mut self.names, &label.low);
        }
        if let Some(guard) = &arm.guard {
            self.expr(guard);
        }
        if let Some(value) = value {
            self.expr(value);
        }
        self.body(&arm.body);
        self.names = saved;
    }
    fn body(&mut self, body: &[Stmt]) {
        let saved = (
            self.names.clone(),
            self.types.clone(),
            self.open_constructors,
        );
        for stmt in body {
            match stmt {
                Stmt::MachineBlock { span, .. } | Stmt::InlineAsm { span, .. } => self.error(
                    *span,
                    "generic routines require an Action! body without machine code",
                ),
                Stmt::Call { expr, .. } | Stmt::Check { expr, .. } => self.expr(expr),
                Stmt::Assign { target, value, .. } | Stmt::CompoundAssign { target, value, .. } => {
                    self.expr(target);
                    self.expr(value);
                }
                Stmt::Return { value: Some(v), .. } => self.expr(v),
                Stmt::Let { name, value, .. } => {
                    self.expr(value);
                    self.names.insert(normalize_name(name));
                }
                Stmt::Define(d) => {
                    for e in &d.entries {
                        self.names.insert(normalize_name(&e.name));
                    }
                }
                Stmt::UseVariant { .. } => self.open_constructors = true,
                Stmt::Handler { name, body, .. } => {
                    let key = normalize_name(name);
                    let inserted = self.names.insert(key.clone());
                    self.body(std::slice::from_ref(body));
                    if inserted {
                        self.names.remove(&key);
                    }
                }
                Stmt::If {
                    branches,
                    else_body,
                    ..
                } => {
                    for branch in branches {
                        self.expr(&branch.condition);
                        self.body(&branch.body);
                    }
                    self.body(else_body);
                }
                Stmt::For {
                    target,
                    start,
                    end,
                    step,
                    body,
                    ..
                } => {
                    self.expr(target);
                    self.expr(start);
                    self.expr(end);
                    if let Some(step) = step {
                        self.expr(step);
                    }
                    self.body(body);
                }
                Stmt::Case { selector, arms, .. } => {
                    self.expr(selector);
                    for arm in arms {
                        self.arm(arm, None);
                    }
                }
                Stmt::While {
                    condition, body, ..
                } => {
                    self.expr(condition);
                    self.body(body);
                }
                Stmt::DoUntil {
                    condition, body, ..
                } => {
                    self.body(body);
                    if let Some(c) = condition {
                        self.expr(c);
                    }
                }
                Stmt::LexicalBlock {
                    declarations, body, ..
                } => {
                    let old = (self.names.clone(), self.types.clone());
                    self.declarations(declarations);
                    self.body(body);
                    (self.names, self.types) = old;
                }
                _ => {}
            }
        }
        (self.names, self.types, self.open_constructors) = saved;
    }
}
