//! Change one token gap at a time, keeping source positions out of AST equality.
use actionc::{
    ast::{Item, Stmt},
    lexer::{Token, TokenKind, tokenize},
    parser::parse,
};
use std::collections::BTreeSet;
use std::path::Path;

// Only the two edges of an actual block marker are line-delimited. A name
// such as "End" used in an expression must still participate in the sweep.
fn block_markers(stmts: &[Stmt], edges: &mut BTreeSet<usize>) {
    for stmt in stmts {
        match stmt {
            Stmt::LexicalBlock { span, body, .. } => {
                edges.extend([span.start, span.end]);
                block_markers(body, edges);
            }
            Stmt::Case { arms, .. } => {
                for arm in arms {
                    block_markers(&arm.body, edges);
                }
            }
            Stmt::If {
                branches,
                else_body,
                ..
            } => {
                for branch in branches {
                    block_markers(&branch.body, edges);
                }
                block_markers(else_body, edges);
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } | Stmt::DoUntil { body, .. } => {
                block_markers(body, edges)
            }
            _ => {}
        }
    }
}

fn align_offsets(original: &[Token], edited: &mut [Token]) -> bool {
    original.len() == edited.len()
        && original.iter().zip(edited).all(|(a, b)| {
            if let (
                TokenKind::InlineAsm {
                    source_offset: old, ..
                },
                TokenKind::InlineAsm {
                    source_offset: new, ..
                },
            ) = (&a.kind, &mut b.kind)
            {
                *new = *old;
            }
            b.span = a.span;
            // Keep b.line so the parser still sees the new line breaks.
            a.kind == b.kind
        })
}

// Temporary list of layout-sensitive token gaps from the audit. Each
// remaining difference must match an exact fixture and token position.
fn known_gaps(file: &str) -> &'static [usize] {
    match file {
        "let_bindings.act" => &[46],
        "lexical_type_scopes.act" => &[24, 26, 44, 46],
        "native_entry_initialization.act" => &[113],
        _ => &[],
    }
}

fn check_layout(path: &Path, source: &str, newline: &str) -> (usize, usize) {
    let tokens = tokenize(source).unwrap();
    let expected = parse(&tokens).unwrap_or_else(|e| panic!("{} {e:?}", path.display()));
    let mut markers = BTreeSet::new();
    for item in expected.modules.iter().flat_map(|m| &m.items) {
        if let Item::Routine(routine) = item {
            block_markers(&routine.body, &mut markers);
        }
    }
    let mut known = known_gaps(path.file_name().unwrap().to_str().unwrap())
        .iter()
        .copied()
        .collect::<BTreeSet<_>>();
    let mut tested = 0;
    let mut exceptions = 0;
    for (index, pair) in tokens.windows(2).enumerate() {
        let [a, b] = pair else { unreachable!() };
        if matches!(b.kind, TokenKind::Eof) {
            break;
        }
        let gap = a.span.end..b.span.start;
        if !source[gap.clone()].chars().all(char::is_whitespace) {
            continue;
        }
        let joining = source[gap.clone()].contains('\n');
        let mut edited = source.to_owned();
        edited.replace_range(gap, if joining { " " } else { newline });
        let Ok(mut changed) = tokenize(&edited) else {
            continue;
        };
        if !align_offsets(&tokens, &mut changed) {
            continue;
        }
        if joining
            && [a, b]
                .iter()
                .any(|t| markers.contains(&t.span.start) || markers.contains(&t.span.end))
        {
            exceptions += 1;
            continue;
        }
        let result = parse(&changed);
        if known.remove(&index) {
            assert!(
                result.as_ref() != Ok(&expected),
                "{} gap {index} now passes",
                path.display()
            );
            continue;
        }
        assert!(
            result.as_ref() == Ok(&expected),
            "{} line {} gap {index} {:?} {} {:?} ({newline:?}): {}",
            path.display(),
            a.line,
            a.kind,
            if joining { "join" } else { "split" },
            b.kind,
            result
                .err()
                .map_or_else(|| "different AST".into(), |e| format!("{e:?}"))
        );
        tested += 1;
    }
    assert!(known.is_empty(), "{} stale gaps {known:?}", path.display());
    (tested, exceptions)
}

#[test]
fn whitespace_independence() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/nir");
    let paths = std::fs::read_dir(dir)
        .unwrap()
        .map(|p| p.unwrap().path())
        .filter(|p| p.extension().is_some_and(|s| s == "act"))
        .collect::<BTreeSet<_>>();
    let mut total = (0, 0);
    for path in &paths {
        let source = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
        let lf = check_layout(path, &source, "\n");
        let crlf = check_layout(path, &source.replace('\n', "\r\n"), "\r\n");
        assert_eq!(lf, crlf, "{}", path.display());
        total.0 += lf.0;
        total.1 += lf.1;
    }
    assert!(total.0 > 0);
    eprintln!(
        "{} fixtures, {} equivalent layouts, {} block delimiter gaps",
        paths.len(),
        total.0,
        total.1
    );
}
