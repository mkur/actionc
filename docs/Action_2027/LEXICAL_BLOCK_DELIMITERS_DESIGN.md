# Can BEGIN and END share a line with their bodies?

**Keep structural `BEGIN` and `END` on lines of their own.** Both names
remain available as identifiers. A formatter must preserve those marker
lines and avoid turning an ordinary name into a marker by wrapping it.

A single whitespace-independent reading of `BEGIN … END` would change
existing programs. For inline blocks, prefer a distinct spelling.

## A change in layout can introduce memory writes

These two complete programs produce the same sequence of token kinds and
values. Both compile in modern classic and MIR6502.

```action
TYPE Begin=[BYTE field]
TYPE End=[BYTE field]
CARD a=$0600,b=$0602
PROC Main()
  BEGIN a=$4000 END b=$4100
RETURN
```

The routine starts with two local declarations. Local `a` has type `Begin`
and address `$4000`. Local `b` has type `End` and address `$4100`. They
shadow the global variables. The routine body contains only `RETURN`.

```action
TYPE Begin=[BYTE field]
TYPE End=[BYTE field]
CARD a=$0600,b=$0602
PROC Main()
  BEGIN
    a=$4000
  END
  b=$4100
RETURN
```

Here the block contains one assignment and the next statement assigns to
`b`. Both names resolve to the global CARDs. Calling `Main` stores `$4000`
at `$0600` and `$4100` at `$0602`.

| Layout | Compatibility | Optimized classic and MIR6502 |
|---|---|---|
| Joined | Two declarations | Only `RTS` in the routine |
| Separate markers | Requires the modern profile | Four byte stores followed by `RTS` |

The smaller example in the [parser tests](../../src/parser.rs) has the
same ambiguity. With `TYPE Begin=[BYTE field]` in scope, `BEGIN END` declares
a variable named `End`. Separate markers create an empty child scope.

## Why lookahead cannot settle this

The [parser](../../src/parser.rs) checks for local declarations before
statements. Both checks use `is_bare_contextual_at` to distinguish block
markers from names. Removing the line checks loses information.

- **Match the next END or consult the symbol table.** Both examples have a
  matching pair and both readings pass semantic analysis. Choosing one
  changes the other. Rejecting ambiguity breaks valid modern programs.
- **Require colons or a declaration keyword.** Colons already separate
  statements. With `DEFINE Begin="SET $E=$4000", End="SET $E=$4000"` and
  `BYTE out`, the statement `IF out THEN BEGIN:out=7:END FI` compiles in
  all three modes. The names invoke directive macros. The same macros allow
  `BEGIN BYTE x x=1 out=x END RETURN` after a routine header. Here `x` is a
  routine local.

The [CASE layout change](WHITESPACE_INDEPENDENCE_IMPLEMENTATION_PLAN.md)
can use `OF` after a selector and `THEN` after a pattern or guard. A lexical
block has no corresponding header. Its declaration list and body can both
be empty.

## If inline blocks become a requirement

One candidate is a pair of braces. The current [lexer](../../src/lexer.rs)
rejects them in statement positions, so this spelling is available for a
future extension.

```text
IF ready THEN { BYTE x x=key out=x } FI
```

Open only at a statement boundary. Allow any layout between tokens and
support empty and nested blocks. Require matching delimiters when nesting
the two spellings. Report a mismatched closer at that token and a missing
closer at the opener.

Reuse [`Stmt::LexicalBlock`](../../src/ast.rs) and the existing
[scope and storage rules](LEXICAL_BLOCKS_IMPLEMENTATION_PLAN.md#language-contract).
Keep the modern profile check in semantic analysis. No new IR form or
backend rule is needed.

This adds a second spelling and retains the line convention for existing
blocks. If the exact words `BEGIN … END` must support arbitrary layout,
reserve them only in an explicitly selected future language edition with
a migration path for identifiers.

## Evidence and regression checks

Checked at [`c836d3d4`](https://github.com/mkur/actionc/commit/c836d3d4f0b70cf628889d9fc4aadfd4b04990ed)
with LF and CRLF. The two programs above produced different syntax trees
after aligning source offsets. To inspect each routine, save the example
as `block.act` and run the following command.

```sh
cargo run --bin actionc-emit -- --profile modern --emit-semir block.act
```

SemIR and the emitted Atari load files confirmed the two readings.
Joining each of the 22 exempt marker gaps in the [fixture sweep](../../tests/nir_fixture_support/whitespace.rs)
produced a parser error every time. Those fixtures alone would miss the
silent change demonstrated above.

Before extending the syntax, add both programs as regressions for binding
and memory writes. Cover `Begin()`, `End()`, `out=End`, grouped targets,
machine blocks and the directive macros. Compare scope visibility, storage,
`RETURN`, `EXIT` and compatibility diagnostics for both spellings. Preserve
braces in literals, escapes, comments and assembler text.
