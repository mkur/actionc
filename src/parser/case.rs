use super::*;

pub(super) fn contextual(tokens: &[Token], pos: usize, word: &str) -> bool {
    matches!(tokens.get(pos).map(|t| &t.kind), Some(TokenKind::Ident(name)) if name.eq_ignore_ascii_case(word))
}

// A '[' after a complete statement starts a machine block. Array
// assignments use parentheses, just like calls.
fn name_continues(tokens: &[Token], pos: usize) -> bool {
    matches!(
        tokens.get(pos + 1).map(|t| &t.kind),
        Some(
            TokenKind::LParen
                | TokenKind::Dot
                | TokenKind::Caret
                | TokenKind::Assign
                | TokenKind::CompoundAssign(_)
        )
    )
}

/// Look only as far as the selector delimiter. Skip grouped operands and IF
/// values, and stop at adjacent statements, including the calls Case(1) Of().
pub(super) fn case_of(tokens: &[Token], start: usize) -> Option<usize> {
    if !contextual(tokens, start, "CASE")
        || matches!(
            tokens.get(start + 1)?.kind,
            TokenKind::Assign | TokenKind::CompoundAssign(_) | TokenKind::Dot | TokenKind::Caret
        )
    {
        return None;
    }
    if contextual(tokens, start + 1, "OF") && contextual(tokens, start + 2, "WHEN") {
        // Keep the diagnostic for a missing selector local to this CASE.
        return Some(start + 1);
    }
    let mut groups = 0usize;
    let mut ifs = 0usize;
    let mut head_end = 0;
    for i in start + 1..tokens.len() {
        if i < head_end { continue; }
        if let Some(end) = generics::routine_head_end(tokens, i) {
            head_end = end;
            continue;
        }
        let kind = &tokens[i].kind;
        match kind {
            TokenKind::Eof
            | TokenKind::Colon
            | TokenKind::Keyword(
                Keyword::Proc | Keyword::Func | Keyword::Return | Keyword::Module,
            ) => return None,
            TokenKind::LParen | TokenKind::LBracket => groups += 1,
            TokenKind::RParen | TokenKind::RBracket => groups = groups.checked_sub(1)?,
            _ if groups != 0 => continue,
            TokenKind::Keyword(Keyword::If) => ifs += 1,
            TokenKind::Keyword(Keyword::Fi) => ifs = ifs.checked_sub(1)?,
            _ if ifs != 0 => continue,
            TokenKind::Keyword(
                Keyword::Then
                | Keyword::Else
                | Keyword::ElseIf
                | Keyword::Do
                | Keyword::Od
                | Keyword::Until,
            )
            | TokenKind::Comma => return None,
            TokenKind::Ident(_) if i > start + 1 && token_can_end_expr(&tokens[i - 1]) => {
                return (contextual(tokens, i, "OF") && !name_continues(tokens, i)).then_some(i);
            }
            _ => {}
        }
    }
    None
}

pub(super) struct CaseHeader {
    pub next: usize,
    pub labels: Vec<CaseLabel>,
    pub guard: Option<Expr>,
}

/// Find the first guard or THEN outside a constructor or grouped label.
/// Leave enclosing delimiters and the next routine intact on missing THEN.
fn pattern_end(tokens: &[Token], start: usize) -> usize {
    let mut depth = 0usize;
    let mut head_end = 0;
    for i in start + 1..tokens.len() {
        if i < head_end { continue; }
        if let Some(end) = generics::routine_head_end(tokens, i) {
            head_end = end;
            continue;
        }
        match tokens[i].kind {
            TokenKind::Eof
            | TokenKind::Colon
            | TokenKind::Keyword(
                Keyword::Proc | Keyword::Func | Keyword::Return | Keyword::Module,
            ) => return i,
            TokenKind::LParen | TokenKind::LBracket => depth += 1,
            TokenKind::RParen | TokenKind::RBracket if depth != 0 => depth -= 1,
            _ if depth != 0 => {}
            TokenKind::RParen
            | TokenKind::RBracket
            | TokenKind::Keyword(
                Keyword::If
                | Keyword::Then
                | Keyword::Else
                | Keyword::ElseIf
                | Keyword::Fi
                | Keyword::Od
                | Keyword::Until,
            ) => return i,
            TokenKind::Ident(_) if i > start + 1 && token_can_end_expr(&tokens[i - 1]) => return i,
            _ => {}
        }
    }
    tokens.len()
}

pub(super) fn parse_case_header(
    tokens: &[Token],
    start: usize,
    selection_depth: usize,
    diagnostics: &mut Vec<Diagnostic>,
) -> CaseHeader {
    let end = pattern_end(tokens, start);
    let guarded = matches!(
        tokens.get(end).map(|t| &t.kind),
        Some(TokenKind::Keyword(Keyword::If))
    );
    let header = &tokens[start + 1..end];
    let mut parser = Parser::new(header);
    let labels = parser.parse_case_labels(header, guarded);
    diagnostics.extend(parser.diagnostics);

    let mut next = end;
    let guard = if guarded {
        next += 1;
        let mut parser = ExprParser::new(&tokens[next..]);
        parser.selection_depth = selection_depth;
        let value = parser.parse_expr(0);
        if value.is_some() {
            next += parser.pos;
        } else {
            diagnostics.push(Diagnostic::new(
                tokens[end].span,
                "expected CASE guard condition after IF",
            ));
        }
        diagnostics.extend(parser.diagnostics);
        value
    } else {
        None
    };
    if matches!(
        tokens.get(next).map(|t| &t.kind),
        Some(TokenKind::Keyword(Keyword::Then))
    ) {
        next += 1;
    } else {
        diagnostics.push(Diagnostic::new(
            tokens[start].span,
            "expected THEN after CASE pattern or guard",
        ));
    }
    CaseHeader {
        next,
        labels,
        guard,
    }
}

impl Parser<'_> {
    pub(super) fn case_statement_of(&self, pos: usize) -> Option<usize> {
        case_of(&self.tokens, pos)
    }

    pub(super) fn is_case_end_at(&self, pos: usize) -> bool {
        self.case_depth != 0
            && self.is_contextual_at(pos, "ESAC")
            && !name_continues(&self.tokens, pos)
    }

    pub(super) fn is_case_arm_start_at(&self, pos: usize) -> bool {
        if self.case_depth == 0 || !self.is_contextual_at(pos, "WHEN") {
            return false;
        }
        if self.tokens.get(pos + 1).is_some_and(|t| t.kind == TokenKind::Dot) {
            // WHEN is contextual. A field assignment to When.x can also
            // begin with these tokens, including just before an IF.
            let end = pattern_end(&self.tokens, pos);
            return matches!(self.tokens.get(end).map(|t| &t.kind),
                Some(TokenKind::Keyword(Keyword::Then | Keyword::If)))
                && !self.tokens[pos + 2..end].iter().any(|t|
                    matches!(t.kind, TokenKind::Assign | TokenKind::CompoundAssign(_)));
        }
        if self
            .tokens
            .get(pos + 1)
            .is_some_and(|t| t.kind == TokenKind::LParen)
        {
            // An empty argument list can only be a call, even before an IF.
            if self
                .tokens
                .get(pos + 2)
                .is_some_and(|t| t.kind == TokenKind::RParen)
            {
                return false;
            }
            // When(1) is a call unless the pattern leads into a header.
            let end = pattern_end(&self.tokens, pos);
            return matches!(
                self.tokens.get(end).map(|t| &t.kind),
                Some(TokenKind::Keyword(Keyword::Then | Keyword::If))
            );
        }
        !name_continues(&self.tokens, pos)
    }

    pub(super) fn parse_case_statement(&mut self, of: usize) -> Stmt {
        let start = self.peek().span.start;
        let selector = self.build_value_from_tokens(self.tokens[self.pos + 1..of].to_vec());
        if matches!(selector.kind, ExprKind::Missing | ExprKind::Raw) {
            self.diagnostics.push(Diagnostic::new(
                selector.span,
                "expected CASE selector before OF",
            ));
        }
        self.pos = of + 1;
        self.case_depth += 1;
        let mut arms = Vec::new();
        let mut saw_else = false;
        let mut when_count = 0;
        while !self.at_eof() && !self.is_case_end_at(self.pos) {
            let arm_start = self.peek().span.start;
            let mut guard = None;
            let labels = if self.is_case_arm_start_at(self.pos) {
                if saw_else {
                    self.diagnostics.push(Diagnostic::new(
                        self.peek().span,
                        "WHEN cannot follow CASE ELSE",
                    ));
                }
                when_count += 1;
                let mut header =
                    parse_case_header(&self.tokens, self.pos, 0, &mut self.diagnostics);
                for label in &mut header.labels {
                    self.number_value_scopes(&mut label.low);
                    if let Some(high) = &mut label.high {
                        self.number_value_scopes(high);
                    }
                }
                if let Some(value) = &mut header.guard {
                    self.number_value_scopes(value);
                }
                guard = header.guard;
                self.pos = header.next;
                Some(header.labels)
            } else if self.check_keyword(Keyword::Else) {
                if saw_else {
                    self.diagnostics
                        .push(Diagnostic::new(self.peek().span, "duplicate CASE ELSE"));
                }
                self.bump();
                saw_else = true;
                None
            } else {
                self.diagnostics.push(Diagnostic::new(
                    self.peek().span,
                    "expected WHEN, ELSE, or ESAC in CASE",
                ));
                // Do not consume the next routine or an enclosing construct's end.
                if self.is_routine_boundary() || self.is_structural_statement_terminator() {
                    break;
                }
                self.bump();
                continue;
            };
            let body = self.parse_statement_list_until(&[Keyword::Else]);
            let syntax_id = LexicalBlockSyntaxId(self.next_lexical_block_syntax_id);
            self.next_lexical_block_syntax_id += 1;
            arms.push(CaseArm {
                syntax_id,
                labels,
                guard,
                body,
                span: Span::new(arm_start, self.previous_end()),
            });
        }
        if self.is_case_end_at(self.pos) {
            self.bump();
        } else {
            self.diagnostics.push(Diagnostic::new(
                self.peek().span,
                "expected ESAC to close CASE",
            ));
        }
        self.case_depth -= 1;
        if when_count == 0 {
            self.diagnostics.push(Diagnostic::new(
                Span::new(start, self.previous_end()),
                "CASE requires at least one WHEN arm",
            ));
        }
        Stmt::Case {
            selector,
            arms,
            span: Span::new(start, self.previous_end()),
        }
    }

    pub(super) fn parse_case_labels(&mut self, tokens: &[Token], guarded: bool) -> Vec<CaseLabel> {
        let mut nesting = 0usize;
        for token in tokens {
            match token.kind {
                TokenKind::LParen => nesting += 1,
                TokenKind::RParen => nesting = nesting.saturating_sub(1),
                _ => {}
            }
            if nesting > 64 {
                self.diagnostics.push(Diagnostic::new(
                    token.span,
                    "CASE pattern nesting exceeds 64 levels",
                ));
                return Vec::new();
            }
        }
        let mut labels = Vec::new();
        let mut start = 0;
        let mut depth = 0usize;
        let mut generic_end = 0usize;
        for index in 0..=tokens.len() {
            if index < generic_end {
                continue;
            }
            if let Some(end) = super::generics::generic_head_end(tokens, index) {
                generic_end = end;
                continue;
            }
            if index < tokens.len() {
                match tokens[index].kind {
                    TokenKind::LParen | TokenKind::LBracket => depth += 1,
                    TokenKind::RParen | TokenKind::RBracket => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
            if index == tokens.len()
                || (depth == 0 && matches!(tokens[index].kind, TokenKind::Comma))
            {
                let part = &tokens[start..index];
                let mut depth = 0usize;
                let mut range = None;
                for (i, token) in part.iter().enumerate() {
                    match token.kind {
                        TokenKind::LParen | TokenKind::LBracket => depth += 1,
                        TokenKind::RParen | TokenKind::RBracket => depth = depth.saturating_sub(1),
                        TokenKind::Keyword(Keyword::To) if depth == 0 => range = Some(i),
                        _ => {}
                    }
                }
                if matches!(part, [Token { kind: TokenKind::Ident(name), .. }] if name == "_")
                    && !guarded
                {
                    self.diagnostics.push(Diagnostic::new(
                        part[0].span,
                        "bare CASE wildcards are not supported; use ELSE or WHEN _ IF condition THEN",
                    ));
                }
                let low =
                    self.build_value_from_tokens(part[..range.unwrap_or(part.len())].to_vec());
                let high = range.map(|i| self.build_value_from_tokens(part[i + 1..].to_vec()));
                let span = Span::new(
                    low.span.start,
                    high.as_ref().map_or(low.span.end, |expr| expr.span.end),
                );
                if matches!(low.kind, ExprKind::Missing | ExprKind::Raw)
                    || high
                        .as_ref()
                        .is_some_and(|expr| matches!(expr.kind, ExprKind::Missing | ExprKind::Raw))
                {
                    self.diagnostics
                        .push(Diagnostic::new(span, "expected constant CASE label"));
                }
                labels.push(CaseLabel { low, high, span });
                start = index + 1;
            }
        }
        labels
    }
}
