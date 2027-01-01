# 13. Real and fixed-point numbers

You scored 900, 700 and 400 points in three games. The total is
2000. What should the scoreboard show for your average? Before
you round it, make sure you still have the fraction.

### **Listing 13–1.** Average three scores

```action
MODULE AVERAGE
USE SYS

PROC Main()
  CARD total
  REAL average
  total=900+700+400
  average=total/3
  SYS.PrintRE(@average)
  average=total/3.0
  SYS.PrintRE(@average)
RETURN

ENDMODULE
```

```output
666
666.666666
```

In the first division both operands are integers. Divide 2000 by 3
and you get 666 with 2 left over. Integer division drops the
remainder. By the time the result reaches the `REAL` variable
`average`, the two thirds of a point are gone.

In the second division, `3.0` makes Action! convert `total` to `REAL`
**before** dividing. Now you can see the fraction. `SYS.PrintRE`
takes the address of the result and ends the line.

> **Try it.** Raise the last score from 400 to 401. Now the total
> divides evenly by three. Both lines read 667.

## Writing a real number

A decimal point or an exponent makes a literal real. The letter E
introduces a power of ten. Both `0.125` and `125E-3` mean one eighth.
To name the divisor in Listing 13–1, declare `CONST REAL GAMES=3.0`
and divide by `GAMES`.

On the Atari a `REAL` occupies six bytes. Five hold up to ten
significant decimal digits. The other carries the sign and exponent.
One eighth fits exactly. Two thirds would take an endless string
of sixes. Allow for a small error when comparing calculated values.

## Getting a whole number

Your average is closer to 667 than to 666. Round it for the
scoreboard and keep the original for the next calculation.

### **Listing 13–2.** Round the average for the scoreboard

```action
MODULE SCOREBOARD
USE SYS

PROC ShowScore(REAL POINTER points)
  CARD rounded
  rounded=CARD(points^)
  SYS.PrintCE(rounded)
RETURN

PROC Main()
  REAL average
  average=2000.0/3
  ShowScore(@average)
  SYS.PrintRE(@average)
RETURN

ENDMODULE
```

```output
667
666.666666
```

`ShowScore` receives the address of `average`. The expression
`points^` reads the six bytes there. `CARD(points^)` rounds the
value to the nearest integer. Only `rounded` gets the whole number,
so the second line still shows the fraction.

> **Try it.** Replace `2000.0/3` with `666.5`. The scoreboard
> still shows 667. The second line now reads 666.5.

## Conversion rules

An exact half rounds away from zero. If `delta` holds −2.5,
`INT(delta)` gives −3. Check that the rounded answer fits the
destination type. For the greatest integer at or below a value,
use `MATH.Floor`. For example, 666.9 rounds to 667 but its floor
is 666.

The compiler rejects a conversion it can evaluate in advance if
the constant has a fractional part. For example, `CARD(666.5)`
is an error. Write `667` if that’s the value you want.

> **Compiler limitation.** In optimized mode, converting a real
> inside `SYS.PrintCE` can print the wrong score. Assign the result
> to `rounded` first, as above. See [Appendix H](../resources.md#h-known-limits).

## Keeping a fraction of a pixel

Your ship moves one and a half pixels per frame. After four frames
it should be six pixels from the start. Taking one step each time
gets you only four pixels. Rounding each step up gets you eight.
How can you make the ship land on six?

### **Listing 13–3.** Move a ship for four frames

```action
MODULE MOTION
USE SYS
USE MATH.Q8_8 AS Q

PROC Main()
  INT x,speed
  BYTE frame
  x=0
  speed=Q.FromRatio(3,2)
  FOR frame=1 TO 4 DO
    x==+speed
    SYS.PrintIE(Q.Trunc(x))
  OD
RETURN

ENDMODULE
```

```output
1
3
4
6
```

Pick a small unit and count in whole units. This is **fixed-point**
arithmetic. The `USE` line gives the Q8.8 library the short name
`Q`. In **Q8.8** an `INT` counts units of 1/256 of a pixel. One
pixel takes 256 units and half a pixel takes 128.
`Q.FromRatio(3,2)` gives you their sum, 384.

| Frame | Stored units | Position in pixels | Pixel drawn |
| ---: | ---: | ---: | ---: |
| 1 | 384 | 1.5 | 1 |
| 2 | 768 | 3 | 3 |
| 3 | 1152 | 4.5 | 4 |
| 4 | 1536 | 6 | 6 |

`Q.Trunc(x)` drops the fraction toward zero for drawing. It leaves
`x` alone. The halves from the first two frames add up to a whole
pixel. Each move costs just one integer addition. To move one
whole pixel, add `Q.One`. Adding 1 advances only 1/256 of a pixel.

> **Try it.** Set `speed=Q.Half`. The ship takes two frames to
> move one pixel. The four lines read 0, 1, 1 and 2.

## Choosing a scale

Start with the largest coordinate the ship needs. A signed Q8.8
position can reach pixel 127. Add one pixel at exactly 127 and the
position wraps to −128. On a wider playfield, keep a separate
whole-pixel coordinate or use a wider integer.

| Format | Units per pixel | Range in pixels |
| --- | ---: | --- |
| [Q8.8](../../docs/FIXED_POINT_Q8_8.md) | 256 | −128 up to but excluding 128 |
| [Q4.12](../../docs/FIXED_POINT_Q4_12.md) | 4096 | −8 up to but excluding 8 |

Both formats use two bytes. Q4.12 gives you sixteen times as many
steps per pixel. It suits small changes in speed. Both formats wrap
on overflow. The [fixed-point sample](../../samples/fixed-point/README.md)
prints the stored integers so you can follow the arithmetic.

## Syntax and rules

| Form | Rule |
| --- | --- |
| [`CONST REAL GAMES=3.0`](#writing-a-real-number) | Supply a signed real literal or an earlier real constant. Put calculations in a routine. |
| `total/3.0` | With a real operand, `+`, `-`, `*` and `/` promote a `BYTE`, `CHAR`, `INT` or `CARD` to `REAL`. Keep `MOD`, shifts and bit operations for integers. |
| [`CARD(average)`](#conversion-rules) | Round a real variable to the nearest integer. Exact halves go away from zero. |
| [`REAL POINTER p`](#getting-a-whole-number) | Pass `@average`. Read or write the number with `p^`. |
| `SYS.InputR(@x)` | Read into a `REAL` variable. |
| `SYS.PrintRE(@x)` | Print a real and end the line. `SYS.PrintR(@x)` leaves the line open. Copy a constant into a variable to take its address. |
| [`Q.FromRatio(3,2)`](#keeping-a-fraction-of-a-pixel) | Represent 1½ at the chosen scale. Add, subtract and compare values at the same scale. |
| `Q.Mul(x,y)`, `Q.Div(x,y)` | Restore the scale after multiplication or division. Check for zero before dividing. |
| `Q.Trunc(x)` | Get the whole part as an ordinary `INT`, dropping the fraction toward zero. |

**Real results.** Give the procedure a destination pointer and
assign through it. The [math library](../../docs/tutorials/REAL.md#use-the-math-library)
does this in `MATH.Sqrt(@x,@root)`. For a complete calculation
with real output, see [samples/real-basics.act](../../samples/real-basics.act).

> **Atari OS.** Both runtimes use the OS floating-point package.
> Its working registers are shared. A real calculation in an
> interrupt routine can spoil one already in progress.
