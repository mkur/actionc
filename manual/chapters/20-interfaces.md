# 20. Interfaces and initialization

The high score is 900. One player scores 750 and the next scores
950. How can you let each game submit its score without giving it
direct access to the record?

Keep `best` private. The three routines marked `PUBLIC` form the
module’s **public interface**. As in [Listing 19–1](19-modules.md),
save each file under the name in its `; File` comment and compile
`./main.act`.

### **Listing 20–1.** Keep the highest score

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

## Setting the starting value

As in [Chapter 19](19-modules.md#choosing-a-name-for-an-import),
`AS` gives the module a local name. Here `BOOK` means `GAME.RECORDBOOK`.
The call to `BOOK.Init(900)` stores 900 in `best`. Action! gives
the name `Init` no special meaning.

`BOOK.Submit(750)` leaves the record alone, so the first
`BOOK.High()` returns 900. The next player beats the record by
50. The same function now returns 950.

The compiler rejects `BOOK.best=750` because `best` is private.
Calling `BOOK.Init(750)` would be legal and would lower the record.
Call `Init` once when you load the saved score. After each game,
call `Submit`.

> **Try it.** Start with 700 instead of 900. The first score now
> sets a record. The display reads 750 and 950.

## Once per session or once per game?

The first player beats the record. When the next player starts,
which number should go back to zero? Give the two jobs different
names. `Init` sets the record for the session.
`NewGame` clears the current score.

### **Listing 20–2.** Start a second game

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
  SYS.Print("SCORE ")
  SYS.PrintCE(points)
  SYS.Print("HIGH  ")
  SYS.PrintCE(best)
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

The first `NewGame` sets `points` to zero. The award takes it to
950, so `Award` raises `best` too. The next `NewGame` writes only
to `points`. The second player starts at zero with 950 to beat.

> **Try it.** Insert `SCORES.Init(900)` just before the second
> `SCORES.NewGame()`. The last line changes to `HIGH  900`.
> You’ve restored the old record and lost the new one.

## Reading a library interface

Three players share a machine. You want to clear all three scores
at once. Look up `Zero` in [`embedded/modules/sys.act`](../../embedded/modules/sys.act).

```text
PUBLIC EXTERNAL PROC Zero(BYTE POINTER address, CARD size)
```

`EXTERNAL` tells you the runtime supplies the implementation.
`address` points to the first byte to clear. The `CARD` parameter
`size` tells `Zero` how many **bytes** to clear.

### **Listing 20–3.** Clear every player’s score

```action
MODULE NEWGAME
USE SYS

CARD ARRAY scores(3)=[950 750 600]

PROC Show()
  SYS.PrintC(scores(0))
  SYS.Print(" ")
  SYS.PrintC(scores(1))
  SYS.Print(" ")
  SYS.PrintCE(scores(2))
RETURN

PROC Main()
  LET start=BYTE POINTER(@scores(0))
  Show()
  SYS.Zero(start,SIZEOF(scores))
  Show()
RETURN

ENDMODULE
```

```output
950 750 600
0 0 0
```

`@scores(0)` gives the address of the first word. The cast lets
`Zero` treat that address as a byte pointer. Three `CARD` elements
occupy six bytes, so `SIZEOF(scores)` gives 6.

> **Try it.** Replace `SIZEOF(scores)` with `ELEMENTS(scores)`.
> You’ll see `0 512 600` on the second line. Where did 512 come from?

![Three words stored low byte first. Clearing three bytes leaves 0 and 2 in the middle word. Clearing six bytes leaves every byte zero.](../images/clear-scores.svg)

**Figure 20–1.** The first row shows the starting bytes in decimal.
The next two show which bytes `Zero` clears in each run.

The Atari stores the low byte first, as in [Listing 5–3](05-variables.md#two-names-for-the-same-memory).
The middle score is 2 × 256 + 238 = 750. Clearing three bytes
erases both bytes of 950 and the low byte of 750. Its high byte
still holds 2, so the score becomes 2 × 256 = 512. The 600 stays intact.

## One call, two runtimes

Save the original Listing 20–3 as `clear.act`. Build it twice.

```sh
actionc --runtime cart \
  --wait-for-key \
  -o cart.xex clear.act

actionc --runtime standalone \
  --wait-for-key \
  -o solo.xex clear.act
```

Load `cart.xex` with the Action! cartridge present. It calls the
cartridge’s routines. You can run `solo.xex` without the cartridge.
The compiler includes the required routines and their dependencies
in that file. Both programs print the scores followed by three zeros.

The declaration in `SYS` stays the same in both builds. You can
choose the runtime independently of the compiler mode. See
[Appendix G](../resources.md#g-modes-and-targets) for the Atari options.

## Syntax and rules

| Form | Rule |
| --- | --- |
| [`CARD best`](#setting-the-starting-value) | A variable declared at module level is private by default. It keeps its value between calls. |
| `PUBLIC PROC Init(CARD n)` | Other modules can call the procedure. It runs each time you call it. |
| `PUBLIC CARD FUNC High()` | Let the caller read a result without giving it access to the variable. |
| `USE GAME.RECORDBOOK AS BOOK` | Make the public names available through `BOOK`. Importing the module runs no setup code. |
| [`BOOK.Init(900)`](#setting-the-starting-value) | Execute the procedure here. The argument supplies the starting record. |
| [`PUBLIC EXTERNAL PROC Zero(…)`](#reading-a-library-interface) | Declare a public procedure supplied elsewhere. The declaration has no body or closing `RETURN`. |
| `SYS.Zero(start,n)` | Clear `n` bytes beginning at `start`. Use `SIZEOF` for the whole array. |

**Order of calls.** An imported module cannot contain executable
statements at top level. If you load a saved record from disk,
read it before you call `Init`. Put those calls in that order in
the entry procedure. Changing the order of the imports cannot
change the order of the calls.

**Lifetime.** In [Listing 20–2](#once-per-session-or-once-per-game)
a session lasts as long as the program runs. Call `Init` once per
session and `NewGame` before the first award of each game. To keep
the record after you quit, save it before the program returns.

[Part IV](../outline.md) takes you from an Action! call into the
6502 routine that receives the arguments.
