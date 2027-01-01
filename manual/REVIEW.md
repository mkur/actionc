# Manual review: preview edition, 2026-12-31

This review covers the 74-page preview build of *Modern Action! Programmer's
Manual* stamped `F797E49317E7` (built from `f797e493` on `docs/manual`). It is
not a book source and is not listed in [book.yaml](book.yaml).

Page, chapter and listing numbers refer to that build. The current
[Chapter 17](chapters/17-generics.md#choosing-a-capacity) also covers
generic routines and constant parameters, which became available after
the version reviewed here.

## Summary

The written chapters are strong. They pose concrete game problems, open with a
complete listing and its output, and end with a "Try it" exercise. Every
listing output and "Try it" prediction was checked by hand and found correct.
The listings are also verified by `tools/vm-runtime-tests/tests/manual_core.rs`
in both modes and runtimes.

The structure is weaker. There are forward references, topics are spread across
several chapters, and the tutorial format competes with the promise that
Part II is a reference. About a third of the planned book is still
placeholders.

## Structure

### Placeholders and duplicates

- Part IV contains only Chapter 26. Chapters 20–25, Parts V–VI and Appendices
  B, C, D and G–J are one-paragraph stubs. Contents jumps from 19 to 26 and lists
  Parts V and VI on the same page. Appendix B refers to a precedence table that
  it does not contain. Either fill these in or label them clearly as planned.
- Appendix F appears twice: a stub "F. Differences from Action! 3.6" (p. 72),
  then the real "Appendix F. Reading Action! 3.6 programs" (p. 73). The real one
  comes after the G–J stubs and has a different title.

### Front matter

The Reader's Guide and Part I both teach "hello world". Chapters 1–3 fit on one
page. Merge them into a single "Getting started" chapter.

### Chapter 4 covers too much

[04-structure.md](chapters/04-structure.md) covers modules and `USE`, the entry
point, constants and variables, names and punctuation, line rules, literals and
escapes, character codes, and a keyword table. Split it into program structure
and lexical elements, or move the lexical half to an appendix.

### Forward references

Part II says you can follow the examples in order, but some listings use
features that are taught later:

| Listing | Uses | Taught in |
|---|---|---|
| 5–2 (scope) | `FOR`, `BEGIN`/`END` | Ch. 7 |
| 6–3 (guard a division) | `IF`, `PROC` with parameters | Ch. 7, Ch. 8 |
| Ch. 8 "Calling through a pointer" | `FUNC POINTER`, `@` | Ch. 10 |
| 9–4 (sine wave) | `DATA`, array view via `@sine`, `STEP -1` | Ch. 26 (purpose of `DATA`), Ch. 10 (`@`) |

### Topics spread across chapters

- Modules appear in Ch. 4, 12 and 18. The `USE` / `USE … AS` / `USE ALL FROM`
  table is printed in both Ch. 12 and Ch. 18.
- Routine pointers are covered in Ch. 8 prose and again in Listing 10–2.
- `?`/`ON` error handling is taught at the end of Ch. 16, continued in Ch. 17,
  and its rules live in Appendix E. Its main use is `Result<T,E>`-style variants,
  so it should be its own chapter after generics. Move the Appendix E rules into
  that chapter.
- Byte views appear twice: aliasing in Listing 5–3 and unions in Listing 15–1.
  Neither chapter explains when to choose one over the other.

### Tutorial versus reference

Part II says "Use these chapters to look up a rule", but the rules are mixed
into the narrative. For example, the full `FOR` semantics are split across two
pages of Ch. 7 and Appendix F. Add a short syntax-and-rules box at the end of
each chapter.

### Chapter 12 lacks a clear theme

Listing 12–1 is just `CONST`/`LET` and does not show files or directives.
Listing 12–2 then switches to the legacy style (`DEFINE`, bare `MODULE`,
`INCLUDE`) after eight chapters of modern style. Present it as the traditional
way to split a program, with Ch. 18 as the modern way. Alternatively, move
`ORG`/`SET` to the Atari chapters and `INCLUDE`/`DEFINE` to a legacy section.

### Part III mixes themes

Ch. 13 (real and fixed-point numbers) and Ch. 14 (rectangular arrays) extend
Part II topics. Ch. 14 follows naturally from Ch. 9 and Ch. 13 from Ch. 5–6.
Part III could then cover only unions, variants, generics, error handling,
modules and interfaces.

### Chapter 26 contains Part IV material

The CIO and hardware-register sections belong in the planned Ch. 24 and Ch. 25.
Chapter 26 should keep code blocks, `ASM` and the calling convention.

### Suggested order

| # | Chapter |
|---|---|
| 0 | Getting started |
| 4 | Program structure |
| 5 | Lexical elements |
| 6 | Variables and integer types |
| 7 | Expressions, with no `IF` or `PROC` in its examples |
| 8 | Control flow |
| 9 | Routines |
| 10 | Arrays and strings |
| 11 | Rectangular arrays |
| 12 | Pointers, including routine pointers |
| 13 | Records and enums |
| 14 | Real and fixed-point numbers |
| 15 | Traditional source files and directives |

Part III would then contain unions, variants, generics, a new error-handling
chapter, modules and interfaces. Each chapter would end with a rules box.

## Examples

### What works

Several examples come back in later chapters, where the new feature replaces
the old approach:

- Listing 10–3 (flag plus out-pointer) becomes Listing 17–1 (`Option<CARD>`).
- Listing 9–1's array becomes the bowling table in Listing 14–1.
- The Ch. 12 score printer becomes a module in Ch. 18.
- Listing 4–3's digit test becomes `Decode` in Ch. 16.

### Listings that illustrate their feature well

- **4–3, three ways to write a seven:** separates characters, numbers and
  strings at a glance.
- **5–1, marbles:** the "Try it" calls `InputB` twice and gains two marbles,
  showing why `LET` evaluates once.
- **6–1, two ways to add one, with Figure 6–1:** shows where a widening
  conversion has to go.
- **6–3, guard a division:** a natural reason for short-circuit `AND`.
- **8–2 and 8–3's "Try it":** the `OWN` counter and `GUESSES 8` show local
  storage that survives between calls.
- **9–3, initials:** builds a length-prefixed string by hand and shows the
  capacity boundary.
- **11–3 with Figure 11–1:** a bridge from the old byte table to records.
- **13–3, fraction of a pixel:** good motivation for fixed-point numbers.
- **16–2 and 16–3:** literal patterns, guards, `_`, unreachable arms and nested
  patterns.
- **17–4 with its step-by-step table:** shows `?` passing a failure up through
  `Score` to `Show`.
- **26–1 and 26–2:** the same instruction written three ways, and the bytes
  arriving in A, X, Y and `$A3`.

### Listings that illustrate their feature weakly

| Listing | Problem | Suggestion |
|---|---|---|
| 7–1, extra ship (`IF` as a value) | `IF score>=500 THEN 1 ELSE 0 FI` is redundant after Ch. 6 shows that a comparison already gives 0 or 1. The `ELSEIF` arms never run, and the output is only `3`. | Choose between meaningfully different values. Use input that reaches the `ELSEIF` arms. |
| 7–2, classify a hit (first `CASE`) | Starts with guards and overlapping ranges. The statement form appears only in prose. | Start with a plain `CASE` statement and add guards afterwards. |
| 7–3, free slot | The `DO…UNTIL` countdown is unrelated to the slot search and is the wrap-to-255 pattern that the text then warns against. | Use the natural `DO…UNTIL` case: ask until the input is valid. |
| `FOR` | Has no listing of its own. | Add one. |
| Ch. 7 "Leaving an arm empty" | Requires three prose edits to Listing 7–4. | Print the result as a full listing. |
| 9–4, sine wave | Uses `DATA`, then says a `BYTE ARRAY` would do. | Use a `BYTE ARRAY` here. Introduce `DATA` in 26–3, where mixing bytes and addresses gives it a purpose. |
| 10–2, scoring rule | Repeats Ch. 8. | Keep one version. |
| 11–2, advance a game (enums) | Prints `0` and `1`, turning named states back into numbers. | Print the state names with `CASE`. |
| 12–1, print the last index | Does not illustrate files or directives. | Replace it with a listing that does. |
| 15–2, keep the color (union) | Stores a color in byte 2 of an array member. That is a record's job, as the chapter itself says. | Use a byte block that is also read as typed fields, or a register pair read whole and by byte. |
| 17–2, history (generic record) | Only shows that `SIZEOF` differs between instantiations. Generic routines do not exist. | State that limitation. Show a type reused across several functions, such as `Option` or `Result`. |
| 17–3, nested `Result<Option<CARD>,BYTE>` | The full type is written out six times. | Show a shorter way to write it, if the language allows, or use a smaller example. |
| 16–4, grid | Introduces `?`, `ON`, a `BEGIN` block as handler and early return together. | Introduce them in stages in a dedicated error-handling chapter. |

### Across the book

- Inputs are mostly hard-coded. That suits automated checks, but only Listings
  3–1 and 5–1 interact with the player.
- Several listings show three or four features at once. Lead with the one new
  feature and add the rest in "Try it" or a second listing.

## Content and editorial issues

### Compiler behavior stated in tutorial prose

- p. 39: "In optimized mode a real conversion inside the call to `SYS.PrintCE`
  can print the wrong number." Fix the compiler, or move the note to Appendix H.
- p. 56: the instruction "Keep the `./`… A bare `main.act` can give a missing
  module error" describes a usability bug as if it were a rule.
- pp. 19 and 74: `FOR` limits "can" be read again, and "the optimized compiler
  can save an indexed limit". State one language rule.

### References that work only online

Text such as "the selection guide", "the price example", "the rainbow
program", "the Koala loader", "the matching guide" and "the tile program" works
only as a hyperlink. The book has 79 external links to commit-pinned GitHub blob
URLs. They are unusable in print, require `mkur/actionc` to be public, and one
points into `surveys/`. Add page numbers or titles for print.

### Errors

- p. 63: the text says "`lda #40` loads… `lda ticks` reads memory", but Listing
  26–1 uses `inc ticks` and contains no `lda`.
- Listings 16–4 and 17–4 print the test marker `; MIR6502`.
- p. 74: "the note on page 63" means the cartridge manual's page, but this
  book's page 63 is Chapter 26.
- p. 61: passing `ELEMENTS(scores)` also clears the low byte of the second
  score, changing 750 to 512. Explaining that would teach more than saying only
  that the last score is untouched.
- p. 62: "Continue with / 26 / Machine code…" breaks across lines.
- p. 3: "the program from the cover" does not work in HTML.

### Inconsistencies

- Constant names use `POINTS`/`WIN`, `Elapsed` and `Players`/`Rounds`.
- Pointer fields are written as both `who.score` and `w^.samples`.
- `SCompare` lacks the `SYS.` prefix.
- Parameter lists sometimes use commas between groups and sometimes do not.
- The voice switches between "you" and "we".
- 65816 `CSTRING`/`c"…"` details appear in an Atari-only book (Ch. 9,
  Appendix A).
- Ch. 12 shows `DEFINE STRING="CHAR ARRAY"`, while Appendix A lists `STRING` as a
  built-in name.

### Untested claims in the text

Specific build facts such as "`EE 11 30`", "`ticks` at `$3011`" and "17 bytes
for `--wait-for-key`" (p. 63) are not checked by the manual test. Either check
them or make them less specific.

### Smaller points

- Ch. 2 assumes the reader has the repository and a Rust toolchain. Readers of
  the manual probably need a binary download.

## Example plan

This plan applies the shared arcade setting from
[README.md](README.md#example-setting) to each existing listing.

- **Keep** means the listing already fits. A label of "keep (rename)" means
  rename identifiers only.
- **Re-theme** means keep the feature and structure but move the example into
  the shared game.
- **Rewrite** means the example illustrates its feature poorly.
- **Neutral** means use a technical, non-game example.
- **New** means add a listing that does not exist yet.

### Part I and Chapter 4

| Listing | Action | Notes |
|---|---|---|
| Hello, 3–1, 4–1 | Keep | These come before the setting is introduced. |
| 4–2, score the first hit | Keep | Introduces `score` and `POINTS`. |
| 4–3, three ways to write a seven | Keep | Its digit test returns in Ch. 16. |

### Chapters 5 and 6

| Listing | Action | Notes |
|---|---|---|
| 5–1, marbles | Re-theme | Players 1 and 2 trade points by one entered amount. Keep the "Try it" that calls `InputB` twice. |
| 5–2, scope | Keep | Remove the forward reference to `FOR`, or move the listing after Ch. 7. |
| 5–3, two halves of a score | Keep | |
| 6–1, two ways to add one | Keep | The score passing 65,535 is an optional on-theme framing. |
| 6–2, seven pixels left | Keep | |
| 6–3, medals | Keep | Remove its forward references to `IF` and `PROC`. |

### Chapter 7

| Listing | Action | Notes |
|---|---|---|
| 7–1, extra ship | Rewrite | Use `IF score>=1000 THEN 2 ELSEIF score>=500 THEN 1 ELSE 0 FI`. Choose a score that reaches the `ELSEIF` arm. |
| 7–2, classify a hit | Rewrite | Start with a plain `CASE` statement for damage by enemy kind. Add the guard in a second step. |
| 7–3, free slot | Re-theme | Keep the `WHILE`/`EXIT` half for enemy slots. Drop the countdown. |
| New, `DO…UNTIL` | New | Ask for a starting wave from 1 to 3 until the input is valid. Use an `input` fence. |
| New, `FOR` | New | Use a "3 2 1 GO" countdown with `STEP -1`, then draw remaining lives. |
| 7–4, guessing game | Keep | Frame it as a bonus round. |
| "Leaving an arm empty" | Rewrite | Print the edited program as a full listing. |

### Chapters 8 and 9

| Listing | Action | Notes |
|---|---|---|
| 8–1, award | Keep | |
| 8–2, number the rounds | Keep (rename) | Rename `NextRound` to `NextWave`. |
| 8–3, play two rounds | Keep | Bonus round. Move the routine-pointer prose to Ch. 10. |
| 9–1, total four rounds | Keep | Hits per wave. |
| 9–2, edit a copy | Re-theme | Edit high-score initials instead of `CAT`. |
| 9–3, initials | Keep | |
| 9–4, sine wave | Re-theme | Make it an enemy's swoop path in a `BYTE ARRAY`. Introduce `DATA` in 26–3. |

### Chapters 10–12

| Listing | Action | Notes |
|---|---|---|
| 10–1, change the middle word | Keep | |
| 10–2, scoring rule | Keep | Make it the only routine-pointer example, with difficulty-dependent scoring. |
| 10–3, find a score | Keep | Listing 17–1 reworks it. |
| 11–1, checkpoint | Keep | |
| 11–2, advance a game | Rewrite | Use the full `Phase` enum and print state names with `CASE`. |
| 11–3, tie-break | Keep | |
| 12–1, print the last index | Rewrite | Use `ORG $4000` to leave room for a screen buffer, or show `INCLUDE`. |
| 12–2, shared score printer | Keep | Present it as the traditional way to split a program. |

### Chapters 13 and 14

| Listing | Action | Notes |
|---|---|---|
| 13–1, lap time | Re-theme | Average score over three games, with `REAL`. |
| 13–2, round the time | Re-theme | Round the average for the scoreboard. |
| 13–3, ball | Keep (rename) | Use a ship or shot moving 1.5 pixels per frame. |
| 14–1, bowling | Re-theme | Count enemies left per row of the playfield map. |
| 14–2, best throw | Re-theme | Pass one row to find the first enemy in it. |
| 14–3, scorecard | Re-theme | Use a high-score entry with an embedded `CHAR ARRAY initials(4)`. |

### Chapters 15 and 16

| Listing | Action | Notes |
|---|---|---|
| 15–1, score bytes | Keep | Saved data. |
| 15–2, score and color | Neutral | Use a register pair read whole and by byte, or a header read as bytes and fields. |
| 16–1, pen | Re-theme | `Event` with `NONE`, `KEY`, `MOVE` and `FIRE` moves the ship. |
| 16–2, keystrokes | Re-theme | Space pauses, a digit chooses a wave, and any other key shows help. |
| 16–3, recorded move | Re-theme | Attract-mode playback of recorded input. |
| 16–4, grid | Move | Move it to a new error-handling chapter. Use two digit keys for the start position. |

### Chapters 17–19

| Listing | Action | Notes |
|---|---|---|
| 17–1, optional index | Keep | |
| 17–2, history | Rewrite | Reuse one generic type across several functions, such as `Option<BYTE>` for a free slot and `Option<CARD>` for a score. State that routines are not generic. |
| 17–3, nested result | Rewrite | Load the high-score table with less type repetition. |
| 17–4, read a score | Keep | Saved data. Move it to the error-handling chapter. |
| 18–1, 18–2 | Keep | |
| 19–1, 19–2, 19–3 | Keep | |

### Chapter 26 and the appendices

| Listing | Action | Notes |
|---|---|---|
| 26–1, 26–2 | Neutral | Already neutral. |
| 26–3, addresses in DATA | Keep | It shares the swoop table from 9–4 and introduces `DATA`. |
| Appendix E CIO fragment | Keep | |
