# 19. Interfaces and initialization

A high score should never go down when someone finishes a game.
Keep it private and give the rest of the program three operations.
Set the starting record, submit a score and ask for the best so far.
These operations form the module’s **public interface**.

### **Listing 19–1.** Keep the highest score

```action
; File game/recordbook.act
MODULE GAME.RECORDBOOK
CARD best

PUBLIC PROC Init(CARD previous)
  best=previous
RETURN

PUBLIC PROC Submit(CARD points)
  IF points>best THEN best=points FI
RETURN

PUBLIC CARD FUNC High()
RETURN(best)
ENDMODULE

; File main.act
MODULE ARCADE
USE SYS
USE GAME.RECORDBOOK AS BOOK

PROC Main()
  BOOK.Init(900)
  BOOK.Submit(750)
  SYS.PrintCE(BOOK.High())
  BOOK.Submit(950)
  SYS.PrintCE(BOOK.High())
RETURN
ENDMODULE
```

```output
900
950
```

Use the [two-file arrangement](18-modules.md) from Chapter 18.
Create `game/recordbook.act` beside the score printer and replace
`main.act`. The old printer is no longer imported.

## Setting the starting value

`USE` makes names available. Only the call to `BOOK.Init(900)`
sets the starting record. `Init` is an ordinary procedure. Action!
gives its name no special meaning. A second call would set the record
again, even if a player had beaten it in the meantime.

The caller can ask for `BOOK.High()` but cannot write `BOOK.best`.
The test in `Submit` is the only rule a completed game needs.
The module can later keep the winner’s initials alongside the score
without changing how the caller reads the number.

> **Try it.** Start with 700 instead of 900. The first score now
> sets a record. The display reads 750 and 950.

## Once per session or once per game?

Give the player two games. Start each at zero, but carry the high
score from one to the next. The calls in `Main` show exactly when
each value is reset.

### **Listing 19–2.** Start a second game

```action
; File game/scores.act
MODULE GAME.SCORES
USE SYS
CARD points,best

PUBLIC PROC Init(CARD previous)
  best=previous
RETURN

PUBLIC PROC NewGame()
  points=0
RETURN

PUBLIC PROC Award(CARD bonus)
  points==+bonus
  IF points>best THEN best=points FI
RETURN

PUBLIC PROC Show()
  SYS.Print("SCORE ") SYS.PrintCE(points)
  SYS.Print("HIGH  ") SYS.PrintCE(best)
RETURN
ENDMODULE

; File main.act
MODULE ARCADE
USE GAME.SCORES

PROC Main()
  SCORES.Init(900)
  SCORES.NewGame()
  SCORES.Award(950)
  SCORES.Show()
  SCORES.NewGame()
  SCORES.Show()
RETURN
ENDMODULE
```

```output
SCORE 950
HIGH  950
SCORE 0
HIGH  950
```

Run `Init` once after reading the previous record. Call `NewGame`
before the first award in **every** game. Here the second call
clears the score while leaving the record intact.

An imported module cannot contain executable statements at top
level. When one module needs a value from another, put the calls in
that order in the entry procedure. For example, load the saved scores
before initializing the display. Rearranging the `USE` lines cannot
change the order of those calls.

## Reading a library interface

A game can also keep one score per player. To clear the whole table
at the start of a game, look up `Zero` in the
[system library](../../embedded/modules/sys.act).

```text
PUBLIC EXTERNAL PROC Zero(BYTE POINTER address, CARD size)
```

The declaration gives the routine’s name and the types of its
arguments. `EXTERNAL` tells you that the implementation is supplied
elsewhere. The compiler selects it when you choose a runtime.
The procedure has no body in the interface file.

### **Listing 19–3.** Clear every player’s score

```action
MODULE NEWGAME
USE SYS

CARD ARRAY scores(3)=[950 750 600]

PROC Main()
  SYS.PrintCE(scores(2))
  SYS.Zero(BYTE POINTER(@scores(0)),SIZEOF(scores))
  SYS.PrintCE(scores(2))
RETURN

ENDMODULE
```

```output
600
0
```

The address is the start of the first word. The conversion gives
`Zero` a byte pointer to that address. The second argument counts
**bytes**. `SIZEOF(scores)` gives 6. Passing `ELEMENTS(scores)`
would clear just three bytes, leaving the last score untouched.

## One call, two runtimes

Save the listing as `clear.act`. Build it twice, keeping the files
under different names.

```sh
actionc --mode optimized --runtime cart --wait-for-key \
  -o cart.xex clear.act
actionc --mode optimized --runtime standalone --wait-for-key \
  -o solo.xex clear.act
```

The cartridge build calls services in the resident Action! cartridge.
The standalone build brings the required routines and their dependencies
into the executable. Importing `SYS` alone costs no runtime code.
Both programs use the same call and print the same two lines.

The [modules tutorial](../../docs/tutorials/MODULES.md#choose-the-runtime)
covers runtime selection. Continue to [Part IV](../outline.md) for
Atari memory, devices and machine code.
