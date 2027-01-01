# 8. Procedures and functions

You have 300 points. How much would you score if you hit four
targets worth 25 points each? Use a **function** to calculate
the new amount and a **procedure** to print it. Then print your
original score.

### **Listing 8–1.** Add a bonus without changing the base score

```action
MODULE AWARDS
USE SYS

CARD FUNC Award(CARD base
                BYTE targets,rate)
  base=base+targets*rate
RETURN(base)

PROC Show(CARD amount)
  SYS.Print("POINTS ")
  SYS.PrintCE(amount)
RETURN

PROC Main()
  LET CARD total=300
  Show(Award(total,4,25))
  Show(total)
RETURN

ENDMODULE
```

```output
POINTS 400
POINTS 300
```

## Reading a header

A procedure and a function are both **routines**. A routine’s
**header** declares its name and its **parameters**.
The values you supply in a call are the **arguments**.

In `CARD FUNC Award`, the first `CARD` gives the type of the
result. Inside the parentheses, `CARD base` declares one parameter.
`BYTE targets,rate` declares two more. Put a comma between names
of the same type. Start the next group with its type.

| Parameter | Argument in the call to Award |
| --- | --- |
| `CARD base` | `total` supplies 300. |
| `BYTE targets` | 4 targets |
| `BYTE rate` | 25 points per target |

Read `Show(Award(total,4,25))` from the inside out. `Award` adds
4 × 25 to its copy of 300 and returns 400. That becomes the
argument to `Show`. The next call reads `total` again. Changing
`base` left `total` at 300.

> **Try it.** Change the first call to `Show(Award(total,2,25))`.
> The first line reads POINTS 350. The second still reads POINTS 300.

## Keeping state across calls

The first wave of enemies is wave 1. Each time another wave arrives,
give it the next number. Who should remember the last number?
Keep it inside the function that hands out the numbers.

### **Listing 8–2.** Number the waves

```action
MODULE WAVES
USE SYS

BYTE FUNC NextWave()
  OWN BYTE wave=[0]
  wave==+1
RETURN(wave)

PROC Main()
  LET first=NextWave()
  LET second=NextWave()
  SYS.PrintBE(first)
  SYS.PrintBE(second)
  SYS.PrintBE(first)
RETURN

ENDMODULE
```

```output
1
2
1
```

`OWN` says that calls share one local variable. Its initializer
`[0]` takes effect once. The empty parentheses in `NextWave()`
tell you that the function takes no arguments.

| Statement | Effect on the wave number |
| --- | --- |
| `LET first=NextWave()` | The first call changes 0 to 1. `first` gets 1. |
| `LET second=NextWave()` | The next call changes 1 to 2. `second` gets 2. |
| `SYS.PrintBE(first)` | Reading `first` leaves `wave` at 2. |

After 255 the byte wraps to zero. For a longer game, change the
local and the function result to `CARD` and print with `SYS.PrintCE`.

> **Try it.** Replace the final `SYS.PrintBE(first)` with
> `SYS.PrintBE(NextWave())`. The third line becomes 3. Each call
> advances the counter, even when it’s inside another call.

## Local storage on the Atari

An ordinary Atari local can also keep its value between calls.
Use `OWN` to make that intention clear. To start afresh each time,
put an assignment in the routine body.

A block limits where a name is visible. Entering the block does
not give you a fresh set of storage cells. Avoid calling an active
routine again, whether by recursion or from an interrupt. The
second call can overwrite values the first call still needs.

## Dividing a game into routines

In [Listing 7–8](07-control.md#nesting-a-test-inside-a-loop) the
Atari guesses 2, 4, 6 and 8 until it wins or runs out of guesses.
Either way the last line says DONE. In this bonus round, report
how many guesses it took or tell the player there was no match.

### **Listing 8–3.** Play two bonus rounds

```action
MODULE GUESSING
USE SYS

BYTE FUNC Tries(BYTE secret)
  BYTE guess,count
  count=0
  FOR guess=2 TO 8 STEP 2 DO
    count==+1
    IF guess=secret THEN
      RETURN(count)
    FI
  OD
RETURN(0)

PROC Round(BYTE target)
  LET n=Tries(target)
  IF n=0 THEN
    SYS.PrintE("NO MATCH")
  ELSE
    SYS.Print("GUESSES ")
    SYS.PrintBE(n)
  FI
RETURN

PROC Main()
  Round(6)
  Round(5)
RETURN

ENDMODULE
```

```output
GUESSES 3
NO MATCH
```

`Main` passes 6 to `Round`, where its name is `target`.
`Round` passes it to `Tries`, where its name is `secret`.
The third guess matches. `RETURN(count)` leaves both the loop
and the function. Back in `Round`, `n` gets 3.

The next call sets `count` to zero again. None of the four guesses
matches 5, so the loop finishes. `RETURN(0)` supplies zero.
Even the quickest win takes one guess, so zero always means failure.

Declare each helper before the first routine that calls it.
That’s why `Tries` comes first on the page even though execution
starts in `Main`.

> **Try it.** Add `Round(2)` after `Round(5)`. The last line reads
> GUESSES 1. Which statement makes the first two rounds irrelevant
> to that count?

## Resetting the counter

Keep the third round you added to Listing 8–3. Replace the two
lines `BYTE guess,count` and `count=0` in `Tries` with this one.

```text
  BYTE guess,count=[0]
```

The last line now reads GUESSES 8. On the Atari the initializer
sets the starting count just once. Follow the three calls.

| Call | How the count changes |
| --- | --- |
| `Round(6)` | Three guesses take it from 0 to 3. |
| `Round(5)` | Four more take it to 7. The function returns 0 but leaves 7 in `count`. |
| `Round(2)` | One more takes it to 8. The first guess wins. |

Restore the original two lines to count just the current round.

## Passing storage

A number such as `base` in Listing 8–1 reaches the routine as a
copy converted to the parameter type. Sometimes a routine needs
to work on the caller’s actual data. [Chapter 9](09-arrays.md)
passes a whole table of hits to a function. [Chapter 10](10-pointers.md)
passes the address of one score so a procedure can increase it.

## A note on INLINE

`INLINE` before a routine header requests expansion at the call
site. MIR6502 can substitute a suitable routine’s body for the call.
The optimized classic compiler keeps the call. The caller uses the
same syntax and should see the same result either way.

## Syntax and rules

| Form | Rule |
| --- | --- |
| [`PROC Show(CARD n)`](#reading-a-header) | Declare a procedure. Call it as a statement, as in `Show(300)`. |
| `CARD FUNC Award(…)` | Declare a function with a `CARD` result. Use the call wherever you need that value. |
| `CARD base BYTE targets,rate` | Group parameters by type. Separate all arguments in the call with commas. |
| [`NextWave()`](#keeping-state-across-calls) | Keep the parentheses for an empty parameter or argument list. |
| `RETURN` | Leave a procedure. Execution resumes after the call. |
| [`RETURN(value)`](#dividing-a-game-into-routines) | Leave a function, even inside a loop. Supply a result on every path. |
| `OWN BYTE wave=[0]` | Share one local across calls. Initialize it once. |
| [`count=0`](#resetting-the-counter) | Reset the variable each time execution reaches the assignment. |
| [`INLINE PROC Show(…)`](#a-note-on-inline) | Request expansion. The compiler may keep the call. |

**Arguments.** Supply all the arguments in declaration order.
Some traditional calls let you omit trailing scalar arguments.
An omitted argument has no reliable default. Calls with record
values require all their arguments.
