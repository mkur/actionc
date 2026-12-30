# Action! with actionc

**Modern Action! for Atari 8-bit computers · Preview edition**

Start with the [first modern Action! program](guide.md) and
[build instructions](contents.md#part-i-getting-started). The examples use
the default MIR6502 mode and standalone runtime. The
[core language reference](contents.md#part-ii-the-core-language) covers
Chapters 4–12, from declarations and expressions to records and source files.
The [advanced types and modules preview](outline.md) introduces variants
and outlines Chapters 13–34 and the appendices.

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
| `python -B -m unittest discover -s manual` | Test links, fonts, embedded assets, line endings and the Chapter 6 arithmetic |

Open the single HTML file directly in a browser. Use Find to search the
entire book, including the code. The A4 PDF has bookmarks and a clickable
contents list. The [manual workflow](../.github/workflows/manual.yml) builds
both files as a downloadable preview artifact on changes to the manual.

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

1. Write a UTF-8 GitHub Flavored Markdown file in [chapters](chapters/).
   Use a unique filename such as `13-real.md`. Start with a
   level-one heading. Use level two for sections and level three for
   subsections.
2. Add the file to the ordered `sources` list in [book.yaml](book.yaml).
   Link to the chapter from [contents.md](contents.md) or
   [outline.md](outline.md). Label partial chapters as previews.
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

## Writing and layout

- Teach modern Action! from the start. Introduce a feature where the reader
  first needs it. Include a short example, explain the result and give the
  reader a change to try. Note mode, runtime or target limits where they apply.
- Follow each complete `action` fence with a blank line and an `output` fence
  containing the exact printed lines. Leave the entry procedure’s final
  `RETURN` on its own line. Use `text` for fragments and `sh` for commands.
- Give a numbered listing a level-three heading such as
  `### **Listing 6–1.** Two ways to add one` immediately before the fence.
  Number listings and figures separately within each chapter. Give diagrams
  descriptive alt text and a caption starting with `**Figure 6–1.**`.
  [Chapter 6](chapters/06-expressions.md) shows both conventions.
- Use tables for lookup and block quotes for brief cautions. Keep color
  optional for understanding the text. Use headings and links for navigation.
- Change shared book metadata in [book.yaml](book.yaml). The
  [print template](templates/print.typ) and [HTML template](templates/reader.html)
  with its [stylesheet](templates/reader.css) control presentation.
  Review the section labels in the template’s `new-page` list when headings
  change. Inspect both the Mac and portable layouts as chapters grow.

The [listing test](../tools/vm-runtime-tests/tests/manual_core.rs) runs
the reader’s guide, core chapters and Part III preview in the Atari VM.
It checks output on both modern backends with cartridge and standalone
services. The second test covers the [larger integer sample](../samples/long-integers/README.md)
used in Chapter 6.

```sh
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test manual_core --test long_integers_sample
```
