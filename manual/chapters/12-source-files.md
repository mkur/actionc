# 12. Source files and directives

Two games print the score in the same way. How can you change the
heading in both games by editing just one file?

Keep the printer in `show.act`. For the first game, save `show.act`
and `main.act` in the same directory. Each `; File` comment below
starts a separate file.

### **Listing 12–1.** Put the score printer in a separate file

```action
; File show.act
PROC ShowScore(CARD points)
  SYS.Print("SCORE ")
  SYS.PrintCE(points)
RETURN

; File main.act
MODULE ARCADE
USE SYS
INCLUDE "show.act"

PROC Main()
  ShowScore(900+50)
RETURN

ENDMODULE
```

```output
SCORE 950
```

## Including source text

In the directory containing both files, compile just the **root file**,
`main.act`. Use this command for each program in this chapter.

```sh
actionc --wait-for-key ./main.act
```

`INCLUDE` is a **directive**, an instruction to the compiler. The
compiler starts with `main.act`. At `INCLUDE "show.act"` it reads
the printer, then returns to `main.act` and reads `Main`. You get the
same program as if you had typed the four lines of `ShowScore` in
place of the directive.

Both procedures now belong to `ARCADE`. That’s why `ShowScore` can
use the `SYS` import in `main.act`. Load `main.xex` on your Atari.
As in [Chapter 4](04-structure.md#where-execution-begins), the last
procedure with code is the entry point. Here `Main` adds the bonus
of 50 to 900 and passes 950 to `ShowScore`.

If a second game includes the same file, each `.xex` contains its
own copy of the printer. To change SCORE to POINTS in both games,
edit `show.act` once and compile each game again.

> **Try it.** Insert `ShowScore(900)` just above the call in `Main`.
> Build `main.act` again. The same printer now gives you two lines,
> SCORE 900 and SCORE 950.

## Splitting a working program

Suppose you find a game written in the traditional Action! style.
Its score printer comes first, followed by a line containing just
`MODULE`. You can move the printer into its own file and leave that
line in place. Save this pair of files in a fresh directory.

### **Listing 12–2.** A traditional score printer

```action
; File show.act
PROC ShowScore(CARD points)
  Print("SCORE ")
  PrintCE(points)
RETURN

; File main.act
DEFINE BONUS="50"
INCLUDE "D:show.act"

MODULE
CARD best=[900]

PROC Main()
  Print("BONUS ")
  PrintBE(BONUS)
  ShowScore(best+BONUS)
RETURN
```

```output
BONUS 50
SCORE 950
```

Use the same build command as for Listing 12–1. The short library
names still work. You can read `PrintCE` here as `SYS.PrintCE`.

| When you see | How to read it |
| --- | --- |
| `DEFINE BONUS="50"` | In a calculation, `BONUS` stands for 50. The letters inside `"BONUS "` stay as written. |
| `INCLUDE "D:show.act"` | `D:` names the Atari disk device. On your computer `actionc` drops the prefix and looks beside `main.act`. |
| `MODULE` | Resume global declarations after a routine. Both sections share one set of names. |

The bare `MODULE` lets you declare `best` after `ShowScore`. There’s
no `ENDMODULE` to add. A file with a [named module](04-structure.md#calling-the-system-library)
cannot also contain a bare `MODULE`.

Follow the two uses of the name `BONUS`. First `PrintBE` prints 50 beside
the heading. Then `Main` adds 50 to `best` and passes the sum to
the printer. The word stored in `best` still holds 900.

For more on reading cartridge programs, see
[Appendix F](../action-36.md#declarations-and-directives).

> **Try it.** Change the definition to `DEFINE BONUS="25"`. Both
> numbers change. You should see BONUS 25 and SCORE 925.

## DEFINE and CONST

This time the player starts with 50 points. The `DEFINE` in
Listing 12–2 worked in a calculation. To use the name `BONUS` for
the initial value of `score`, declare it with `CONST`. Now you can
write `[BONUS]` just as you would write `[50]`.

Create a directory called `game` beside `main.act`. Save both
`rules.act` and `score.act` inside `game`.

### **Listing 12–3.** Start with a bonus

```action
; File game/rules.act
CONST CARD BONUS=50

; File game/score.act
INCLUDE "rules.act"
CARD score=[BONUS]

PROC Hit(CARD points)
  score==+points
  SYS.PrintCE(score)
RETURN

; File main.act
MODULE ARCADE
USE SYS
INCLUDE "game/score.act"

PROC Main()
  Hit(900)
  Hit(10)
RETURN

ENDMODULE
```

```output
950
960
```

## Following an include

![main.act includes game/score.act, which includes rules.act in the same game directory.](../images/include-paths.svg)

**Figure 12–1.** Start each relative path in the directory of the
file containing that `INCLUDE`. Writing `"game/rules.act"` inside
`score.act` would send the compiler looking for `game/game/rules.act`.

The compiler reads the constant in `rules.act` and returns to
`score.act` to initialize `score` with 50. The first hit adds 900
to make 950. The next adds just 10. The player gets the bonus once.

> **Try it.** Replace the constant in `rules.act` with
> `DEFINE BONUS="50"`. Build `main.act` again. The compiler points to
> `[BONUS]` in `score.act` and asks for a compile-time `CONST`.
> Restore the constant to run the game.

## Choosing the load address

Suppose you plan to use the 4,096 bytes from `$3000` through `$3FFF`
for a screen buffer. The program’s **origin**, the address where
loading begins, is normally `$3000`. If you fill the buffer, you’ll
overwrite the program. Use `ORG` to move it up to `$4000`.

Save this program as `main.act`. It checks where the compiler placed
the score. You can run it before setting up a display.

### **Listing 12–4.** Leave room for the screen

```action
ORG $4000
MODULE ARCADE
USE SYS

CARD score=[950]

PROC Main()
  IF CARD(@score)>=$4000 THEN
    SYS.PrintE("ABOVE BUFFER")
  ELSE
    SYS.PrintE("BELOW $4000")
  FI
  SYS.PrintCE(score)
RETURN

ENDMODULE
```

```output
ABOVE BUFFER
950
```

[`@score` gives the address](10-pointers.md#following-an-address) of
the word. `CARD(@score)` lets you compare that address with `$4000`.
`SYS.PrintCE(score)` prints the contents of the word. Moving the program
changes the address and leaves the score at 950.

## Reading the generated listing

Build the program with a listing. Use the default MIR6502 mode
and standalone runtime.

```sh
actionc --wait-for-key --listing main.asm ./main.act
```

Open `main.asm` in a text editor. Find these three entries.

| Look for | What it tells you |
| --- | --- |
| `ACTIONC_ORIGIN = $4000` | The first load segment starts here. |
| `DATA ARCADE.score` | The address of the two bytes holding 950. |
| `PROC ARCADE.Main` | The address range of the entry procedure. |

Why doesn’t `Main` start at `$4000`? With `--wait-for-key` the first
instructions call `Main`, wait for a key when it returns and then
return to the loader.

> **Try it.** Add `--origin 0x3800` before `./main.act`, leaving
> `ORG $4000` in the file. The listing now gives `$3800` as the origin.
> Run the new `main.xex`. You should see `BELOW $4000` and 950.
> Remove the override before using that area for a display.

## Syntax and rules

Give the compiler the root file. It follows `INCLUDE` and `USE`
while building the program. The Atari needs none of the `.act`
files when you load the `.xex`.

| Form | Rule |
| --- | --- |
| [`INCLUDE "file.act"`](#including-source-text) | Read the file at this point. Its declarations share the surrounding scope. |
| [`INCLUDE "dir/file.act"`](#following-an-include) | Resolve each relative path from the file that contains the directive. |
| [`MODULE`](#splitting-a-working-program) | Start another section of global declarations in a traditional program. Leave the line bare. |
| [`MODULE name`](04-structure.md#calling-the-system-library) | Put the name on the same line. Close the module with `ENDMODULE`. |
| [`USE name`](18-modules.md#choosing-a-name-for-an-import) | Import a named module’s public declarations. Put imports before the declarations that use them. |
| [`DEFINE BONUS="50"`](#splitting-a-working-program) | Use the quoted definition in a calculation. For `[BONUS]`, declare a `CONST` instead. |
| [`CONST CARD BONUS=50`](#define-and-const) | Give a number a type and a name. You can use it in calculations and initializers. |
| [`ORG address`](#choosing-the-load-address) | Choose the origin once in the root file. Write the constant expression on one line. |
| `SET address=value` | Supply a traditional compiler setting. Use an assignment for a write at run time. |

**Sharing source.** An included fragment cannot declare a named
module or set the origin. Match the spelling and case of filenames
on disk. Including the same file twice can declare a name twice.
A chain of includes that leads back to itself is an error.

**Sharing a routine.** To give the printer its own private names,
put it in a named module and mark the procedure `PUBLIC`.
In [Listing 18–1](18-modules.md) the caller imports the module
with `USE GAME.SCORE` and prints the same score with `SCORE.Show(900+50)`.

**Origin.** Write `ORG` before the named module header or among the
root file’s top-level declarations. The first available setting wins.

1. An explicit `--origin` on the command line.
2. The root file’s `ORG`.
3. An address inferred from traditional `SET` directives for the
   code pointer (`$E`) and code base (`$491`).
4. The Atari default, `$3000`.

> **Compiler limitation.** In optimized mode with the standalone
> runtime and `--wait-for-key`, a program using `SET $E=$4000` and
> `SET $491=$4000` can fail to build. Replace that pair with
> `ORG $4000`. See [Appendix H](../reference.md#h-known-limits).

**Fixed addresses.** Moving the program moves its code and data.
An address you supply yourself, as in [`BYTE shade=$02C6`](05-variables.md#choosing-storage),
stays fixed. Check that the entire program fits in free memory before
using a buffer. `ORG` alone reserves no space for it.
