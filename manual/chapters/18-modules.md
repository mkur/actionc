# 18. Modules and imports

You’ve been calling `SYS.PrintE` since [Chapter 4](04-structure.md#calling-the-system-library).
Now give another program a routine it can call as `SCORE.Show`.
We’ll put the [score printer from Chapter 12](12-source-files.md#splitting-a-working-program)
in a module called `GAME.SCORE`.

Create a directory for the project and a directory named `game` inside
it. Each `; File` comment below starts a separate file. Save the first
part in `game/score.act` and the second in `main.act`.

### **Listing 18–1.** Put the score printer in a module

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

Run this command in the directory containing `main.act`.

```sh
actionc --mode optimized --runtime standalone --wait-for-key ./main.act
```

Keep the `./` on the filename. It gives the compiler a directory
in which to look for `game/score.act`. A bare `main.act` can give
a missing module error. Load `main.xex` as usual.

Only the root file goes on the command line.
As in [Chapter 4](04-structure.md#where-execution-begins), the last
procedure with code in the root file is the entry point.

`PUBLIC` makes `Show` available to the caller. By default the last
part of the module name becomes the qualifier, so the call reads
`SCORE.Show`. The module uses `SYS` for its own printing. The
root needs to know only what `Show` takes as an argument.

> **Try it.** Change the heading in `score.act` to `"POINTS "`.
> Compile `./main.act` again. The same call now prints POINTS 950.

## When two modules use the same name

Print the number of lives below the score. Both modules can have
a procedure named `Show`. The qualifier tells the compiler which
one you want, and each procedure accepts its own type of argument.

### **Listing 18–2.** Print the score and the remaining lives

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

| In the module header | In the procedure |
| --- | --- |
| `USE GAME.SCORE` | `SCORE.Show(950)` |
| `USE GAME.SCORE AS POINTS` | `POINTS.Show(950)` |
| `USE ALL FROM GAME.SCORE` | `Show(950)` |

An alias belongs to the importing file. Choose one when two module
names end in the same word. `USE ALL FROM` opens all public names
without a qualifier. It takes no alias and leaves private names
hidden. Opening both modules in Listing 18–2 would give `Show` two
meanings. The compiler rejects the collision.

Each file supplies its own imports. Both printers call `SYS.Print`,
so both import `SYS`. The main program calls only `SCORE.Show` and
`LIVES.Show`. It needs just those two modules.

## Finding a module on disk

Use uppercase names in the source and lowercase paths on disk.
Replace each dot in a module name with a directory separator and
append `.act`. The file must declare the name you asked for.
Each file holds at most one named module.

Suppose two games share a score printer. You can keep a single copy
in a directory beside the two games. Here’s one way to arrange them.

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

From inside `maze` or `racer`, compile the caller from Listing 18–1
with an extra search directory.

```sh
actionc --mode optimized --runtime standalone --wait-for-key \
  --module-path ../shared ./main.act
```

Give `--module-path` the directory **above** `game`. The compiler
appends `game/score.act` itself. The same rule applies if a module
in `shared` imports another module.

## Search order

1. Reuse a module already loaded for this build.
2. Look among the modules built into the compiler, including `SYS`,
   `MATH` and the Atari hardware modules.
3. Look below the directory containing the root source file.
4. Try each `--module-path` directory in command-line order.

A local `maze/game/score.act` therefore takes precedence over the
shared file. If you edit the shared printer and nothing changes,
look for a local copy. The compiler reserves the `SYS` and `ATARI`
namespaces. A file on disk cannot replace their built-in modules.

## Following an import

In the [color example](../../samples/modules/project/main.act), find
`USE DEMO.COLOR AS PALETTE` and follow the call to `PALETTE.Advance()`.
The procedure lives in [demo/color.act](../../samples/modules/project/demo/color.act).
That file in turn uses `ATARI.GTIA` and `ATARI.OS`. Its private
variable `phase` belongs to the color module.

The compiler follows imports starting at the root. Other files in
the directory are left alone. Once it loads a user module it includes
the whole module, even private routines. To save space, keep a large
optional feature in a separate module and import it only in programs
that use it.

> **Try it.** Move the printer from Listing 18–1 to `shared` as
> shown above. Build once with the extra search directory and once
> without it. The second build should report a missing module.
