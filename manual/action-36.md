# Appendix F. Reading Action! 3.6 programs

Use the printed page numbers in the cartridge manual to find a topic
in this book. The table follows **Part IV, The ACTION! Language**,
in the reference manual for *The ACTION! System* by Optimized Systems
Software and Action Computer Services. Page numbers refer to
GoodByteXL’s 2022 revised and enlarged edition for cartridge version 3.6.

## Finding a topic from Part IV

| Original chapter and pages | Where to look in this book |
| --- | --- |
| 1. Introduction, 47 | [Program structure](chapters/04-structure.md) and [where execution begins](chapters/04-structure.md#where-execution-begins) |
| 2. Vocabulary, 48–50 | [Names and punctuation](chapters/04-structure.md#names-and-punctuation), [keywords and symbols](reference.md#a-keywords-and-identifiers) and [character codes](chapters/04-structure.md#numbers-characters-and-strings) |
| 3. Fundamental data types, 51–56 | [Variables and constants](chapters/05-variables.md), [ranges](chapters/05-variables.md#integer-types) and [shared addresses](chapters/05-variables.md#two-names-for-the-same-memory) |
| 4. Expressions, 57–65 | [Precedence](chapters/06-expressions.md#order-of-operations), [arithmetic](chapters/06-expressions.md#choosing-the-arithmetic-width) and [compound tests](chapters/06-expressions.md#testing-two-conditions) |
| 5. Statements, 66–86 | [Assignments and choices](chapters/07-control.md), [loops](chapters/07-control.md#counting-with-for) and [nesting](chapters/07-control.md#nesting-a-test-inside-a-loop) |
| 6. Procedures and functions, 87–106 | [Calls and returns](chapters/08-routines.md), [scope](chapters/05-variables.md#which-name-is-visible) and [parameters](chapters/08-routines.md#passing-storage) |
| 7. Compiler directives, 107–110 | [Source files](chapters/12-source-files.md), [definitions](chapters/12-source-files.md#define-and-const) and [load address](chapters/12-source-files.md#choosing-the-load-address) |
| 8. Extended data types, 111–133 | [Pointers](chapters/10-pointers.md), [arrays and strings](chapters/09-arrays.md), [records](chapters/11-records.md) and [virtual records](chapters/11-records.md#from-a-byte-table-to-an-array-of-records) |
| 9. Advanced concepts, 134–139 | [Code blocks](chapters/27-machine-code.md), [fixed addresses](chapters/27-machine-code.md#calling-a-routine-at-a-fixed-address) and [returning two answers](chapters/10-pointers.md#returning-two-answers) |

## Trying a cartridge program

Make a working copy. Keep the original file and its included files
together. For a program called `game.act` that expects the Action!
cartridge, start with this command.

```sh
actionc --mode compatibility --runtime cart --listing game.asm game.act
```

Run `game.xex` with the cartridge present. Record the results of a
short play session before you change the source. Keep the runtime
fixed when you try `--mode optimized` so you can tell which change
affected the program.

Use [the reader’s build settings](guide.md) for the modern Action!
listings in this book. The language mode determines which source
features you can use. The runtime determines where library calls go.

## Differences that can change an answer

### Arithmetic and comparisons

The note on page 63 warns about signed arithmetic when dividing a
large `CARD`. In `actionc`, for operands up to a word wide, a `CARD`
on either side of `/` or `MOD` selects unsigned arithmetic. For example,
`$FFFF/2` gives 32,767 with remainder 1. Converting `$FFFF` to an
`INT` first makes the dividend −1. The quotient is then zero and the
remainder is −1. This rule also applies in compatibility mode.

The same page confines comparisons to conditions. In modern Action!
you can keep a comparison result in a byte. `LET won=score>=1000`
remembers 0 or 1. If the score changes, test it again to get a new
answer. [Chapter 6](chapters/06-expressions.md#testing-two-conditions)
also explains when `AND` and `OR` can skip the second test.

### Loop limits

Page 78 describes a `FOR` loop that saves the starting value, limit
and step on entry. In modern Action! a loop such as `FOR i=1 TO rounds`
can read `rounds` again. Suppose it starts at 3 and `PlayRound`
changes it to 1. The game can end after just one round. To play all
three, save the limit before the loop.

```text
LET last=rounds
FOR i=1 TO last DO
  PlayRound()
OD
```

Even if `PlayRound` changes `rounds`, this loop keeps the original
limit. To let the game shorten the match, use a `WHILE` loop that
reads `rounds` each time. For a step supplied by the player, check
its sign and reject zero before entering the loop.

### Declarations and directives

A bare `MODULE` on page 110 resumes global declarations. Leave it
bare when combining sections of one file. A named module has its own
interface and closes with `ENDMODULE`. The two forms cannot share
a file. [Chapter 12](chapters/12-source-files.md#splitting-a-working-program)
shows how to split a program while keeping its original namespace.

Page 107 describes `DEFINE` as text substitution. In `actionc` a
numeric `DEFINE` can work in a calculation yet fail in an initializer.
Use `CONST BYTE BONUS=50` if you need to write `BYTE points=[BONUS]`.

On the cartridge `SET` could change the Atari’s memory while the
program was being compiled. A cross-compiler runs on a different
machine. Use `ORG` to choose the load address and a run-time
assignment for a hardware write.

### Passing records

The discussion on page 106 treats a record name as the address of
its first field. When converting a routine to modern Action!, decide
whether it needs to modify the original. For a private copy declare a
parameter of the record type. To update the caller’s record, declare
a pointer and pass the address explicitly, as in
[`Award(@live)`](chapters/11-records.md#copying-or-sharing).

For more on version-specific behavior, see the
[cartridge notes and errata](../surveys/probes/original-compiler/MANUAL_CROSSCHECK.md)
and [storage layouts](../docs/ACTION_STORAGE_LAYOUT.md).
