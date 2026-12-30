# Part I. Getting started

## 1. Introduction to modern Action!

An Atari screen, a joystick position and a player’s score all have a
representation in memory. In Action! you can put a name on an individual
byte, combine several bytes into a record and pass that record to a
function. A module gathers the names other parts of a program will need.

The [first program](guide.md) uses `LET` to give the bonus a name without
making it another variable to maintain. When you need a score that changes,
declare a `CARD` and assign to it. When you need a fixed rule for every
level, declare a `CONST`. [Chapter 5](chapters/05-variables.md) compares
all three choices.

## 2. Installing and using the compiler

From the repository root with a current Rust toolchain, install the compiler
and the optional [emulator runner](../docs/ACTIONC_RUN.md).

```sh
cargo install --path . --bin actionc
cargo install --path . --bin actionc-run
```

Return to the directory containing `arcade.act`. Ask for an assembly
listing alongside the executable, or compile and launch in a configured
emulator.

```sh
actionc --listing arcade.asm arcade.act
actionc-run arcade.act
```

The default standalone runtime includes the library routines the program
needs. Use `--runtime cart` for a machine with the Action! cartridge.
Both choices support modern source. The default mode is `mir6502`.
Use `--mode optimized` for modern source on the classic backend, or
`--mode compatibility` for legacy source. See the
[command reference](../USAGE.md) for other targets and options.

## 3. Your first programs

To try three awards, replace the second `LET` in the first program
with this statement. Keep the two print calls.

```text
LET bonus=CASE level OF
WHEN 1 THEN 10
WHEN 2 THEN 25
ELSE 50
ESAC
```

Try levels 1, 2 and 3. The answers are 10, 25 and 50. To read a key
instead of editing the source, look at [a program that waits for a
keypress](../samples/modules/hello.act). It uses the same `SYS` module
and imports `ATARI.OS` for the keyboard.

# Part II. The core language

Use these chapters to look up a construct or follow the examples in order.
The listings assume modern Action!. A program without a module header is
a complete single file. In either form the short names `PrintE`,
`PrintBE`, `PrintCE` and `PrintIE` write a string, byte, unsigned word
or signed word and end the line. Omit the final E to continue the line.

## Program text and data

- [4. Program structure and notation](chapters/04-structure.md) follows
  execution from the entry procedure and explains names, literals and punctuation.
- [5. Variables, constants and scope](chapters/05-variables.md) compares
  `CONST`, `LET` and mutable storage, with a table of integer ranges.
- [6. Expressions and operators](chapters/06-expressions.md) gives the
  precedence table, conversions, bit masks, shifts and arithmetic rules.

## Decisions and routines

- [7. Assignments and control flow](chapters/07-control.md) covers updates,
  `IF` and `CASE` as statements and expressions, counting and loop exits.
- [8. Procedures and functions](chapters/08-routines.md) explains calls,
  parameter groups, results, persistent locals and indirect calls.

## Working with memory

- [9. Arrays and strings](chapters/09-arrays.md) covers indexing, element
  counts, buffers and length-prefixed text.
- [10. Pointers and addresses](chapters/10-pointers.md) explains `@`, `^`,
  `NULL`, typed callbacks and access to changing hardware.
- [11. Records and enumerations](chapters/11-records.md) shows how fields
  fit together, when a value is copied and how to name a state.

## Organizing a program

- [12. Source files and directives](chapters/12-source-files.md) describes
  modules, includes, definitions and the program’s load address.

> **Reading older code.** Older sources often use `DEFINE` for numbers,
> a bare `MODULE` between sections and fixed addresses for library calls.
> The [porting chapter](outline.md#33-porting-a-cartridge-program) and
> [compatibility appendix](outline.md#f-differences-from-action-36)
> collect the references for that work.
