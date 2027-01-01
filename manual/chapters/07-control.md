# 7. Assignments and control flow

An assignment changes a place in memory. A test chooses which statements
run. A loop brings control back to a test or a count.

## Updating a value

In `score=score+10`, the first `score` names the destination. The second
supplies its old value. An array element, record field or dereferenced
pointer can also receive a value. A constant or a `LET` binding cannot.

Write `==` followed immediately by an operator to use the destination as
the first operand. A compound update selects the destination once. This
matters when a subscript calls a function. The operator keeps its ordinary
precedence.

| Update | Equivalent for a simple variable |
| --- | --- |
| `x==+1` | `x=x+1` |
| `x==-1` | `x=x-1` |
| `x==*2+3` | `x=(x*2)+3` |
| `x==*(2+3)` | `x=x*(2+3)` |
| `x==RSH 1` | `x=x RSH 1` |
| `x==&$7F` | `x=x & $7F` |

The same form works with division, `MOD`, `LSH`, `OR` and `XOR`.
You can also write `==REM` for `==MOD`. In an expression, use `MOD`.
In a condition a single `=` asks whether two values are equal.

## IF as a statement or a value

### **Listing 7–1.** Award an extra ship

```action
MODULE EXTRASHIP
USE SYS

PROC Main()
  BYTE ships
  LET score=500
  ships=2
  LET bonus=IF score>=500 THEN 1 ELSE 0 FI
  ships==+bonus
  IF ships=0 THEN
    SYS.PrintE("GAME OVER")
  ELSEIF ships=1 THEN
    SYS.PrintE("LAST SHIP")
  ELSE
    SYS.PrintBE(ships)
  FI
RETURN

ENDMODULE
```

```output
3
```

Tests run in order. The first true test wins. Any number of `ELSEIF`
branches can follow. An `IF` statement may omit `ELSE`. The value form
requires it. Only one result expression is evaluated.

## Selecting with CASE

Use `CASE` when several alternatives depend on one value. The selector
is evaluated once. List constants after `WHEN`, separated by commas.
`TO` includes both endpoints of an ascending integer range.

### **Listing 7–2.** Classify a hit

```action
MODULE HITS
USE SYS

PROC Main()
  LET hit=8
  LET shield=1
  LET loss=CASE hit OF
    WHEN 0 THEN 0
    WHEN 1 TO 9 IF shield#0 THEN 1
    WHEN 1 TO 9 THEN 2
    ELSE 3
  ESAC
  SYS.PrintBE(loss)
RETURN

ENDMODULE
```

```output
1
```

A guard after `IF` runs only when a label matches. A false guard lets
the search continue. Set `shield` to 0 and the second range gives 2.
Without the first guard the two ranges would overlap illegally. Labels
must fit the selector. Each accepted arm ends the search.

For a statement, put statements after each `THEN`. An unmatched value
continues after `ESAC` if you omit `ELSE`. For an integer or enumeration
**expression**, give one expression per arm and include `ELSE`.

## Choosing a result type

In an `IF` or `CASE` expression every result must have the same integer
type or belong to the same enumeration. The compiler checks all arms,
including ones that will never run. Convert inside the arms. For a
`CARD` named `score`, write `IF ready THEN score ELSE CARD(0) FI`.
A type on the surrounding `LET` cannot resolve mismatched arms.

Tests, arguments, indexes and return expressions can all use a selected
value. The final `FI` or `ESAC` marks the end of the expression. See the
[selection guide](../../docs/tutorials/IF_CASE_EXPRESSIONS.md) for nested
examples and [Chapter 11](11-records.md) for enumeration labels.

> **Try it.** Change the hit to 0, then to 10. Work out which tests are
> skipped on each run. The two results are 0 and 3.

## Counting with FOR

Declare the counter before the loop. `FOR i=1 TO 5 DO` visits 1, 2, 3,
4 and 5. The default step is one. `FOR i=5 TO 1 STEP -2 DO` visits 5, 3
and 1. End the body with `OD`. An initial value already beyond the limit
in the direction of travel skips the body.

`FOR` sets the counter to its starting value, then evaluates the
inclusive limit **once**. In `FOR i=1 TO LastWave() DO`, the function
sees `i=1` and runs even if the body never executes. Each time you
enter the loop, `FOR` captures a fresh limit.

Choose a nonzero constant step for portability. For a changing limit
or a calculated step, use `WHILE` and update the counter yourself.
See [Loop limits in Appendix F](../action-36.md#loop-limits).

## Testing before or after a pass

| Form | When does the body run? |
| --- | --- |
| `WHILE test DO ... OD` | While the test is true. The first test may skip the body. |
| `DO ... UNTIL test OD` | At least once. A true test at the end stops the loop. |
| `DO ... OD` | Repeatedly until control leaves the loop. |

### **Listing 7–3.** Find the first empty slot

```action
MODULE FREESLOT
USE SYS

BYTE ARRAY slots(5)=[4 2 0 7 0]

PROC Main()
  BYTE i
  i=0
  WHILE i<5 DO
    IF slots(i)=0 THEN EXIT FI
    i==+1
  OD
  SYS.PrintBE(i)

  DO
    SYS.PrintB(i)
    i==-1
  UNTIL i=0
  OD
  SYS.PutE()
RETURN

ENDMODULE
```

```output
2
21
```

`EXIT` leaves the innermost loop, even inside an `IF` or `CASE`. The
first loop stops at index 2 before the increment. The second prints 2
and 1 without a separator. `SYS.PutE()` finishes the line. A `RETURN` would
leave the entire routine.

> **Check the first pass.** If the first slot is empty, the countdown
> starts at zero and the byte wraps to 255. To skip the countdown in that
> case, use `WHILE i>0 DO` and remove the `UNTIL` test.

## Nesting a test inside a loop

The Atari has picked a secret number. Each guess gets one of three
answers. A correct guess ends the game immediately. To make the game
easy to check, let the computer try 2, 4, 6 and 8 in order.

### **Listing 7–4.** Guess an even number

```action
MODULE GUESSING
USE SYS

PROC Main()
  BYTE guess
  LET secret=6
  FOR guess=2 TO 8 STEP 2 DO
    SYS.PrintB(guess)
    IF guess<secret THEN
      SYS.PrintE(" TOO LOW")
    ELSEIF guess>secret THEN
      SYS.PrintE(" TOO HIGH")
    ELSE
      SYS.PrintE(" RIGHT")
      EXIT
    FI
  OD
  SYS.PrintE("DONE")
RETURN

ENDMODULE
```

```output
2 TOO LOW
4 TOO LOW
6 RIGHT
DONE
```

Pair each opening word with its closing word, starting from the inside.
`FI` closes the choice of answers. `OD` closes the loop. The first
two guesses reach `OD` and the loop adds 2. On the third pass both
comparisons fail. `EXIT` takes control straight to `SYS.PrintE("DONE")`.
The loop never tries 8.

## Leaving an arm empty

Suppose the game gives hints only for the first two guesses.
Set `secret` to 5 and replace the first line of the `IF` with these lines.

```text
IF guess>4 AND guess#secret THEN  ; Withhold the hint
ELSEIF guess<secret THEN
```

The first arm contains a comment and no instructions. Older manuals
call this a **null statement**. When the test succeeds, control goes
straight past `FI`. Move `SYS.PrintB(guess)` into each arm that prints a
message so a silent guess leaves no stray digit. Now you see two
low guesses followed by DONE.

> **Try it.** In the original listing, set `secret` to 5. Two guesses
> are low and two are high. [Chapter 8](08-routines.md#dividing-a-game-into-routines)
> shows how to report that the player ran out of guesses.
