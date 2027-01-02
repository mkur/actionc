# 19. Modules and imports

In [Listing 12–1](12-source-files.md), `INCLUDE` put the score printer
inside `ARCADE`. The printer relied on `ARCADE` to import `SYS`.
Give the printer a **module** of its own so you can use it in
any game, even one that never calls `SYS` directly.

Create a project directory with a `game` directory inside it.
Each `; File` comment starts a separate file. Save `main.act` in the
project directory and `score.act` in `game`.

### **Listing 19–1.** Put the score printer in a module

```action
; File game/score.act
MODULE GAME.SCORE
USE SYS

PUBLIC PROC Show(CARD points)
  SYS.Print("SCORE ")
  SYS.PrintCE(points)
RETURN

ENDMODULE

; File main.act
MODULE ARCADE
USE GAME.SCORE

PROC Main()
  SCORE.Show(900+50)
RETURN

ENDMODULE
```

```output
SCORE 950
```

## Building the project

In the project directory, compile just the **root file**, `main.act`.

```sh
actionc --wait-for-key main.act
```

The compiler follows `USE GAME.SCORE` to `game/score.act`.
`PUBLIC` makes `Show` available to other modules. The last part of
`GAME.SCORE` gives you the **qualifier** `SCORE` in `SCORE.Show`.

Run `main.xex`. As in [Chapter 4](04-structure.md#where-execution-begins),
the last procedure with code in the root file runs first. `Main` adds
50 to 900 and passes 950 to `Show`. You get the same line as in
Chapter 12. This time only `GAME.SCORE` needs `USE SYS`.

> **Try it.** Change `"SCORE "` to `"POINTS "` in `game/score.act`.
> Rebuild without editing `main.act`. The line now reads POINTS 950.

## When two modules use the same name

Give the remaining lives a printer too. Both procedures can be
called `Show`, even though one takes a `CARD` and the other a `BYTE`.

### **Listing 19–2.** Print the score and the remaining lives

```action
; File game/score.act
MODULE GAME.SCORE
USE SYS
PUBLIC PROC Show(CARD points)
  SYS.Print("SCORE ")
  SYS.PrintCE(points)
RETURN
ENDMODULE

; File game/lives.act
MODULE GAME.LIVES
USE SYS
PUBLIC PROC Show(BYTE count)
  SYS.Print("LIVES ")
  SYS.PrintBE(count)
RETURN
ENDMODULE

; File main.act
MODULE ARCADE
USE GAME.SCORE
USE GAME.LIVES

PROC Main()
  SCORE.Show(950)
  LIVES.Show(3)
RETURN
ENDMODULE
```

```output
SCORE 950
LIVES 3
```

## Choosing a name for an import

In `SCORE.Show(950)`, the qualifier selects the score printer.
The compiler then checks the argument against its `CARD` parameter.
In `LIVES.Show(3)` it checks the 3 against `BYTE`.

Each row below gives you a different way to call the same printer.
The file stays at `game/score.act`.

| In the module header | In the procedure |
| --- | --- |
| `USE GAME.SCORE` | `SCORE.Show(950)` |
| `USE GAME.SCORE AS POINTS` | `POINTS.Show(950)` |
| `USE ALL FROM GAME.SCORE` | `Show(950)` |

`AS` gives the module a local name, or **alias**. It helps when
two module names end in the same word. `USE ALL FROM` brings the
public names into scope directly. Opening both printers this way
would give `Show` two meanings. The compiler rejects that collision.

> **Try it.** Replace `LIVES.Show(3)` with `SCORE.Show(3)`.
> The two lines now read SCORE 950 and SCORE 3.

For one public type, write `USE Result FROM RESULTS` in the header.
You can then use `Result<BYTE,CARD>` in a signature. Other names,
including `Map`, stay outside the scope of this import.

You can also open a module inside a routine. First put
`USE RESULTS AS R` in the header. Then put `USE ALL FROM R` after
the local declarations. You can write `Map` from there to the end of
the routine or the enclosing `BEGIN` block. In another routine you
can open `OPTIONS` and use its own `Map`. If you need both in one
scope, qualify the calls.

## Finding a module on disk

Now let two games share the printer from Listing 19–1. Put a copy
of its `main.act` in each game directory. Keep just one copy of
`score.act` under `shared`.

```text
arcade/
  shared/
    game/
      score.act
  maze/
    main.act
  racer/
    main.act
```

From inside `maze` or `racer`, build with an extra search directory.
The backslash continues the command in a Unix shell. You can also
type the command on one line and leave out the backslash.

```sh
actionc --module-path ../shared \
  --wait-for-key main.act
```

For `USE GAME.SCORE`, the compiler converts the name to lowercase,
replaces each dot with a directory separator and adds `.act`.
It appends `game/score.act` to each directory it tries.
The argument to `--module-path` is the directory **above** `game`.

| Path from the maze game | What the compiler finds |
| --- | --- |
| `./game/score.act` | No local printer. Keep looking. |
| `../shared/game/score.act` | The file declares `MODULE GAME.SCORE`. Use its printer. |

If the first file it finds declares a different module, the compiler
reports the mismatch. It stops there, even if a later directory has
the right file.

## Search order

1. Reuse a module already loaded for this build.
2. Look among the modules built into the compiler, including `SYS`,
   `MATH` and the Atari hardware modules.
3. Look below the directory containing the root source file.
4. Try each `--module-path` directory in command-line order.

The same directories apply to imports inside the shared printer.
For example, if the printer imports `GAME.FONT`, the maze build
looks for `maze/game/font.act` before `shared/game/font.act`.
A relative [`INCLUDE` in Chapter 12](12-source-files.md#following-an-include)
starts from the file containing the directive.

> **Try it.** Put the POINTS version of the printer in
> `maze/game/score.act`. Leave SCORE in the shared file. Rebuild both
> games with the command above. Maze prints POINTS 950 and Racer
> prints SCORE 950.

## Following an import

How do you find the code behind a call such as `PALETTE.Advance()`?
In [`samples/modules/project/main.act`](../../samples/modules/project/main.act),
look for the import that defines `PALETTE`.

```text
USE DEMO.COLOR AS PALETTE
```

Follow `DEMO.COLOR` to [`demo/color.act`](../../samples/modules/project/demo/color.act).
There you’ll find `PUBLIC PROC Advance()`. It changes a private
variable called `phase` and uses `ATARI.GTIA` and `ATARI.OS` to change
a color. The caller can advance the color without knowing which
register to write.

## Syntax and rules

| Form | Rule |
| --- | --- |
| [`MODULE GAME.SCORE`](#building-the-project) | Put the name on the same line as `MODULE`. A file can contain at most one named module. |
| `ENDMODULE` | Close the named module. A [bare `MODULE`](12-source-files.md#splitting-a-working-program) starts a traditional section instead. |
| `PUBLIC PROC Show(…)` | Let other modules call the procedure. Declarations are private by default. |
| [`USE GAME.SCORE`](#choosing-a-name-for-an-import) | Refer to public names through the last part of the module name, as in `SCORE.Show`. |
| `USE GAME.SCORE AS POINTS` | Choose the qualifier `POINTS` in this file. The module and its storage stay the same. |
| `USE ALL FROM GAME.SCORE` | Bring public names into scope without a qualifier. You cannot add `AS` to this form. |
| [`--module-path dir`](#search-order) | Add a search directory after the project directory. Repeat the option to add more. |

**Visibility.** Put imports before the declarations that use them.
Each module supplies its own imports. In Listing 19–2 both printers
import `SYS`. To call `SYS.Print` in `main.act`, add `USE SYS` there
too. An import does not pass its names on to the next caller.

**Files.** Use lowercase paths for project modules. The compiler
reserves `SYS` and `ATARI` for built-in modules. Imports can form a
chain, but a chain that leads back to itself is an error.

**Program size.** The compiler follows imports from the root file.
It currently includes each project module it reaches in full,
including private routines. Keep a large optional feature in its
own module so games that omit the import also omit its code.

**Starting a game.** Importing a module makes its names available.
[Chapter 20](20-interfaces.md) shows when to set its starting values.
