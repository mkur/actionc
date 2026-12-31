# 7. Assignments and control flow

Finish a wave with at least 500 points and you earn an extra life.
You have two lives and 490 points. Is one last hit worth ten points enough?

### **Listing 7–1.** Award an extra life

```action
MODULE LASTHIT
USE SYS

CONST CARD POINTS=10

PROC Main()
  CARD score
  BYTE lives
  score=490
  lives=2
  score==+POINTS
  IF score>=500 THEN
    lives==+1
    SYS.PrintE("EXTRA LIFE")
  FI
  SYS.Print("LIVES ")
  SYS.PrintBE(lives)
RETURN

ENDMODULE
```

```output
EXTRA LIFE
LIVES 3
```

## Updating a value

The assignment `score=490` sets the starting score. The **compound
update** `score==+POINTS` adds ten to the value already there. It has
the same effect here as `score=score+POINTS`.

Read `IF score>=500 THEN` as “if the score is at least 500, then
do the following.” The score is exactly 500, so both statements
between `THEN` and `FI` run. The first adds a life. The second
announces it. The calls after `FI` print the number of lives in either case.

Write `==` followed immediately by the operator. The
[precedence rules in Chapter 6](06-expressions.md#order-of-operations) still apply.

| Update | Equivalent for a simple variable |
| --- | --- |
| `x==+1` | `x=x+1` |
| `x==-1` | `x=x-1` |
| `x==*2+3` | `x=(x*2)+3` |
| `x==*(2+3)` | `x=x*(2+3)` |
| `x==RSH 1` | `x=x RSH 1` |
| `x==&$7F` | `x=x & $7F` |

> **Try it.** Start with 489 points. The score reaches 499. You see only LIVES 2.

## IF as a statement or a value

At the end of a wave, award two lives for 1,000 points or more,
one for 500 through 999 and none below 500. Type 750 and press RETURN.

### **Listing 7–2.** Choose the size of the bonus

```action
MODULE BONUSLIVES
USE SYS

PROC Main()
  BYTE lives
  lives=2
  SYS.PrintE("SCORE?")
  LET score=SYS.InputC()
  LET bonus=IF score>=1000 THEN 2
    ELSEIF score>=500 THEN 1
    ELSE 0
  FI
  lives==+bonus
  SYS.Print("LIVES ")
  SYS.PrintBE(lives)
RETURN

ENDMODULE
```

```output
SCORE?
```

```input
750
```

```output
LIVES 3
```

`SYS.InputC()` reads an unsigned word. The first test fails for 750.
The test after `ELSEIF` succeeds, so the whole `IF` expression gives
`bonus` the value 1. Adding it to 2 leaves three lives.

| Score | At least 1,000? | At least 500? | Bonus |
| ---: | --- | --- | ---: |
| 499 | No | No | 0 |
| 750 | No | Yes | 1 |
| 1,000 | Yes | Skipped | 2 |

Tests run in order. The first true test wins. Each choice is called
an **arm**. You can have as many `ELSEIF` arms as you need. Zero is
false and a nonzero integer is true. In a test, a single `=` asks
whether two values are equal.

An `IF` **statement** can skip all its work, as in Listing 7–1.
An `IF` **expression** must supply a value, so it needs an `ELSE`.
Only the chosen result is evaluated. The closing `FI` marks the end
of the expression.

> **Try it.** Enter 1000. You get LIVES 4. Both comparisons would be
> true, but only the first runs. If you tested for 500 first, even a
> score of 1,000 would earn just one extra life.

## Selecting with CASE

A collision costs energy. Enemy kinds 1 and 2 cause a light hit.
Kinds 3 through 5 cause a heavy hit. Use `CASE` to decide what
to do with the enemy number.

### **Listing 7–3.** Identify a hit

```action
MODULE COLLISION
USE SYS

PROC Main()
  BYTE energy
  energy=10
  LET kind=4
  CASE kind OF
    WHEN 1,2 THEN
      SYS.PrintE("LIGHT HIT")
      energy==-1
    WHEN 3 TO 5 THEN
      SYS.PrintE("HEAVY HIT")
      energy==-3
    ELSE SYS.PrintE("MISS")
  ESAC
  SYS.Print("ENERGY ")
  SYS.PrintBE(energy)
RETURN

ENDMODULE
```

```output
HEAVY HIT
ENERGY 7
```

The value after `CASE` is the **selector**. The program evaluates it
once. Each `WHEN` starts an arm. The first lists two labels separated
by a comma. The second gives a range. Both ends count, so 3, 4 and 5
all select the same arm.

For kind 4 the program prints HEAVY HIT and subtracts three. It then
continues after `ESAC`. Only one arm runs. For any number outside
1 through 5, `ELSE` prints MISS and the energy stays at ten.

Use constant labels that fit the selector. Write integer ranges from
low to high. For an integer selector you can omit `ELSE` in a statement.
If no label matches, execution continues after `ESAC`.

> **Try it.** Change `kind` to 2. Which arm contains that label?
> The two lines are LIGHT HIT and ENERGY 9.

## Choosing a value with CASE

If you only need the amount of damage, give each arm a value.
Replace the `CASE` statement in Listing 7–3 with this calculation.

```text
LET damage=CASE kind OF
  WHEN 1,2 THEN 1
  WHEN 3 TO 5 THEN 3
  ELSE 0
ESAC
energy==-damage
```

For kind 4, the second arm gives 3. The assignment after `ESAC`
subtracts it from `energy`. Now the only line you see is ENERGY 7.

## Guarding a CASE arm

With the shield up, a heavy hit costs just one point. How can you
give the same enemy two different damage values?

### **Listing 7–4.** Let the shield absorb part of a hit

```action
MODULE SHIELD
USE SYS

PROC Main()
  BYTE energy
  energy=10
  LET kind=4
  LET shieldUp=1
  LET damage=CASE kind OF
    WHEN 1,2 THEN 1
    WHEN 3 TO 5 IF shieldUp THEN 1
    WHEN 3 TO 5 THEN 3
    ELSE 0
  ESAC
  energy==-damage
  SYS.Print("ENERGY ")
  SYS.PrintBE(energy)
RETURN

ENDMODULE
```

```output
ENERGY 9
```

Read the second arm in two steps. Is 4 in the range 3 through 5?
Yes. Now is the shield up? Yes again. The result is 1, so the player
keeps nine points of energy.

The extra test after `IF` is a **guard**. It runs only if the label
matches. A false guard lets the search continue. That’s why the next
arm can use the same range. Removing just `IF shieldUp` would leave
two overlapping unguarded ranges, which the compiler rejects.

A guard belongs to its `WHEN` arm. The following `THEN` ends the
test. There’s no separate `FI`. You can guard a `CASE` statement’s
arms in the same way.

## Choosing a result type

In a `CASE` expression, give one value per arm. For an integer or
enumeration selector, include `ELSE`. Both `IF` and `CASE` require
all results to have the same integer type or belong to the same
enumeration. The compiler checks even the arms that never run.

Convert inside the arm. For a `CARD` score, write
`IF ready THEN score ELSE CARD(0) FI`. The literal `0` alone is a
`BYTE`. A type on the surrounding `LET` converts the finished result
too late to make the arms agree. See the tutorial
[Choosing values with IF and CASE](../../docs/tutorials/IF_CASE_EXPRESSIONS.md)
for nested expressions.

> **Try it.** Set `shieldUp` to 0. The guard fails. The next arm
> gives 3 and the display reads ENERGY 7, as in Listing 7–3.

## Counting with FOR

Count down to the next wave. Then draw one star for each life left.
Both jobs have a known number of repetitions.

### **Listing 7–5.** Count down and show the remaining lives

```action
MODULE COUNTDOWN
USE SYS

PROC Main()
  BYTE i
  LET lives=3
  FOR i=3 TO 1 STEP -1 DO
    SYS.PrintB(i)
    SYS.Print(" ")
  OD
  SYS.PrintE("GO")
  SYS.Print("LIVES")
  FOR i=1 TO lives DO
    SYS.Print(" *")
  OD
  SYS.PutE()
RETURN

ENDMODULE
```

```output
3 2 1 GO
LIVES * * *
```

Declare the **counter** before the loop. The first `FOR` sets `i` to 3.
The statements between `DO` and `OD` form the **body**. Each time you
reach `OD`, the loop adds the step and tests again. With `STEP -1`
the counter visits 3, 2 and 1. The next value, 0, is past the limit.

The second `FOR` starts `i` afresh at 1. The default step is one.
The three passes print three stars. `SYS.PutE()` finishes the line.

The start expression runs once. The limit is inclusive, but a step
can skip over it. If the start is already past the limit in the
direction of travel, the body never runs.

| Loop header | Values of `i` in the body |
| --- | --- |
| `FOR i=1 TO 6 STEP 2 DO` | 1, 3, 5 |
| `FOR i=5 TO 1 STEP -2 DO` | 5, 3, 1 |
| `FOR i=5 TO 1 DO` | None. The default step goes up. |

> **Portability.** Use a nonzero constant step. Backends can differ
> in when they read a limit. To keep the original value, save it with
> `LET last=rounds` before the loop and use `TO last`. For a changing
> limit or a calculated step, use `WHILE`. See [Appendix F](../action-36.md#loop-limits).

> **Try it.** Set `lives` to 0. The countdown stays the same. The
> second line reads LIVES with no stars. Which test skips the loop?

## Testing before or after a pass

Where can the next enemy appear? Search five slots from left to right.
Each holds an enemy number or zero for a free slot. Read `slots(i)`
as “the byte in slot `i`,” counting from zero.

### **Listing 7–6.** Find room for an enemy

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
  IF i<5 THEN
    SYS.Print("SLOT ")
    SYS.PrintBE(i)
  ELSE
    SYS.PrintE("FULL")
  FI
RETURN

ENDMODULE
```

```output
SLOT 2
```

| Slot | 0 | 1 | 2 | 3 | 4 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Enemy | 4 | 2 | 0 | 7 | 0 |
| Search | Next | Next | Stop | — | — |

`WHILE` tests before each pass. It allows a read only while `i` is
less than 5. At slot 2, `EXIT` leaves the loop before the increment.
The test after `OD` finds that `i` is still in range.

If every slot is occupied, the last increment takes `i` to 5. The
next test fails before the program can read beyond the table.
[Chapter 9](09-arrays.md#indexing-and-measuring) shows how to get
the count from the array itself.

You can also put both tests at the top. Replace the whole `WHILE`
loop with these three lines.

```text
WHILE i<5 AND slots(i)#0 DO
  i==+1
OD
```

Keep the bounds test on the left. When `i` reaches 5, the first test
fails and the second never reads `slots(5)`. This is the same
[short-circuit evaluation](06-expressions.md#testing-two-conditions)
that protected the division in Listing 6–3.

> **Try it.** Fill both empty slots by changing the initial values
> to `[4 2 6 7 3]`. Both versions print FULL.

## Asking until the answer is valid

The player can start on wave 1, 2 or 3. You need to ask at least
once before you can test the answer. Put the test at the end.

### **Listing 7–7.** Choose a starting wave

```action
MODULE STARTWAVE
USE SYS

PROC Main()
  BYTE wave
  DO
    SYS.PrintE("WAVE (1-3)?")
    wave=SYS.InputB()
  UNTIL wave>=1 AND wave<=3
  OD
  SYS.Print("STARTING WAVE ")
  SYS.PrintBE(wave)
RETURN

ENDMODULE
```

```output
WAVE (1-3)?
```

```input
4
```

```output
WAVE (1-3)?
```

```input
2
```

```output
STARTING WAVE 2
```

Type each number and press RETURN. The first answer, 4, is greater
than 3. The `UNTIL` test is false, so the program asks again. The
second answer, 2, satisfies both tests. The loop ends with 2 in `wave`.

![WHILE tests first and repeats while true. DO runs the body first and repeats while UNTIL is false.](../images/loop-tests.svg)

**Figure 7–1.** Follow the arrows from the top. A true `WHILE` test
starts a pass. A true `UNTIL` test ends the loop.

If you need to test in the middle, write `DO` and `OD` on their own
around the body. Put `IF test THEN EXIT FI` where you want to stop.
Without a way out, this loop repeats forever.

> **Try it.** Enter 3 at the first prompt. You see STARTING WAVE 3
> immediately. The `<=` test includes the last wave.

## Nesting a test inside a loop

In a bonus round, the Atari tries 2, 4, 6 and 8 in order. Give it
a hint after each wrong guess. Stop as soon as it finds the secret.

### **Listing 7–8.** Guess an even number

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

Read the closing words from the inside out. `FI` closes the choice
of answers. `OD` closes the loop. The first two guesses reach `OD`,
so the loop adds 2 each time.

On the third pass both comparisons fail. The `ELSE` arm prints RIGHT.
`EXIT` leaves the innermost loop, even inside an `IF` or `CASE`. The
next statement prints DONE. The loop never tries 8.

| Guess | Arm taken | Next step |
| ---: | --- | --- |
| 2 | `guess<secret` | Reach `OD` and try 4. |
| 4 | `guess<secret` | Reach `OD` and try 6. |
| 6 | `ELSE` | Skip to the line after `OD`. |

A `RETURN` in place of `EXIT` would leave the entire routine. In
that case the program would finish without printing DONE.

> **Try it.** Set `secret` to 5. Now all four guesses reach `OD`.
> You see two low guesses, two high guesses and DONE.

## Leaving an arm empty

Give hints only for the first two guesses. A correct guess should
still win at any time. What should the program do on a late miss?

### **Listing 7–9.** Withhold the last two hints

```action
MODULE HINTS
USE SYS

PROC Main()
  BYTE guess
  LET secret=5
  FOR guess=2 TO 8 STEP 2 DO
    IF guess>4 AND guess#secret THEN
      ; Withhold the hint
    ELSEIF guess<secret THEN
      SYS.PrintB(guess)
      SYS.PrintE(" TOO LOW")
    ELSEIF guess>secret THEN
      SYS.PrintB(guess)
      SYS.PrintE(" TOO HIGH")
    ELSE
      SYS.PrintB(guess)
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
DONE
```

For guesses 6 and 8 the first test succeeds. Its arm contains only a
comment. Older manuals call this a **null statement**. Control goes
straight past `FI` to `OD`. The loop still advances to the next guess
if there is one.

Notice where `SYS.PrintB(guess)` has moved. Listing 7–8 printed the
number before the test. Here each message comes with its own number.
If you printed each guess before the test, the last line would read
`68DONE`. The two silent guesses would leave their digits on the screen.

The last line still says DONE whether the Atari won or ran out of
guesses. [Chapter 8](08-routines.md#dividing-a-game-into-routines)
gives the search to a function so its caller can tell the difference.

> **Try it.** Set `secret` to 8. Guess 6 stays silent. At 8 the test
> `guess#secret` fails, so you see `8 RIGHT` before DONE.

## Syntax and rules

In these forms, `test` is a condition, `a` and `b` are values and
`…` stands for statements or omitted arms.

| Form | Rule |
| --- | --- |
| [`x=value`](#updating-a-value) | Store the value in a writable destination. In a test, `=` means equal. |
| `x==+value` | Select the destination once. Apply the operator with its usual precedence. |
| [`IF test THEN … FI`](#if-as-a-statement-or-a-value) | Run the statements if true. A final `ELSE` is optional. |
| `ELSEIF test THEN …` | Try the next test only if all earlier tests failed. |
| `IF test THEN a ELSE b FI` | Produce one value. The `ELSE` is required. |
| [`CASE x OF … ESAC`](#selecting-with-case) | Read the selector once. Run the first matching arm. Use at least one `WHEN`. |
| `WHEN a,b THEN …` | Match either constant. |
| `WHEN a TO b THEN …` | Match an ascending integer range, including both ends. |
| [`WHEN a IF test THEN …`](#guarding-a-case-arm) | Test the guard after a match. If false, keep looking. |
| [`CASE x OF … ELSE b ESAC`](#choosing-a-value-with-case) | With an integer or enumeration selector, `ELSE` is required for a value and optional for a statement. |
| [`FOR i=a TO b DO … OD`](#counting-with-for) | Count up by one through the limit. The body can run zero times. |
| `FOR i=a TO b STEP n DO … OD` | Add the step after each pass. A negative step counts down. |
| [`WHILE test DO … OD`](#testing-before-or-after-a-pass) | Test before each pass. A false first test skips the body. |
| [`DO … UNTIL test OD`](#asking-until-the-answer-is-valid) | Run the body at least once. Stop when the test succeeds. |
| `DO … OD` | Repeat until control leaves the loop. |
| [`EXIT`](#nesting-a-test-inside-a-loop) | Leave the innermost loop. Continue after its `OD`. |

**Destinations.** An assignment can change a variable, an array element,
a record field or an object reached through a pointer. Constants and
`LET` bindings cannot receive assignments. A compound update selects
the destination once, even when the subscript calls a function.

**Updates.** The [update table](#updating-a-value) shows six common
forms. You can also use division, `MOD`, `LSH`, `OR` and `XOR`.
You can write `==REM` for `==MOD`. In an expression use `MOD`.

**Results.** Use an `IF` or `CASE` value in a calculation, test, argument,
index or return expression. [All arms must agree on the result type](#choosing-a-result-type).
For more on selectors, see [Chapter 11 on enumerations](11-records.md#states-with-names)
and [Chapter 16 on variants](16-variants.md#order-and-coverage).
