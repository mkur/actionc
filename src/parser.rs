use crate::ast::*;
use crate::diagnostic::Diagnostic;
use crate::lexer::{Keyword, Token, TokenKind};
use crate::source::Span;
use std::collections::{HashMap, HashSet};

mod case;
mod enums;
mod let_binding;
mod generics;
mod selection;
mod data;

pub fn parse(tokens: &[Token]) -> Result<Program, Vec<Diagnostic>> {
    let mut parser = Parser::new(tokens);
    let mut program = parser.parse_program();
    program.first_pipeline = tokens.iter().find(|t| t.kind == TokenKind::Pipeline).map(|t| t.span);

    if parser.diagnostics.is_empty() {
        Ok(program)
    } else {
        Err(parser.diagnostics)
    }
}

pub fn parse_machine_items(tokens: &[Token]) -> Result<Vec<MachineItem>, Vec<Diagnostic>> {
    let mut parser = Parser::new(tokens);
    let stmt = parser.parse_machine_block_statement();
    if !parser.at_eof() {
        parser.diagnostics.push(Diagnostic::new(
            parser.peek().span,
            "unexpected token after machine block",
        ));
    }
    if !parser.diagnostics.is_empty() {
        return Err(parser.diagnostics);
    }
    let Stmt::MachineBlock { items, .. } = stmt else {
        unreachable!("machine block parser should return a machine block statement");
    };
    Ok(items)
}

struct Parser<'a> {
    tokens: std::borrow::Cow<'a, [Token]>,
    pos: usize,
    diagnostics: Vec<Diagnostic>,
    known_non_type_defines: HashSet<String>,
    known_define_values: HashMap<String, String>,
    in_named_module: bool,
    next_lexical_block_syntax_id: u32,
    lexical_block_depth: usize,
    case_depth: usize,
    type_application_depth: usize,
    origin: Option<OrgDirective>,
}

impl<'a> Parser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        Self {
            tokens: std::borrow::Cow::Borrowed(tokens),
            pos: 0,
            diagnostics: Vec::new(),
            known_non_type_defines: HashSet::new(),
            known_define_values: HashMap::new(),
            in_named_module: false,
            next_lexical_block_syntax_id: 0,
            lexical_block_depth: 0,
            case_depth: 0,
            type_application_depth: 0,
            origin: None,
        }
    }

    fn parse_program(&mut self) -> Program {
        if let Some(named_start) = self.named_module_start_after_source_annotations() {
            while self.pos < named_start {
                if let TokenKind::ActioncAnnotation(text) = self.peek().kind.clone() {
                    let span = self.bump().span;
                    if !is_source_actionc_annotation(&text) {
                        self.diagnostics.push(Diagnostic::new(
                            span,
                            "only source-level actionc annotations may precede a named module",
                        ));
                    }
                } else if self.is_org_directive_at(self.pos) {
                    self.parse_org();
                } else {
                    unreachable!("named-module prefix accepts only source annotations and ORG");
                }
            }
            return self.parse_named_program();
        }

        let mut modules = Vec::new();

        while !self.at_eof() {
            if self.is_named_module_start_at(self.pos) {
                self.diagnostics.push(Diagnostic::new(
                    self.peek().span,
                    "a source file cannot mix legacy regions with a named module",
                ));
                self.skip_named_module();
                continue;
            }
            self.eat_keyword(Keyword::Module);
            modules.push(self.parse_module());
        }

        Program::legacy_with_origin(modules, self.origin.clone())
    }

    fn parse_named_program(&mut self) -> Program {
        let start = self.peek().span.start;
        self.expect_keyword(Keyword::Module);
        let path = self.parse_module_path().unwrap_or_else(|| {
            ModulePath::new(vec!["<missing module name>".to_string()], self.peek().span)
        });
        let mut uses = Vec::new();
        while self.is_contextual_at(self.pos, "USE") {
            uses.push(self.parse_use());
        }

        self.in_named_module = true;
        let mut items = Vec::new();
        let mut pending_annotations = Vec::new();
        while !self.at_eof() && !self.is_contextual_at(self.pos, "ENDMODULE") {
            if self.is_contextual_at(self.pos, "USE") {
                let span = self.peek().span;
                self.diagnostics.push(Diagnostic::new(
                    span,
                    "USE clauses must precede module declarations",
                ));
                self.parse_use();
                continue;
            }
            if self.is_contextual_at(self.pos, "IMPORT") {
                let span = self.bump().span;
                self.diagnostics.push(Diagnostic::new(
                    span,
                    "IMPORT is not supported; use USE <module> or USE ALL FROM <module>",
                ));
                continue;
            }
            if self.check_keyword(Keyword::Module) {
                self.diagnostics.push(Diagnostic::new(
                    self.peek().span,
                    "a named module cannot contain a legacy or second MODULE",
                ));
                self.bump();
                continue;
            }
            if let TokenKind::ActioncAnnotation(text) = self.peek().kind.clone() {
                let span = self.bump().span;
                if let Some(annotation) = parse_actionc_annotation(&text) {
                    pending_annotations.push(annotation);
                } else if is_source_actionc_annotation(&text) {
                    pending_annotations.clear();
                } else {
                    self.diagnostics.push(Diagnostic::new(
                        span,
                        format!("unknown actionc annotation `{text}`"),
                    ));
                }
                continue;
            }

            if self.is_org_directive_at(self.pos) {
                pending_annotations.clear();
                self.parse_org();
                continue;
            }

            let public_span = if self.eat_contextual("PUBLIC") {
                Some(self.tokens[self.pos - 1].span)
            } else {
                None
            };
            let visibility = if public_span.is_some() {
                Visibility::Public
            } else {
                Visibility::Private
            };
            let mut inline = self.parse_inline_modifier();
            let external_span = if self.eat_contextual("EXTERNAL") {
                Some(self.tokens[self.pos - 1].span)
            } else {
                None
            };
            if self.is_inline_declaration_start_at(self.pos) {
                let after_external = self.parse_inline_modifier();
                if inline.requested() {
                    self.diagnostics.push(Diagnostic::new(
                        after_external.span.unwrap(),
                        "duplicate INLINE modifier",
                    ));
                }
                inline = after_external;
            }
            if let Some(span) = inline.span {
                if external_span.is_some() {
                    self.diagnostics.push(Diagnostic::new(
                        span,
                        "INLINE cannot qualify an EXTERNAL declaration",
                    ));
                } else if !self.check_keyword(Keyword::Proc) && !self.is_func_decl_start() {
                    self.diagnostics.push(Diagnostic::new(
                        span,
                        "INLINE must precede PROC or a typed FUNC declaration",
                    ));
                }
            }
            if let Some(span) = external_span
                && public_span.is_none()
            {
                self.diagnostics.push(Diagnostic::new(
                    span,
                    "EXTERNAL callable declarations must be PUBLIC",
                ));
            }

            if self.is_data_decl_at(self.pos) {
                pending_annotations.clear();
                self.reject_external_on_non_routine(external_span, "DATA");
                let mut data = self.parse_data_decl();
                data.visibility = visibility;
                items.push(Item::Data(data));
            } else if self.check_keyword(Keyword::Define) {
                pending_annotations.clear();
                self.reject_external_on_non_routine(external_span, "DEFINE");
                if let Some(span) = public_span {
                    self.diagnostics.push(Diagnostic::new(
                        span,
                        "PUBLIC cannot qualify DEFINE; use a typed CONST for an exported value",
                    ));
                }
                items.push(Item::Define(self.parse_define()));
            } else if self.check_keyword(Keyword::Include) {
                pending_annotations.clear();
                self.reject_external_on_non_routine(external_span, "INCLUDE");
                self.reject_public_on_non_declaration(public_span, "INCLUDE");
                items.push(Item::Include(self.parse_include()));
            } else if self.check_keyword(Keyword::Set) {
                pending_annotations.clear();
                self.reject_external_on_non_routine(external_span, "SET");
                self.reject_public_on_non_declaration(public_span, "SET");
                items.push(Item::Set(self.parse_set()));
            } else if self.check_keyword(Keyword::Type) {
                pending_annotations.clear();
                self.reject_external_on_non_routine(external_span, "TYPE");
                let mut decl = self.parse_type_decl();
                decl.visibility = visibility;
                items.push(Item::Declaration(Decl::Type(decl)));
            } else if self.check_keyword(Keyword::Record) {
                pending_annotations.clear();
                self.reject_external_on_non_routine(external_span, "RECORD");
                let mut decl = self.parse_record_decl();
                decl.visibility = visibility;
                items.push(Item::Declaration(Decl::Record(decl)));
            } else if self.is_const_decl_start() {
                pending_annotations.clear();
                self.reject_external_on_non_routine(external_span, "CONST");
                let mut decl = self.parse_const_decl();
                decl.visibility = visibility;
                items.push(Item::Declaration(Decl::Const(decl)));
            } else if self.is_generator_start() {
                self.reject_external_on_non_routine(external_span, "a generator");
                items.push(self.parse_generator(visibility, &mut pending_annotations));
            } else if self.is_var_decl_start() {
                pending_annotations.clear();
                self.reject_external_on_non_routine(external_span, "a variable declaration");
                let mut decl = self.parse_var_decl();
                decl.visibility = visibility;
                items.push(Item::Declaration(Decl::Var(decl)));
            } else if self.check_keyword(Keyword::Proc) || self.is_func_decl_start() {
                let annotations = std::mem::take(&mut pending_annotations);
                let mut routine = self.parse_routine(annotations, external_span.is_some());
                routine.visibility = visibility;
                routine.inline = inline;
                items.push(Item::Routine(routine));
            } else if self.is_statement_start() {
                pending_annotations.clear();
                self.reject_external_on_non_routine(external_span, "a statement");
                self.reject_public_on_non_declaration(public_span, "a statement");
                let statement_start = self.peek().span.start;
                self.parse_statement();
                self.diagnostics.push(Diagnostic::new(
                    Span::new(statement_start, self.previous_end()),
                    "named modules cannot contain executable top-level statements",
                ));
            } else {
                pending_annotations.clear();
                self.reject_external_on_non_routine(external_span, "this construct");
                self.reject_public_on_non_declaration(public_span, "this construct");
                let token = self.bump().clone();
                items.push(Item::Unsupported {
                    span: token.span,
                    note: format!("top-level construct starting with {:?}", token.kind),
                });
            }
        }

        if self.eat_contextual("ENDMODULE") {
            // The block is complete.
        } else {
            self.diagnostics.push(Diagnostic::new(
                self.peek().span,
                "named module is missing ENDMODULE",
            ));
        }
        self.in_named_module = false;
        let end = self.previous_end();

        if !self.at_eof() {
            let message = if self.is_named_module_start_at(self.pos) {
                "a source file can contain only one named module"
            } else {
                "declarations are not allowed after ENDMODULE"
            };
            self.diagnostics
                .push(Diagnostic::new(self.peek().span, message));
            while !self.at_eof() {
                self.bump();
            }
        }

        Program {
            modules: vec![Module { items }],
            first_pipeline: None,
            source_kind: SourceUnitKind::Named(NamedModuleDecl {
                path,
                uses,
                span: Span::new(start, end),
            }),
            origin: self.origin.clone(),
        }
    }

    fn is_local_use_start_at(&self, pos: usize) -> bool {
        self.is_contextual_at(pos, "USE")
            && self.is_contextual_at(pos + 1, "ALL")
            && self.is_contextual_at(pos + 2, "FROM")
    }

    fn parse_use(&mut self) -> UseDecl {
        let start = self.peek().span.start;
        self.eat_contextual("USE");
        let all = self.eat_contextual("ALL");
        let selected_type = if !all && self.is_contextual_at(self.pos + 1, "FROM") {
            let name = self.expect_ident();
            self.eat_contextual("FROM");
            name
        } else { None };
        if all && !self.eat_contextual("FROM") {
            self.diagnostics.push(Diagnostic::new(
                self.peek().span,
                "expected FROM after USE ALL",
            ));
        }
        let path = self.parse_module_path().unwrap_or_else(|| {
            self.diagnostics.push(Diagnostic::new(
                self.peek().span,
                if all {
                    "expected module path after USE ALL FROM"
                } else {
                    "expected module path after USE"
                },
            ));
            ModulePath::new(vec!["<missing module name>".to_string()], self.peek().span)
        });

        if self.check(TokenKind::Dot)
            && matches!(
                self.tokens.get(self.pos + 1).map(|token| &token.kind),
                Some(TokenKind::Star)
            )
        {
            let wildcard_start = self.bump().span.start;
            let wildcard_end = self.bump().span.end;
            self.diagnostics.push(Diagnostic::new(
                Span::new(wildcard_start, wildcard_end),
                "USE <module>.* is not supported; use USE ALL FROM <module>",
            ));
        }

        let explicit_alias = if self.eat_contextual("AS") {
            self.expect_ident()
        } else {
            None
        };
        if all && explicit_alias.is_some() {
            self.diagnostics.push(Diagnostic::new(
                Span::new(start, self.previous_end()),
                "USE ALL FROM cannot use AS",
            ));
        }
        if selected_type.is_some() && explicit_alias.is_some() {
            self.diagnostics.push(Diagnostic::new(path.span, "selective type imports cannot use AS"));
        }
        let alias = if all || selected_type.is_some() {
            None
        } else {
            explicit_alias.or_else(|| path.components.last().cloned())
        };

        UseDecl {
            path,
            alias,
            selected_type,
            all,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_module_path(&mut self) -> Option<ModulePath> {
        let start = self.peek().span.start;
        let first = self.expect_ident_if_present()?;
        let mut components = vec![first];
        let mut path_end = self.previous_end();
        while self.check(TokenKind::Dot)
            && !matches!(
                self.tokens.get(self.pos + 1).map(|token| &token.kind),
                Some(TokenKind::Star)
            )
        {
            self.bump();
            let Some(component) = self.expect_ident() else {
                break;
            };
            components.push(component);
            path_end = self.previous_end();
        }
        Some(ModulePath::new(components, Span::new(start, path_end)))
    }

    fn reject_public_on_non_declaration(&mut self, span: Option<Span>, target: &str) {
        if let Some(span) = span {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!("PUBLIC cannot qualify {target}"),
            ));
        }
    }

    fn reject_external_on_non_routine(&mut self, span: Option<Span>, target: &str) {
        if let Some(span) = span {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!("EXTERNAL cannot qualify {target}"),
            ));
        }
    }

    fn is_named_module_start_at(&self, pos: usize) -> bool {
        matches!(
            (
                self.tokens.get(pos),
                self.tokens.get(pos + 1),
            ),
            (
                Some(Token {
                    kind: TokenKind::Keyword(Keyword::Module),
                    line: module_line,
                    ..
                }),
                Some(Token {
                    kind: TokenKind::Ident(_),
                    line: name_line,
                    ..
                })
            ) if module_line == name_line
        )
    }

    fn named_module_start_after_source_annotations(&self) -> Option<usize> {
        let mut pos = self.pos;
        loop {
            if matches!(
                self.tokens.get(pos).map(|token| &token.kind),
                Some(TokenKind::ActioncAnnotation(_))
            ) {
                pos += 1;
                continue;
            }
            if self.is_org_directive_at(pos) {
                let line = self.tokens[pos].line;
                pos += 1;
                while self.tokens.get(pos).is_some_and(|token| {
                    !matches!(token.kind, TokenKind::Eof) && token.line == line
                }) {
                    pos += 1;
                }
                continue;
            }
            break;
        }
        self.is_named_module_start_at(pos).then_some(pos)
    }

    fn skip_named_module(&mut self) {
        self.bump();
        while !self.at_eof() && !self.is_contextual_at(self.pos, "ENDMODULE") {
            self.bump();
        }
        self.eat_contextual("ENDMODULE");
    }

    fn parse_module(&mut self) -> Module {
        let mut items = Vec::new();
        let mut pending_annotations = Vec::new();

        while !self.at_eof() && !self.check_keyword(Keyword::Module) {
            if let TokenKind::ActioncAnnotation(text) = self.peek().kind.clone() {
                let span = self.bump().span;
                if let Some(annotation) = parse_actionc_annotation(&text) {
                    pending_annotations.push(annotation);
                } else if is_source_actionc_annotation(&text) {
                    pending_annotations.clear();
                } else {
                    self.diagnostics.push(Diagnostic::new(
                        span,
                        format!("unknown actionc annotation `{text}`"),
                    ));
                }
            } else if self.is_data_decl_at(self.pos) {
                pending_annotations.clear();
                items.push(Item::Data(self.parse_data_decl()));
            } else if self.is_org_directive_at(self.pos) {
                pending_annotations.clear();
                self.parse_org();
            } else if self.check_keyword(Keyword::Define) {
                pending_annotations.clear();
                items.push(Item::Define(self.parse_define()));
            } else if self.check_keyword(Keyword::Include) {
                pending_annotations.clear();
                items.push(Item::Include(self.parse_include()));
            } else if self.check_keyword(Keyword::Set) {
                pending_annotations.clear();
                items.push(Item::Set(self.parse_set()));
            } else if self.check_keyword(Keyword::Type) {
                pending_annotations.clear();
                items.push(Item::Declaration(Decl::Type(self.parse_type_decl())));
            } else if self.check_keyword(Keyword::Record) {
                pending_annotations.clear();
                items.push(Item::Declaration(Decl::Record(self.parse_record_decl())));
            } else if self.is_const_decl_start() {
                pending_annotations.clear();
                items.push(Item::Declaration(Decl::Const(self.parse_const_decl())));
            } else if self.is_inline_declaration_start_at(self.pos) {
                let inline = self.parse_inline_modifier();
                if self.check_keyword(Keyword::Proc) || self.is_func_decl_start() {
                    let annotations = std::mem::take(&mut pending_annotations);
                    let mut routine = self.parse_routine(annotations, false);
                    routine.inline = inline;
                    items.push(Item::Routine(routine));
                } else {
                    self.diagnostics.push(Diagnostic::new(
                        inline.span.unwrap(),
                        "INLINE must precede PROC or a typed FUNC declaration",
                    ));
                }
            } else if self.is_generator_start() {
                items.push(self.parse_generator(Visibility::Private, &mut pending_annotations));
            } else if self.is_var_decl_start() {
                pending_annotations.clear();
                items.push(Item::Declaration(Decl::Var(self.parse_var_decl())));
            } else if self.check_keyword(Keyword::Proc) || self.is_func_decl_start() {
                let annotations = std::mem::take(&mut pending_annotations);
                items.push(Item::Routine(self.parse_routine(annotations, false)));
            } else if self.is_bare_contextual_at(self.pos, "END") {
                pending_annotations.clear();
                let span = self.bump().span;
                self.diagnostics
                    .push(Diagnostic::new(span, "stray END without a matching BEGIN"));
            } else if self.is_statement_start() {
                pending_annotations.clear();
                let is_lexical_block = self.is_bare_contextual_at(self.pos, "BEGIN");
                let statement = self.parse_statement();
                if is_lexical_block && let Stmt::LexicalBlock { span, .. } = &statement {
                    self.diagnostics.push(Diagnostic::new(
                        *span,
                        "lexical blocks are only allowed inside routines",
                    ));
                }
                items.push(Item::Statement(statement));
            } else {
                pending_annotations.clear();
                let token = self.bump().clone();
                items.push(Item::Unsupported {
                    span: token.span,
                    note: format!("top-level construct starting with {:?}", token.kind),
                });
            }
        }

        Module { items }
    }

    fn parse_define(&mut self) -> DefineDecl {
        self.expect_keyword(Keyword::Define);
        let mut entries = Vec::new();

        loop {
            let start = self.peek().span.start;
            let Some(name) = self.expect_ident() else {
                break;
            };
            self.expect(TokenKind::Assign);
            let value = match &self.peek().kind {
                TokenKind::String(value) => {
                    let value = value.clone();
                    self.bump();
                    value
                }
                _ => {
                    self.diagnostics.push(Diagnostic::new(
                        self.peek().span,
                        "expected string constant in DEFINE",
                    ));
                    self.collect_expr_until(Stop::define_entry()).text
                }
            };
            if !define_value_is_type_alias(&value) {
                self.known_non_type_defines.insert(normalize_name(&name));
            }
            self.known_define_values
                .insert(normalize_name(&name), value.clone());
            entries.push(DefineEntry {
                name,
                value,
                span: Span::new(start, self.previous_end()),
            });

            if !self.eat(TokenKind::Comma) {
                break;
            }
        }

        DefineDecl { entries }
    }

    fn parse_include(&mut self) -> IncludeDirective {
        let start = self.peek().span.start;
        self.expect_keyword(Keyword::Include);
        let path = match &self.peek().kind {
            TokenKind::String(path) => {
                let path = path.clone();
                self.bump();
                path
            }
            _ => {
                self.diagnostics
                    .push(Diagnostic::new(self.peek().span, "expected include path"));
                String::new()
            }
        };

        IncludeDirective {
            path,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_org(&mut self) {
        let directive_span = self.peek().span;
        let start = directive_span.start;
        if !self.current_token_begins_physical_line() {
            self.diagnostics.push(Diagnostic::new(
                directive_span,
                "ORG must start on its own line",
            ));
        }
        let line = self.peek().line;
        self.bump();

        let expr_start = self.peek().span.start;
        let mut expr_end = expr_start;
        let mut tokens = Vec::new();
        while !self.at_eof() && self.peek().line == line {
            let token = self.bump();
            expr_end = token.span.end;
            tokens.push(token.clone());
        }
        let address = self.build_value_expr(tokens, Span::new(expr_start, expr_end));
        if matches!(address.kind, ExprKind::Missing | ExprKind::Raw) {
            self.diagnostics.push(Diagnostic::new(
                directive_span,
                "expected one complete ORG address expression on the directive line",
            ));
        }
        let directive = OrgDirective {
            address,
            span: Span::new(start, self.previous_end()),
        };
        if self.origin.is_some() {
            self.diagnostics.push(Diagnostic::new(
                directive.span,
                "duplicate ORG directive; a program can declare its origin only once",
            ));
        } else {
            self.origin = Some(directive);
        }
    }

    fn parse_set(&mut self) -> SetDirective {
        let start = self.peek().span.start;
        self.expect_keyword(Keyword::Set);
        let address = self.collect_expr_until(Stop::set_address());
        self.expect(TokenKind::Assign);
        let value = self.collect_expr_until(Stop::top_level());

        SetDirective {
            address,
            value,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_type_decl(&mut self) -> TypeDecl {
        let start = self.peek().span.start;
        self.expect_keyword(Keyword::Type);
        let name = self
            .expect_ident()
            .unwrap_or_else(|| "<missing type name>".to_string());
        let parameters = self.parse_type_parameters();
        self.expect(TokenKind::Assign);
        let is_enum = self.is_contextual_at(self.pos, "ENUM");
        let is_variant = self.is_contextual_at(self.pos, "VARIANT");
        let is_union = self.is_contextual_at(self.pos, "UNION");
        if !is_enum && !is_variant && !is_union && !self.check(TokenKind::LBracket) {
            let target = self.parse_result_type_ref().unwrap_or(TypeRef {
                base: TypeBase::Fund(FundType::Byte), pointer: false,
            });
            return TypeDecl {
                visibility: Visibility::Private, name, parameters,
                definition: TypeDefinition::Alias(target),
                span: Span::new(start, self.previous_end()),
            };
        }
        if is_union { self.bump(); }
        if is_variant { self.bump(); }
        if is_enum {
            self.bump();
            if self.eat(TokenKind::Colon) {
                self.diagnostics.push(Diagnostic::new(self.peek().span, "ENUM has BYTE representation; type annotations are not supported"));
                self.bump();
            }
        }
        self.expect(TokenKind::LBracket);
        let definition = if is_enum {
            TypeDefinition::Enum(self.parse_enum_members())
        } else if is_variant {
            let mut alternatives = Vec::new();
            while !self.at_eof() && !self.check(TokenKind::RBracket) {
                if self.eat(TokenKind::Comma) { continue; }
                let start = self.peek().span.start;
                let Some(name) = self.expect_ident() else { self.bump(); continue; };
                let fields = if self.eat(TokenKind::LBracket) {
                    let fields = self.parse_field_decls_until(TokenKind::RBracket);
                    self.expect(TokenKind::RBracket);
                    fields
                } else { Vec::new() };
                alternatives.push(VariantAlternative { name, fields, span: Span::new(start, self.previous_end()) });
            }
            TypeDefinition::Variant(alternatives)
        } else if is_union {
            TypeDefinition::Union(self.parse_field_decls_until(TokenKind::RBracket))
        } else {
            TypeDefinition::Record(self.parse_field_decls_until(TokenKind::RBracket))
        };
        self.expect(TokenKind::RBracket);

        TypeDecl {
            visibility: Visibility::Private,
            name,
            parameters,
            definition,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_record_decl(&mut self) -> RecordDecl {
        let start = self.peek().span.start;
        self.expect_keyword(Keyword::Record);
        let name = self
            .expect_ident()
            .unwrap_or_else(|| "<missing record name>".to_string());
        let fields = if self.eat(TokenKind::Assign) {
            self.expect(TokenKind::LBracket);
            let fields = self.parse_field_decls_until(TokenKind::RBracket);
            self.expect(TokenKind::RBracket);
            fields
        } else {
            Vec::new()
        };

        RecordDecl {
            visibility: Visibility::Private,
            name,
            fields,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_const_decl(&mut self) -> ConstDecl {
        let start = self.peek().span.start;
        self.bump();
        let declared_type = self
            .parse_fund_type()
            .map(ConstDeclaredType::Fund)
            .or_else(|| {
                let is_typed_native_integer = matches!(
                    (&self.peek().kind, self.tokens.get(self.pos + 1).map(|token| &token.kind)),
                    (TokenKind::Ident(name), Some(TokenKind::Ident(_)))
                        if matches!(
                            name.to_ascii_uppercase().as_str(),
                            "LONGINT" | "LONGCARD" | "ADDRESS" | "SIZE"
                        )
                );
                if is_typed_native_integer {
                    let TokenKind::Ident(name) = self.bump().kind.clone() else {
                        unreachable!();
                    };
                    return Some(ConstDeclaredType::Named(QualifiedName::simple(name)));
                }
                let is_typed_real = matches!(
                    (&self.peek().kind, self.tokens.get(self.pos + 1).map(|token| &token.kind)),
                    (TokenKind::Ident(name), Some(TokenKind::Ident(_)))
                        if name.eq_ignore_ascii_case("REAL")
                );
                is_typed_real.then(|| {
                    self.bump();
                    ConstDeclaredType::Real
                })
            })
            .or_else(|| self.parse_named_const_type());
        let mut entries = Vec::new();

        loop {
            let entry_start = self.peek().span.start;
            let Some(name) = self.expect_ident() else {
                break;
            };
            self.expect(TokenKind::Assign);
            let value = self.collect_scalar_initializer_expr(Stop::const_entry());
            if matches!(value.kind, ExprKind::Missing) {
                self.diagnostics
                    .push(Diagnostic::new(value.span, "expected expression in CONST"));
            } else if matches!(value.kind, ExprKind::Raw) {
                self.diagnostics
                    .push(Diagnostic::new(value.span, "invalid expression in CONST"));
            }
            entries.push(ConstEntry {
                name,
                span: Span::new(entry_start, value.span.end),
                value,
            });

            if !self.eat(TokenKind::Comma) {
                break;
            }
        }

        ConstDecl {
            visibility: Visibility::Private,
            declared_type,
            entries,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn is_generator_start(&self) -> bool {
        self.is_fund_type_start_at(self.pos)
            && self.is_contextual_at(self.pos + 1, "GENERATOR")
            && matches!(self.tokens.get(self.pos + 2).map(|t| &t.kind), Some(TokenKind::Ident(_)))
            && matches!(self.tokens.get(self.pos + 3).map(|t| &t.kind), Some(TokenKind::LParen))
    }

    // In a local declaration section, `BYTE generator PrintE()` already
    // means a scalar declaration followed by a call. A typed parameter
    // starts a new generator. After the routine body even () is unambiguous.
    fn generator_is_local_before_call(&self) -> bool {
        let first = self.pos + 4;
        self.is_generator_start() && (!self.is_var_decl_start_at(first)
            || (self.is_fund_type_start_at(first)
                && self.tokens.get(first + 1).is_some_and(|t| t.kind == TokenKind::LParen)))
    }

    fn parse_generator(&mut self, visibility: Visibility, annotations: &mut Vec<ActioncAnnotation>) -> Item {
        let start = self.peek().span.start;
        if !annotations.is_empty() {
            self.diagnostics.push(Diagnostic::new(self.peek().span, "routine annotations cannot qualify a GENERATOR"));
            annotations.clear();
        }
        let result = self.parse_fund_type().expect("generator result type");
        self.bump(); // contextual GENERATOR
        let name = self.expect_ident().unwrap_or_default();
        let params = self.parse_param_list();
        let mut locals = Vec::new();
        while self.is_decl_start() && (!self.is_routine_boundary() || self.generator_is_local_before_call()) {
            locals.push(self.parse_decl());
        }
        // Keep YIELD as structured call syntax until the generator body is
        // bound, so an ordinary routine named Yield remains legal elsewhere.
        let body = self.parse_statement_list_until(&[]);
        if !matches!(body.last(), Some(Stmt::Return { .. })) {
            self.diagnostics.push(Diagnostic::new(self.peek().span, "GENERATOR must end with RETURN"));
        }
        Item::Generator(Generator {
            visibility, result, name, params, locals, body,
            span: Span::new(start, self.previous_end()),
        })
    }

    fn parse_routine(&mut self, annotations: Vec<ActioncAnnotation>, is_external: bool) -> Routine {
        let start = self.peek().span.start;
        let kind = if self.eat_keyword(Keyword::Proc) {
            RoutineKind::Proc
        } else {
            let return_type = self.parse_result_type_ref().unwrap_or(TypeRef {
                base: TypeBase::Fund(FundType::Card),
                pointer: false,
            });
            self.expect_keyword(Keyword::Func);
            RoutineKind::Func {
                return_type: Box::new(return_type),
            }
        };

        while self.next_token_is_routine_name_after_define_directive() {
            self.bump();
        }

        let name = self
            .expect_ident()
            .unwrap_or_else(|| "<missing routine name>".to_string());

        let parameters = self.parse_type_parameters();
        let system_address = if self.eat(TokenKind::Assign) {
            Some(self.collect_expr_until(Stop::routine_address()))
        } else {
            None
        };

        let params = self.parse_param_list();
        if is_external {
            if let Some(address) = &system_address {
                self.diagnostics.push(Diagnostic::new(
                    address.span,
                    "EXTERNAL callable declarations cannot specify a system address",
                ));
            }
            return Routine {
                parameters,
                inline: Default::default(),
                visibility: Visibility::Private,
                is_external: true,
                kind,
                name,
                system_address,
                params,
                locals: Vec::new(),
                body: Vec::new(),
                annotations,
                span: Span::new(start, self.previous_end()),
            };
        }
        let mut locals = Vec::new();
        let mut leading_body = Vec::new();
        while !self.is_routine_boundary()
            || (system_address.is_none() && self.generator_is_local_before_call())
        {
            if self.check_keyword(Keyword::Define) {
                leading_body.push(Stmt::Define(self.parse_define()));
            } else if self.current_token_is_define_directive_invocation() {
                leading_body.push(self.parse_define_directive_invocation());
            } else if self.is_decl_start() {
                locals.push(self.parse_decl());
            } else {
                break;
            }
        }

        let mut body = leading_body;
        self.consume_statement_separators();
        while self.is_local_use_start_at(self.pos) {
            body.push(self.parse_statement());
            self.consume_statement_separators();
        }
        while self.is_handler_start_at(self.pos) {
            body.push(self.parse_handler());
            self.consume_statement_separators();
        }
        body.extend(self.parse_statement_list_until(&[]));

        Routine {
            parameters,
            inline: Default::default(),
            visibility: Visibility::Private,
            is_external: false,
            kind,
            name,
            system_address,
            params,
            locals,
            body,
            annotations,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_param_list(&mut self) -> Vec<VarDecl> {
        self.expect(TokenKind::LParen);
        let mut params = Vec::new();

        while !self.at_eof() && !self.check(TokenKind::RParen) {
            if self.is_var_decl_start() {
                params.push(self.parse_var_decl_until(Stop::params()));
            } else if self.eat(TokenKind::Comma) {
                continue;
            } else {
                self.diagnostics.push(Diagnostic::new(
                    self.peek().span,
                    "expected parameter declaration",
                ));
                self.bump();
            }
        }

        self.expect(TokenKind::RParen);
        params
    }

    fn parse_decl(&mut self) -> Decl {
        if self.check_keyword(Keyword::Type) {
            Decl::Type(self.parse_type_decl())
        } else if self.check_keyword(Keyword::Record) {
            Decl::Record(self.parse_record_decl())
        } else if self.is_const_decl_start() {
            Decl::Const(self.parse_const_decl())
        } else {
            Decl::Var(self.parse_var_decl())
        }
    }

    fn parse_var_decl(&mut self) -> VarDecl {
        self.parse_var_decl_until(Stop::declaration())
    }

    fn parse_var_decl_until(&mut self, stop: Stop) -> VarDecl {
        let start = self.peek().span.start;
        let mut qualifiers = VarQualifiers::default();
        if self.is_const_array_start_at(self.pos) {
            self.bump();
            qualifiers.is_const_array = true;
        }
        while self.is_storage_modifier_at(self.pos) {
            let flag = if self.is_contextual_at(self.pos, "OWN") {
                &mut qualifiers.is_own
            } else {
                &mut qualifiers.is_volatile
            };
            if *flag {
                self.diagnostics.push(Diagnostic::new(self.peek().span, "duplicate storage modifier"));
            }
            *flag = true;
            self.bump();
        }
        let mut ty = self.parse_type_ref().unwrap_or_else(|| TypeRef {
            base: TypeBase::Named(QualifiedName::simple("<missing type>")),
            pointer: false,
        });
        let storage = if self.eat_keyword(Keyword::Array) {
            VarStorage::Array
        } else {
            VarStorage::Plain
        };
        let entries = self.parse_decl_entries(&mut ty, storage, stop);

        VarDecl {
            visibility: Visibility::Private,
            qualifiers,
            ty,
            storage,
            entries,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_decl_entries(
        &mut self,
        ty: &mut TypeRef,
        storage: VarStorage,
        stop: Stop,
    ) -> Vec<DeclEntry> {
        let mut entries = Vec::new();

        while !self.at_eof()
            && (!self.check_decl_entry_stop(stop)
                || (entries.is_empty() && self.is_contextual_at(self.pos, "INLINE")))
        {
            if !entries.is_empty()
                && self.check(TokenKind::Comma)
                && self.next_token_starts_decl()
                && !self.comma_continues_fund_decl(ty, stop)
                && !self.comma_continues_named_pointer_decl(ty)
                && !self.comma_continues_named_value_decl(ty)
            {
                break;
            }
            let continued = entries.is_empty() || self.eat(TokenKind::Comma);
            if !continued {
                break;
            }
            if self.check_decl_entry_stop(stop) && !self.is_contextual_at(self.pos, "INLINE") {
                break;
            }

            let start = self.peek().span.start;
            let Some(name) = self.expect_ident() else {
                break;
            };
            let mut dimensions = Vec::new();
            let size = if storage == VarStorage::Plain
                && matches!(ty.base, TypeBase::Callable(_))
                && self.check(TokenKind::LParen)
            {
                self.parse_callable_prototype(ty);
                None
            } else if self.eat(TokenKind::LParen) {
                dimensions.push(self.collect_expr_until(Stop::array_size()));
                while self.eat(TokenKind::Comma) {
                    dimensions.push(self.collect_expr_until(Stop::array_size()));
                }
                for bound in &dimensions {
                    if matches!(bound.kind, ExprKind::Missing) {
                        self.diagnostics.push(Diagnostic::new(bound.span,
                            "array dimensions require an explicit bound"));
                    }
                }
                self.expect(TokenKind::RParen);
                if dimensions.len() == 1 { dimensions.pop() } else { None }
            } else {
                None
            };
            if storage == VarStorage::Array
                && matches!(ty.base, TypeBase::Callable(_))
                && self.check(TokenKind::LParen)
            {
                self.parse_callable_prototype(ty);
            }
            let placement = if storage == VarStorage::Array && self.is_placement_start() {
                self.bump();
                Some(self.collect_expr_until(Stop::until_token(TokenKind::Assign)))
            } else { None };
            let initializer = if self.eat(TokenKind::Assign) {
                Some(self.collect_initializer_expr(stop.for_initializer()))
            } else {
                None
            };
            entries.push(DeclEntry {
                name,
                size,
                dimensions,
                placement,
                initializer,
                span: Span::new(start, self.previous_end()),
            });
        }

        entries
    }

    fn parse_callable_prototype(&mut self, ty: &mut TypeRef) {
        let params = self.parse_param_list();
        for entry in params.iter().flat_map(|decl| &decl.entries) {
            if !entry.dimensions.is_empty() {
                self.diagnostics.push(Diagnostic::new(entry.span,
                    "multidimensional ARRAY parameters are not supported yet"));
            }
        }
        if let TypeBase::Callable(callable) = &mut ty.base {
            callable.params = params
                .into_iter()
                .flat_map(|decl| {
                    let count = decl.entries.len();
                    std::iter::repeat_n(
                        crate::ast::CallableParamTypeRef {
                            ty: decl.ty,
                            storage: decl.storage,
                        },
                        count,
                    )
                })
                .collect();
        }
    }

    fn comma_continues_named_pointer_decl(&self, ty: &TypeRef) -> bool {
        matches!(ty.base, TypeBase::Named(_) | TypeBase::Applied { .. })
            && ty.pointer
            && matches!(
                self.tokens.get(self.pos + 1).map(|token| &token.kind),
                Some(TokenKind::Ident(_))
            )
    }

    fn comma_continues_named_value_decl(&self, ty: &TypeRef) -> bool {
        matches!(ty.base, TypeBase::Named(_) | TypeBase::Applied { .. })
            && !ty.pointer
            && matches!(
                self.tokens.get(self.pos + 1).map(|token| &token.kind),
                Some(TokenKind::Ident(_))
            )
    }

    fn comma_continues_fund_decl(&self, ty: &TypeRef, stop: Stop) -> bool {
        matches!(ty.base, TypeBase::Fund(_))
            && (stop.stop_at_top_level || ty.pointer || self.declaration_group_starts_at(self.pos + 2))
            && matches!(
                self.tokens.get(self.pos + 1).map(|token| &token.kind),
                Some(TokenKind::Ident(_))
            )
    }

    // A comma may continue a scalar name list before a contextual/named
    // type: `CARD a,b LONGCARD c`. Resolve only this comma ambiguity from
    // the declaration suffix; ordinary statement/declaration lookahead must
    // retain its contextual-keyword behavior.
    fn declaration_group_starts_at(&self, pos: usize) -> bool {
        if !self.is_var_decl_start_at(pos) {
            return false;
        }
        if matches!(
            self.tokens.get(pos).map(|t| &t.kind),
            Some(TokenKind::Ident(_))
        ) && matches!(
            self.tokens.get(pos + 1).map(|t| &t.kind),
            Some(TokenKind::Ident(_))
        ) {
            return !self.declaration_group_starts_at(pos + 1);
        }
        true
    }

    fn parse_field_decls_until(&mut self, terminator: TokenKind) -> Vec<VarDecl> {
        let mut fields = Vec::new();
        let stop = Stop::fields(terminator.clone());

        while !self.at_eof() && !self.check(terminator.clone()) {
            if self.eat(TokenKind::Comma) {
                continue;
            }
            if self.is_var_decl_start() {
                fields.push(self.parse_var_decl_until(stop));
            } else {
                self.diagnostics.push(Diagnostic::new(
                    self.peek().span,
                    "expected field declaration",
                ));
                self.bump();
            }
        }

        fields
    }

    fn is_handler_start_at(&self, pos: usize) -> bool {
        self.is_contextual_at(pos, "ON")
            && self.type_ref_end_at(pos + 1).is_some_and(|end|
                self.tokens.get(end).is_some_and(|t| t.kind == TokenKind::LParen))
    }

    fn parse_handler(&mut self) -> Stmt {
        let start = self.bump().span.start;
        let syntax_id = LexicalBlockSyntaxId(self.next_lexical_block_syntax_id);
        self.next_lexical_block_syntax_id += 1;
        let error_type = self.parse_type_ref().expect("ON type lookahead");
        self.expect(TokenKind::LParen);
        let name = self.expect_ident().unwrap_or_default();
        self.expect(TokenKind::RParen);
        let body = if self.is_statement_list_terminator(&[]) || self.is_handler_start_at(self.pos) {
            let span = self.peek().span;
            self.diagnostics.push(Diagnostic::new(span, "ON requires a handler statement"));
            Stmt::Unsupported { span, note: "missing handler".into() }
        } else {
            self.parse_statement()
        };
        Stmt::Handler { syntax_id, error_type, name, body: Box::new(body),
            span: Span::new(start, self.previous_end()) }
    }

    fn parse_statement(&mut self) -> Stmt {
        let start = self.peek().span.start;
        if self.is_local_use_start_at(self.pos) {
            let syntax_id = LexicalBlockSyntaxId(self.next_lexical_block_syntax_id);
            self.next_lexical_block_syntax_id += 1;
            let declaration = self.parse_use();
            if self.check(TokenKind::Lt) {
                self.diagnostics.push(Diagnostic::new(
                    self.peek().span,
                    "local USE ALL FROM does not support explicit generic arguments",
                ));
            }
            Stmt::UseVariant {
                syntax_id,
                target: QualifiedName::new(declaration.path.components),
                span: declaration.span,
            }
        } else if self.is_handler_start_at(self.pos) {
            self.diagnostics.push(Diagnostic::new(self.peek().span,
                "ON belongs in the routine header after declarations and initial USE statements"));
            self.parse_handler()
        } else if self.is_let_start_at(self.pos) {
            self.parse_let_statement()
        } else if let Some(of) = self.case_statement_of(self.pos) {
            self.parse_case_statement(of)
        } else if self.is_bare_contextual_at(self.pos, "BEGIN") {
            self.parse_lexical_block_statement()
        } else if self.eat_keyword(Keyword::Return) {
            let expr = if self.eat(TokenKind::LParen) {
                let expr = self.collect_expr_until(Stop::return_expr());
                self.expect(TokenKind::RParen);
                Some(expr)
            } else {
                None
            };
            Stmt::Return {
                value: expr,
                span: Span::new(start, self.previous_end()),
            }
        } else if self.eat_keyword(Keyword::Exit) {
            Stmt::Exit {
                span: Span::new(start, self.previous_end()),
            }
        } else if self.check_keyword(Keyword::If) {
            self.parse_if_statement()
        } else if self.check_keyword(Keyword::While) {
            self.parse_while_statement()
        } else if self.check_keyword(Keyword::Do) {
            self.parse_do_statement()
        } else if self.check_keyword(Keyword::For) {
            self.parse_for_statement()
        } else if self.check_keyword(Keyword::Define) {
            Stmt::Define(self.parse_define())
        } else if self.check(TokenKind::LBracket) {
            self.parse_machine_block_statement()
        } else if matches!(self.peek().kind, TokenKind::InlineAsm { .. }) {
            self.parse_inline_asm_statement()
        } else if self.current_token_is_define_directive_invocation() {
            self.parse_define_directive_invocation()
        } else {
            self.parse_assignment_or_call_statement(start)
        }
    }

    fn parse_lexical_block_statement(&mut self) -> Stmt {
        let start = self.peek().span.start;
        self.bump();
        let syntax_id = LexicalBlockSyntaxId(self.next_lexical_block_syntax_id);
        self.next_lexical_block_syntax_id += 1;
        self.lexical_block_depth += 1;
        let mut declarations = Vec::new();
        let mut body = Vec::new();
        let mut saw_statement = false;
        let mut closed = false;

        loop {
            if self.consume_statement_separators() {
                continue;
            }
            if self.is_bare_contextual_at(self.pos, "END") {
                self.bump();
                closed = true;
                break;
            }
            if self.at_eof()
                || self.is_routine_boundary()
                || self.is_structural_statement_terminator()
            {
                break;
            }
            if self.is_decl_start() {
                if saw_statement {
                    self.diagnostics.push(Diagnostic::new(
                        self.peek().span,
                        "block declarations must precede statements",
                    ));
                }
                declarations.push(self.parse_decl());
                continue;
            }
            if self.check_keyword(Keyword::Define) {
                let span = self.peek().span;
                self.diagnostics.push(Diagnostic::new(
                    span,
                    "DEFINE is not supported inside a lexical block",
                ));
            }
            if self.check_keyword(Keyword::Include) || self.check_keyword(Keyword::Set) {
                let span = self.peek().span;
                let construct = if self.check_keyword(Keyword::Include) {
                    self.parse_include();
                    "INCLUDE"
                } else {
                    self.parse_set();
                    "SET"
                };
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!("{construct} is not allowed inside a lexical block"),
                ));
                continue;
            }

            saw_statement = true;
            let before = self.pos;
            body.push(self.parse_statement());
            if self.pos == before {
                self.bump();
            }
        }

        if !closed {
            self.diagnostics.push(Diagnostic::new(
                self.peek().span,
                "lexical block is missing END",
            ));
        }
        self.lexical_block_depth -= 1;

        Stmt::LexicalBlock {
            syntax_id,
            declarations,
            body,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_inline_asm_statement(&mut self) -> Stmt {
        let token = self.bump().clone();
        let TokenKind::InlineAsm {
            source,
            source_offset,
            opaque,
        } = token.kind
        else {
            unreachable!("inline assembler parser requires an inline assembler token");
        };
        let mode = if opaque {
            crate::asm6502::InlineAsmMode::Opaque
        } else {
            crate::asm6502::InlineAsmMode::Analyzed
        };
        let program = match crate::asm6502::assemble(&source, source_offset, mode) {
            Ok(program) => program,
            Err(diagnostics) => {
                self.diagnostics.extend(diagnostics);
                crate::asm6502::InlineAsmProgram {
                    block_review: None,
                    items: Vec::new(),
                    bytes: Vec::new(),
                    relocations: Vec::new(),
                    source,
                    mode,
                }
            }
        };
        Stmt::InlineAsm {
            program,
            span: token.span,
        }
    }

    fn parse_define_directive_invocation(&mut self) -> Stmt {
        let token = self.bump().clone();
        Stmt::MachineBlock {
            items: Vec::new(),
            text: token_text(&token),
            span: token.span,
        }
    }

    fn parse_statement_list_until(&mut self, terminators: &[Keyword]) -> Vec<Stmt> {
        let mut body = Vec::new();

        loop {
            if self.consume_statement_separators() {
                continue;
            }
            if self.is_statement_list_terminator(terminators) {
                break;
            }

            let before = self.pos;
            body.push(self.parse_statement());
            if self.pos == before {
                self.bump();
            }
        }

        body
    }

    fn parse_if_statement(&mut self) -> Stmt {
        let start = self.peek().span.start;
        self.expect_keyword(Keyword::If);
        let condition = self.collect_expr_until(Stop::until_keyword(&[Keyword::Then]));
        self.eat_keyword(Keyword::Then);
        let body = self.parse_statement_list_until(&[Keyword::ElseIf, Keyword::Else, Keyword::Fi]);
        let mut branches = vec![IfBranch { condition, body }];

        while self.eat_keyword(Keyword::ElseIf) {
            let condition = self.collect_expr_until(Stop::until_keyword(&[Keyword::Then]));
            self.eat_keyword(Keyword::Then);
            let body =
                self.parse_statement_list_until(&[Keyword::ElseIf, Keyword::Else, Keyword::Fi]);
            branches.push(IfBranch { condition, body });
        }

        let else_body = if self.eat_keyword(Keyword::Else) {
            self.parse_statement_list_until(&[Keyword::Fi])
        } else {
            Vec::new()
        };
        self.expect_keyword(Keyword::Fi);

        Stmt::If {
            branches,
            else_body,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_while_statement(&mut self) -> Stmt {
        let start = self.peek().span.start;
        self.expect_keyword(Keyword::While);
        let condition = self.collect_expr_until(Stop::until_keyword(&[Keyword::Do]));
        self.eat_keyword(Keyword::Do);
        let body = self.parse_statement_list_until(&[Keyword::Od]);
        self.expect_keyword(Keyword::Od);

        Stmt::While {
            condition,
            body,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_do_statement(&mut self) -> Stmt {
        let start = self.peek().span.start;
        self.expect_keyword(Keyword::Do);
        let body = self.parse_statement_list_until(&[Keyword::Until, Keyword::Od]);
        let condition = if self.eat_keyword(Keyword::Until) {
            Some(self.collect_expr_until(Stop::until_keyword(&[Keyword::Od])))
        } else {
            None
        };
        self.expect_keyword(Keyword::Od);

        Stmt::DoUntil {
            body,
            condition,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_for_statement(&mut self) -> Stmt {
        let start = self.peek().span.start;
        self.expect_keyword(Keyword::For);
        let target = self.collect_expr_until(Stop::until_token(TokenKind::Assign));
        self.expect(TokenKind::Assign);
        let start_expr = self.collect_expr_until(Stop::until_keyword(&[Keyword::To]));
        self.expect_keyword(Keyword::To);
        let end = self.collect_expr_until(Stop::until_keyword(&[Keyword::Step, Keyword::Do]));
        let step = if self.eat_keyword(Keyword::Step) {
            Some(self.collect_expr_until(Stop::until_keyword(&[Keyword::Do])))
        } else {
            None
        };
        self.eat_keyword(Keyword::Do);
        let body = self.parse_statement_list_until(&[Keyword::Od]);
        self.expect_keyword(Keyword::Od);

        Stmt::For {
            target,
            start: start_expr,
            end,
            step,
            body,
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_machine_block_statement(&mut self) -> Stmt {
        let start = self.peek().span.start;
        self.expect(TokenKind::LBracket);
        let mut tokens = Vec::new();
        let mut items = Vec::new();

        while !self.at_eof() && !self.check(TokenKind::RBracket) {
            if self.eat(TokenKind::Colon) {
                continue;
            }
            let (item, item_tokens) = self.parse_machine_block_item();
            items.push(item);
            tokens.extend(item_tokens);
        }
        self.expect(TokenKind::RBracket);

        Stmt::MachineBlock {
            items,
            text: tokens_text(&tokens),
            span: Span::new(start, self.previous_end()),
        }
    }

    fn parse_machine_block_item(&mut self) -> (MachineItem, Vec<Token>) {
        let first = self.bump().clone();
        match first.kind.clone() {
            TokenKind::Number(number) => {
                let mut tokens = vec![first];
                if let Some((offset, offset_tokens)) = self.parse_machine_block_offset() {
                    tokens.extend(offset_tokens);
                    return (
                        MachineItem::AddressExpr(MachineAddressExpr {
                            selector: None,
                            explicit_address: false,
                            atom: MachineAddressAtom::Number(number),
                            offset,
                            text: compact_tokens_text(&tokens),
                        }),
                        tokens,
                    );
                }
                (MachineItem::Number(number), tokens)
            }
            TokenKind::String(value) => (MachineItem::StringLiteral(value), vec![first]),
            TokenKind::Char(value) => (MachineItem::CharLiteral(value), vec![first]),
            TokenKind::Ident(name) => {
                let mut tokens = vec![first];
                let name = self.parse_qualified_name_tail(name, &mut tokens);
                if matches!(self.peek().kind, TokenKind::Caret) {
                    tokens.push(self.bump().clone());
                    let offset =
                        if let Some((offset, offset_tokens)) = self.parse_machine_block_offset() {
                            tokens.extend(offset_tokens);
                            offset
                        } else {
                            0
                        };
                    return (
                        MachineItem::AddressExpr(MachineAddressExpr {
                            selector: None,
                            explicit_address: false,
                            atom: MachineAddressAtom::Name(name),
                            offset,
                            text: compact_tokens_text(&tokens),
                        }),
                        tokens,
                    );
                }
                if let Some((offset, offset_tokens)) = self.parse_machine_block_offset() {
                    tokens.extend(offset_tokens);
                    return (
                        MachineItem::AddressExpr(MachineAddressExpr {
                            selector: None,
                            explicit_address: false,
                            atom: MachineAddressAtom::Name(name),
                            offset,
                            text: compact_tokens_text(&tokens),
                        }),
                        tokens,
                    );
                }
                (MachineItem::Name(name), tokens)
            }
            TokenKind::Star => {
                let mut tokens = vec![first];
                let offset =
                    if let Some((offset, offset_tokens)) = self.parse_machine_block_offset() {
                        tokens.extend(offset_tokens);
                        offset
                    } else {
                        0
                    };
                (
                    MachineItem::AddressExpr(MachineAddressExpr {
                        selector: None,
                        explicit_address: false,
                        atom: MachineAddressAtom::Current,
                        offset,
                        text: compact_tokens_text(&tokens),
                    }),
                    tokens,
                )
            }
            TokenKind::At => self.parse_machine_block_address_expr(None, true, first),
            TokenKind::Lt | TokenKind::Gt => {
                let selector = if matches!(first.kind, TokenKind::Lt) {
                    AddressByteSelector::Low
                } else {
                    AddressByteSelector::High
                };
                if matches!(self.peek().kind, TokenKind::At) {
                    let at = self.bump().clone();
                    let (mut item, mut tokens) =
                        self.parse_machine_block_address_expr(Some(selector), true, at);
                    let mut all_tokens = vec![first];
                    all_tokens.append(&mut tokens);
                    if let MachineItem::AddressExpr(expr) = &mut item {
                        expr.text = compact_tokens_text(&all_tokens);
                    }
                    return (item, all_tokens);
                }
                self.parse_machine_block_address_expr(Some(selector), false, first)
            }
            _ => {
                let raw = token_text(&first);
                (MachineItem::Raw(raw), vec![first])
            }
        }
    }

    fn parse_machine_block_address_expr(
        &mut self,
        selector: Option<AddressByteSelector>,
        explicit_address: bool,
        prefix: Token,
    ) -> (MachineItem, Vec<Token>) {
        let mut tokens = vec![prefix];
        let Some(atom) = self.parse_machine_block_atom(&mut tokens) else {
            return (MachineItem::Raw(tokens_text(&tokens)), tokens);
        };
        if matches!(atom, MachineAddressAtom::Name(_))
            && matches!(self.peek().kind, TokenKind::Caret)
        {
            tokens.push(self.bump().clone());
        }
        let offset = if let Some((offset, offset_tokens)) = self.parse_machine_block_offset() {
            tokens.extend(offset_tokens);
            offset
        } else {
            0
        };
        (
            MachineItem::AddressExpr(MachineAddressExpr {
                selector,
                explicit_address,
                atom,
                offset,
                text: compact_tokens_text(&tokens),
            }),
            tokens,
        )
    }

    fn parse_machine_block_atom(&mut self, tokens: &mut Vec<Token>) -> Option<MachineAddressAtom> {
        let token = self.peek().clone();
        match token.kind.clone() {
            TokenKind::Number(number) => {
                tokens.push(self.bump().clone());
                Some(MachineAddressAtom::Number(number))
            }
            TokenKind::Ident(name) => {
                tokens.push(self.bump().clone());
                Some(MachineAddressAtom::Name(
                    self.parse_qualified_name_tail(name, tokens),
                ))
            }
            TokenKind::Star => {
                tokens.push(self.bump().clone());
                Some(MachineAddressAtom::Current)
            }
            _ => None,
        }
    }

    fn parse_machine_block_offset(&mut self) -> Option<(i32, Vec<Token>)> {
        if !matches!(self.peek().kind, TokenKind::Plus | TokenKind::Minus) {
            return None;
        }
        let next = self
            .tokens
            .get(self.pos.saturating_add(1))
            .map(|token| &token.kind)?;
        if !matches!(next, TokenKind::Number(_) | TokenKind::Ident(_)) {
            return None;
        }
        let op = self.bump().clone();
        let sign = if matches!(op.kind, TokenKind::Minus) {
            -1
        } else {
            1
        };
        let number_token = self.peek().clone();
        let value = match number_token.kind.clone() {
            TokenKind::Number(number) => sign * number.value.unwrap_or(0) as i32,
            TokenKind::Ident(_) => 0,
            _ => unreachable!("offset lookahead already checked for number or identifier"),
        };
        self.bump();
        Some((value, vec![op, number_token]))
    }

    fn parse_assignment_or_call_statement(&mut self, start: usize) -> Stmt {
        let target_tokens = self.collect_tokens_until_statement_assignment();

        if self.eat(TokenKind::Assign) {
            let value = self.collect_statement_expr();
            return Stmt::Assign {
                target: self.build_value_from_tokens(target_tokens),
                value,
                span: Span::new(start, self.previous_end()),
            };
        }

        if let Some(op) = self.eat_compound_assign_op() {
            let value_start = self.peek().span.start;
            let value_tokens = self.collect_statement_expr_tokens();
            let value_end = value_tokens
                .last()
                .map(|token| token.span.end)
                .unwrap_or(value_start);
            let target = self.build_value_from_tokens(target_tokens);
            let mut value = build_compound_assignment_expr(
                &target,
                op,
                value_tokens.clone(),
                Span::new(target.span.start, value_end),
            );
            self.number_value_scopes(&mut value);
            if simple_compound_assignment_value(&value, &target, op) {
                return Stmt::CompoundAssign {
                    target,
                    op,
                    value: self.build_value_expr(value_tokens, Span::new(value_start, value_end)),
                    span: Span::new(start, self.previous_end()),
                };
            }
            return Stmt::Assign {
                target,
                value,
                span: Span::new(start, self.previous_end()),
            };
        }

        if target_tokens.is_empty() {
            let token = self.bump().clone();
            return Stmt::Unsupported {
                span: token.span,
                note: format!("statement starting with {:?}", token.kind),
            };
        }

        let expr = self.build_value_from_tokens(target_tokens);
        let span = Span::new(start, self.previous_end());
        if matches!(expr.kind, ExprKind::Check { .. }) {
            Stmt::Check { expr, span }
        } else {
            Stmt::Call { expr, span }
        }
    }

    fn parse_type_ref(&mut self) -> Option<TypeRef> {
        if self.eat_keyword(Keyword::Proc) {
            self.expect_keyword(Keyword::Pointer);
            return Some(TypeRef {
                base: TypeBase::Callable(Box::new(crate::ast::CallableTypeRef {
                    kind: RoutineKind::Proc,
                    params: Vec::new(),
                })),
                pointer: false,
            });
        }
        let base = if let Some(fund) = self.parse_fund_type() {
            TypeBase::Fund(fund)
        } else if let Some(name) = self.expect_ident_if_present() {
            let name = self.parse_qualified_name_tail(name, &mut Vec::new());
            self.parse_type_application(name)
        } else {
            self.diagnostics
                .push(Diagnostic::new(self.peek().span, "expected type"));
            return None;
        };
        let pointer = self.eat_keyword(Keyword::Pointer);
        let result = TypeRef { base, pointer };
        if self.eat_keyword(Keyword::Func) {
            self.expect_keyword(Keyword::Pointer);
            return Some(TypeRef {
                base: TypeBase::Callable(Box::new(crate::ast::CallableTypeRef {
                    kind: RoutineKind::Func {
                        return_type: Box::new(result),
                    },
                    params: Vec::new(),
                })),
                pointer: false,
            });
        }

        Some(result)
    }

    fn parse_result_type_ref(&mut self) -> Option<TypeRef> {
        let base = if let Some(fund) = self.parse_fund_type() {
            TypeBase::Fund(fund)
        } else if let Some(name) = self.expect_ident_if_present() {
            let name = self.parse_qualified_name_tail(name, &mut Vec::new());
            self.parse_type_application(name)
        } else {
            self.diagnostics.push(Diagnostic::new(
                self.peek().span,
                "expected function result type",
            ));
            return None;
        };
        Some(TypeRef {
            base,
            pointer: self.eat_keyword(Keyword::Pointer),
        })
    }

    fn parse_qualified_name_tail(
        &mut self,
        first: String,
        consumed: &mut Vec<Token>,
    ) -> QualifiedName {
        let mut components = vec![first];
        while matches!(self.peek().kind, TokenKind::Dot)
            && matches!(
                self.tokens
                    .get(self.pos.saturating_add(1))
                    .map(|token| &token.kind),
                Some(TokenKind::Ident(_))
            )
        {
            consumed.push(self.bump().clone());
            let token = self.bump().clone();
            let TokenKind::Ident(component) = token.kind.clone() else {
                unreachable!();
            };
            consumed.push(token);
            components.push(component);
        }
        QualifiedName::new(components)
    }

    fn parse_fund_type(&mut self) -> Option<FundType> {
        let ty = if self.eat_keyword(Keyword::Byte) {
            FundType::Byte
        } else if self.eat_keyword(Keyword::Card) {
            FundType::Card
        } else if self.eat_keyword(Keyword::Char) {
            FundType::Char
        } else if self.eat_keyword(Keyword::Int) {
            FundType::Int
        } else {
            return None;
        };

        Some(ty)
    }

    fn collect_expr_until(&mut self, stop: Stop) -> Expr {
        let start = self.peek().span.start;
        let mut end = start;
        let mut tokens = Vec::new();
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;

        while !self.at_eof() {
            if self.collect_selection_operand(&mut tokens) { end = tokens.last().unwrap().span.end; continue; }
            if paren_depth == 0
                && bracket_depth == 0
                && ((!tokens.is_empty() && self.check_stop(stop, tokens.last()))
                    || (tokens.is_empty() && self.check_initializer_leading_stop(stop)))
            {
                break;
            }

            if self.collect_generic_head(&mut tokens) { end = tokens.last().unwrap().span.end; continue; }

            let token = self.bump();
            end = token.span.end;
            match token.kind {
                TokenKind::LParen => paren_depth += 1,
                TokenKind::RParen => paren_depth = paren_depth.saturating_sub(1),
                TokenKind::LBracket => bracket_depth += 1,
                TokenKind::RBracket => bracket_depth = bracket_depth.saturating_sub(1),
                _ => {}
            }

            tokens.push(token.clone());
        }

        self.build_value_expr(tokens, Span::new(start, end))
    }

    fn collect_initializer_expr(&mut self, stop: Stop) -> Expr {
        if !self.check(TokenKind::LBracket) {
            return self.collect_scalar_initializer_expr(stop);
        }

        let start = self.peek().span.start;
        let mut end = start;
        let mut tokens = Vec::new();
        let mut bracket_depth = 0usize;

        while !self.at_eof() {
            let token = self.bump();
            end = token.span.end;

            match token.kind {
                TokenKind::LBracket => bracket_depth += 1,
                TokenKind::RBracket => {
                    bracket_depth = bracket_depth.saturating_sub(1);
                    tokens.push(token.clone());
                    if bracket_depth == 0 {
                        break;
                    }
                    continue;
                }
                _ => {}
            }

            tokens.push(token.clone());
        }

        initializer_list_expr(tokens, Span::new(start, end))
    }

    fn collect_scalar_initializer_expr(&mut self, stop: Stop) -> Expr {
        let start = self.peek().span.start;
        let mut end = start;
        let mut tokens = Vec::new();
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;

        while !self.at_eof() {
            if self.collect_selection_operand(&mut tokens) { end = tokens.last().unwrap().span.end; continue; }
            if paren_depth == 0
                && bracket_depth == 0
                && ((!tokens.is_empty()
                    && self.check_scalar_initializer_stop(stop, tokens.last().unwrap()))
                    || (tokens.is_empty() && self.check_initializer_leading_stop(stop)))
            {
                break;
            }
            if paren_depth == 0
                && bracket_depth == 0
                && !tokens.is_empty()
                && self.is_statement_expr_boundary(tokens.last().unwrap())
            {
                break;
            }

            if self.collect_generic_head(&mut tokens) { end = tokens.last().unwrap().span.end; continue; }

            let token = self.bump();
            end = token.span.end;
            match token.kind {
                TokenKind::LParen => paren_depth += 1,
                TokenKind::RParen => paren_depth = paren_depth.saturating_sub(1),
                TokenKind::LBracket => bracket_depth += 1,
                TokenKind::RBracket => bracket_depth = bracket_depth.saturating_sub(1),
                _ => {}
            }
            tokens.push(token.clone());
        }

        self.build_value_expr(tokens, Span::new(start, end))
    }

    fn check_scalar_initializer_stop(&self, stop: Stop, previous: &Token) -> bool {
        if stop.tokens.iter().any(|kind| self.check(kind.clone()))
            || stop
                .keywords
                .iter()
                .any(|keyword| self.check_keyword(*keyword))
        {
            return true;
        }

        // A name followed by a declaration can superficially resemble the
        // start of a named-type declaration.  Do not stop after an operator:
        // consume the operand first, then recognize the actual declaration
        // boundary on the next token.
        token_can_end_expr(previous)
            && ((stop.stop_at_top_level && self.is_top_level_start())
                || (stop.stop_before_decl_start && self.is_decl_start()))
    }

    fn check_initializer_leading_stop(&self, stop: Stop) -> bool {
        stop.tokens.iter().any(|kind| self.check(kind.clone()))
            || stop
                .keywords
                .iter()
                .any(|keyword| self.check_keyword(*keyword))
            || (stop.stop_at_top_level
                && self.is_routine_boundary()
                && !self.data_starts_operand(None))
    }

    fn collect_tokens_until_statement_assignment(&mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;

        while !self.at_eof() {
            if self.collect_selection_operand(&mut tokens) { continue; }
            if paren_depth == 0
                && bracket_depth == 0
                && (self.check(TokenKind::Assign)
                    || matches!(self.peek().kind, TokenKind::CompoundAssign(_)))
            {
                break;
            }
            if paren_depth == 0
                && bracket_depth == 0
                && !tokens.is_empty()
                && self.is_statement_expr_boundary(tokens.last().unwrap())
            {
                break;
            }
            if paren_depth == 0 && bracket_depth == 0 && self.is_statement_boundary(tokens.last()) {
                break;
            }

            if self.collect_generic_head(&mut tokens) { continue; }

            let token = self.bump().clone();
            match token.kind {
                TokenKind::LParen => paren_depth += 1,
                TokenKind::RParen => paren_depth = paren_depth.saturating_sub(1),
                TokenKind::LBracket => bracket_depth += 1,
                TokenKind::RBracket => bracket_depth = bracket_depth.saturating_sub(1),
                _ => {}
            }
            tokens.push(token);
        }

        tokens
    }

    fn collect_statement_expr(&mut self) -> Expr {
        let start = self.peek().span.start;
        let tokens = self.collect_statement_expr_tokens();
        let end = tokens.last().map(|token| token.span.end).unwrap_or(start);

        self.build_value_expr(tokens, Span::new(start, end))
    }

    fn collect_statement_expr_tokens(&mut self) -> Vec<Token> {
        let mut tokens = Vec::new();
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;

        while !self.at_eof() {
            if self.collect_selection_operand(&mut tokens) { continue; }
            if paren_depth == 0
                && bracket_depth == 0
                && !tokens.is_empty()
                && self.is_statement_expr_boundary(tokens.last().unwrap())
            {
                break;
            }
            if paren_depth == 0 && bracket_depth == 0 && self.is_statement_boundary(tokens.last()) {
                break;
            }

            // A complete explicit address ends in '>', which by itself
            // would require a right operand for a comparison.
            if let Some(end) = generics::routine_head_end(&self.tokens, self.pos) {
                while self.pos < end { tokens.push(self.bump()); }
                if paren_depth == 0 && bracket_depth == 0 && self.token_can_start_statement() {
                    break;
                }
                continue;
            }
            if self.collect_generic_head(&mut tokens) { continue; }

            let token = self.bump().clone();
            match token.kind {
                TokenKind::LParen => paren_depth += 1,
                TokenKind::RParen => paren_depth = paren_depth.saturating_sub(1),
                TokenKind::LBracket => bracket_depth += 1,
                TokenKind::RBracket => bracket_depth = bracket_depth.saturating_sub(1),
                _ => {}
            }
            tokens.push(token);
        }

        tokens
    }

    fn is_decl_start(&self) -> bool {
        self.check_keyword(Keyword::Type)
            || self.check_keyword(Keyword::Record)
            || self.is_const_decl_start()
            || self.is_var_decl_start()
    }

    fn next_token_starts_decl(&self) -> bool {
        self.is_decl_start_at(self.pos + 1)
    }

    fn is_var_decl_start(&self) -> bool {
        self.is_var_decl_start_at(self.pos)
    }

    fn is_decl_start_at(&self, pos: usize) -> bool {
        matches!(
            self.tokens.get(pos).map(|token| &token.kind),
            Some(TokenKind::Keyword(Keyword::Type)) | Some(TokenKind::Keyword(Keyword::Record))
        ) || self.is_const_decl_start_at(pos)
            || self.is_var_decl_start_at(pos)
    }

    fn is_const_decl_start(&self) -> bool {
        self.is_const_decl_start_at(self.pos)
    }

    fn is_const_decl_start_at(&self, pos: usize) -> bool {
        if self.is_contextual_at(pos, "CONST") {
            let mut end = pos + 2;
            if matches!(self.tokens.get(pos + 1).map(|token| &token.kind), Some(TokenKind::Ident(_))) {
                while matches!(self.tokens.get(end).map(|token| &token.kind), Some(TokenKind::Dot))
                    && matches!(self.tokens.get(end + 1).map(|token| &token.kind), Some(TokenKind::Ident(_))) {
                    end += 2;
                }
                if matches!(self.tokens.get(end).map(|token| &token.kind), Some(TokenKind::Ident(_)))
                    && matches!(self.tokens.get(end + 1).map(|token| &token.kind), Some(TokenKind::Assign)) {
                    return true;
                }
            }
        }
        let untyped = matches!(
            (
                self.tokens.get(pos).map(|token| &token.kind),
                self.tokens.get(pos + 1).map(|token| &token.kind),
                self.tokens.get(pos + 2).map(|token| &token.kind)
            ),
            (
                Some(TokenKind::Ident(keyword)),
                Some(TokenKind::Ident(_)),
                Some(TokenKind::Assign)
            ) if keyword.eq_ignore_ascii_case("CONST")
        );
        let typed = matches!(
            self.tokens.get(pos).map(|token| &token.kind),
            Some(TokenKind::Ident(keyword)) if keyword.eq_ignore_ascii_case("CONST")
        ) && self.is_fund_type_start_at(pos + 1)
            && matches!(
                (
                    self.tokens.get(pos + 2).map(|token| &token.kind),
                    self.tokens.get(pos + 3).map(|token| &token.kind)
                ),
                (Some(TokenKind::Ident(_)), Some(TokenKind::Assign))
            );
        let typed_real = matches!(
            (
                self.tokens.get(pos).map(|token| &token.kind),
                self.tokens.get(pos + 1).map(|token| &token.kind),
                self.tokens.get(pos + 2).map(|token| &token.kind),
                self.tokens.get(pos + 3).map(|token| &token.kind),
            ),
            (
                Some(TokenKind::Ident(keyword)),
                Some(TokenKind::Ident(real)),
                Some(TokenKind::Ident(_)),
                Some(TokenKind::Assign),
            ) if keyword.eq_ignore_ascii_case("CONST") && real.eq_ignore_ascii_case("REAL")
        );
        let typed_native_integer = matches!(
            (
                self.tokens.get(pos).map(|token| &token.kind),
                self.tokens.get(pos + 1).map(|token| &token.kind),
                self.tokens.get(pos + 2).map(|token| &token.kind),
                self.tokens.get(pos + 3).map(|token| &token.kind),
            ),
            (
                Some(TokenKind::Ident(keyword)),
                Some(TokenKind::Ident(ty)),
                Some(TokenKind::Ident(_)),
                Some(TokenKind::Assign),
            ) if keyword.eq_ignore_ascii_case("CONST")
                && matches!(
                    ty.to_ascii_uppercase().as_str(),
                    "LONGINT" | "LONGCARD" | "ADDRESS" | "SIZE"
                )
        );
        untyped || typed || typed_real || typed_native_integer
    }

    fn is_placement_start(&self) -> bool {
        if !self.is_contextual_at(self.pos, "AT") { return false; }
        // An existing variable assignment or a call to At after a local
        // declaration must remain a statement. Parenthesized addresses
        // are distinguishable by the following initializer.
        match self.tokens.get(self.pos + 1).map(|t| &t.kind) {
            Some(TokenKind::Assign | TokenKind::CompoundAssign(_) | TokenKind::Dot | TokenKind::Caret) => false,
            Some(TokenKind::LParen) => {
                let mut depth = 0;
                for (i, token) in self.tokens.iter().enumerate().skip(self.pos + 1) {
                    match token.kind {
                        TokenKind::LParen => depth += 1,
                        TokenKind::RParen => {
                            depth -= 1;
                            if depth == 0 {
                                return match self.tokens.get(i + 1).map(|t| &t.kind) {
                                    Some(TokenKind::Assign) => self.tokens.get(i + 2)
                                        .is_some_and(|t| t.kind == TokenKind::LBracket),
                                    Some(kind) => ExprParser::binary_op(kind).is_some(),
                                    None => false,
                                };
                            }
                        }
                        _ => {}
                    }
                }
                false
            }
            _ => true,
        }
    }

    fn is_const_array_start_at(&self, pos: usize) -> bool {
        self.is_contextual_at(pos, "CONST") && self.is_fund_type_start_at(pos + 1)
            && matches!(self.tokens.get(pos + 2).map(|t| &t.kind), Some(TokenKind::Keyword(Keyword::Array)))
    }

    fn is_var_decl_start_at(&self, pos: usize) -> bool {
        if self.is_const_array_start_at(pos) { return true; }
        if self.is_handler_start_at(pos) || self.is_let_start_at(pos) || self.is_local_use_start_at(pos) {
            return false;
        }
        if self.case_statement_of(pos).is_some()
            || self.is_case_arm_start_at(pos)
            || self.is_case_end_at(pos)
        {
            return false;
        }
        if self.is_bare_contextual_at(pos, "BEGIN") || self.is_bare_contextual_at(pos, "END") {
            return false;
        }
        self.is_storage_modifier_at(pos) || self.is_unqualified_var_decl_start_at(pos)
    }

    fn is_storage_modifier_at(&self, pos: usize) -> bool {
        let mut next = pos;
        while self.is_contextual_at(next, "OWN") || self.is_contextual_at(next, "VOLATILE") {
            next += 1;
            if self.is_unqualified_var_decl_start_at(next) {
                // In "Own item  item.field=...", Own is the type and the
                // dotted name starts the following statement.
                if self.is_contextual_at(pos, "OWN")
                    && self.type_ref_end_at(next).is_some_and(|name| {
                        matches!(self.tokens.get(name).map(|t| &t.kind), Some(TokenKind::Ident(_)))
                            && self.tokens.get(name + 1).is_some_and(|t| t.kind == TokenKind::Dot)
                    })
                {
                    return false;
                }
                return true;
            }
        }
        false
    }

    fn is_unqualified_var_decl_start_at(&self, pos: usize) -> bool {
        self.is_proc_pointer_decl_start_at(pos)
            || self.is_func_pointer_decl_start_at(pos)
            || (self.is_fund_type_start_at(pos)
                && !self.is_func_decl_start_at(pos)
                && !matches!(
                    self.tokens.get(pos + 1).map(|token| &token.kind),
                    Some(TokenKind::Keyword(Keyword::Func))
                ))
            || self.is_named_var_decl_start_at(pos)
    }

    fn is_contextual_at(&self, pos: usize, expected: &str) -> bool {
        matches!(
            self.tokens.get(pos).map(|token| &token.kind),
            Some(TokenKind::Ident(name)) if name.eq_ignore_ascii_case(expected)
        )
    }

    fn is_org_directive_at(&self, pos: usize) -> bool {
        if !self.is_contextual_at(pos, "ORG") {
            return false;
        }
        let Some(token) = self.tokens.get(pos) else {
            return false;
        };
        let begins_line = pos == 0
            || self
                .tokens
                .get(pos - 1)
                .is_none_or(|previous| previous.line != token.line);
        let next = self.tokens.get(pos + 1);
        // A numeric address cannot be the name of a variable of type Org.
        // Recognize a misplaced directive so parse_org can diagnose it.
        if !begins_line {
            return next.is_some_and(|t| {
                t.line == token.line && matches!(t.kind, TokenKind::Number(_))
            });
        }
        !matches!(
            next.map(|t| &t.kind),
            Some(
                TokenKind::Assign | TokenKind::CompoundAssign(_) | TokenKind::LParen
                    | TokenKind::Dot | TokenKind::LBracket | TokenKind::Caret
            )
        )
    }

    fn is_proc_pointer_decl_start_at(&self, pos: usize) -> bool {
        matches!(
            (
                self.tokens.get(pos).map(|token| &token.kind),
                self.tokens.get(pos + 1).map(|token| &token.kind)
            ),
            (
                Some(TokenKind::Keyword(Keyword::Proc)),
                Some(TokenKind::Keyword(Keyword::Pointer))
            )
        ) && self.callable_decl_name_follows(pos + 2)
    }

    fn is_func_pointer_decl_start_at(&self, pos: usize) -> bool {
        self.type_ref_end_at(pos).is_some_and(|end| {
            matches!(
                (
                    self.tokens.get(end).map(|token| &token.kind),
                    self.tokens.get(end + 1).map(|token| &token.kind)
                ),
                (
                    Some(TokenKind::Keyword(Keyword::Func)),
                    Some(TokenKind::Keyword(Keyword::Pointer))
                )
            ) && self.callable_decl_name_follows(end + 2)
        })
    }

    fn callable_decl_name_follows(&self, pos: usize) -> bool {
        matches!(
            self.tokens.get(pos).map(|token| &token.kind),
            Some(TokenKind::Ident(_))
        ) || matches!(
            (
                self.tokens.get(pos).map(|token| &token.kind),
                self.tokens.get(pos + 1).map(|token| &token.kind)
            ),
            (
                Some(TokenKind::Keyword(Keyword::Array)),
                Some(TokenKind::Ident(_))
            )
        )
    }

    fn is_named_var_decl_start_at(&self, pos: usize) -> bool {
        if self.is_func_decl_start_at(pos) {
            return false;
        }
        let Some(TokenKind::Ident(name)) = self.tokens.get(pos).map(|token| &token.kind) else {
            return false;
        };
        if self.known_non_type_defines.contains(&normalize_name(name)) {
            return false;
        }
        let mut next = pos + 1;
        while matches!(
            (
                self.tokens.get(next).map(|token| &token.kind),
                self.tokens.get(next + 1).map(|token| &token.kind)
            ),
            (Some(TokenKind::Dot), Some(TokenKind::Ident(_)))
        ) {
            next += 2;
        }
        if matches!(self.tokens.get(next).map(|token| &token.kind), Some(TokenKind::Lt)) {
            let Some(end) = generics::application_end(&self.tokens, next) else { return false; };
            next = end;
        }
        matches!(
            self.tokens.get(next).map(|token| &token.kind),
            Some(TokenKind::Ident(_)) | Some(TokenKind::Keyword(Keyword::Array | Keyword::Pointer))
        )
    }

    fn is_fund_type_start_at(&self, pos: usize) -> bool {
        matches!(
            self.tokens.get(pos).map(|token| &token.kind),
            Some(
                TokenKind::Keyword(Keyword::Byte)
                    | TokenKind::Keyword(Keyword::Card)
                    | TokenKind::Keyword(Keyword::Char)
                    | TokenKind::Keyword(Keyword::Int)
            )
        )
    }

    fn is_func_decl_start(&self) -> bool {
        self.is_func_decl_start_at(self.pos)
    }

    fn is_func_decl_start_at(&self, pos: usize) -> bool {
        self.type_ref_end_at(pos).is_some_and(|end| {
            matches!(
                (
                    self.tokens.get(end).map(|token| &token.kind),
                    self.tokens.get(end + 1).map(|token| &token.kind)
                ),
                (
                    Some(TokenKind::Keyword(Keyword::Func)),
                    Some(TokenKind::Ident(_))
                )
            )
        })
    }

    fn type_ref_end_at(&self, pos: usize) -> Option<usize> {
        let mut end = if self.is_fund_type_start_at(pos)
            || matches!(
                self.tokens.get(pos).map(|token| &token.kind),
                Some(TokenKind::Ident(_))
            ) {
            pos + 1
        } else {
            return None;
        };
        while matches!(
            self.tokens.get(end).map(|token| &token.kind),
            Some(TokenKind::Dot)
        ) && matches!(
            self.tokens.get(end + 1).map(|token| &token.kind),
            Some(TokenKind::Ident(_))
        ) {
            end += 2;
        }
        if matches!(self.tokens.get(end).map(|token| &token.kind), Some(TokenKind::Lt)) {
            end = generics::application_end(&self.tokens, end)?;
        }
        if matches!(
            self.tokens.get(end).map(|token| &token.kind),
            Some(TokenKind::Keyword(Keyword::Pointer))
        ) {
            end += 1;
        }
        Some(end)
    }

    fn next_token_is_routine_name_after_define_directive(&self) -> bool {
        self.current_token_is_define_directive_invocation()
            && matches!(
                self.tokens.get(self.pos + 1).map(|token| &token.kind),
                Some(TokenKind::Ident(_))
            )
    }

    fn current_token_is_define_directive_invocation(&self) -> bool {
        let Some(TokenKind::Ident(name)) = self.tokens.get(self.pos).map(|token| &token.kind)
        else {
            return false;
        };
        self.known_define_values
            .get(&normalize_name(name))
            .is_some_and(|value| define_value_is_set_directive_macro(value))
    }

    fn is_inline_declaration_start_at(&self, pos: usize) -> bool {
        self.is_contextual_at(pos, "INLINE")
            && (self.is_contextual_at(pos + 1, "INLINE")
                || self.is_contextual_at(pos + 1, "EXTERNAL")
                || self.is_contextual_at(pos + 1, "PUBLIC")
                || self.is_var_decl_start_at(pos + 1)
                || self.is_const_decl_start_at(pos + 1)
                || self.is_func_decl_start_at(pos + 1)
                || matches!(
                    self.tokens.get(pos + 1).map(|t| &t.kind),
                    Some(TokenKind::Keyword(
                        Keyword::Proc | Keyword::Type | Keyword::Record | Keyword::Define
                    ))
                ))
    }

    fn parse_inline_modifier(&mut self) -> crate::routine_options::InlineHint {
        let mut hint = crate::routine_options::InlineHint::default();
        while self.is_inline_declaration_start_at(self.pos) {
            let span = self.bump().span;
            if hint.requested() {
                self.diagnostics.push(Diagnostic::new(span, "duplicate INLINE modifier"));
            } else {
                hint = crate::routine_options::InlineHint {
                    preference: crate::routine_options::InlinePreference::Prefer,
                    span: Some(span),
                };
            }
        }
        hint
    }

    fn is_routine_boundary(&self) -> bool {
        self.is_generator_start()
            || self.is_data_decl_at(self.pos)
            || self.check_keyword(Keyword::Module)
            || self.is_inline_declaration_start_at(self.pos)
            || (self.in_named_module
                && (self.is_contextual_at(self.pos, "ENDMODULE")
                    || self.is_public_top_level_start()))
            || (self.check_keyword(Keyword::Proc) && !self.is_proc_pointer_decl_start_at(self.pos))
            || self.is_func_decl_start()
            || self.at_eof()
    }

    fn is_public_top_level_start(&self) -> bool {
        if !self.is_contextual_at(self.pos, "PUBLIC") {
            return false;
        }
        let mut next = self.pos + 1;
        while self.is_contextual_at(next, "EXTERNAL")
            || self.is_contextual_at(next, "INLINE")
        {
            next += 1;
        }
        matches!(
            self.tokens.get(next).map(|token| &token.kind),
            Some(TokenKind::Keyword(
                Keyword::Define
                    | Keyword::Include
                    | Keyword::Set
                    | Keyword::Type
                    | Keyword::Record
                    | Keyword::Proc
            ))
        ) || self.is_data_decl_at(next)
            || self.is_const_decl_start_at(next)
            || self.is_var_decl_start_at(next)
            || self.is_func_decl_start_at(next)
    }

    fn is_statement_body_boundary(&self) -> bool {
        self.is_routine_boundary()
            || matches!(self.peek().kind, TokenKind::ActioncAnnotation(_))
            || self.check_keyword(Keyword::Include)
            || self.check_keyword(Keyword::Set)
            || self.is_decl_start()
    }

    fn is_statement_start(&self) -> bool {
        !self.is_routine_boundary()
    }

    fn is_statement_boundary(&self, previous: Option<&Token>) -> bool {
        // A pending operand or field can look like the start of a named
        // declaration (e.g. "out=key END") or a contextual closer.
        let complete = previous.is_some_and(token_can_end_expr);
        if !complete && matches!(self.peek().kind, TokenKind::Ident(_)) {
            return false;
        }
        self.is_handler_start_at(self.pos)
            || self.is_let_start_at(self.pos)
            || self.is_local_use_start_at(self.pos)
            || (self.is_routine_boundary() && !self.data_starts_operand(previous))
            || self.check_keyword(Keyword::Include)
            || self.check_keyword(Keyword::Set)
            || self.check_keyword(Keyword::Define)
            || self.check_keyword(Keyword::Type)
            || self.check_keyword(Keyword::Record)
            || self.is_const_decl_start()
            || (self.lexical_block_depth > 0 && complete && self.is_decl_start())
            || matches!(self.peek().kind, TokenKind::ActioncAnnotation(_))
            || self.is_structural_statement_terminator()
            || matches!(
                self.peek().kind,
                TokenKind::Colon | TokenKind::RParen | TokenKind::RBracket
            )
    }

    fn is_structural_statement_terminator(&self) -> bool {
        self.is_case_arm_start_at(self.pos)
            || self.is_case_end_at(self.pos)
            || self.check_keyword(Keyword::ElseIf)
            || self.check_keyword(Keyword::Else)
            || self.check_keyword(Keyword::Fi)
            || self.check_keyword(Keyword::Od)
            || self.check_keyword(Keyword::Until)
            || self.is_bare_contextual_at(self.pos, "END")
    }

    fn is_bare_contextual_at(&self, pos: usize, expected: &str) -> bool {
        if !self.is_contextual_at(pos, expected) {
            return false;
        }
        // A wrapped empty argument list can only be a call. Keep the
        // block reading before a grouped target or a machine block.
        let next = self.tokens.get(pos + 1).map(|t| &t.kind);
        if matches!(
            next,
            Some(TokenKind::Dot | TokenKind::Caret | TokenKind::Assign | TokenKind::CompoundAssign(_))
        ) || (next == Some(&TokenKind::LParen)
            && self.tokens.get(pos + 2).is_some_and(|t| t.kind == TokenKind::RParen))
        {
            return false;
        }
        let line = self.tokens[pos].line;
        let previous_is_same_line = pos
            .checked_sub(1)
            .and_then(|previous| self.tokens.get(previous))
            .is_some_and(|token| token.line == line);
        let next_is_same_line = self
            .tokens
            .get(pos + 1)
            .is_some_and(|token| !matches!(token.kind, TokenKind::Eof) && token.line == line);
        !previous_is_same_line && !next_is_same_line
    }

    fn current_token_begins_physical_line(&self) -> bool {
        self.pos == 0 || self.tokens[self.pos - 1].line != self.peek().line
    }

    fn is_statement_list_terminator(&self, terminators: &[Keyword]) -> bool {
        self.at_eof()
            || self.is_statement_body_boundary()
            || self.check_any_keyword(terminators)
            || self.is_structural_statement_terminator()
    }

    fn consume_statement_separators(&mut self) -> bool {
        let mut consumed = false;
        while self.eat(TokenKind::Colon) {
            consumed = true;
        }
        consumed
    }

    fn is_statement_expr_boundary(&self, previous: &Token) -> bool {
        token_can_end_expr(previous) && self.token_can_start_statement()
    }

    fn token_can_start_statement(&self) -> bool {
        matches!(
            self.peek().kind,
            TokenKind::Ident(_)
                | TokenKind::LBracket
                | TokenKind::InlineAsm { .. }
                | TokenKind::Keyword(Keyword::If)
                | TokenKind::Keyword(Keyword::While)
                | TokenKind::Keyword(Keyword::Do)
                | TokenKind::Keyword(Keyword::For)
                | TokenKind::Keyword(Keyword::Return)
                | TokenKind::Keyword(Keyword::Exit)
        )
    }

    fn check_any_keyword(&self, keywords: &[Keyword]) -> bool {
        keywords.iter().any(|keyword| self.check_keyword(*keyword))
    }

    fn check_stop(&self, stop: Stop, previous: Option<&Token>) -> bool {
        if stop.stop_at_top_level
            && self.is_top_level_start()
            && !self.data_starts_operand(previous)
        {
            return true;
        }
        if stop.stop_before_decl_start && self.is_decl_start() {
            return true;
        }
        if stop
            .keywords
            .iter()
            .any(|keyword| self.check_keyword(*keyword))
        {
            return true;
        }
        stop.tokens.iter().any(|kind| self.check(kind.clone()))
    }

    fn check_decl_entry_stop(&self, stop: Stop) -> bool {
        if stop.tokens.iter().any(|kind| self.check(kind.clone())) {
            return true;
        }
        if stop
            .keywords
            .iter()
            .any(|keyword| self.check_keyword(*keyword))
        {
            return true;
        }
        stop.stop_at_top_level
            && (self.is_routine_boundary()
                || matches!(self.peek().kind, TokenKind::ActioncAnnotation(_)))
    }

    fn is_top_level_start(&self) -> bool {
        self.is_data_decl_at(self.pos)
            || matches!(self.peek().kind, TokenKind::ActioncAnnotation(_))
            || self.is_inline_declaration_start_at(self.pos)
            || (self.in_named_module
                && (self.is_contextual_at(self.pos, "ENDMODULE")
                    || self.is_contextual_at(self.pos, "USE")
                    || self.is_contextual_at(self.pos, "PUBLIC")))
            || self.check_keyword(Keyword::Module)
            || self.is_org_directive_at(self.pos)
            || self.check_keyword(Keyword::Include)
            || self.check_keyword(Keyword::Set)
            || self.check_keyword(Keyword::Define)
            || self.check_keyword(Keyword::Type)
            || self.check_keyword(Keyword::Record)
            || self.is_const_decl_start()
            || self.check_keyword(Keyword::Proc)
            || self.is_func_decl_start()
            || self.is_var_decl_start()
            || self.at_eof()
    }

    fn expect_ident(&mut self) -> Option<String> {
        match &self.peek().kind {
            TokenKind::Ident(name) => {
                let name = name.clone();
                self.bump();
                Some(name)
            }
            _ => {
                self.diagnostics
                    .push(Diagnostic::new(self.peek().span, "expected identifier"));
                None
            }
        }
    }

    fn expect_ident_if_present(&mut self) -> Option<String> {
        match &self.peek().kind {
            TokenKind::Ident(name) => {
                let name = name.clone();
                self.bump();
                Some(name)
            }
            _ => None,
        }
    }

    fn expect_keyword(&mut self, keyword: Keyword) {
        if !self.eat_keyword(keyword) {
            self.diagnostics.push(Diagnostic::new(
                self.peek().span,
                format!("expected keyword {:?}", keyword),
            ));
        }
    }

    fn expect(&mut self, kind: TokenKind) {
        if !self.eat(kind.clone()) {
            self.diagnostics.push(Diagnostic::new(
                self.peek().span,
                format!("expected token {:?}", kind),
            ));
        }
    }

    fn eat_keyword(&mut self, keyword: Keyword) -> bool {
        if self.check_keyword(keyword) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn eat_contextual(&mut self, expected: &str) -> bool {
        if self.is_contextual_at(self.pos, expected) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn check_keyword(&self, keyword: Keyword) -> bool {
        self.check(TokenKind::Keyword(keyword))
    }

    fn eat(&mut self, kind: TokenKind) -> bool {
        if self.check(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn eat_compound_assign_op(&mut self) -> Option<BinaryOp> {
        let TokenKind::CompoundAssign(op) = &self.peek().kind else {
            return None;
        };
        let op = compound_assign_op(op);
        self.bump();
        op
    }

    fn check(&self, kind: TokenKind) -> bool {
        self.peek().kind == kind
    }

    fn bump(&mut self) -> Token {
        let token = self.peek().clone();
        if !self.at_eof() {
            self.pos += 1;
        }
        token
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn at_eof(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Eof)
    }

    fn previous_end(&self) -> usize {
        self.tokens
            .get(self.pos.saturating_sub(1))
            .map(|token| token.span.end)
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy)]
struct Stop {
    tokens: &'static [TokenKind],
    keywords: &'static [Keyword],
    stop_at_top_level: bool,
    stop_before_decl_start: bool,
}

impl Stop {
    fn const_entry() -> Self {
        Self {
            tokens: &[TokenKind::Comma],
            keywords: &[],
            stop_at_top_level: true,
            stop_before_decl_start: true,
        }
    }

    fn define_entry() -> Self {
        Self {
            tokens: &[TokenKind::Comma],
            keywords: &[],
            stop_at_top_level: true,
            stop_before_decl_start: false,
        }
    }

    fn set_address() -> Self {
        Self {
            tokens: &[TokenKind::Assign],
            keywords: &[],
            stop_at_top_level: false,
            stop_before_decl_start: false,
        }
    }

    fn top_level() -> Self {
        Self {
            tokens: &[],
            keywords: &[],
            stop_at_top_level: true,
            stop_before_decl_start: false,
        }
    }

    fn routine_address() -> Self {
        Self {
            tokens: &[TokenKind::LParen],
            keywords: &[],
            stop_at_top_level: false,
            stop_before_decl_start: false,
        }
    }

    fn params() -> Self {
        Self {
            tokens: &[TokenKind::RParen],
            keywords: &[],
            stop_at_top_level: false,
            stop_before_decl_start: true,
        }
    }

    fn declaration() -> Self {
        Self {
            tokens: &[],
            keywords: &[],
            stop_at_top_level: true,
            stop_before_decl_start: true,
        }
    }

    fn fields(terminator: TokenKind) -> Self {
        match terminator {
            TokenKind::RBracket => Self {
                tokens: &[TokenKind::RBracket],
                keywords: &[],
                stop_at_top_level: false,
                stop_before_decl_start: true,
            },
            _ => Self {
                tokens: &[],
                keywords: &[],
                stop_at_top_level: false,
                stop_before_decl_start: true,
            },
        }
    }

    fn array_size() -> Self {
        Self {
            tokens: &[TokenKind::Comma, TokenKind::RParen],
            keywords: &[],
            stop_at_top_level: false,
            stop_before_decl_start: false,
        }
    }

    fn return_expr() -> Self {
        Self {
            tokens: &[TokenKind::RParen],
            keywords: &[],
            stop_at_top_level: false,
            stop_before_decl_start: false,
        }
    }

    fn until_token(token: TokenKind) -> Self {
        match token {
            TokenKind::Assign => Self {
                tokens: &[TokenKind::Assign],
                keywords: &[],
                stop_at_top_level: false,
                stop_before_decl_start: false,
            },
            _ => Self {
                tokens: &[],
                keywords: &[],
                stop_at_top_level: false,
                stop_before_decl_start: false,
            },
        }
    }

    fn until_keyword(keywords: &'static [Keyword]) -> Self {
        Self {
            tokens: &[],
            keywords,
            stop_at_top_level: false,
            stop_before_decl_start: false,
        }
    }

    fn for_initializer(self) -> Self {
        Self {
            tokens: &[TokenKind::Comma],
            keywords: self.keywords,
            stop_at_top_level: self.stop_at_top_level,
            stop_before_decl_start: self.stop_before_decl_start,
        }
    }
}

fn build_expr_checked(tokens: Vec<Token>, span: Span) -> (Expr, Vec<Diagnostic>) {
    if tokens.is_empty() {
        return (Expr {
            kind: ExprKind::Missing,
            text: String::new(),
            span,
        }, Vec::new());
    }

    let text = tokens_text(&tokens);
    let mut parser = ExprParser::new(&tokens);
    let kind = parser
        .parse_expr(0)
        .filter(|_| parser.is_finished())
        .map(|expr| expr.kind)
        .unwrap_or(ExprKind::Raw);

    if matches!(kind, ExprKind::Raw) && parser.diagnostics.is_empty()
        && tokens.iter().any(|t| t.kind == TokenKind::Pipeline)
    {
        parser.diagnostics.push(Diagnostic::new(span, "malformed pipeline expression"));
    }
    if matches!(kind, ExprKind::Raw)
        && tokens.windows(3).any(|w| matches!((&w[0].kind, &w[1].kind, &w[2].kind),
            (TokenKind::Colon, TokenKind::Colon, TokenKind::Lt)))
    {
        parser.diagnostics.push(Diagnostic::new(span, "malformed routine specialization"));
    }
    if matches!(kind, ExprKind::Raw | ExprKind::Missing)
        && (0..tokens.len()).any(|pos| selection::starts_selection(&tokens, pos))
    {
        parser.diagnostics.push(Diagnostic::new(span, "malformed IF/CASE value expression"));
    }
    let mut expr = Expr { kind, text, span };
    normalize_expr_spans(&mut expr, span);
    (expr, parser.diagnostics)
}

fn define_value_is_type_alias(value: &str) -> bool {
    let Ok(tokens) = crate::lexer::tokenize(value) else {
        return false;
    };
    let kinds = tokens
        .iter()
        .filter(|token| !matches!(token.kind, TokenKind::Eof))
        .map(|token| &token.kind)
        .collect::<Vec<_>>();

    matches!(
        kinds.as_slice(),
        [TokenKind::Keyword(
            Keyword::Byte | Keyword::Card | Keyword::Char | Keyword::Int
        )] | [
            TokenKind::Keyword(Keyword::Byte | Keyword::Card | Keyword::Char | Keyword::Int),
            TokenKind::Keyword(Keyword::Array | Keyword::Pointer)
        ] | [
            TokenKind::Keyword(Keyword::Proc),
            TokenKind::Keyword(Keyword::Pointer)
        ] | [
            TokenKind::Keyword(Keyword::Byte | Keyword::Card | Keyword::Char | Keyword::Int),
            TokenKind::Keyword(Keyword::Func),
            TokenKind::Keyword(Keyword::Pointer)
        ]
    )
}

fn define_value_is_set_directive_macro(value: &str) -> bool {
    let Ok(tokens) = crate::lexer::tokenize(value) else {
        return false;
    };
    let tokens = tokens
        .iter()
        .filter(|token| !matches!(token.kind, TokenKind::Eof))
        .collect::<Vec<_>>();
    if tokens.is_empty() {
        return false;
    }

    let mut index = 0usize;
    let mut saw_set = false;
    while index < tokens.len() {
        if !matches!(tokens[index].kind, TokenKind::Keyword(Keyword::Set)) {
            return false;
        }
        saw_set = true;
        index += 1;

        while index < tokens.len() && !matches!(tokens[index].kind, TokenKind::Assign) {
            if matches!(tokens[index].kind, TokenKind::Keyword(Keyword::Set)) {
                return false;
            }
            index += 1;
        }
        if index >= tokens.len() {
            return false;
        }
        index += 1;

        while index < tokens.len()
            && !matches!(tokens[index].kind, TokenKind::Keyword(Keyword::Set))
        {
            index += 1;
        }
    }
    saw_set
}

fn normalize_name(name: &str) -> String {
    name.to_ascii_uppercase()
}

fn build_compound_assignment_expr(
    target: &Expr,
    op: BinaryOp,
    value_tokens: Vec<Token>,
    span: Span,
) -> Expr {
    let text = format!(
        "{}{}{}",
        target.text,
        binary_op_text(op),
        tokens_text(&value_tokens)
    );
    let mut parser = ExprParser::new(&value_tokens);
    let kind = parser
        .parse_expr_after_left(target.clone(), op, binary_op_precedence(op))
        .filter(|_| parser.is_finished())
        .map(|expr| expr.kind)
        .unwrap_or(ExprKind::Raw);

    let mut expr = Expr { kind, text, span };
    normalize_expr_spans(&mut expr, span);
    expr
}

fn simple_compound_assignment_value(expr: &Expr, target: &Expr, op: BinaryOp) -> bool {
    matches!(
        &expr.kind,
        ExprKind::Binary {
            op: expr_op,
            left,
            ..
        } if *expr_op == op && left.kind == target.kind
    )
}

fn initializer_list_expr(tokens: Vec<Token>, span: Span) -> Expr {
    let text = tokens_text(&tokens);
    let body = if matches!(
        tokens.first().map(|token| &token.kind),
        Some(TokenKind::LBracket)
    ) && matches!(
        tokens.last().map(|token| &token.kind),
        Some(TokenKind::RBracket)
    ) {
        &tokens[1..tokens.len().saturating_sub(1)]
    } else {
        return Expr {
            kind: ExprKind::Raw,
            text,
            span,
        };
    };
    let mut elements = Vec::new();
    let mut index = 0usize;
    while index < body.len() {
        if matches!(body[index].kind, TokenKind::Comma) {
            index += 1;
            continue;
        }
        let start = index;
        let mut negative = false;
        if matches!(body[index].kind, TokenKind::Plus | TokenKind::Minus) {
            negative = matches!(body[index].kind, TokenKind::Minus);
            index += 1;
            if index >= body.len() {
                elements.push(initializer_element(
                    &body[start..index],
                    InitializerElementKind::Invalid,
                ));
                break;
            }
        }
        let kind = match &body[index].kind {
            TokenKind::Number(number) => {
                index += 1;
                InitializerElementKind::Literal {
                    value: InitializerLiteral::Number(number.clone()),
                    negative,
                }
            }
            TokenKind::Char(ch) => {
                index += 1;
                InitializerElementKind::Literal {
                    value: InitializerLiteral::Char(*ch),
                    negative,
                }
            }
            TokenKind::Ident(name)
                if matches!(normalize_name(name).as_str(), "TRUE" | "FALSE" | "NIL") =>
            {
                let value = match normalize_name(name).as_str() {
                    "TRUE" => InitializerLiteral::True,
                    "FALSE" => InitializerLiteral::False,
                    _ => InitializerLiteral::Nil,
                };
                index += 1;
                InitializerElementKind::Literal { value, negative }
            }
            TokenKind::Ident(target) => {
                let mut target_components = vec![target.clone()];
                index += 1;
                while index + 1 < body.len()
                    && matches!(body[index].kind, TokenKind::Dot)
                    && let TokenKind::Ident(component) = &body[index + 1].kind
                {
                    target_components.push(component.clone());
                    index += 2;
                }
                let target = QualifiedName::new(target_components);
                if index < body.len() && body[index].kind == TokenKind::LParen {
                    // The qualified head is already parsed. Consume just the argument
                    // list so that the next item stays outside this expression.
                    let mut parser = ExprParser::new(&body[index + 1..]);
                    let args = parser.parse_call_arguments();
                    index += 1 + parser.pos;
                    match args {
                        Some(args) if matches!(body[start].kind, TokenKind::Ident(_))
                            && parser.diagnostics.is_empty() =>
                            InitializerElementKind::Invocation { target, args },
                        _ => InitializerElementKind::Invalid,
                    }
                } else {
                    InitializerElementKind::Constant { target, negative }
                }
            }
            TokenKind::Lt | TokenKind::Gt | TokenKind::At if !negative => {
                let selector = match body[index].kind {
                    TokenKind::Lt => Some(AddressByteSelector::Low),
                    TokenKind::Gt => Some(AddressByteSelector::High),
                    TokenKind::At => None,
                    _ => unreachable!(),
                };
                index += 1;
                if selector.is_some()
                    && index < body.len()
                    && matches!(body[index].kind, TokenKind::At)
                {
                    index += 1;
                }
                let Some(Token {
                    kind: TokenKind::Ident(_),
                    ..
                }) = body.get(index)
                else {
                    if index < body.len() {
                        index += 1;
                    }
                    elements.push(initializer_element(
                        &body[start..index],
                        InitializerElementKind::Invalid,
                    ));
                    continue;
                };
                let mut parser = ExprParser::new(&body[index..]);
                let Some(target) = parser.parse_prefix() else {
                    index += 1;
                    elements.push(initializer_element(&body[start..index], InitializerElementKind::Invalid));
                    continue;
                };
                index += parser.pos;
                let mut addend = 0i32;
                if index + 1 < body.len()
                    && matches!(body[index].kind, TokenKind::Plus | TokenKind::Minus)
                    && let TokenKind::Number(number) = &body[index + 1].kind
                    && let Some(value) = number.value
                {
                    addend = i32::try_from(value).unwrap_or(i32::MAX);
                    if matches!(body[index].kind, TokenKind::Minus) {
                        addend = -addend;
                    }
                    index += 2;
                }
                if let Some(name) = qualified_name_from_expr_kind(&target.kind) {
                    InitializerElementKind::Address { selector, target: name, addend }
                } else {
                    InitializerElementKind::SubobjectAddress { selector, target: Box::new(target), addend }
                }
            }
            _ => {
                index += 1;
                InitializerElementKind::Invalid
            }
        };
        elements.push(initializer_element(&body[start..index], kind));
    }
    Expr {
        kind: ExprKind::InitializerList(elements),
        text,
        span,
    }
}

fn initializer_element(tokens: &[Token], kind: InitializerElementKind) -> InitializerElement {
    let span = match (tokens.first(), tokens.last()) {
        (Some(first), Some(last)) => Span::new(first.span.start, last.span.end),
        _ => Span::new(0, 0),
    };
    InitializerElement {
        kind,
        text: compact_tokens_text(tokens),
        span,
    }
}

struct ExprParser<'a> {
    tokens: &'a [Token],
    pos: usize,
    selection_depth: usize,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> ExprParser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        Self { tokens, pos: 0, selection_depth: 0, diagnostics: Vec::new() }
    }

    fn parse_expr(&mut self, min_prec: u8) -> Option<Expr> {
        let mut left = self.parse_prefix()?;

        while let Some((op, prec)) = self.peek_binary_op() {
            if prec < min_prec {
                break;
            }
            self.pos += 1;
            let right = self.parse_expr(prec + 1)?;
            left = binary_expr(op, left, right);
        }

        if min_prec == 0 { self.pipeline_tail(left) } else { Some(left) }
    }

    fn pipeline_tail(&mut self, mut input: Expr) -> Option<Expr> {
        while self.eat(TokenKind::Pipeline) {
            let operator = self.tokens[self.pos - 1].span;
            let stage = self.parse_prefix();
            let Some(Expr { kind: ExprKind::Call { callee, mut args }, span, .. }) = stage else {
                self.diagnostics.push(Diagnostic::new(operator,
                    "expected a named call after |>; use F() for a unary stage or (x |> F())? to check its result"));
                return None;
            };
            if qualified_name_from_expr_kind(&callee.kind).is_none()
                && !matches!(callee.kind, ExprKind::RoutineInstance { .. })
            {
                self.diagnostics.push(Diagnostic::new(callee.span, "expected a named pipeline stage"));
                return None;
            }
            let span = Span::new(input.span.start, span.end);
            args.insert(0, input);
            input = Expr { kind: ExprKind::Call { callee, args }, text: String::new(), span };
        }
        Some(input)
    }

    fn parse_expr_after_left(
        &mut self,
        left: Expr,
        op: BinaryOp,
        compound_prec: u8,
    ) -> Option<Expr> {
        let right = self.parse_expr(compound_prec + 1)?;
        let mut left = binary_expr(op, left, right);

        while let Some((op, prec)) = self.peek_binary_op() {
            self.pos += 1;
            let right = self.parse_expr(prec + 1)?;
            left = binary_expr(op, left, right);
        }

        self.pipeline_tail(left)
    }

    // The opening parenthesis belongs to the caller.
    fn parse_call_arguments(&mut self) -> Option<Vec<Expr>> {
        let mut args = Vec::new();
        while !self.at_end() && !self.check(TokenKind::RParen) {
            args.push(self.parse_expr(0)?);
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.eat(TokenKind::RParen).then_some(args)
    }

    fn parse_prefix(&mut self) -> Option<Expr> {
        if selection::starts_selection(self.tokens, self.pos) {
            return self.parse_selection();
        }
        let start = self.pos;
        let token = self.bump()?;
        let kind = match &token.kind {
            TokenKind::Number(number) => ExprKind::Number(number.clone()),
            TokenKind::String(value) => ExprKind::String(value.clone()),
            TokenKind::CString(value) => ExprKind::CString(value.clone()),
            TokenKind::Char(value) => ExprKind::Char(*value),
            TokenKind::Dot => {
                let Some(Token { kind: TokenKind::Ident(name), .. }) = self.bump() else {
                    self.diagnostics.push(Diagnostic::new(token.span, "expected a member name after ."));
                    return None;
                };
                ExprKind::ContextualMember(name.clone())
            }
            TokenKind::Ident(name) => {
                if let Some(end) = generics::routine_head_end(self.tokens, start) {
                    let mut head = self.tokens[start..end].to_vec();
                    let last = head.last()?;
                    head.push(Token { kind: TokenKind::Eof, span: Span::new(last.span.end, last.span.end), line: last.line });
                    let mut parser = Parser::new(&head);
                    parser.bump();
                    let definition = parser.parse_qualified_name_tail(name.clone(), &mut Vec::new());
                    parser.expect(TokenKind::Colon);
                    parser.expect(TokenKind::Colon);
                    let TypeBase::Applied { definition, arguments } = parser.parse_type_application(definition) else { return None; };
                    self.diagnostics.extend(parser.diagnostics);
                    self.pos = end;
                    ExprKind::RoutineInstance { definition, arguments }
                } else if generics::generic_head_end(self.tokens, start).is_some() {
                    let mut type_tokens = self.tokens[start..].to_vec();
                    let last = type_tokens.last().unwrap();
                    if !matches!(last.kind, TokenKind::Eof) {
                        type_tokens.push(Token { kind: TokenKind::Eof,
                            span: Span::new(last.span.end, last.span.end), line: last.line });
                    }
                    let mut parser = Parser::new(&type_tokens);
                    let ty = parser.parse_result_type_ref()?;
                    if !parser.diagnostics.is_empty() { return None; }
                    self.pos = start + parser.pos;
                    ExprKind::TypeRef(ty)
                } else { ExprKind::Name(name.clone()) }
            },
            TokenKind::Keyword(keyword) if fundamental_type_from_keyword(*keyword).is_some() => {
                let fund = fundamental_type_from_keyword(*keyword)?;
                let pointer = self.eat(TokenKind::Keyword(Keyword::Pointer));
                let ty = TypeRef {
                    base: TypeBase::Fund(fund),
                    pointer,
                };
                if self.eat(TokenKind::LParen) {
                    let inner = self.parse_expr(0)?;
                    if !self.eat(TokenKind::RParen) {
                        return None;
                    }
                    ExprKind::Cast {
                        ty,
                        expr: Box::new(inner),
                    }
                } else {
                    ExprKind::TypeRef(ty)
                }
            }
            TokenKind::Star => ExprKind::CurrentLocation,
            TokenKind::Plus => ExprKind::Unary {
                op: UnaryOp::Plus,
                expr: Box::new(self.parse_expr(7)?),
            },
            TokenKind::Minus => ExprKind::Unary {
                op: UnaryOp::Neg,
                expr: Box::new(self.parse_expr(7)?),
            },
            TokenKind::At => ExprKind::Unary {
                op: UnaryOp::AddressOf,
                expr: Box::new(self.parse_expr(7)?),
            },
            TokenKind::LParen => {
                let expr = self.parse_expr(0)?;
                if !self.eat(TokenKind::RParen) {
                    return None;
                }
                expr.kind
            }
            _ => return None,
        };
        let mut expr = self.spanned_expr(kind, start);

        loop {
            let kind = if self.eat(TokenKind::LParen) {
                let mut args = self.parse_call_arguments()?;
                if let ExprKind::TypeRef(ty) = &expr.kind
                    && ty.pointer
                {
                    if args.len() != 1 {
                        self.diagnostics.push(Diagnostic::new(
                            expr.span,
                            "pointer cast requires exactly one argument",
                        ));
                        return None;
                    }
                    ExprKind::Cast {
                        ty: ty.clone(),
                        expr: Box::new(args.remove(0)),
                    }
                } else {
                    ExprKind::Call {
                        callee: Box::new(expr),
                        args,
                    }
                }
            } else if self.eat(TokenKind::LBracket) {
                let index = self.parse_expr(0)?;
                if !self.eat(TokenKind::RBracket) {
                    return None;
                }
                ExprKind::Index {
                    base: Box::new(expr),
                    index: Box::new(index),
                }
            } else if self.eat(TokenKind::Question) {
                ExprKind::Check { expr: Box::new(expr), operator: self.tokens[self.pos - 1].span }
            } else if self.eat(TokenKind::Caret) {
                ExprKind::Unary {
                    op: UnaryOp::Deref,
                    expr: Box::new(expr),
                }
            } else if self.eat(TokenKind::Dot) {
                let Some(Token {
                    kind: TokenKind::Ident(field),
                    ..
                }) = self.bump()
                else {
                    return None;
                };
                ExprKind::Field {
                    base: Box::new(expr),
                    field: field.clone(),
                }
            } else if self.eat(TokenKind::Keyword(Keyword::Pointer)) {
                let name = qualified_name_from_expr_kind(&expr.kind)?;
                ExprKind::TypeRef(TypeRef {
                    base: TypeBase::Named(name),
                    pointer: true,
                })
            } else {
                break;
            };
            expr = self.spanned_expr(kind, start);
        }

        Some(expr)
    }

    fn spanned_expr(&self, kind: ExprKind, start: usize) -> Expr {
        Expr {
            kind,
            text: String::new(),
            span: Span::new(
                self.tokens[start].span.start,
                self.tokens[self.pos - 1].span.end,
            ),
        }
    }

    fn peek_binary_op(&self) -> Option<(BinaryOp, u8)> {
        Self::binary_op(&self.peek()?.kind)
    }

    fn binary_op(kind: &TokenKind) -> Option<(BinaryOp, u8)> {
        let op = match kind {
            TokenKind::Plus => BinaryOp::Add,
            TokenKind::Minus => BinaryOp::Sub,
            TokenKind::Star => BinaryOp::Mul,
            TokenKind::Slash => BinaryOp::Div,
            TokenKind::Assign => BinaryOp::Eq,
            TokenKind::Ne => BinaryOp::Ne,
            TokenKind::Lt => BinaryOp::Lt,
            TokenKind::Le => BinaryOp::Le,
            TokenKind::Gt => BinaryOp::Gt,
            TokenKind::Ge => BinaryOp::Ge,
            TokenKind::Keyword(Keyword::Mod) => BinaryOp::Mod,
            TokenKind::Keyword(Keyword::Lsh) => BinaryOp::Lsh,
            TokenKind::Keyword(Keyword::Rsh) => BinaryOp::Rsh,
            TokenKind::Keyword(Keyword::And) => BinaryOp::And,
            TokenKind::Keyword(Keyword::Or) => BinaryOp::Or,
            TokenKind::Keyword(Keyword::Xor) => BinaryOp::Xor,
            _ => return None,
        };
        Some((op, binary_op_precedence(op)))
    }

    fn is_finished(&self) -> bool {
        self.pos == self.tokens.len()
    }

    fn at_end(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn bump(&mut self) -> Option<&'a Token> {
        let token = self.peek()?;
        self.pos += 1;
        Some(token)
    }

    fn check(&self, kind: TokenKind) -> bool {
        self.peek().is_some_and(|token| token.kind == kind)
    }

    fn eat(&mut self, kind: TokenKind) -> bool {
        if self.check(kind) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
}

fn qualified_name_from_expr_kind(kind: &ExprKind) -> Option<QualifiedName> {
    match kind {
        ExprKind::Name(name) => Some(QualifiedName::simple(name.clone())),
        ExprKind::Field { base, field } => {
            let mut name = qualified_name_from_expr_kind(&base.kind)?;
            name.components.push(field.clone());
            Some(name)
        }
        _ => None,
    }
}

fn binary_op_precedence(op: BinaryOp) -> u8 {
    match op {
        BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod | BinaryOp::Lsh | BinaryOp::Rsh => 6,
        BinaryOp::Add | BinaryOp::Sub => 5,
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            4
        }
        BinaryOp::And => 3,
        BinaryOp::Or => 2,
        BinaryOp::Xor => 1,
    }
}

fn binary_expr(op: BinaryOp, left: Expr, right: Expr) -> Expr {
    let span = Span::new(left.span.start, right.span.end);
    Expr {
        kind: ExprKind::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
        },
        text: String::new(),
        span,
    }
}

fn normalize_expr_spans(expr: &mut Expr, fallback: Span) {
    if expr.span == Span::new(0, 0) {
        expr.span = fallback;
    }
    let span = expr.span;
    match &mut expr.kind {
        ExprKind::Selection(selection) => {
            for child in selection.expressions_mut() { normalize_expr_spans(child, span); }
        }
        ExprKind::Prepared { .. } => unreachable!("prepared expressions are created only by classic projection"),
        ExprKind::Check { expr, .. } | ExprKind::Unary { expr, .. } => normalize_expr_spans(expr, span),
        ExprKind::Cast { expr, .. } => normalize_expr_spans(expr, span),
        ExprKind::Binary { left, right, .. } => {
            normalize_expr_spans(left, span);
            normalize_expr_spans(right, span);
        }
        ExprKind::Call { callee, args } => {
            normalize_expr_spans(callee, span);
            for arg in args {
                normalize_expr_spans(arg, span);
            }
        }
        ExprKind::Index { base, index } => {
            normalize_expr_spans(base, span);
            normalize_expr_spans(index, span);
        }
        ExprKind::Field { base, .. } => normalize_expr_spans(base, span),
        ExprKind::Missing
        | ExprKind::Raw
        | ExprKind::InitializerList(_)
        | ExprKind::CurrentLocation
        | ExprKind::ContextualMember(_) | ExprKind::RoutineInstance { .. } | ExprKind::TypeRef(_)
        | ExprKind::Number(_)
        | ExprKind::String(_)
            | ExprKind::CString(_)
        | ExprKind::Char(_)
        | ExprKind::Name(_) => {}
    }
}

fn fundamental_type_from_keyword(keyword: Keyword) -> Option<FundType> {
    match keyword {
        Keyword::Byte => Some(FundType::Byte),
        Keyword::Card => Some(FundType::Card),
        Keyword::Char => Some(FundType::Char),
        Keyword::Int => Some(FundType::Int),
        _ => None,
    }
}

fn compound_assign_op(op: &str) -> Option<BinaryOp> {
    match op {
        "+" => Some(BinaryOp::Add),
        "-" => Some(BinaryOp::Sub),
        "*" => Some(BinaryOp::Mul),
        "/" => Some(BinaryOp::Div),
        "&" | "AND" => Some(BinaryOp::And),
        "%" | "OR" => Some(BinaryOp::Or),
        "!" | "XOR" => Some(BinaryOp::Xor),
        "MOD" | "REM" => Some(BinaryOp::Mod),
        "LSH" => Some(BinaryOp::Lsh),
        "RSH" => Some(BinaryOp::Rsh),
        _ => None,
    }
}

fn binary_op_text(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => " MOD ",
        BinaryOp::Lsh => " LSH ",
        BinaryOp::Rsh => " RSH ",
        BinaryOp::And => " AND ",
        BinaryOp::Or => " OR ",
        BinaryOp::Xor => " XOR ",
        BinaryOp::Eq => "=",
        BinaryOp::Ne => "<>",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
    }
}

fn token_can_end_expr(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::Keyword(Keyword::Fi)
            | TokenKind::Ident(_)
            | TokenKind::Number(_)
            | TokenKind::String(_)
            | TokenKind::CString(_)
            | TokenKind::Char(_)
            | TokenKind::RParen
            | TokenKind::RBracket
            | TokenKind::Caret
            | TokenKind::Question
    )
}

fn tokens_text(tokens: &[Token]) -> String {
    let mut text = String::new();
    for token in tokens {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&token_text(token));
    }
    text
}

fn compact_tokens_text(tokens: &[Token]) -> String {
    tokens.iter().map(token_text).collect::<String>()
}

fn token_text(token: &Token) -> String {
    match &token.kind {
        TokenKind::Ident(text) => text.clone(),
        TokenKind::InlineAsm { source, opaque, .. } => {
            let qualifier = if *opaque { " OPAQUE" } else { "" };
            format!("ASM{qualifier}\n{source}ENDASM")
        }
        TokenKind::Number(number) => number.text.clone(),
        TokenKind::String(text) => format!("\"{text}\""),
        TokenKind::CString(bytes) => format!("c\"{}\"", bytes.iter().map(|b| format!("\\x{b:02X}")).collect::<String>()),
        TokenKind::Char(ch) => format!("'{ch}"),
        TokenKind::ActioncAnnotation(text) => format!(";@actionc {text}"),
        TokenKind::Keyword(keyword) => format!("{keyword:?}").to_ascii_uppercase(),
        TokenKind::Assign => "=".to_string(),
        TokenKind::CompoundAssign(op) => format!("=={op}"),
        TokenKind::Plus => "+".to_string(),
        TokenKind::Minus => "-".to_string(),
        TokenKind::Star => "*".to_string(),
        TokenKind::Slash => "/".to_string(),
        TokenKind::Lt => "<".to_string(),
        TokenKind::Gt => ">".to_string(),
        TokenKind::Le => "<=".to_string(),
        TokenKind::Ge => ">=".to_string(),
        TokenKind::Ne => "<>".to_string(),
        TokenKind::At => "@".to_string(),
        TokenKind::Caret => "^".to_string(),
        TokenKind::Question => "?".to_string(),
        TokenKind::Pipeline => "|>".to_string(),
        TokenKind::Dot => ".".to_string(),
        TokenKind::Colon => ":".to_string(),
        TokenKind::Comma => ",".to_string(),
        TokenKind::LParen => "(".to_string(),
        TokenKind::RParen => ")".to_string(),
        TokenKind::LBracket => "[".to_string(),
        TokenKind::RBracket => "]".to_string(),
        TokenKind::Eof => "<eof>".to_string(),
    }
}

fn parse_actionc_annotation(text: &str) -> Option<ActioncAnnotation> {
    let normalized = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    match normalized.as_str() {
        "RETURNS A=$A0" => Some(ActioncAnnotation::ReturnsAEqualsA0),
        _ if normalized.starts_with("READS-BUFFER ") || normalized.starts_with("WRITES-BUFFER ") => {
            let parts: Vec<_> = normalized.split_whitespace().collect();
            use crate::callee6502::BufferLength;
            let [direction, pointer, tail @ ..] = parts.as_slice() else { return None };
            let length = match tail {
                [word] if word.starts_with("COUNT16=") => BufferLength::WordCount(word.strip_prefix("COUNT16=")?.parse().ok()?),
                [fixed] => BufferLength::Fixed(fixed.strip_prefix("BYTES=")?.parse().ok()?),
                [count, zero] => BufferLength::Count {
                    parameter: count.parse().ok()?,
                    zero_means_256: match *zero { "ZERO=256" => true, "ZERO=0" => false, _ => return None },
                },
                _ => return None,
            };
            Some(ActioncAnnotation::Buffer(crate::callee6502::ArgumentBuffer {
                pointer: pointer.parse().ok()?, length, write: *direction == "WRITES-BUFFER",
            }))
        }
        _ if normalized.starts_with("REQUIRES INDIRECT-WRITES ") => {
            parse_annotation_address_range(normalized.strip_prefix("REQUIRES INDIRECT-WRITES ")?).map(ActioncAnnotation::IndirectWriteRange)
        }
        _ if normalized.starts_with("DEFINES-ON-RETURN ") => {
            let mut bytes = std::collections::BTreeSet::new();
            for item in normalized.strip_prefix("DEFINES-ON-RETURN ")?.split_whitespace() {
                let range = parse_annotation_zero_page_range(item)?;
                bytes.extend(range.start..=range.end);
            }
            Some(ActioncAnnotation::DefinesOnReturn(bytes))
        }
        _ if normalized.starts_with("PRESERVES-VIA ") || normalized.starts_with("INSTALLED-CALLBACK ") => {
            let mut fields = normalized.split_whitespace();
            let directive = fields.next()?;
            let subject = fields.next()?;
            let hash = if directive == "INSTALLED-CALLBACK" { Some(fields.next()?) } else { None };
            let ranges = fields.map(parse_annotation_zero_page_range).collect::<Option<Vec<_>>>()?;
            if ranges.is_empty() { return None; }
            if directive == "PRESERVES-VIA" {
                Some(ActioncAnnotation::PreservesVia { vector: subject.to_owned(), ranges })
            } else {
                let hash = hash?;
                (hash.len() == 16).then_some(())?;
                Some(ActioncAnnotation::InstalledCallback { vector: subject.to_owned(), fingerprint: u64::from_str_radix(hash, 16).ok()?, ranges })
            }
        }
        "ENTRY-READS ABI" => Some(ActioncAnnotation::PhysicalAbiInputs),
        "ABI-INPUTS-ONLY" => Some(ActioncAnnotation::OrdinaryAbiInputs),
        _ if normalized.starts_with("REVIEWED-6502 ") => {
            let hex = normalized.strip_prefix("REVIEWED-6502 ")?;
            (hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(())?;
            Some(ActioncAnnotation::Reviewed6502 { fingerprint: u64::from_str_radix(hex, 16).ok()? })
        }
        _ if normalized.starts_with("READS-ONLY ") || normalized.starts_with("WRITES-ONLY ") => {
            let (direction, values) = normalized.split_once(' ')?;
            let ranges = if values == "NONE" { Vec::new() } else {
                values.split_whitespace().map(parse_review_range).collect::<Option<Vec<_>>>()?
            };
            Some(if direction == "READS-ONLY" { ActioncAnnotation::ReadsOnly(ranges) }
                else { ActioncAnnotation::WritesOnly(ranges) })
        }
        _ if normalized.starts_with("ABI-INPUTS-ONLY ") => {
            let hex = normalized.strip_prefix("ABI-INPUTS-ONLY ")?;
            (hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(())?;
            Some(ActioncAnnotation::AbiInputsOnly { fingerprint: u64::from_str_radix(hex, 16).ok()? })
        }
        "PROFILE COMPAT" | "PROFILE LEGACY" => Some(ActioncAnnotation::DebugProfileCompat),
        _ if normalized.starts_with("WRITES ") => parse_writes_annotation(&normalized),
        _ => parse_effect_annotation(&normalized),
    }
}

fn parse_review_range(text: &str) -> Option<crate::callee6502::DataRange<String>> {
    use crate::callee6502::DataRange;
    if let Some(r) = parse_annotation_zero_page_range(text) {
        return Some(DataRange { global: None, start: r.start.into(), end: r.end.into() });
    }
    if let Some(range) = parse_annotation_address_range(text) {
        return Some(DataRange { global: None, start: range.start, end: range.end });
    }
    let (name, offsets) = text.strip_suffix(']')?.split_once('[')?;
    let (low, high) = offsets.split_once("..")?;
    let (start, end) = (low.parse().ok()?, high.parse().ok()?);
    (start <= end).then_some(DataRange { global: Some(parse_annotation_symbol(name)?.to_owned()), start, end })
}

fn is_source_actionc_annotation(text: &str) -> bool {
    let normalized = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    matches!(
        normalized.as_str(),
        "PROFILE MODERN" | "BACKEND CLASSIC" | "BACKEND MIR6502" | "BACKEND MIR68K" | "ERROR-VECTOR DEFAULT"
    )
        || normalized.strip_prefix("TARGET ").is_some_and(|name| name.parse::<crate::target::TargetId>().is_ok())
}

fn parse_writes_annotation(text: &str) -> Option<ActioncAnnotation> {
    let (_, items) = text.split_once(' ')?;
    let mut addresses = AnnotationAddressRanges::default();
    for item in items.split(' ') {
        if let Some(range) = parse_annotation_address_range(item) {
            if !addresses.push(range) {
                return None;
            }
        } else {
            for symbol in item.split('/') {
                let symbol = parse_annotation_symbol(symbol)?;
                if addresses.symbols.len() >= 8 {
                    return None;
                }
                addresses.symbols.push(symbol.to_string());
            }
        }
    }
    Some(ActioncAnnotation::Writes { addresses })
}

fn parse_effect_annotation(text: &str) -> Option<ActioncAnnotation> {
    let (kind, items) = text.split_once(' ')?;
    if !matches!(kind, "PRESERVES" | "CLOBBERS") {
        return None;
    }
    let mut registers = AnnotationRegisterSet::default();
    let mut zero_page = AnnotationZeroPageRanges::default();
    for item in items.split(' ') {
        match item {
            "A" => registers.a = true,
            "X" => registers.x = true,
            "Y" => registers.y = true,
            _ => {
                if let Some(range) = parse_annotation_zero_page_range(item) {
                    if !zero_page.push(range) {
                        return None;
                    }
                } else {
                    for symbol in item.split('/') {
                        let symbol = parse_annotation_symbol(symbol)?;
                        if zero_page.symbols.len() >= 8 {
                            return None;
                        }
                        zero_page.symbols.push(symbol.to_string());
                    }
                }
            }
        }
    }
    Some(match kind {
        "PRESERVES" => ActioncAnnotation::Preserves {
            registers,
            zero_page,
        },
        "CLOBBERS" => ActioncAnnotation::Clobbers {
            registers,
            zero_page,
        },
        _ => unreachable!(),
    })
}

fn parse_annotation_zero_page_range(text: &str) -> Option<AnnotationZeroPageRange> {
    let (start, end) = if let Some((start, end)) = text.split_once('-') {
        (start, end)
    } else if let Some((start, end)) = text.split_once('/') {
        (start, end)
    } else {
        (text, text)
    };
    let start = parse_annotation_hex_byte(start)?;
    let end = parse_annotation_hex_byte(end)?;
    (start <= end).then_some(AnnotationZeroPageRange { start, end })
}

fn parse_annotation_hex_byte(text: &str) -> Option<u8> {
    let hex = text.trim().strip_prefix('$')?;
    (hex.len() == 2)
        .then(|| u8::from_str_radix(hex, 16).ok())
        .flatten()
}

fn parse_annotation_symbol(text: &str) -> Option<&str> {
    let mut chars = text.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    chars
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        .then_some(text)
}

fn parse_annotation_address_range(text: &str) -> Option<AnnotationAddressRange> {
    let (start, end) = if let Some((start, end)) = text.split_once('-') {
        (start, end)
    } else if let Some((start, end)) = text.split_once('/') {
        (start, end)
    } else {
        (text, text)
    };
    let start = parse_annotation_hex_word(start)?;
    let end = parse_annotation_hex_word(end)?;
    (start <= end).then_some(AnnotationAddressRange { start, end })
}

fn parse_annotation_hex_word(text: &str) -> Option<u16> {
    let hex = text.trim().strip_prefix('$')?;
    (hex.len() == 4)
        .then(|| u16::from_str_radix(hex, 16).ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;

    #[test]
    fn parses_minimal_proc() {
        let tokens = tokenize("PROC Main() RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        assert_eq!(program.modules.len(), 1);
        assert_eq!(program.modules[0].items.len(), 1);
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::Return { value: None, span } = &routine.body[0] else {
            panic!("expected bare return");
        };
        assert_eq!(*span, Span::new(12, 18));
    }

    #[test]
    fn same_line_module_name_commits_to_named_syntax() {
        let program = parse(&tokenize("; lead\n\nMODULE DEMO.PLAYER\nENDMODULE").unwrap()).unwrap();
        let SourceUnitKind::Named(module) = &program.source_kind else {
            panic!("expected named module");
        };
        assert_eq!(module.path.components, ["DEMO", "PLAYER"]);
        assert_eq!(program.modules.len(), 1);
    }

    #[test]
    fn source_annotations_may_precede_a_named_module() {
        let source = ";@actionc profile modern\n; ordinary comment\nMODULE DEMO\nENDMODULE";
        let program = parse(&tokenize(source).unwrap()).unwrap();
        assert!(matches!(program.source_kind, SourceUnitKind::Named(_)));
    }

    #[test]
    fn next_line_identifier_keeps_legacy_module_boundary() {
        let program = parse(&tokenize("MODULE\nPLAYER_STATE current").unwrap()).unwrap();
        assert_eq!(program.source_kind, SourceUnitKind::Legacy);
        assert_eq!(program.modules.len(), 1);
        assert!(matches!(
            program.modules[0].items[0],
            Item::Declaration(Decl::Var(_))
        ));
    }

    #[test]
    fn parses_named_uses_and_grouped_public_volatile_storage() {
        let source = r#"
            MODULE DEMO.VIDEO
              USE ATARI.ANTIC
              USE ATARI.GTIA AS VIDEO
              USE ALL FROM SYS
              PUBLIC VOLATILE BYTE DMACTL=$D400, WSYNC=$D40A
            ENDMODULE
        "#;
        let program = parse(&tokenize(source).unwrap()).unwrap();
        let SourceUnitKind::Named(module) = &program.source_kind else {
            panic!("expected named module");
        };
        assert_eq!(module.uses.len(), 3);
        assert_eq!(module.uses[0].alias.as_deref(), Some("ANTIC"));
        assert_eq!(module.uses[1].alias.as_deref(), Some("VIDEO"));
        assert!(module.uses[2].all);
        assert_eq!(module.uses[2].alias, None);

        let Item::Declaration(Decl::Var(registers)) = &program.modules[0].items[0] else {
            panic!("expected register declaration");
        };
        assert_eq!(registers.visibility, Visibility::Public);
        assert!(registers.qualifiers.is_volatile);
        assert_eq!(registers.entries.len(), 2);
    }

    #[test]
    fn parses_public_external_callable_signatures_without_bodies() {
        let source = "MODULE SYS\n\
                      PUBLIC EXTERNAL PROC Zero(BYTE POINTER address, CARD size)\n\
                      PUBLIC EXTERNAL BYTE FUNC Peek(CARD address)\n\
                      ENDMODULE\n";
        let program = parse(&tokenize(source).unwrap()).unwrap();
        assert_eq!(program.modules[0].items.len(), 2);
        for item in &program.modules[0].items {
            let Item::Routine(routine) = item else {
                panic!("expected external routine");
            };
            assert!(routine.is_external);
            assert!(routine.body.is_empty());
            assert!(routine.locals.is_empty());
            assert_eq!(routine.visibility, Visibility::Public);
        }
    }

    #[test]
    fn rejects_private_or_fixed_address_external_callables() {
        for (source, expected) in [
            (
                "MODULE BAD\nEXTERNAL PROC Hidden()\nENDMODULE",
                "EXTERNAL callable declarations must be PUBLIC",
            ),
            (
                "MODULE BAD\nPUBLIC EXTERNAL PROC Fixed=$A000()\nENDMODULE",
                "EXTERNAL callable declarations cannot specify a system address",
            ),
        ] {
            let diagnostics = parse(&tokenize(source).unwrap()).unwrap_err();
            assert!(
                diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains(expected)),
                "{diagnostics:?}"
            );
        }
    }

    #[test]
    fn parses_public_types_constants_records_and_routines() {
        let source = r#"
            MODULE API
              PUBLIC CONST BYTE LIMIT=10
              PUBLIC TYPE PAIR=[BYTE left,right]
              PUBLIC RECORD STATE=[BYTE value]
              PUBLIC PROC Reset() RETURN
            ENDMODULE
        "#;
        let program = parse(&tokenize(source).unwrap()).unwrap();
        let items = &program.modules[0].items;
        assert!(
            matches!(&items[0], Item::Declaration(Decl::Const(decl)) if decl.visibility == Visibility::Public)
        );
        assert!(
            matches!(&items[1], Item::Declaration(Decl::Type(decl)) if decl.visibility == Visibility::Public)
        );
        assert!(
            matches!(&items[2], Item::Declaration(Decl::Record(decl)) if decl.visibility == Visibility::Public)
        );
        assert!(
            matches!(&items[3], Item::Routine(routine) if routine.visibility == Visibility::Public)
        );
    }

    #[test]
    fn rejects_invalid_named_module_constructs() {
        for (source, expected) in [
            ("MODULE DEMO\nBYTE value", "missing ENDMODULE"),
            (
                "MODULE DEMO\nBYTE value\nUSE SYS\nENDMODULE",
                "USE clauses must precede",
            ),
            (
                "MODULE DEMO\nPUBLIC DEFINE X=\"BYTE\"\nENDMODULE",
                "PUBLIC cannot qualify DEFINE",
            ),
            (
                "MODULE DEMO\nBYTE value\nvalue=1\nENDMODULE",
                "executable top-level statements",
            ),
            (
                "MODULE DEMO\nUSE ALL FROM SYS AS S\nENDMODULE",
                "USE ALL FROM cannot use AS",
            ),
            (
                "MODULE DEMO\nIMPORT SYS\nENDMODULE",
                "IMPORT is not supported",
            ),
            (
                "MODULE DEMO\nUSE SYS.*\nENDMODULE",
                "use USE ALL FROM <module>",
            ),
            (
                "MODULE ONE\nENDMODULE\nMODULE TWO\nENDMODULE",
                "only one named module",
            ),
            (
                "BYTE legacy\nMODULE DEMO\nENDMODULE",
                "cannot mix legacy regions",
            ),
        ] {
            let diagnostics = parse(&tokenize(source).unwrap()).unwrap_err();
            assert!(
                diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains(expected)),
                "expected `{expected}` for `{source}`, got {diagnostics:?}"
            );
        }
    }

    #[test]
    fn contextual_module_words_remain_legacy_identifiers() {
        let program =
            parse(&tokenize("BYTE USE, ALL, FROM, AS, PUBLIC, ENDMODULE, IMPORT").unwrap())
                .unwrap();
        let Item::Declaration(Decl::Var(decl)) = &program.modules[0].items[0] else {
            panic!("expected legacy declaration");
        };
        assert_eq!(
            decl.entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["USE", "ALL", "FROM", "AS", "PUBLIC", "ENDMODULE", "IMPORT"]
        );
    }

    #[test]
    fn public_remains_an_identifier_inside_named_routine_bodies() {
        let program = parse(
            &tokenize(
                "MODULE DEMO\nBYTE PUBLIC\nPROC Main() PUBLIC=1 RETURN\nPUBLIC BYTE Result\nENDMODULE",
            )
            .unwrap(),
        )
        .unwrap();
        let items = &program.modules[0].items;
        let Item::Routine(routine) = &items[1] else {
            panic!("expected routine");
        };
        assert!(matches!(
            &routine.body[0],
            Stmt::Assign {
                target: Expr {
                    kind: ExprKind::Name(name),
                    ..
                },
                ..
            } if name.eq_ignore_ascii_case("PUBLIC")
        ));
        let Item::Declaration(Decl::Var(result)) = &items[2] else {
            panic!("expected public declaration after routine");
        };
        assert_eq!(result.visibility, Visibility::Public);
    }

    #[test]
    fn attaches_actionc_annotations_to_next_routine() {
        let tokens = tokenize(
            ";@actionc preserves $AE-$AF\n;@actionc returns A=$A0\nBYTE FUNC F() [$85 $A0 $60]",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();

        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        assert_eq!(
            routine.annotations,
            vec![
                ActioncAnnotation::Preserves {
                    registers: AnnotationRegisterSet::default(),
                    zero_page: AnnotationZeroPageRanges {
                        ranges: [
                            Some(AnnotationZeroPageRange {
                                start: 0xAE,
                                end: 0xAF,
                            }),
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                            None,
                        ],
                        symbols: Vec::new(),
                    },
                },
                ActioncAnnotation::ReturnsAEqualsA0,
            ]
        );
    }

    #[test]
    fn parses_actionc_effect_annotation_lists() {
        let tokens = tokenize(
            ";@actionc preserves A X Y $AC/$AD $AE-$AF\n;@actionc clobbers $A0/$A1\nPROC F() RETURN",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();

        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let ActioncAnnotation::Preserves {
            registers,
            zero_page,
        } = &routine.annotations[0]
        else {
            panic!("expected preserves annotation");
        };
        assert!(registers.a && registers.x && registers.y);
        assert_eq!(
            zero_page.ranges[0],
            Some(AnnotationZeroPageRange {
                start: 0xAC,
                end: 0xAD,
            })
        );
        assert_eq!(
            zero_page.ranges[1],
            Some(AnnotationZeroPageRange {
                start: 0xAE,
                end: 0xAF,
            })
        );
        assert!(matches!(
            routine.annotations[1],
            ActioncAnnotation::Clobbers { .. }
        ));
    }

    #[test]
    fn parses_actionc_debug_profile_annotation() {
        let tokens = tokenize(";@actionc profile compat\nPROC F() RETURN").unwrap();
        let program = parse(&tokens).unwrap();

        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        assert_eq!(
            routine.annotations,
            vec![ActioncAnnotation::DebugProfileCompat]
        );

        let tokens = tokenize(";@actionc profile legacy\nPROC F() RETURN").unwrap();
        let program = parse(&tokens).unwrap();

        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        assert_eq!(
            routine.annotations,
            vec![ActioncAnnotation::DebugProfileCompat]
        );
    }

    #[test]
    fn accepts_source_level_actionc_codegen_annotations() {
        let tokens = tokenize(
            ";@actionc profile modern\n;@actionc backend mir6502\nBYTE x\nPROC F() RETURN",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();

        assert_eq!(program.modules[0].items.len(), 2);
        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected routine");
        };
        assert!(routine.annotations.is_empty());
    }

    #[test]
    fn parses_actionc_symbolic_effect_annotation_items() {
        let tokens = tokenize(";@actionc clobbers kx/ky\nPROC Position=*() [$60]").unwrap();
        let program = parse(&tokens).unwrap();

        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let ActioncAnnotation::Clobbers { zero_page, .. } = &routine.annotations[0] else {
            panic!("expected clobbers annotation");
        };
        assert_eq!(zero_page.symbols, ["KX", "KY"]);
    }

    #[test]
    fn parses_actionc_writes_annotation() {
        let tokens = tokenize(";@actionc writes $0340-$03BF\nPROC F() RETURN").unwrap();
        let program = parse(&tokens).unwrap();

        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        assert_eq!(
            routine.annotations,
            vec![ActioncAnnotation::Writes {
                addresses: AnnotationAddressRanges {
                    ranges: [
                        Some(AnnotationAddressRange {
                            start: 0x0340,
                            end: 0x03BF,
                        }),
                        None,
                        None,
                        None,
                        None,
                        None,
                        None,
                        None,
                    ],
                    symbols: Vec::new(),
                }
            }]
        );
    }

    #[test]
    fn parses_actionc_symbolic_writes_annotation_items() {
        let tokens = tokenize(";@actionc writes Ioerr $0340-$03BF\nPROC F() RETURN").unwrap();
        let program = parse(&tokens).unwrap();

        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let ActioncAnnotation::Writes { addresses } = &routine.annotations[0] else {
            panic!("expected writes annotation");
        };
        assert_eq!(addresses.symbols, ["IOERR"]);
        assert_eq!(
            addresses.ranges[0],
            Some(AnnotationAddressRange {
                start: 0x0340,
                end: 0x03BF,
            })
        );
    }

    #[test]
    fn attaches_actionc_annotations_after_machine_block_routine() {
        let tokens =
            tokenize("PROC P=*()\n[$60]\n;@actionc returns A=$A0\nBYTE FUNC F() [$85 $A0 $60]")
                .unwrap();
        let program = parse(&tokens).unwrap();

        assert_eq!(program.modules[0].items.len(), 2);
        let Item::Routine(previous) = &program.modules[0].items[0] else {
            panic!("expected previous routine");
        };
        assert!(previous.annotations.is_empty());
        assert_eq!(previous.body.len(), 1);

        let Item::Routine(annotated) = &program.modules[0].items[1] else {
            panic!("expected annotated routine");
        };
        assert_eq!(
            annotated.annotations,
            vec![ActioncAnnotation::ReturnsAEqualsA0]
        );
    }

    #[test]
    fn stops_declaration_before_actionc_annotation() {
        let tokens = tokenize(
            "BYTE ARRAY allocbuf($800)=$2000\n;@actionc preserves $AC/$AD\nPROC MovePage=*() [$60]",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();

        assert_eq!(program.modules[0].items.len(), 2);
        let Item::Declaration(Decl::Var(decl)) = &program.modules[0].items[0] else {
            panic!("expected declaration");
        };
        assert_eq!(decl.entries.len(), 1);
        assert_eq!(decl.entries[0].name, "allocbuf");
        let Some(initializer) = &decl.entries[0].initializer else {
            panic!("expected initializer");
        };
        let ExprKind::Number(number) = &initializer.kind else {
            panic!("expected numeric initializer, got {initializer:?}");
        };
        assert_eq!(number.value, Some(0x2000));

        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected annotated routine");
        };
        assert_eq!(
            routine.annotations,
            vec![ActioncAnnotation::Preserves {
                registers: AnnotationRegisterSet::default(),
                zero_page: AnnotationZeroPageRanges {
                    ranges: [
                        Some(AnnotationZeroPageRange {
                            start: 0xAC,
                            end: 0xAD,
                        }),
                        None,
                        None,
                        None,
                        None,
                        None,
                        None,
                        None,
                    ],
                    symbols: Vec::new(),
                },
            }]
        );
    }

    #[test]
    fn parses_define_entries_as_strings() {
        let tokens = tokenize("DEFINE SIZE = \"20\", DEVICE = \"D:\"").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Define(define) = &program.modules[0].items[0] else {
            panic!("expected define");
        };
        assert_eq!(define.entries[0].name, "SIZE");
        assert_eq!(define.entries[0].value, "20");
        assert_eq!(define.entries[1].name, "DEVICE");
        assert_eq!(define.entries[1].value, "D:");
    }

    #[test]
    fn rejects_numeric_define_values_like_original_grammar() {
        let tokens = tokenize("DEFINE RTCLOK = 20").unwrap();
        assert!(parse(&tokens).is_err());
    }

    #[test]
    fn parses_global_const_expressions() {
        let tokens = tokenize(
            "CONST Width=40, Height=Width+2*4 CONST ScreenBytes=CARD(Width)*Height PROC Main() RETURN",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();

        let Item::Declaration(Decl::Const(first)) = &program.modules[0].items[0] else {
            panic!("expected first CONST declaration");
        };
        assert_eq!(first.entries.len(), 2);
        assert_eq!(first.entries[0].name, "Width");
        assert_eq!(first.entries[0].value.text, "40");
        assert!(matches!(
            first.entries[1].value.kind,
            ExprKind::Binary {
                op: BinaryOp::Add,
                ..
            }
        ));

        let Item::Declaration(Decl::Const(second)) = &program.modules[0].items[1] else {
            panic!("expected second CONST declaration");
        };
        assert_eq!(second.entries[0].name, "ScreenBytes");
        assert!(matches!(
            second.entries[0].value.kind,
            ExprKind::Binary {
                op: BinaryOp::Mul,
                ..
            }
        ));
    }

    #[test]
    fn parses_typed_and_adjacent_const_declarations() {
        let tokens = tokenize(
            "CONST BYTE Color=$70, Mode=Color CONST CARD Base=$5000, End=Base+$100 \
             CONST CHAR Eol='E CONST INT MinusOne=-1 PROC Main() RETURN",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();

        let declarations = program.modules[0]
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Declaration(Decl::Const(declaration)) => Some(declaration),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(declarations.len(), 4);
        assert_eq!(
            declarations[0].declared_type,
            Some(ConstDeclaredType::Fund(FundType::Byte))
        );
        assert_eq!(declarations[0].entries[1].value.text, "Color");
        assert_eq!(
            declarations[1].declared_type,
            Some(ConstDeclaredType::Fund(FundType::Card))
        );
        assert_eq!(declarations[1].entries[1].value.text, "Base + $100");
        assert_eq!(
            declarations[2].declared_type,
            Some(ConstDeclaredType::Fund(FundType::Char))
        );
        assert_eq!(
            declarations[3].declared_type,
            Some(ConstDeclaredType::Fund(FundType::Int))
        );
    }

    #[test]
    fn parses_contextual_real_const_type_without_stealing_real_as_a_name() {
        let tokens = tokenize("CONST REAL Pi=3.14 CONST REAL=1").unwrap();
        let program = parse(&tokens).unwrap();
        let declarations = program.modules[0]
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Declaration(Decl::Const(declaration)) => Some(declaration),
                _ => None,
            })
            .collect::<Vec<_>>();

        assert_eq!(declarations[0].declared_type, Some(ConstDeclaredType::Real));
        assert_eq!(declarations[0].entries[0].name, "Pi");
        assert_eq!(declarations[1].declared_type, None);
        assert_eq!(declarations[1].entries[0].name, "REAL");
    }

    #[test]
    fn adjacent_inferred_const_can_end_in_another_const_name() {
        let tokens = tokenize("CONST First=1 CONST Second=First CONST Third=Second+1").unwrap();
        let program = parse(&tokens).unwrap();

        assert_eq!(program.modules[0].items.len(), 3);
        let Item::Declaration(Decl::Const(second)) = &program.modules[0].items[1] else {
            panic!("expected second CONST declaration");
        };
        assert_eq!(second.declared_type, None);
        assert_eq!(second.entries[0].value.text, "First");
    }

    #[test]
    fn parses_contextual_volatile_global_array_and_local_declarations() {
        let tokens = tokenize(
            "VOLATILE BYTE WSYNC=$D40A, VCOUNT=$D40B \
             volatile BYTE ARRAY Pokey(16)=$D200 \
             PROC Main() VOLATILE CARD Clock=$0012 RETURN",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();

        let Item::Declaration(Decl::Var(registers)) = &program.modules[0].items[0] else {
            panic!("expected volatile register declaration");
        };
        assert!(registers.qualifiers.is_volatile);
        assert_eq!(registers.entries.len(), 2);

        let Item::Declaration(Decl::Var(array)) = &program.modules[0].items[1] else {
            panic!("expected volatile array declaration");
        };
        assert!(array.qualifiers.is_volatile);
        assert_eq!(array.storage, VarStorage::Array);

        let Item::Routine(routine) = &program.modules[0].items[2] else {
            panic!("expected routine");
        };
        let Decl::Var(clock) = &routine.locals[0] else {
            panic!("expected volatile local declaration");
        };
        assert!(clock.qualifiers.is_volatile);
    }

    #[test]
    fn parses_case_insensitive_local_const_declaration() {
        let tokens = tokenize(
            "PROC Main() const Stride=2, Limit=Stride LSH 3 BYTE value value=Limit RETURN",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };

        assert_eq!(routine.locals.len(), 2);
        let Decl::Const(constants) = &routine.locals[0] else {
            panic!("expected local CONST declaration");
        };
        assert_eq!(constants.entries.len(), 2);
        assert_eq!(constants.entries[1].value.text, "Stride LSH 3");
        assert!(matches!(routine.locals[1], Decl::Var(_)));
        assert!(matches!(routine.body[0], Stmt::Assign { .. }));
    }

    #[test]
    fn const_is_contextual_outside_declaration_position() {
        let tokens = tokenize("BYTE CONST PROC Main() CONST=1 RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected routine");
        };
        assert!(matches!(routine.body[0], Stmt::Assign { .. }));
    }

    #[test]
    fn rejects_missing_or_invalid_const_expression() {
        let missing = tokenize("CONST Value= PROC Main() RETURN").unwrap();
        assert!(parse(&missing).is_err());

        let invalid = tokenize("CONST Value=1+ PROC Main() RETURN").unwrap();
        assert!(parse(&invalid).is_err());
    }

    #[test]
    fn parses_directives_and_global_declarations() {
        let tokens = tokenize(
            "INCLUDE \"SYS.ACT\" SET $491=$20 MODULE BYTE CH=$2FC, hue=[0] CARD COLOR4=$2C8",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();
        assert_eq!(program.modules.len(), 2);
        assert!(matches!(program.modules[0].items[0], Item::Include(_)));
        assert!(matches!(program.modules[0].items[1], Item::Set(_)));
        assert!(matches!(program.modules[1].items[0], Item::Declaration(_)));
        assert!(matches!(program.modules[1].items[1], Item::Declaration(_)));
    }

    #[test]
    fn parses_org_before_a_named_module_as_program_metadata() {
        let tokens = tokenize("ORG $A000\nMODULE Demo\nPROC Main() RETURN\nENDMODULE").unwrap();
        let program = parse(&tokens).unwrap();
        let origin = program.origin.expect("parsed ORG directive");

        assert!(matches!(
            origin.address.kind,
            ExprKind::Number(number) if number.value == Some(0xA000)
        ));
        assert!(matches!(program.source_kind, SourceUnitKind::Named(_)));
    }

    #[test]
    fn rejects_duplicate_org_directives() {
        let diagnostics =
            parse(&tokenize("ORG $A000\nORG $B000\nPROC Main() RETURN").unwrap()).unwrap_err();

        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("duplicate ORG directive"))
        );
    }

    #[test]
    fn org_remains_contextual_in_identifier_positions() {
        let program = parse(&tokenize("BYTE ORG\nPROC Main()\nORG=1\nRETURN").unwrap()).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected routine");
        };
        assert!(matches!(routine.body[0], Stmt::Assign { .. }));
        assert!(program.origin.is_none());
    }

    #[test]
    fn parses_arrays_pointers_and_routine_signature() {
        let tokens = tokenize(
            "BYTE ARRAY Buf(10) CARD POINTER Ptr PROC Copy(BYTE POINTER dest, src, CARD size) RETURN",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();
        assert_eq!(program.modules[0].items.len(), 3);

        let Item::Routine(routine) = &program.modules[0].items[2] else {
            panic!("expected routine");
        };
        assert_eq!(routine.name, "Copy");
        assert_eq!(routine.params.len(), 2);
        assert_eq!(routine.params[0].entries.len(), 2);
        assert!(routine.params[0].ty.pointer);
    }

    #[test]
    fn parses_named_type_parameter_group_after_comma() {
        let tokens =
            tokenize("DEFINE STRING=\"CHAR ARRAY\" PROC Output(BYTE d, STRING s) RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected routine");
        };

        assert_eq!(routine.params.len(), 2);
        assert_eq!(routine.params[0].entries[0].name, "d");
        assert_eq!(routine.params[1].entries[0].name, "s");
    }

    #[test]
    fn comma_groups_before_named_types_in_parameters_and_fields() {
        for source in [
            "TYPE Pair=[BYTE value] TYPE R=[CARD a,b LONGCARD c BYTE d,e LONGINT f Pair p] PROC Test(CARD a,b LONGCARD c BYTE d,e LONGINT f Pair p) RETURN",
            "TYPE Pair=[BYTE value] TYPE R=[CARD a, Pair p LONGCARD c] PROC Test(CARD a, Pair p LONGCARD c) RETURN",
        ] {
            for text in [
                source.to_string(),
                source
                    .replace(" TYPE", "\r\nTYPE")
                    .replace(" PROC", "\r\nPROC"),
            ] {
                let program = parse(&tokenize(&text).unwrap()).unwrap();
                let Item::Declaration(Decl::Type(record)) = &program.modules[0].items[1] else {
                    panic!("record");
                };
                let Item::Routine(routine) = &program.modules[0].items[2] else {
                    panic!("routine");
                };
                let TypeDefinition::Record(declarations) = &record.definition else {
                    panic!("record fields");
                };
                let fields: Vec<_> = declarations
                    .iter()
                    .flat_map(|d| d.entries.iter().map(|e| e.name.as_str()))
                    .collect();
                let params: Vec<_> = routine
                    .params
                    .iter()
                    .flat_map(|d| d.entries.iter().map(|e| e.name.as_str()))
                    .collect();
                assert_eq!(fields, params);
                assert_eq!(
                    fields,
                    if source.contains("a,b") {
                        vec!["a", "b", "c", "d", "e", "f", "p"]
                    } else {
                        vec!["a", "p", "c"]
                    }
                );
            }
        }
    }

    #[test]
    fn parses_sized_named_type_declaration() {
        let tokens = tokenize("DEFINE STRING=\"CHAR ARRAY\" STRING copy_right(0)=\"ACS\"").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Declaration(Decl::Var(decl)) = &program.modules[0].items[1] else {
            panic!("expected declaration");
        };

        assert_eq!(decl.entries[0].name, "copy_right");
        assert!(decl.entries[0].size.is_some());
    }

    #[test]
    fn parses_named_type_array_declaration() {
        let tokens = tokenize("TYPE Pair=[BYTE tag] Pair ARRAY recs(2) BYTE out").unwrap();
        let program = parse(&tokens).unwrap();
        assert_eq!(program.modules[0].items.len(), 3);
        let Item::Declaration(Decl::Var(decl)) = &program.modules[0].items[1] else {
            panic!("expected declaration");
        };

        assert!(matches!(decl.ty.base, TypeBase::Named(ref name) if name == "Pair"));
        assert_eq!(decl.storage, VarStorage::Array);
        assert_eq!(decl.entries[0].name, "recs");
        assert!(decl.entries[0].size.is_some());
    }

    #[test]
    fn parses_system_routine_address_and_locals() {
        let tokens = tokenize("PROC ChkErr=*(BYTE result) BYTE local RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        assert_eq!(routine.system_address.as_ref().unwrap().text, "*");
        assert_eq!(
            routine.system_address.as_ref().unwrap().kind,
            ExprKind::CurrentLocation
        );
        assert_eq!(routine.locals.len(), 1);
    }

    #[test]
    fn parses_set_define_markers_around_routine_headers() {
        let tokens = tokenize(
            "DEFINE RAM=\"SET $682=$E^ SET $B5=$C800 SET $E=$680^\", \
             ROM=\"SET $680=$E^ SET $B5=$5800 SET $E=$682^\" \
             PROC ROM Init() RAM BYTE x ROM x=1 RETURN",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected routine");
        };

        assert_eq!(routine.name, "Init");
        assert_eq!(routine.locals.len(), 1);
        assert!(
            matches!(routine.body[0], Stmt::MachineBlock { ref items, .. } if items.is_empty())
        );
        assert!(
            matches!(routine.body[1], Stmt::MachineBlock { ref items, .. } if items.is_empty())
        );
        assert!(matches!(routine.body[2], Stmt::Assign { .. }));
    }

    #[test]
    fn parses_routine_defines_before_local_declarations() {
        let tokens = tokenize(
            "PROC Throw(BYTE index) DEFINE TXS=\"$9A\" BYTE sp=$A2 IF index>=25 THEN [] FI RETURN",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();
        assert_eq!(program.modules[0].items.len(), 1);
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };

        assert_eq!(routine.locals.len(), 1);
        let Decl::Var(local) = &routine.locals[0] else {
            panic!("expected local var");
        };
        assert_eq!(local.entries[0].name, "sp");
        assert!(matches!(routine.body[0], Stmt::Define(_)));
        assert!(matches!(routine.body[1], Stmt::If { .. }));
    }

    #[test]
    fn parses_expression_precedence_into_ast() {
        let source = "BYTE FUNC F() RETURN(1+2*3)";
        let tokens = tokenize(source).unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::Return { value: Some(expr), span } = &routine.body[0] else {
            panic!("expected return expression");
        };
        assert_eq!(&source[span.start..span.end], "RETURN(1+2*3)");
        assert_eq!(&source[expr.span.start..expr.span.end], "1+2*3");

        let ExprKind::Binary {
            op: BinaryOp::Add,
            right,
            ..
        } = &expr.kind
        else {
            panic!("expected addition root, got {:#?}", expr.kind);
        };
        assert!(matches!(
            right.kind,
            ExprKind::Binary {
                op: BinaryOp::Mul,
                ..
            }
        ));
    }

    #[test]
    fn compound_assignment_operator_binds_above_rhs_addition() {
        let tokens = tokenize("PROC Main() x==*2+r RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::Assign { value, .. } = &routine.body[0] else {
            panic!("expected expanded assignment, got {:#?}", routine.body[0]);
        };

        let ExprKind::Binary {
            op: BinaryOp::Add,
            left,
            ..
        } = &value.kind
        else {
            panic!("expected addition root, got {:#?}", value.kind);
        };
        assert!(matches!(
            left.kind,
            ExprKind::Binary {
                op: BinaryOp::Mul,
                ..
            }
        ));
    }

    #[test]
    fn compound_assignment_addition_keeps_rhs_multiply_together() {
        let tokens = tokenize("PROC Main() x==+2*r RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::CompoundAssign {
            op: BinaryOp::Add,
            value,
            ..
        } = &routine.body[0]
        else {
            panic!(
                "expected simple compound assignment, got {:#?}",
                routine.body[0]
            );
        };

        let ExprKind::Binary {
            op: BinaryOp::Mul, ..
        } = &value.kind
        else {
            panic!("expected multiply RHS, got {:#?}", value.kind);
        };
    }

    #[test]
    fn parenthesized_compound_assignment_rhs_stays_simple_compound() {
        let tokens = tokenize("PROC Main() x==*(2+r) RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::CompoundAssign {
            op: BinaryOp::Mul,
            value,
            ..
        } = &routine.body[0]
        else {
            panic!(
                "expected simple compound assignment, got {:#?}",
                routine.body[0]
            );
        };

        assert!(matches!(
            value.kind,
            ExprKind::Binary {
                op: BinaryOp::Add,
                ..
            }
        ));
    }

    #[test]
    fn parses_calls_and_pointer_unary_into_ast() {
        let tokens = tokenize("BYTE FUNC F() RETURN(Peek(@screen))").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::Return { value: Some(expr), .. } = &routine.body[0] else {
            panic!("expected return expression");
        };

        let ExprKind::Call { callee, args } = &expr.kind else {
            panic!("expected call, got {:#?}", expr.kind);
        };
        assert!(matches!(callee.kind, ExprKind::Name(ref name) if name == "Peek"));
        assert_eq!(args.len(), 1);
        assert!(matches!(
            args[0].kind,
            ExprKind::Unary {
                op: UnaryOp::AddressOf,
                ..
            }
        ));
    }

    #[test]
    fn parses_fundamental_typed_casts_into_ast() {
        let tokens =
            tokenize("BYTE FUNC F(BYTE POINTER menu) RETURN(CHAR POINTER(menu)^)").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::Return { value: Some(expr), .. } = &routine.body[0] else {
            panic!("expected return expression");
        };

        let ExprKind::Unary {
            op: UnaryOp::Deref,
            expr: cast,
        } = &expr.kind
        else {
            panic!("expected dereference of cast, got {:#?}", expr.kind);
        };
        let ExprKind::Cast { ty, expr: inner } = &cast.kind else {
            panic!("expected cast, got {:#?}", cast.kind);
        };
        assert_eq!(ty.base, TypeBase::Fund(FundType::Char));
        assert!(ty.pointer);
        assert!(matches!(inner.kind, ExprKind::Name(ref name) if name == "menu"));
    }

    #[test]
    fn parses_function_pointer_declarations() {
        let tokens =
            tokenize("PROC POINTER handler BYTE FUNC POINTER key PROC Main() RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Declaration(Decl::Var(proc_ptr)) = &program.modules[0].items[0] else {
            panic!("expected proc pointer declaration");
        };
        let TypeBase::Callable(proc_callable) = &proc_ptr.ty.base else {
            panic!("expected PROC POINTER type, got {:#?}", proc_ptr.ty);
        };
        assert!(matches!(proc_callable.kind, RoutineKind::Proc));
        let Item::Declaration(Decl::Var(func_ptr)) = &program.modules[0].items[1] else {
            panic!("expected func pointer declaration");
        };
        let TypeBase::Callable(func_callable) = &func_ptr.ty.base else {
            panic!("expected FUNC POINTER type, got {:#?}", func_ptr.ty);
        };
        let RoutineKind::Func { return_type } = &func_callable.kind else {
            panic!("expected function callable kind");
        };
        assert_eq!(return_type.base, TypeBase::Fund(FundType::Byte));
        assert!(!return_type.pointer);
    }

    #[test]
    fn parses_machine_block_low_high_label_bytes() {
        let tokens = tokenize("PROC Main() [ <Target >Target ]").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::MachineBlock { items, .. } = &routine.body[0] else {
            panic!("expected machine block");
        };
        assert_eq!(
            items,
            &[
                MachineItem::AddressExpr(MachineAddressExpr {
                    selector: Some(AddressByteSelector::Low),
                    explicit_address: false,
                    atom: MachineAddressAtom::Name("Target".into()),
                    offset: 0,
                    text: "<Target".to_string()
                }),
                MachineItem::AddressExpr(MachineAddressExpr {
                    selector: Some(AddressByteSelector::High),
                    explicit_address: false,
                    atom: MachineAddressAtom::Name("Target".into()),
                    offset: 0,
                    text: ">Target".to_string()
                })
            ]
        );
    }

    #[test]
    fn parses_machine_block_colons_as_separators() {
        let tokens = tokenize("PROC Main() [ TSX : STX sp ] RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::MachineBlock { items, .. } = &routine.body[0] else {
            panic!("expected machine block");
        };

        assert_eq!(
            items,
            &[
                MachineItem::Name("TSX".into()),
                MachineItem::Name("STX".into()),
                MachineItem::Name("sp".into()),
            ]
        );
    }

    #[test]
    fn parses_machine_block_caret_symbol_address() {
        let tokens =
            tokenize("PROC Main() [ screen^ <screen^ >screen^ screen^+1 screen^+OFF ]").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::MachineBlock { items, .. } = &routine.body[0] else {
            panic!("expected machine block");
        };
        assert_eq!(
            items,
            &[
                MachineItem::AddressExpr(MachineAddressExpr {
                    selector: None,
                    explicit_address: false,
                    atom: MachineAddressAtom::Name("screen".into()),
                    offset: 0,
                    text: "screen^".to_string()
                }),
                MachineItem::AddressExpr(MachineAddressExpr {
                    selector: Some(AddressByteSelector::Low),
                    explicit_address: false,
                    atom: MachineAddressAtom::Name("screen".into()),
                    offset: 0,
                    text: "<screen^".to_string()
                }),
                MachineItem::AddressExpr(MachineAddressExpr {
                    selector: Some(AddressByteSelector::High),
                    explicit_address: false,
                    atom: MachineAddressAtom::Name("screen".into()),
                    offset: 0,
                    text: ">screen^".to_string()
                }),
                MachineItem::AddressExpr(MachineAddressExpr {
                    selector: None,
                    explicit_address: false,
                    atom: MachineAddressAtom::Name("screen".into()),
                    offset: 1,
                    text: "screen^+1".to_string()
                }),
                MachineItem::AddressExpr(MachineAddressExpr {
                    selector: None,
                    explicit_address: false,
                    atom: MachineAddressAtom::Name("screen".into()),
                    offset: 0,
                    text: "screen^+OFF".to_string()
                })
            ]
        );
    }

    #[test]
    fn parses_machine_block_byte_stream_address_items() {
        let tokens =
            tokenize("PROC Main() [ @Target+1 <@Target >$0348 \"AB\" 'C *+5 + - ]").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::MachineBlock { items, .. } = &routine.body[0] else {
            panic!("expected machine block");
        };
        assert_eq!(
            items,
            &[
                MachineItem::AddressExpr(MachineAddressExpr {
                    selector: None,
                    explicit_address: true,
                    atom: MachineAddressAtom::Name("Target".into()),
                    offset: 1,
                    text: "@Target+1".to_string()
                }),
                MachineItem::AddressExpr(MachineAddressExpr {
                    selector: Some(AddressByteSelector::Low),
                    explicit_address: true,
                    atom: MachineAddressAtom::Name("Target".into()),
                    offset: 0,
                    text: "<@Target".to_string()
                }),
                MachineItem::AddressExpr(MachineAddressExpr {
                    selector: Some(AddressByteSelector::High),
                    explicit_address: false,
                    atom: MachineAddressAtom::Number(crate::lexer::NumberLiteral {
                        text: "$0348".to_string(),
                        kind: crate::lexer::NumberKind::Card,
                        value: Some(0x0348)
                    }),
                    offset: 0,
                    text: ">$0348".to_string()
                },),
                MachineItem::StringLiteral("AB".to_string()),
                MachineItem::CharLiteral('C'),
                MachineItem::AddressExpr(MachineAddressExpr {
                    selector: None,
                    explicit_address: false,
                    atom: MachineAddressAtom::Current,
                    offset: 5,
                    text: "*+5".to_string()
                }),
                MachineItem::Raw("+".to_string()),
                MachineItem::Raw("-".to_string())
            ]
        );
    }

    #[test]
    fn parsed_subexpressions_keep_diagnostic_spans() {
        let tokens = tokenize("BYTE FUNC F() RETURN(Peek(@screen)+1)").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::Return { value: Some(expr), .. } = &routine.body[0] else {
            panic!("expected return expression");
        };
        let ExprKind::Binary { left, right, .. } = &expr.kind else {
            panic!("expected binary expression");
        };
        let ExprKind::Call { callee, args } = &left.kind else {
            panic!("expected call expression");
        };

        assert_ne!(left.span, Span::new(0, 0));
        assert_ne!(callee.span, Span::new(0, 0));
        assert_ne!(args[0].span, Span::new(0, 0));
        assert_ne!(right.span, Span::new(0, 0));
    }

    #[test]
    fn parses_record_field_access_into_ast() {
        let tokens = tokenize("PROC Main() a.b=1 RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::Assign { target, .. } = &routine.body[0] else {
            panic!("expected assignment");
        };
        let ExprKind::Field { base, field } = &target.kind else {
            panic!("expected field access, got {:#?}", target.kind);
        };

        assert!(matches!(base.kind, ExprKind::Name(ref name) if name == "a"));
        assert_eq!(field, "b");
    }

    #[test]
    fn parses_numeric_array_initializers_structurally() {
        let tokens = tokenize("BYTE ARRAY code=[$A9 $00 $60]").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Declaration(Decl::Var(var)) = &program.modules[0].items[0] else {
            panic!("expected declaration");
        };
        let ExprKind::InitializerList(elements) =
            &var.entries[0].initializer.as_ref().unwrap().kind
        else {
            panic!("expected structured initializer list");
        };

        assert_eq!(elements.len(), 3);
        assert!(elements.iter().all(|element| matches!(
            element.kind,
            InitializerElementKind::Literal {
                value: InitializerLiteral::Number(_),
                negative: false
            }
        )));
    }

    #[test]
    fn parses_relocatable_initializer_elements_with_addends() {
        let tokens = tokenize("BYTE ARRAY dlist(3)=[$41 <dlist+2 >dlist]").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Declaration(Decl::Var(var)) = &program.modules[0].items[0] else {
            panic!("expected declaration");
        };
        let ExprKind::InitializerList(elements) =
            &var.entries[0].initializer.as_ref().unwrap().kind
        else {
            panic!("expected structured initializer list");
        };

        assert!(matches!(
            &elements[1].kind,
            InitializerElementKind::Address {
                selector: Some(AddressByteSelector::Low),
                target,
                addend: 2
            } if target == "dlist"
        ));
        assert!(matches!(
            &elements[2].kind,
            InitializerElementKind::Address {
                selector: Some(AddressByteSelector::High),
                target,
                addend: 0
            } if target == "dlist"
        ));
    }

    #[test]
    fn parses_qualified_constants_in_initializer_lists() {
        let tokens = tokenize("BYTE ARRAY data(3)=[Limit -Palette.Dark +Delta]").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Declaration(Decl::Var(var)) = &program.modules[0].items[0] else {
            panic!("expected declaration");
        };
        let ExprKind::InitializerList(elements) =
            &var.entries[0].initializer.as_ref().unwrap().kind
        else {
            panic!("expected structured initializer list");
        };

        assert!(matches!(
            &elements[0].kind,
            InitializerElementKind::Constant {
                target,
                negative: false
            } if target == "Limit"
        ));
        assert!(matches!(
            &elements[1].kind,
            InitializerElementKind::Constant {
                target,
                negative: true
            } if target == "Palette.Dark"
        ));
        assert!(
            matches!(
                &elements[2].kind,
                InitializerElementKind::Constant {
                    target,
                    negative: false
                } if target == "Delta"
            ),
            "third initializer: {:#?}",
            elements[2]
        );
    }

    #[test]
    fn parses_assignments_calls_and_machine_blocks() {
        let tokens = tokenize("PROC Main() x=1 y==+1 Print(x) [$A9 $00 _Cio] RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };

        assert!(matches!(routine.body[0], Stmt::Assign { .. }));
        assert!(matches!(
            routine.body[1],
            Stmt::CompoundAssign {
                op: BinaryOp::Add,
                ..
            }
        ));
        assert!(matches!(routine.body[2], Stmt::Call { .. }));
        assert!(matches!(routine.body[3], Stmt::MachineBlock { .. }));
    }

    #[test]
    fn lexical_block_words_remain_ordinary_names() {
        let tokens = tokenize(
            "TYPE Begin=[BYTE End] Begin value PROC Main(Begin POINTER begin) \
             Begin POINTER end begin.End=1 End() RETURN PROC End() RETURN",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();

        assert!(matches!(
            program.modules[0].items[0],
            Item::Declaration(Decl::Type(ref decl)) if decl.name == "Begin"
        ));
        assert!(matches!(
            program.modules[0].items[1],
            Item::Declaration(Decl::Var(ref decl))
                if decl.entries[0].name == "value"
        ));
        let Item::Routine(main) = &program.modules[0].items[2] else {
            panic!("expected Main routine");
        };
        assert_eq!(main.params[0].entries[0].name, "begin");
        assert!(matches!(
            main.locals[0],
            Decl::Var(ref decl) if decl.entries[0].name == "end"
        ));
        assert!(matches!(main.body[0], Stmt::Assign { .. }));
        assert!(matches!(main.body[1], Stmt::Call { .. }));
        assert!(matches!(
            program.modules[0].items[3],
            Item::Routine(ref routine) if routine.name == "End"
        ));
    }

    #[test]
    fn nested_layout_calls_keep_distinct_token_spans() {
        let source = "CONST Count=SIZEOF(CARD)+OFFSETOF(Pair,word)+ALIGNOF(BYTE)";
        let program = parse(&tokenize(source).unwrap()).unwrap();
        let Item::Declaration(Decl::Const(decl)) = &program.modules[0].items[0] else {
            panic!("expected constant");
        };
        let ExprKind::Binary {
            left, right: align, ..
        } = &decl.entries[0].value.kind else {
            panic!("expected outer sum");
        };
        let ExprKind::Binary {
            left: size, right: offset, ..
        } = &left.kind else {
            panic!("expected inner sum");
        };
        for (expr, expected) in [
            (size, "SIZEOF(CARD)"),
            (offset, "OFFSETOF(Pair,word)"),
            (align, "ALIGNOF(BYTE)"),
        ] {
            assert_eq!(&source[expr.span.start..expr.span.end], expected);
        }
        let ExprKind::Call { callee, args } = &offset.kind else {
            panic!("expected offset call");
        };
        assert_eq!(&source[callee.span.start..callee.span.end], "OFFSETOF");
        assert_eq!(&source[args[0].span.start..args[0].span.end], "Pair");
        assert_eq!(&source[args[1].span.start..args[1].span.end], "word");
    }

    #[test]
    fn compound_assignment_keeps_target_and_rhs_source_spans() {
        let source = "PROC Main() CARD value value==+SIZEOF(CARD)+SIZEOF(BYTE) RETURN";
        let program = parse(&tokenize(source).unwrap()).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::Assign { target, value, .. } = &routine.body[0] else {
            panic!("expected assignment");
        };
        let ExprKind::Binary { left, right, .. } = &value.kind else {
            panic!("expected outer sum");
        };
        let ExprKind::Binary {
            left: repeated, right: first, ..
        } = &left.kind else {
            panic!("expected inner sum");
        };
        assert_eq!(repeated.span, target.span);
        assert_eq!(&source[first.span.start..first.span.end], "SIZEOF(CARD)");
        assert_eq!(&source[right.span.start..right.span.end], "SIZEOF(BYTE)");
    }

    #[test]
    fn parses_nested_line_delimited_lexical_blocks() {
        let tokens = tokenize(
            "PROC Main()\n\
             BYTE outer\n\
             BEGIN\n\
               CARD value\n\
               value=1\n\
               BEGIN\n\
                 BYTE value\n\
                 value=2\n\
               END\n\
               outer=value\n\
             END\n\
             RETURN\n",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::LexicalBlock {
            syntax_id,
            declarations,
            body,
            ..
        } = &routine.body[0]
        else {
            panic!("expected outer lexical block");
        };

        assert_eq!(*syntax_id, LexicalBlockSyntaxId(0));
        assert_eq!(declarations.len(), 1);
        assert!(matches!(body[0], Stmt::Assign { .. }));
        let Stmt::LexicalBlock {
            syntax_id,
            declarations,
            body,
            ..
        } = &body[1]
        else {
            panic!("expected nested lexical block");
        };
        assert_eq!(*syntax_id, LexicalBlockSyntaxId(1));
        assert_eq!(declarations.len(), 1);
        assert_eq!(body.len(), 1);
        assert!(matches!(routine.body[1], Stmt::Return { value: None, .. }));
    }

    #[test]
    fn block_markers_still_disambiguate_declarations_from_empty_blocks() {
        for (middle, is_block) in [("BEGIN END", false), ("BEGIN\nEND", true)] {
            let source = format!("TYPE Begin=[BYTE field]\nPROC Main()\n{middle}\nRETURN");
            let program = parse(&tokenize(&source).unwrap()).unwrap();
            let Item::Routine(main) = &program.modules[0].items[1] else {
                panic!("expected Main routine");
            };
            if is_block {
                assert!(main.locals.is_empty());
                assert!(matches!(&main.body[0], Stmt::LexicalBlock { body, .. } if body.is_empty()));
            } else {
                assert!(matches!(&main.locals[0], Decl::Var(decl) if decl.entries[0].name == "END"));
                assert!(matches!(main.body[0], Stmt::Return { .. }));
            }
        }
    }

    #[test]
    fn diagnoses_malformed_lexical_blocks() {
        for (source, expected) in [
            ("PROC Main()\nBEGIN\nx=1\n", "lexical block is missing END"),
            (
                "PROC Main()\nBEGIN\nx=1\nBYTE late\nEND\nRETURN\n",
                "block declarations must precede statements",
            ),
            (
                "PROC Main()\nBEGIN\nx=1 BYTE late\nEND\nRETURN\n",
                "block declarations must precede statements",
            ),
            ("PROC Main()\nEND\n", "stray END without a matching BEGIN"),
            (
                "BEGIN\nBYTE value\nEND\n",
                "lexical blocks are only allowed inside routines",
            ),
        ] {
            let diagnostics = parse(&tokenize(source).unwrap()).unwrap_err();
            assert!(
                diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains(expected)),
                "missing `{expected}` for {source:?}: {diagnostics:#?}"
            );
        }
    }

    #[test]
    fn parses_colon_separated_statements() {
        let tokens = tokenize("PROC Main() x=1:y==+1:Print(x):RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };

        assert_eq!(routine.body.len(), 4);
        assert!(matches!(routine.body[0], Stmt::Assign { .. }));
        assert!(matches!(routine.body[1], Stmt::CompoundAssign { .. }));
        assert!(matches!(routine.body[2], Stmt::Call { .. }));
        assert!(matches!(routine.body[3], Stmt::Return { value: None, .. }));
    }

    #[test]
    fn stops_routine_body_before_following_set_directive() {
        let tokens = tokenize("PROC Main() Handle() SET BUFFER=*").unwrap();
        let program = parse(&tokens).unwrap();

        assert_eq!(program.modules[0].items.len(), 2);
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        assert_eq!(routine.body.len(), 1);
        assert!(matches!(routine.body[0], Stmt::Call { .. }));
        assert!(matches!(program.modules[0].items[1], Item::Set(_)));
    }

    #[test]
    fn parses_nested_control_flow_statements() {
        let tokens =
            tokenize("PROC Main() WHILE x DO IF x THEN EXIT ELSE y=1 FI OD RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };

        let Stmt::While { body, .. } = &routine.body[0] else {
            panic!("expected while");
        };
        assert!(matches!(body[0], Stmt::If { .. }));
    }

    #[test]
    fn stops_if_branches_at_else_tokens() {
        let tokens =
            tokenize("PROC Main() IF x THEN y=1 ELSEIF z THEN y=2 ELSE y=3 FI RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::If {
            branches,
            else_body,
            ..
        } = &routine.body[0]
        else {
            panic!("expected if");
        };

        assert_eq!(routine.body.len(), 2);
        assert_eq!(branches.len(), 2);
        assert_eq!(branches[0].body.len(), 1);
        assert_eq!(branches[1].body.len(), 1);
        assert_eq!(else_body.len(), 1);
        assert!(matches!(routine.body[1], Stmt::Return { value: None, .. }));
    }

    #[test]
    fn stops_loop_body_at_od_and_continues_after_loop() {
        let tokens = tokenize("PROC Main() WHILE x DO y=1 OD z=2 RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::While { body, .. } = &routine.body[0] else {
            panic!("expected while");
        };

        assert_eq!(body.len(), 1);
        assert_eq!(routine.body.len(), 3);
        assert!(matches!(routine.body[1], Stmt::Assign { .. }));
        assert!(matches!(routine.body[2], Stmt::Return { value: None, .. }));
    }

    #[test]
    fn skips_colon_before_block_terminators() {
        let tokens = tokenize("PROC Main() IF x THEN y=1:ELSE y=2:FI:RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Stmt::If {
            branches,
            else_body,
            ..
        } = &routine.body[0]
        else {
            panic!("expected if");
        };

        assert_eq!(branches[0].body.len(), 1);
        assert_eq!(else_body.len(), 1);
        assert_eq!(routine.body.len(), 2);
        assert!(matches!(routine.body[1], Stmt::Return { value: None, .. }));
    }

    #[test]
    fn parses_for_and_do_until_statements() {
        let tokens =
            tokenize("PROC Main() FOR i=1 TO 3 DO DO i==+1 UNTIL i=3 OD OD RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };

        let Stmt::For { body, .. } = &routine.body[0] else {
            panic!("expected for");
        };
        assert!(matches!(body[0], Stmt::DoUntil { .. }));
    }

    #[test]
    fn stops_routine_body_at_next_routine() {
        let tokens = tokenize("PROC One() x=1 PROC Two() y=2 RETURN").unwrap();
        let program = parse(&tokens).unwrap();

        assert_eq!(program.modules[0].items.len(), 2);
        let Item::Routine(first) = &program.modules[0].items[0] else {
            panic!("expected first routine");
        };
        let Item::Routine(second) = &program.modules[0].items[1] else {
            panic!("expected second routine");
        };

        assert_eq!(first.body.len(), 1);
        assert_eq!(second.body.len(), 2);
    }

    #[test]
    fn parses_type_and_record_declarations() {
        let tokens =
            tokenize("TYPE Pair=[BYTE left, right CARD value] RECORD Header=[BYTE tag]").unwrap();
        let program = parse(&tokens).unwrap();
        assert_eq!(program.modules[0].items.len(), 2);
        assert!(matches!(
            program.modules[0].items[0],
            Item::Declaration(Decl::Type(_))
        ));
        assert!(matches!(
            program.modules[0].items[1],
            Item::Declaration(Decl::Record(_))
        ));
    }

    #[test]
    fn stops_array_initializer_before_next_local_declaration() {
        let tokens = tokenize("PROC fuji() BYTE ARRAY data=[1] CARD x color=1 RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };

        assert_eq!(routine.locals.len(), 2);
        let Decl::Var(second) = &routine.locals[1] else {
            panic!("expected var declaration");
        };
        assert_eq!(second.entries[0].name, "x");
    }

    #[test]
    fn stops_local_declarations_before_assignment_statements() {
        let tokens = tokenize(
            "BYTE FUNC GCheck(BYTE bN,x,y,bI,bD)\nBYTE bR,bK,bC\nbR=bD\nbC=bD\nRETURN(bR)",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };

        assert_eq!(routine.locals.len(), 1);
        assert!(!routine.body.is_empty());
    }

    #[test]
    fn parses_named_pointer_local_declaration_after_trailing_comma() {
        let tokens = tokenize(
            "TYPE BLOCK=[CARD size,next]\nCARD FUNC Alloc(CARD nBytes)\nBLOCK POINTER last, current,\ntarget\nlast=target\nRETURN(target)",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected routine");
        };
        let Decl::Var(local) = &routine.locals[0] else {
            panic!("expected local declaration");
        };

        assert_eq!(routine.locals.len(), 1);
        assert_eq!(local.entries.len(), 3);
        assert_eq!(local.entries[2].name, "target");
        assert!(matches!(routine.body[0], Stmt::Assign { .. }));
    }

    #[test]
    fn parses_fundamental_local_declaration_before_two_identifier_statement() {
        let tokens =
            tokenize("PROC Circle() INT Phi,Phiy,Phixy,\nx1,y1\nPhi=0\nx1=y1\nRETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[0] else {
            panic!("expected routine");
        };
        let Decl::Var(local) = &routine.locals[0] else {
            panic!("expected local declaration");
        };

        assert_eq!(routine.locals.len(), 1);
        assert_eq!(local.entries.len(), 5);
        assert_eq!(local.entries[3].name, "x1");
        assert!(matches!(routine.body[0], Stmt::Assign { .. }));
    }

    #[test]
    fn parses_named_value_local_declaration_before_two_identifier_statement() {
        let tokens = tokenize(
            "TYPE REAL=[CARD r1,r2,r3]\nPROC Demo()\nREAL x,y,z\nGraphics(1)\nz.r1=3\nRETURN",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected routine");
        };
        let Decl::Var(local) = &routine.locals[0] else {
            panic!("expected local declaration");
        };

        assert_eq!(routine.locals.len(), 1);
        assert_eq!(local.entries.len(), 3);
        assert_eq!(local.entries[2].name, "z");
        assert!(matches!(routine.body[0], Stmt::Call { .. }));
        assert!(matches!(routine.body[1], Stmt::Assign { .. }));
    }

    #[test]
    fn parses_adjacent_machine_define_statements_after_locals() {
        let tokens = tokenize(
            "DEFINE PushAXY=\"[$48]\", PullYXA=\"[$68]\", SaveTemps=\"[$A2]\", GetTemps=\"[$A0]\"\n\
             PROC ScrollColors()\n\
             BYTE temp,i\n\
             PushAXY\n\
             SaveTemps\n\
             temp=1\n\
             Timer2=2\n\
             GetTemps\n\
             PullYXA\n\
             RETURN",
        )
        .unwrap();
        let program = parse(&tokens).unwrap();
        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected routine");
        };

        assert_eq!(routine.locals.len(), 1);
        assert!(matches!(routine.body[0], Stmt::Call { .. }));
        assert!(matches!(routine.body[1], Stmt::Call { .. }));
        assert!(matches!(routine.body[4], Stmt::Call { .. }));
        assert!(matches!(routine.body[5], Stmt::Call { .. }));
        assert!(matches!(routine.body[6], Stmt::Return { .. }));
    }
}
