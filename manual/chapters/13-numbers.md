# 13. Real and fixed-point numbers

Three laps take 37.5 seconds. How long is a lap on average? You
can keep the time in seconds and let `REAL` take care of the decimal
point. Later in this chapter we’ll keep a fraction of a pixel in
an ordinary two-byte integer.

### **Listing 13–1.** Time a lap

```action
MODULE LAPS
USE SYS

CONST REAL Elapsed=37.5

PROC Main()
  BYTE lapsDone
  REAL average
  lapsDone=3
  average=Elapsed/lapsDone
  SYS.PrintRE(@average)
RETURN

ENDMODULE
```

```output
12.5
```

Since `Elapsed` is real, Action! converts the lap count to `REAL`
before dividing. With two integer operands, division discards the
remainder before the assignment. For example, `average=37/lapsDone`
would give exactly 12, even though `average` is real.

`SYS.PrintRE` takes the address of the number and ends the line. Use
`SYS.PrintR` to leave room for a unit such as `" SEC"`. A constant has
no address of its own. To print `Elapsed`, first assign it to a
variable and pass the address of that variable.

Keep `USE SYS` and the qualifier on real input and output calls.
You can read a new time with `SYS.InputR(@time)` if you declare
`REAL time`. The [price example](../../samples/real-basics.act)
shows how to leave the answer on screen until a key is pressed.

## Writing a real number

A decimal point or an exponent makes a literal real. The letter E
introduces a power of ten. Both `0.125` and `125E-3` mean one eighth.
A `CONST REAL` declaration accepts a signed real literal or an earlier
real constant. Put calculations in the procedure.

A real occupies six bytes on the Atari. Five bytes hold up to ten
significant decimal digits. The other byte carries the sign and
exponent. A number like 12.5 fits exactly. One third must be cut
short, so allow for a small error when comparing calculated values.

> **Try it.** Change the elapsed time to `39.0` and run the program.
> Now change the lap count to 2. The two runs give 13 and 19.5
> seconds per lap.

## Getting a whole number

Suppose the scoreboard shows only whole seconds. Keep the precise
average for deciding who won and round a copy for the display.

### **Listing 13–2.** Round the time for the scoreboard

```action
MODULE SCOREBOARD
USE SYS

PROC ShowTime(REAL POINTER seconds)
  CARD rounded
  rounded=CARD(seconds^)
  SYS.PrintCE(rounded)
RETURN

PROC Main()
  REAL lap
  lap=12.5
  ShowTime(@lap)
  SYS.PrintRE(@lap)
RETURN

ENDMODULE
```

```output
13
12.5
```

Pass a real number to a routine with `REAL POINTER`. The parameter
`seconds` holds an address. The expression `seconds^` reads all six
bytes there. Keep the assignment to `rounded` separate. In optimized
mode a real conversion inside the call to `SYS.PrintCE` can print the
wrong number.

To return a real result, give the procedure a destination
pointer and assign through it. This is how the [math library](../../docs/tutorials/REAL.md#use-the-math-library)
returns a square root in `MATH.Sqrt(@x,@root)`.

## Conversion rules

A conversion from a real variable to an integer rounds to the nearest
integer. An exact half goes away from zero. For instance, converting
−2.5 to `INT` gives −3. Check that the rounded answer fits the chosen
type. For the greatest integer at or below a value, use `MATH.Floor`.

The compiler checks a conversion it can evaluate in advance more
strictly. `CARD(12.5)` is an error because the constant has a fractional
part. Write `13` if that’s the value you want.

Use `+`, `-`, `*` and `/` on reals. Keep `MOD`, shifts and bit operations
for integers. A calculation that mixes a `BYTE`, `CHAR`, `INT` or
`CARD` with a real promotes the integer operand.

> **Atari OS.** Real arithmetic uses the OS floating-point package,
> even in a standalone program. Its working registers are shared.
> A real calculation in an interrupt routine can spoil one already
> in progress.

## Keeping a fraction of a pixel

A ball moves one and a half pixels per frame. If we advance it one
pixel each time, it falls behind. If we advance it two, it gets ahead.
Keep the fraction in the position and discard it only when drawing.
With a fixed scale, advancing the ball takes one integer addition
per frame. That saves a call to the floating-point package.

### **Listing 13–3.** Move a ball for four frames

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

The `USE` line gives the fixed-point library the short name `Q`.
In **Q8.8** an `INT` counts units of 1/256. The speed is 384 of those
units. The first addition leaves 384 in `x`. The next brings it to 768,
exactly three pixels. `Q.Trunc` drops the fraction toward zero and
leaves `x` alone.

## Choosing a scale

| Format | Stored value of 1 | Range |
| --- | ---: | --- |
| [Q8.8](../../docs/FIXED_POINT_Q8_8.md) | 256 | −128 up to but excluding 128 |
| [Q4.12](../../docs/FIXED_POINT_Q4_12.md) | 4096 | −8 up to but excluding 8 |

Use ordinary integer addition, subtraction and comparisons at the same
scale. Add `Q.One` to advance one pixel. Adding 1 advances only 1/256
of a pixel. Use `Q.Mul` and `Q.Div` to restore the scale after a product
or quotient. Check for zero before dividing.

Both formats wrap on overflow. A Q8.8 position cannot reach pixel 128.
For a wider playfield, keep a separate whole-pixel coordinate or use
a wider integer. The [fixed-point sample](../../samples/fixed-point/README.md)
prints the stored integers so you can follow the arithmetic.

> **Try it.** Set `speed=Q.Half`. The four positions are 0, 1, 1, 2.
