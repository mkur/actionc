# Modern Action!

**Programmer’s Manual for Atari 8-bit computers · Preview edition**

[Read the PDF](actionc-manual.pdf) for a printable book with bookmarks and
a clickable contents page. Open the [HTML edition](actionc-manual.html)
in a browser for offline reading. It includes the illustrations and fonts.
Both editions come with the compiler. You can also
[download the nightly HTML](https://github.com/mkur/actionc/releases/download/nightly/actionc-manual.html)
separately.

Start with [the greeting on the cover](guide.md). Follow the
[installation instructions](contents.md#2-installing-and-using-the-compiler)
to compile it, then [read a name from the keyboard](contents.md#3-reading-a-name-from-the-keyboard).

The [core language reference](contents.md#part-ii-the-core-language) covers
Chapters 4–12, from [using the system library](chapters/04-structure.md#calling-the-system-library)
to records and source files.
Follow the [guessing game](chapters/07-control.md#nesting-a-test-inside-a-loop)
from a single loop to [a program with three routines](chapters/08-routines.md#dividing-a-game-into-routines).
[Part III](advanced.md) covers advanced types, [generic routines](chapters/17-generics.md#choosing-a-capacity),
[error handling](chapters/18-errors.md) and modules in Chapters 13–20.
Try [moving a ship by half a pixel](chapters/13-numbers.md#keeping-a-fraction-of-a-pixel)
or [sharing a score printer between games](chapters/19-modules.md#finding-a-module-on-disk).
[Chapter 27](chapters/27-machine-code.md) introduces 6502 machine code.
[Appendix A](reference.md#a-keywords-and-identifiers) lists keywords,
built-in names and symbols with links to their use in the book.
[Appendix F](action-36.md) maps the original cartridge manual’s Part IV
to this book and explains how the language has changed.
[Appendices G–J](resources.md) cover build settings and examples. See the
remaining chapters in the [Atari programming outline](outline.md) and
[library and practical programming outline](reference.md).

## Build the preview

Use Python 3.9 or later with a virtual environment. From the repository root
on macOS or Linux, run these commands.

```sh
python3 -m venv build/manual-tools/venv
source build/manual-tools/venv/bin/activate
python -m pip install --only-binary=:all: -r manual/requirements.txt
python manual/build.py all
```

On Windows, use `py -3 -m venv build/manual-tools/venv` and activate the
environment with `.\build\manual-tools\venv\Scripts\Activate.ps1` in
PowerShell. The last two commands are the same.

The [pinned packages](requirements.txt) include Pandoc and Typst. After
installation, the build runs offline. It needs no compiler build, emulator,
font installation or separate typesetting installation.

| Command | Result |
| --- | --- |
| `python manual/build.py check` | Validate book links and render both editions in memory |
| `python manual/build.py html` | Write `build/manual/actionc-manual.html` |
| `python manual/build.py pdf` | Write `build/manual/actionc-manual.pdf` |
| `python manual/build.py all` | Validate and write both files |
| `python manual/build.py banner` | Typeset the repository banner in `build/manual/modern-action.png` |
| `python -B -m unittest discover -s manual` | Test links, fonts, embedded assets, line endings and the Chapter 6 arithmetic |

The [manual workflow](../.github/workflows/manual.yml) builds both files
for review when the manual changes. To refresh the copies in the repository,
commit the source changes first so the book links to the correct revision.
Run `python manual/build.py all`, review the results, then copy
`actionc-manual.pdf` and `actionc-manual.html` from `build/manual/` into
`manual/` and commit both together.

To refresh the [repository banner](../docs/images/modern-action.png), run
`python manual/build.py banner` and copy the PNG into `docs/images/`.
The banner and PDF cover share the same type settings and color palette.

## Design and type

The design draws on FujiNet’s [Atari 8-bit Programmer’s Guide](https://github.com/FujiNetWIFI/fujinet-manuals/releases/download/fujinet-manuals-v1.0/fujinet-programmers-guide-atari.pdf).
The [cover illustration](images/hello-world.svg) shows the
[Hello World sample](../samples/hello-world.act) and its output.
On macOS the PDF uses **Futura** for headings and **Rockwell** for body text
from `/System/Library/Fonts/Supplemental/`. Each missing family falls back
independently to the corresponding font below. Other platforms, including
the Linux preview workflow, use both fallback families.

The HTML reader prefers Futura and Rockwell on the reader’s own device.
It embeds the fallback fonts and their license notices for offline use.

| Use | Typeface and source | Included styles | License |
| --- | --- | --- | --- |
| Cover, headings and labels | [Jost*](https://github.com/indestructible-type/Jost/tree/master/fonts/otf) | Book and Black | [SIL OFL 1.1](fonts/jost/OFL.txt) |
| Body | [Arvo](https://github.com/google/fonts/tree/main/ofl/arvo) | Regular, Bold and Italic | [SIL OFL 1.1](fonts/arvo/OFL.txt) |

Code uses Typst’s built-in DejaVu Sans Mono in print and a local
monospace font in the browser.

## Add a chapter

Use the [editorial conventions](#editorial-conventions) and
[example setting](#example-setting) when writing or revising a chapter.

1. Write a UTF-8 GitHub Flavored Markdown file in [chapters](chapters/).
   Use a unique filename such as `21-memory.md`. Start with a
   level-one heading. Use level two for sections and level three for
   subsections.
2. Add the file to the ordered `sources` list in [book.yaml](book.yaml).
   Link to the chapter from the relevant part in [contents.md](contents.md),
   [advanced.md](advanced.md), [outline.md](outline.md) or [reference.md](reference.md).
   Label unwritten chapters as planned and partial chapters as previews.
   Add the chapter number to the [listing test](../tools/vm-runtime-tests/tests/manual_core.rs)
   when it contains runnable programs.
3. Link to other files with ordinary relative Markdown links. A link to a
   book source jumps to its first heading. Use a fragment such as
   [Moving bits](chapters/06-expressions.md#moving-bits) for a section. Keep images
   under [images](images/) and link relative to the source file.
4. Build both editions. Check narrow screens, table widths, line wrapping,
   print page breaks and the destination of each new link.

The publisher checks that local files exist and that fragments in book
sources name a heading. Other repository links open GitHub at the build’s
Git revision. In a source archive without Git metadata they use `main`.
Remote URLs and fragments outside the book are unchecked. The cover uses
the UTC build date. Set `SOURCE_DATE_EPOCH` to a Unix timestamp to fix it.

## Editorial conventions

Write for someone learning modern Action! on an Atari and for someone
returning to look up a rule. Address the reader as “you”. Give instructions
directly. Use the same word for the same thing throughout the book. A
routine declares **parameters** and a call supplies **arguments**. An array
has a count in **elements** and a size in **bytes**.

### Independent examples

- Start with a problem the reader can describe in a sentence or two. Teach
  one new idea in the first listing. Explain the output by following the
  values that produced it.
- Make every numbered listing runnable on its own. Include its declarations,
  imports, data and files. State any equipment, input or setup it needs.
  When revisiting a problem, keep the same inputs so readers can compare
  solutions. [Listing 10–3](chapters/10-pointers.md#returning-two-answers)
  and [Listing 17–1](chapters/17-generics.md) both search for 900 and 700.
- Use a construct before its own chapter if one sentence makes it clear.
  In [Listing 6–3](chapters/06-expressions.md#testing-two-conditions), say
  that `IF` awards a medal only when both tests pass. Link to
  [Chapter 7](chapters/07-control.md#if-as-a-statement-or-a-value) for the syntax.
  If the reader needs two new ideas to predict the result, split the example.
- End a worked example with a **Try it** block quote. Suggest one change a
  programmer might make and give a result the reader can check. If the change
  takes several edits, show the revised routine or give it a new listing.
  Check the prediction separately from the original output.

### Syntax summaries

End each language chapter with a level-two heading `## Syntax and rules`.
Use a two-column table. Pair the shortest useful form with the rule a reader
is likely to look up, as in these entries for
[loops in Chapter 7](chapters/07-control.md#testing-before-or-after-a-pass).

| Form | Rule |
| --- | --- |
| `WHILE test DO … OD` | Test before each pass. A false first test skips the body. |
| `DO … UNTIL test OD` | Run the body at least once. Stop when the test succeeds. |
| `EXIT` | Leave the innermost loop. Execution continues after its `OD`. |

Use lowercase words such as `test` for values the reader supplies and
`…` for omitted statements. Show optional clauses on separate rows when
they change the rule. Keep square brackets for literal Action! syntax.
Distinguish statement and value forms where their requirements differ.
Link to the worked section for details. Keep the table useful on paper
by including the rule itself.

### Limits and portability

State the language rule in the main text. Put a short, labelled block quote
before a listing that needs a particular build, or beside the operation
that needs care. Name the affected setting and tell the reader what to do.
Distinguish the compiler mode from the runtime.

> **Build setting.** On Atari, `?` and `ON` require MIR6502. With the
> classic backend, use `CASE` to examine the result.

> **Portability.** Use a nonzero constant `STEP` in a `FOR` loop.
> If the player chooses the step at run time, use `WHILE`.

Use **Compiler limitation** for a confirmed defect. Give the affected
mode or runtime, the symptom and a working alternative. Keep the workaround
beside the example and link to the detailed note in Appendix H when available.
If behavior differs between backends,
give portable advice and leave unsettled behavior out of the rules table.
Describe exact addresses and instruction sequences as observations from a
specified build.

### Names and notation

| Use | Convention | Examples |
| --- | --- | --- |
| Keywords, built-in types and constants | Uppercase | `PROC`, `CARD`, `POINTS` |
| Modules, import aliases, enum members and variant alternatives | Uppercase | `GAME.SCORE`, `IO`, `GAME_OVER`, `MOVE` |
| Declared types and routines | PascalCase | `Player`, `ShowScore` |
| Variables, parameters, fields and `LET` bindings | Lower camel case | `lives`, `highScore`, `last` |

- From Chapter 4, give each modern program a named module. Write `USE SYS`
  in each file that calls the system library. Qualify calls in prose and
  listings, including `SYS.SCompare`. Keep original spellings when quoting
  an interface or explaining traditional code.
- In a header, separate parameter groups with a space and names within a
  group with a comma, as in `Award(CARD base BYTE targets,rate)`. Separate
  all arguments in a call with commas, as in `Award(total,4,25)`.
- Prefer `who.score` for a field reached through a record pointer. Use
  explicit `^` when teaching dereferencing or when the expression needs it.
- Use two spaces per indentation level. In a `CASE`, indent `WHEN` and
  `ELSE` one level and their multiline bodies one more. Align `ESAC`
  with the start of the line containing `CASE`.

## Writing and layout

- Follow each complete `action` fence with a blank line and an `output` fence
  containing the exact printed lines. Leave the entry procedure’s final
  `RETURN` on its own line. Use `text` for fragments and `sh` for commands.
- For a program in several files, keep them together in one `action` fence.
  Start each file with a comment such as `; File game/score.act`.
  Put `; File main.act` last. The VM test creates the directories and
  compiles this root file. See [Chapter 19](chapters/19-modules.md).
- For a conversation, follow the prompt’s `output` fence with an `input`
  fence and another `output` fence, separated by blank lines. Each input
  line includes a press of RETURN. The VM queues the typed lines on channel
  zero before it starts the program. See [Listing 3–1](contents.md#3-reading-a-name-from-the-keyboard).
- Give a numbered listing a level-three heading such as
  `### **Listing 6–1.** Two ways to add one` immediately before the fence.
  Number listings and figures separately within each chapter. Give diagrams
  descriptive alt text and a caption starting with `**Figure 6–1.**`.
  [Chapter 6](chapters/06-expressions.md) shows both conventions.
- Use tables for lookup and block quotes for brief cautions. Keep color
  optional for understanding the text. Use headings and links for navigation.
- Write links that readers can follow in print. Include the chapter or
  listing number for material in the book and a title or repository path
  for outside material. Identify the edition when citing another manual’s
  page numbers.
- Change shared book metadata in [book.yaml](book.yaml). The
  [print template](templates/print.typ) and [HTML template](templates/reader.html)
  with its [stylesheet](templates/reader.css) control presentation.
  Review the section labels in the template’s `new-page` list when headings
  change. Inspect both the Mac and portable layouts as chapters grow.

## Example setting

Use one small, unnamed, single-screen arcade game as the usual setting.
Reuse its vocabulary and give each example its own starting state. Leave
out plot and characters. Choose a simpler setting when it makes the lesson
clearer. In [Twenty marbles](chapters/05-variables.md), readers can spot
two extra marbles immediately. Keep machine code and porting examples
technical.

| Game element | Vocabulary |
| --- | --- |
| Scoring | `score`, `POINTS` per target, `best` or high score, `lives`, `wave` |
| Player | `TYPE Player=[BYTE x CARD score]` and fields added as needed |
| Game phase | `TYPE Phase=ENUM [TITLE PLAYING PAUSED GAME_OVER]` |
| Enemies | A fixed table of `slots`, where an empty slot holds 0 |
| High-score table | A `CARD` score and three initials in `CHAR ARRAY initials(4)`, including the length byte |
| Input | `MOVE`, `FIRE`, `KEY` and `NONE` events |
| Playfield | A rectangular map of rows and columns |
| Motion | Positions and speeds in Q8.8 |
| Saved data | Two bytes per score, low byte first. The score 900 is stored as `$84 $03`. |

When a different file format puts the high byte first, say so before
the first read, as in [Listing 18–4](chapters/18-errors.md#returning-early-on-a-failed-read).

## Listing tests

The [listing test](../tools/vm-runtime-tests/tests/manual_core.rs) runs
the reader’s guide, Parts I–III and Chapter 27 in the Atari VM.
It compiles `action` fences with `--wait-for-key` in optimized classic and
MIR6502 modes, each with cartridge and standalone services.
[Chapter 18](chapters/18-errors.md) uses checked results throughout.
Its programs run with MIR6502 and both runtimes. In a chapter with mixed
requirements, mark individual MIR6502 listings with `action mir6502` on
the opening fence, as in [Listing 17–5](chapters/17-generics.md#choosing-a-capacity).
Explain the requirement in a **Build setting** note for the reader.
The extraction test compares LF and CRLF copies of interactive, generic,
checked and multi-file listings.

The VM checks the printed output, sends SPACE and verifies that the program
returns to the loader without leaving a key pending. It does not execute
`text` fragments or edits described in **Try it** exercises. The second
test target covers the [larger integer sample](../samples/long-integers/README.md)
used in Chapter 6.

```sh
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test manual_core --test long_integers_sample
```
