//! Compile-time statement binding and evaluation. Only completed initializer
//! lists cross the boundary to runtime SemIR and the linker.
use crate::semantic::*;
use subject::{SemExpr, SemExprKind, SemLiteral, SemPlaceKind};

const WORK_LIMIT: u32 = 1_000_000;

#[derive(Clone, Copy)]
struct Slot {
    id: SymbolId,
    ty: ScalarType,
}

pub(in crate::semantic) struct Body {
    result: ScalarType,
    parameters: Vec<Slot>,
    statements: Vec<Statement>,
}

struct Statement {
    span: Span,
    op: Op,
}

enum Op {
    Yield(SemExpr),
    Store(Slot, SemExpr),
    Return,
    Exit,
    If(Vec<(SemExpr, Vec<Statement>)>, Vec<Statement>),
    While(SemExpr, Vec<Statement>),
    DoUntil(Vec<Statement>, Option<SemExpr>),
    For {
        slot: Slot,
        start: SemExpr,
        end: SemExpr,
        step: i64,
        body: Vec<Statement>,
    },
}

fn scalar(ty: &ValueType) -> Option<ScalarType> {
    ty.as_scalar().filter(|ty| {
        matches!(
            ty,
            ScalarType::Byte | ScalarType::Char | ScalarType::Int | ScalarType::Card
        )
    })
}

impl Analyzer {
    pub(in crate::semantic) fn bind_generator(&mut self, parent: ScopeId, generator: &Generator) {
        if !self.options.compile_time_generators {
            self.diagnostics.push(Diagnostic::new(
                generator.span,
                "GENERATOR requires the modern profile",
            ));
            return;
        }
        let Some(id) = self.symbols.lookup_exact(parent, &generator.name) else {
            return;
        };
        let scope = self.symbols.add_scope(ScopeKind::Routine, Some(parent));
        let previous_module = self.active_module;
        let previous_routine = self.active_routine.replace(generator.name.clone());
        self.active_module = module_for_scope(&self.symbols, parent);
        let result = self.bind_generator_body(scope, generator);
        self.active_module = previous_module;
        self.active_routine = previous_routine;
        match result {
            Ok(body) => {
                self.generators.insert(id, body);
            }
            Err(error) => self.diagnostics.push(error),
        }
    }

    fn bind_generator_body(
        &mut self,
        scope: ScopeId,
        generator: &Generator,
    ) -> Result<Body, Diagnostic> {
        let mut parameters = vec![];
        for param in &generator.params {
            self.generator_slots(scope, param, Some(&mut parameters))?;
        }
        for decl in &generator.locals {
            match decl {
                Decl::Var(local) => self.generator_slots(scope, local, None)?,
                Decl::Const(local) => self.analyze_const_decl(scope, local),
                _ => {
                    return Err(Diagnostic::new(
                        generator.span,
                        "GENERATOR locals must be scalar variables or numeric constants",
                    ));
                }
            }
        }
        Ok(Body {
            result: ScalarType::from_fund(generator.result),
            parameters,
            statements: self.generator_statements(scope, &generator.body, false)?,
        })
    }

    fn generator_slots(
        &mut self,
        scope: ScopeId,
        decl: &VarDecl,
        mut params: Option<&mut Vec<Slot>>,
    ) -> Result<(), Diagnostic> {
        if decl.storage != VarStorage::Plain
            || decl.qualifiers != VarQualifiers::default()
            || decl.ty.pointer
            || !matches!(
                decl.ty.base,
                TypeBase::Fund(FundType::Byte | FundType::Char | FundType::Card | FundType::Int)
            )
            || decl
                .entries
                .iter()
                .any(|e| e.initializer.is_some() || e.size.is_some() || !e.dimensions.is_empty())
        {
            return Err(Diagnostic::new(
                decl.span,
                "GENERATOR parameters and locals require plain BYTE, CHAR, CARD or INT storage without an initializer",
            ));
        }
        let ty = self.value_type_from_type_ref(scope, &decl.ty);
        let class = if params.is_some() {
            SymbolClass::Param
        } else {
            SymbolClass::Var
        };
        for entry in &decl.entries {
            if let Some(id) = self.declare(
                scope,
                entry.name.clone(),
                class.clone(),
                Some(ty.clone()),
                entry.span,
            ) && let Some(parameters) = &mut params
            {
                parameters.push(Slot {
                    id,
                    ty: ty.as_scalar().unwrap(),
                });
            }
        }
        Ok(())
    }

    fn generator_slot(&self, scope: ScopeId, id: SymbolId) -> Option<Slot> {
        let symbol = &self.symbols.symbols[id.0];
        if symbol.scope != scope || !matches!(symbol.class, SymbolClass::Var | SymbolClass::Param) {
            return None;
        }
        Some(Slot {
            id,
            ty: scalar(symbol.ty.as_ref()?)?,
        })
    }

    fn generator_target(&self, scope: ScopeId, expr: &Expr) -> Result<Slot, Diagnostic> {
        if let ExprKind::Name(name) = &expr.kind
            && let Some(id) = self.symbols.lookup_exact(scope, name)
            && let Some(slot) = self.generator_slot(scope, id)
        {
            return Ok(slot);
        }
        Err(Diagnostic::new(
            expr.span,
            "GENERATOR can only write its own scalar parameters and locals",
        ))
    }

    // Check both sides of branches, even if this generator is never invoked.
    fn check_generator_value(
        &self,
        scope: Option<ScopeId>,
        expr: &SemExpr,
    ) -> Result<(), Diagnostic> {
        let valid = match &expr.kind {
            SemExprKind::Literal(
                SemLiteral::Number(_) | SemLiteral::Char(_) | SemLiteral::Constant(_),
            ) => true,
            SemExprKind::Load(place) => matches!(place.kind, SemPlaceKind::Symbol(id)
                if scope.and_then(|scope| self.generator_slot(scope, id)).is_some()),
            SemExprKind::Cast { expr, .. }
            | SemExprKind::Unary {
                op: UnaryOp::Plus | UnaryOp::Neg,
                expr,
            } => {
                self.check_generator_value(scope, expr)?;
                true
            }
            SemExprKind::Trig256 {
                phase: left,
                amplitude: right,
                ..
            }
            | SemExprKind::Binary { left, right, .. } => {
                self.check_generator_value(scope, left)?;
                self.check_generator_value(scope, right)?;
                true
            }
            _ => false,
        };
        // Layout queries fold to target-sized integers. Permit these in
        // arithmetic and arguments without widening the generator slot types.
        if !valid || (scalar(&expr.ty).is_none() && expr.ty.as_scalar() != Some(ScalarType::Size)) {
            return Err(Diagnostic::new(
                expr.span,
                if scope.is_some() {
                    "GENERATOR expressions require integer constants, parameters or scalar locals"
                } else {
                    "GENERATOR arguments must be compile-time integer expressions"
                },
            ));
        }
        Ok(())
    }

    fn lower_generator_expr(&mut self, scope: ScopeId, value: &Expr) -> SemExpr {
        let previous = std::mem::replace(&mut self.in_generator_expression, true);
        let value = self.lower_expr(scope, value);
        self.in_generator_expression = previous;
        value
    }

    fn generator_value(&mut self, scope: ScopeId, value: &Expr) -> Result<SemExpr, Diagnostic> {
        let value = self.lower_generator_expr(scope, value);
        self.check_generator_value(Some(scope), &value)?;
        Ok(value)
    }

    fn generator_statements(
        &mut self,
        scope: ScopeId,
        statements: &[Stmt],
        in_loop: bool,
    ) -> Result<Vec<Statement>, Diagnostic> {
        let mut result = Vec::new();
        for stmt in statements {
            let span = stmt_span(stmt);
            let op = match stmt {
                Stmt::Call { expr, .. }
                    if let ExprKind::Call { callee, args } = &expr.kind
                        && matches!(&callee.kind, ExprKind::Name(name) if name.eq_ignore_ascii_case("YIELD")) =>
                {
                    let [value] = args.as_slice() else {
                        return Err(Diagnostic::new(
                            span,
                            "YIELD requires exactly one expression",
                        ));
                    };
                    Op::Yield(self.generator_value(scope, value)?)
                }
                Stmt::Assign { target, value, .. } => Op::Store(
                    self.generator_target(scope, target)?,
                    self.generator_value(scope, value)?,
                ),
                Stmt::CompoundAssign {
                    target, op, value, ..
                } => {
                    let slot = self.generator_target(scope, target)?;
                    // A plain local has no address evaluation or aliasing effects.
                    let update = Expr {
                        kind: ExprKind::Binary {
                            op: *op,
                            left: Box::new(target.clone()),
                            right: Box::new(value.clone()),
                        },
                        span,
                        text: String::new(),
                    };
                    Op::Store(slot, self.generator_value(scope, &update)?)
                }
                Stmt::Return { value: None, .. } => Op::Return,
                Stmt::Return { .. } => {
                    return Err(Diagnostic::new(
                        span,
                        "GENERATOR requires bare RETURN, use YIELD for a value",
                    ));
                }
                Stmt::Exit { .. } if in_loop => Op::Exit,
                Stmt::Exit { .. } => return Err(Diagnostic::new(span, "EXIT requires a loop")),
                Stmt::If {
                    branches,
                    else_body,
                    ..
                } => {
                    let mut cases = vec![];
                    for branch in branches {
                        cases.push((
                            self.generator_value(scope, &branch.condition)?,
                            self.generator_statements(scope, &branch.body, in_loop)?,
                        ));
                    }
                    Op::If(cases, self.generator_statements(scope, else_body, in_loop)?)
                }
                Stmt::While {
                    condition, body, ..
                } => Op::While(
                    self.generator_value(scope, condition)?,
                    self.generator_statements(scope, body, true)?,
                ),
                Stmt::DoUntil {
                    body, condition, ..
                } => Op::DoUntil(
                    self.generator_statements(scope, body, true)?,
                    condition
                        .as_ref()
                        .map(|test| self.generator_value(scope, test))
                        .transpose()?,
                ),
                Stmt::For {
                    target,
                    start,
                    end,
                    step,
                    body,
                    ..
                } => {
                    let step = if let Some(step) = step {
                        let value = self.generator_value(scope, step)?;
                        self.evaluate_const_expr(&value)
                            .ok()
                            .map(exact_const_value)
                            .filter(|v| *v != 0)
                            .ok_or_else(|| {
                                Diagnostic::new(
                                    step.span,
                                    "GENERATOR FOR requires a constant nonzero STEP",
                                )
                            })?
                    } else {
                        1
                    };
                    Op::For {
                        slot: self.generator_target(scope, target)?,
                        start: self.generator_value(scope, start)?,
                        end: self.generator_value(scope, end)?,
                        step,
                        body: self.generator_statements(scope, body, true)?,
                    }
                }
                _ => return Err(Diagnostic::new(span, "unsupported statement in GENERATOR")),
            };
            result.push(Statement { span, op });
        }
        Ok(result)
    }

    pub(in crate::semantic) fn expand_generator_list(
        &mut self,
        scope: ScopeId,
        decl: &VarDecl,
        entry: &DeclEntry,
        span: Span,
        elements: &[InitializerElement],
    ) -> Option<(SymbolId, Vec<InitializerElement>)> {
        let id = self.symbols.lookup_exact(scope, &entry.name)?;
        let ty = self.symbols.symbols[id.0].ty.as_ref().and_then(scalar);
        if !self.options.compile_time_generators {
            self.diagnostics.push(Diagnostic::new(
                span,
                "generator initializers require the modern profile",
            ));
            return None;
        }
        let Some(ty) = ty else {
            self.diagnostics.push(Diagnostic::new(
                span,
                "array initializer requires a BYTE, CHAR, CARD or INT element type",
            ));
            return None;
        };
        if !matches!(
            self.symbols.scopes[scope.0].kind,
            ScopeKind::Module(_) | ScopeKind::Global
        ) || decl.storage != VarStorage::Array
            || !entry.dimensions.is_empty()
        {
            self.diagnostics.push(Diagnostic::new(
                span,
                "array initializer requires a one-dimensional module ARRAY",
            ));
            return None;
        }
        let declared = if let Some(size) = &entry.size {
            let Some(&count) = self.array_lengths.get(&id) else {
                self.diagnostics.push(Diagnostic::new(
                    size.span,
                    "array initializer requires a constant array size",
                ));
                return None;
            };
            Some(count as usize)
        } else {
            None
        };
        let capacity = usize::from(u16::MAX / ty.width_bytes());
        if declared.is_some_and(|count| count == 0 || count > capacity) {
            self.diagnostics.push(Diagnostic::new(
                span,
                "initialized array extent must be between 1 and 65535 bytes",
            ));
            return None;
        }
        let mut output = Output {
            name: &entry.name,
            declared,
            capacity,
            elements: Vec::new(),
            remaining: WORK_LIMIT,
            layout: TargetLayout::for_target(self.options.target),
        };
        for element in elements {
            let InitializerElementKind::Invocation { target, args } = &element.kind else {
                if let Err(error) = output.append(element.clone()) {
                    self.diagnostics.push(error);
                    return None;
                }
                continue;
            };
            let generator = self.resolve_qualified_symbol(scope, target, element.span)?;
            if self.symbols.symbols[generator.0].class == SymbolClass::Generator
                && !self.resolve_named_layout_declaration(generator, element.span)
            {
                return None;
            }
            let Some(body) = self.generators.get(&generator) else {
                self.diagnostics.push(Diagnostic::new(
                    element.span,
                    format!("initializer call `{target}` must name a GENERATOR"),
                ));
                return None;
            };
            if body.result != ty {
                self.diagnostics.push(Diagnostic::new(
                    element.span,
                    format!("GENERATOR `{target}` result type must match the array element type"),
                ));
                return None;
            }
            if args.len() != body.parameters.len() {
                self.diagnostics.push(Diagnostic::new(
                    element.span,
                    format!(
                        "GENERATOR `{target}` expects {} arguments, got {}",
                        body.parameters.len(),
                        args.len()
                    ),
                ));
                return None;
            }
            let mut arguments = vec![];
            for arg in args {
                let value = self.lower_generator_expr(scope, arg);
                if value.ty.is_error() {
                    return None;
                }
                if let Err(error) = self.check_generator_value(None, &value) {
                    self.diagnostics.push(error);
                    return None;
                }
                arguments.push(value);
            }
            let body = &self.generators[&generator];
            #[cfg(test)]
            {
                self.generator_invocations += 1;
            }
            if let Err(error) = output.invoke(body, &arguments) {
                self.diagnostics.push(error);
                self.diagnostics.push(Diagnostic::new(
                    element.span,
                    format!(
                        "while expanding `{target}` for {}[{}]",
                        entry.name,
                        output.elements.len()
                    ),
                ));
                return None;
            }
        }
        let end = Span::new(span.end.saturating_sub(1), span.end);
        if let Some(count) = declared
            && output.elements.len() != count
        {
            self.diagnostics.push(Diagnostic::new(
                end,
                format!(
                    "initializer for `{}` produced {} elements, expected {}",
                    entry.name,
                    output.elements.len(),
                    count
                ),
            ));
            return None;
        }
        if output.elements.is_empty() {
            self.diagnostics.push(Diagnostic::new(
                end,
                format!("initializer for `{}` produced no elements", entry.name),
            ));
            return None;
        }
        Some((id, output.elements))
    }
}

/// One budget and one destination for the whole list, including empty calls.
struct Output<'a> {
    name: &'a str,
    declared: Option<usize>,
    capacity: usize,
    elements: Vec<InitializerElement>,
    remaining: u32,
    layout: TargetLayout,
}

impl Output<'_> {
    fn append(&mut self, element: InitializerElement) -> Result<(), Diagnostic> {
        if let Some(count) = self.declared
            && self.elements.len() >= count
        {
            return Err(Diagnostic::new(
                element.span,
                format!(
                    "initializer would write {}[{}] beyond the declared {} elements",
                    self.name,
                    self.elements.len(),
                    count
                ),
            ));
        }
        if self.elements.len() >= self.capacity {
            return Err(Diagnostic::new(
                element.span,
                format!(
                    "initializer for `{}` exceeds 65535 bytes at element {}",
                    self.name,
                    self.elements.len()
                ),
            ));
        }
        self.elements.push(element);
        Ok(())
    }

    fn charge(&mut self, span: Span) -> Result<(), Diagnostic> {
        self.remaining = self.remaining.checked_sub(1).ok_or_else(|| {
            Diagnostic::new(
                span,
                "generator initializer exceeded its compile-time work limit",
            )
        })?;
        Ok(())
    }

    fn invoke(&mut self, body: &Body, arguments: &[SemExpr]) -> Result<(), Diagnostic> {
        let mut frame = Frame {
            slots: HashMap::new(),
            output: self,
            result: body.result,
        };
        for (param, arg) in body.parameters.iter().zip(arguments) {
            let value = frame.eval(arg)?;
            frame.store(*param, value);
        }
        frame.run(&body.statements)?;
        Ok(())
    }
}

struct Frame<'a, 'b> {
    slots: HashMap<SymbolId, ConstValue>,
    output: &'a mut Output<'b>,
    result: ScalarType,
}

#[derive(PartialEq)]
enum Flow {
    Next,
    Exit,
    Return,
}

impl Frame<'_, '_> {
    fn store(&mut self, slot: Slot, value: ConstValue) {
        self.slots
            .insert(slot.id, value.cast_for_layout(slot.ty, self.output.layout));
    }

    fn eval(&mut self, expr: &SemExpr) -> Result<ConstValue, Diagnostic> {
        let mut span = expr.span;
        evaluate_integer_expr(expr, self.output.layout, &mut |node| {
            span = node.span;
            self.output.charge(span).map_err(|error| error.message)?;
            if let SemExprKind::Load(place) = &node.kind
                && let SemPlaceKind::Symbol(id) = place.kind
            {
                return self
                    .slots
                    .get(&id)
                    .copied()
                    .map(Some)
                    .ok_or_else(|| "read of an uninitialized GENERATOR local".to_owned());
            }
            Ok(None)
        })
        .map_err(|message| Diagnostic::new(span, message))
    }

    fn condition(&mut self, expr: &SemExpr) -> Result<bool, Diagnostic> {
        // Only trees of comparisons use short-circuit logic. Integer AND/OR
        // inside other expressions retain their ordinary bitwise semantics.
        if let SemExprKind::Binary {
            op: op @ (BinaryOp::And | BinaryOp::Or),
            left,
            right,
        } = &expr.kind
            && comparison_tree(left)
            && comparison_tree(right)
        {
            self.output.charge(expr.span)?;
            return Ok(if *op == BinaryOp::And {
                self.condition(left)? && self.condition(right)?
            } else {
                self.condition(left)? || self.condition(right)?
            });
        }
        Ok(self.eval(expr)?.bits != 0)
    }

    fn run(&mut self, statements: &[Statement]) -> Result<Flow, Diagnostic> {
        for Statement { span, op } in statements {
            let span = *span;
            self.output.charge(span)?;
            match op {
                Op::Return => return Ok(Flow::Return),
                Op::Exit => return Ok(Flow::Exit),
                Op::Yield(expr) => {
                    let number = self
                        .eval(expr)?
                        .cast_for_layout(self.result, self.output.layout)
                        .number_literal();
                    self.output.append(InitializerElement {
                        text: number.text.clone(),
                        span,
                        kind: InitializerElementKind::Literal {
                            value: InitializerLiteral::Number(number),
                            negative: false,
                        },
                    })?;
                }
                Op::Store(slot, expr) => {
                    let value = self.eval(expr)?;
                    self.store(*slot, value);
                }
                Op::If(branches, otherwise) => {
                    let mut selected = otherwise;
                    for (test, branch) in branches {
                        if self.condition(test)? {
                            selected = branch;
                            break;
                        }
                    }
                    let flow = self.run(selected)?;
                    if flow != Flow::Next {
                        return Ok(flow);
                    }
                }
                Op::While(test, body) => loop {
                    self.output.charge(span)?;
                    if !self.condition(test)? {
                        break;
                    }
                    match self.run(body)? {
                        Flow::Return => return Ok(Flow::Return),
                        Flow::Exit => break,
                        Flow::Next => self.output.charge(span)?,
                    }
                },
                Op::DoUntil(body, test) => loop {
                    match self.run(body)? {
                        Flow::Return => return Ok(Flow::Return),
                        Flow::Exit => break,
                        Flow::Next => {}
                    }
                    if let Some(test) = test {
                        self.output.charge(span)?;
                        if self.condition(test)? {
                            break;
                        }
                    }
                    self.output.charge(span)?;
                },
                Op::For {
                    slot,
                    start,
                    end,
                    step,
                    body,
                } => {
                    let initial = self.eval(start)?;
                    self.store(*slot, initial);
                    let limit = exact_const_value(
                        self.eval(end)?.cast_for_layout(slot.ty, self.output.layout),
                    );
                    loop {
                        self.output.charge(span)?;
                        let current = exact_const_value(self.slots[&slot.id]);
                        if (*step > 0 && current > limit) || (*step < 0 && current < limit) {
                            break;
                        }
                        match self.run(body)? {
                            Flow::Return => return Ok(Flow::Return),
                            Flow::Exit => break,
                            Flow::Next => {}
                        }
                        // Re-read the counter after body writes. Stop before a
                        // wrapped update could re-enter the inclusive range.
                        let next = exact_const_value(self.slots[&slot.id]) + step;
                        if exact_scalar_cast(next, slot.ty) != next {
                            break;
                        }
                        self.store(
                            *slot,
                            ConstValue {
                                ty: slot.ty,
                                bits: next as u64,
                            },
                        );
                        self.output.charge(span)?;
                    }
                }
            }
        }
        Ok(Flow::Next)
    }
}

fn comparison_tree(expr: &SemExpr) -> bool {
    match &expr.kind {
        SemExprKind::Binary {
            op: BinaryOp::And | BinaryOp::Or,
            left,
            right,
        } => comparison_tree(left) && comparison_tree(right),
        SemExprKind::Binary { op, .. } => is_condition_op(*op),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_work_limit_is_shared_even_across_empty_calls() {
        let tokens = crate::lexer::tokenize("BYTE GENERATOR Skip() WHILE 0 DO OD RETURN").unwrap();
        let program = crate::parser::parse(&tokens).unwrap();
        let mut analyzer = Analyzer::with_options(SemanticOptions::modern());
        analyzer.seed_builtins();
        analyzer.analyze_program(&program);
        assert!(
            analyzer.diagnostics.is_empty(),
            "{:?}",
            analyzer.diagnostics
        );
        let body = analyzer.generators.values().next().unwrap();
        // WHILE statement, test, expression, RETURN. No elements are emitted.
        for units in [7, 8] {
            let mut output = Output {
                name: "test",
                declared: None,
                capacity: 1,
                remaining: units,
                elements: vec![],
                layout: TargetLayout::default(),
            };
            output.invoke(body, &[]).unwrap();
            let second = output.invoke(body, &[]);
            assert_eq!(second.is_ok(), units == 8);
            assert_eq!(output.remaining, 0);
            assert!(output.elements.is_empty());
        }
    }

    #[test]
    fn no_runtime_entry_or_generator_storage_under_either_link_policy() {
        use crate::linker::{SemLinkPolicy, select_semir};
        let tokens = crate::lexer::tokenize(
            "BYTE GENERATOR Bytes(BYTE first) BYTE n n=first YIELD(n) RETURN
            BYTE ARRAY a(1)=[Bytes(9)] BYTE result=$600
            PROC Main() result=a(0) RETURN
            CARD GENERATOR Last() YIELD(1) RETURN",
        )
        .unwrap();
        let program = crate::parser::parse(&tokens).unwrap();
        let model = analyze_with_options(&program, SemanticOptions::modern()).unwrap();
        let semir = ir::lower_program(&program, &model);
        for policy in [SemLinkPolicy::EntryReachable, SemLinkPolicy::RetainAll] {
            let linked = select_semir(&semir, policy).unwrap();
            assert_eq!(linked.program_entry_routine().unwrap().symbol.name, "Main");
            let nir = crate::nir::lower_program(&linked);
            crate::nir::verify_program(&nir).unwrap();
            assert_eq!(nir.routines.len(), 1);
            assert_eq!(nir.globals.len(), 2);
            assert!(nir.routines[0].locals.is_empty());
        }
    }
}
