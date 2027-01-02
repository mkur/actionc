# Part I. Getting started

## 1. Introduction to modern Action!

You write an Action! program on your computer and run it on the Atari.
The compiler, `actionc`, turns the text you write into instructions
for the Atari’s processor. The source file ends in `.act`. The program
you load on the Atari ends in `.xex`.

In [the first program](guide.md), changing the name means editing
the source and compiling again. To let a friend type their own name,
the program needs a way to read from the keyboard and a place to
keep the text.

## 2. Installing and using the compiler

From the repository root with a current Rust toolchain, install the compiler
and the optional [emulator runner](../docs/ACTIONC_RUN.md).

```sh
cargo install --path . --bin actionc
cargo install --path . --bin actionc-run
```

In the directory containing `hello.act`, use the first command to build
`hello.xex`. The second builds and runs it in a configured emulator.

```sh
actionc --wait-for-key hello.act
actionc-run --wait-for-key hello.act
```

Add `--listing hello.asm` to the first command to see the 6502 instructions.
The default standalone runtime includes the library routines the program
needs. Use `--runtime cart` for a machine with the Action! cartridge.
Both choices support modern source. The default mode is `mir6502`.
Use `--mode optimized` for modern source on the classic backend, or
`--mode compatibility` for legacy source. See the
[command reference](../USAGE.md) for other targets and options.

## 3. Reading a name from the keyboard

Replace the contents of `hello.act` with this version. Compile and run
it again. Type your name and press RETURN. Read the greeting, then
press SPACE to finish.

### **Listing 3–1.** A personal greeting

```action
PROC Main()
  CHAR ARRAY name(256)
  PrintE("What is your name?")
  InputS(name)
  Print("Hello, ")
  Print(name)
  PrintE("!")
RETURN
```

```output
What is your name?
```

```input
Jo
```

```output
Hello, Jo!
```

`CHAR ARRAY name(256)` reserves 256 bytes for a [string](chapters/09-arrays.md#strings-carry-their-length).
`InputS(name)` waits for RETURN and stores what you typed.
`Print(name)` reads it back. Try `Print("name")` in its place.
Now the Atari says `Hello, name!` no matter what you type.

# Part II. The core language

Use these chapters to look up a rule or follow the examples in order.
Each numbered listing is a complete program. Keep the module header
when you type it. Each chapter ends with a **Syntax and rules**
table for quick reference.

## Program text and data

[**4. Modules and program structure**](chapters/04-structure.md)\
[Import the system library](chapters/04-structure.md#calling-the-system-library)
and find the entry procedure. Read names, punctuation and
[character codes](chapters/04-structure.md#numbers-characters-and-strings).

[**5. Variables, constants and scope**](chapters/05-variables.md)\
Compare `CONST`, `LET` and variables. [Preview a hit](chapters/05-variables.md#which-name-is-visible)
and [read the two bytes of a word](chapters/05-variables.md#two-names-for-the-same-memory).

[**6. Expressions and operators**](chapters/06-expressions.md)\
Look up precedence and conversions. [Guard a division](chapters/06-expressions.md#testing-two-conditions)
and [test two buttons](chapters/06-expressions.md#testing-two-bits).

## Decisions and routines

[**7. Assignments and control flow**](chapters/07-control.md)\
Try [a guessing game](chapters/07-control.md#nesting-a-test-inside-a-loop).
Look up [the rules for assignments, choices and loops](chapters/07-control.md#syntax-and-rules).

[**8. Procedures and functions**](chapters/08-routines.md)\
Pass arguments and return results. Divide a bonus round into
  [three routines](chapters/08-routines.md#dividing-a-game-into-routines).

## Working with memory

[**9. Arrays and strings**](chapters/09-arrays.md)\
[Collect three initials](chapters/09-arrays.md#building-a-string-one-character-at-a-time),
[plot an enemy’s flight](chapters/09-arrays.md#plotting-an-enemy-flight-path)
and use a generator to [build an ANTIC display list](chapters/09-arrays.md#building-an-antic-display-list).

[**10. Pointers and addresses**](chapters/10-pointers.md)\
[Choose a scoring rule](chapters/10-pointers.md#choosing-a-routine-at-run-time)
and [return two answers](chapters/10-pointers.md#returning-two-answers) from a search.

[**11. Records and enumerations**](chapters/11-records.md)\
[Pause and resume a game](chapters/11-records.md#states-with-names).
Find the fields in [a score table](chapters/11-records.md#from-a-byte-table-to-an-array-of-records).

## Organizing a program

[**12. Source files and directives**](chapters/12-source-files.md)\
Put the score printer in a separate file. [Follow an include](chapters/12-source-files.md#following-an-include)
and [leave room for a screen buffer](chapters/12-source-files.md#choosing-the-load-address).

> **Reading older code.** Older sources often use `DEFINE` for numbers,
> a bare `MODULE` between sections and fixed addresses for library calls.
> [Chapter 27](chapters/27-machine-code.md) explains the 6502 calls.
> [Appendix F](action-36.md) gives page references to the original
> manual and points out differences that matter when porting a program.
