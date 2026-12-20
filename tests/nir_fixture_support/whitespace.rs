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
        "case_dispatch.act" => &[
            27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 40, 41, 42, 43, 47, 50, 51,
        ],
        "case_expressions.act" => &[
            45, 46, 47, 48, 49, 50, 51, 52, 58, 62, 63, 64, 65, 66, 67, 68, 69, 73, 74, 93, 94, 95,
            96, 97, 98, 99, 100, 101, 114, 115, 124, 125, 126, 127, 128, 129, 133, 134, 142, 143,
            144, 145, 146, 147, 148, 149, 150, 151, 152, 155, 156, 163, 164, 165, 166, 167, 168,
            169, 170,
        ],
        "case_guards.act" => &[
            46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 61, 64, 65, 66, 67, 68, 69, 70, 71, 76, 79,
            80, 81, 86, 90, 93, 94,
        ],
        "case_ranges.act" => &[
            19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 32, 33, 34, 35, 36, 37, 40, 41, 42, 43, 44,
            45, 46, 47, 48, 49, 50, 51, 52, 53, 57, 60, 61,
        ],
        "case_variant_dynamic.act" => &[
            48, 49, 50, 51, 52, 53, 54, 55, 60, 61, 62, 63, 64, 65, 66, 67, 73, 74, 75, 76, 77, 78,
            79, 80, 81, 82, 83, 84, 87, 88, 93, 94, 95, 96,
        ],
        "case_variant_value.act" => &[30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42],
        "enum_calls.act" => &[65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 80, 86, 87],
        "enum_values.act" => &[
            94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 109, 110, 111, 112, 113,
            114, 118, 121, 122,
        ],
        "generic_types.act" => &[
            78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 92, 93, 94, 95, 96, 97, 98, 99, 100,
            101, 102, 103, 106, 107,
        ],
        "known_constructor_tags.act" => &[
            24, 25, 26, 27, 28, 29, 30, 31, 32, 36, 37, 38, 39, 40, 41, 42, 43, 44, 48, 49,
        ],
        "let_bindings.act" => &[46],
        "lexical_type_scopes.act" => &[24, 26, 44, 46],
        "native_entry_initialization.act" => &[113],
        "nested_patterns.act" => &[
            45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 65, 66, 67, 68,
            69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 84, 85, 86, 87, 88, 89, 90, 91, 92, 95, 96, 97,
            98, 99, 100, 103, 104,
        ],
        "variant_match.act" => &[
            27, 28, 29, 30, 31, 32, 33, 34, 35, 38, 39, 40, 41, 42, 43, 44, 45, 46, 49, 50,
        ],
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
