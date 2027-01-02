# 6. Expressions and operators

You hit three targets worth ten points each and earn a two-point
bonus. Does `2+3*10` give you 32 points or 50?

An **expression** combines values to give a result. Read it in
two passes. First work out which operations go together. Then check
that each result fits in the space available for it.

## Order of operations

Multiplication binds more tightly than addition. The compiler
groups `2+3*10` as `2+(3*10)`. You earn 30 points for the targets
and 2 for the bonus. To count the bonus as two extra targets,
write `(2+3)*10`.

The order in which operators bind is called **precedence**.
Read this table from the top down. Parentheses override the order.

| Operators | What they do |
| --- | --- |
| Leading `+` or `-` | Keep the sign or negate the value |
| `*` `/` `MOD` `LSH` `RSH` | Multiply, divide, take a remainder or shift |
| `+` `-` | Add or subtract |
| `=` `#` `<>` `<` `<=` `>` `>=` | Compare two values |
| `AND` or `&` | Keep bits set in both operands |
| `OR` or `%` | Keep bits set in either operand |
| `XOR` or `!` | Keep bits set in exactly one operand |
| `\|>` | [Pass a value as the first argument of a call](17-generics.md#passing-a-value-to-the-next-call) |

Binary operators on the same row group from left to right.
Compare each pair below. [Appendix B](../reference.md#b-operator-precedence)
gives the complete table, including calls and addresses.

| Expression | Result | With parentheses | Result |
| --- | ---: | --- | ---: |
| `2+3*10` | 32 | `(2+3)*10` | 50 |
| `12/3*2` | 8 | `12/(3*2)` | 2 |
| `2+3 LSH 1` | 8 | `(2+3) LSH 1` | 10 |

The last row shifts a number one bit to the left. Here that doubles
it. On the left you double 3, then add 2. On the right you double
the whole sum.

## Comparing values

With 490 points, have you earned an extra life for reaching 500?
The comparison `score>=500` gives a `BYTE`, 0 for false or 1 for
true. You can save the answer with `LET bonus=score>=500`.
Add ten points to `score` and a fresh comparison gives 1.
The saved answer is still 0.

To test a range, write both comparisons in full. Suppose `x` is 9
and you want to accept values from 4 through 8.

| Expression | What happens |
| --- | --- |
| `4<=x AND x<=8` | 9 passes the first test and fails the second. The answer is false. |
| `4<=x<=8` | The first comparison gives 1. Now `1<=8` is true, so 9 slips through. |

## Choosing the arithmetic width

Your score is 65,535 and you earn one more point. You reserve
a four-byte `LONGCARD` for the new score. Is that enough to keep
the extra point?

### **Listing 6–1.** Two ways to add one

```action
MODULE COUNTER
USE SYS

PROC Main()
  CARD a,b
  LONGCARD narrow,wide
  a=$FFFF b=1
  narrow=a+b
  wide=LONGCARD(a)+b
  SYS.PrintLCE(narrow)
  SYS.PrintLCE(wide)
RETURN

ENDMODULE
```

```output
0
65536
```

`SYS.PrintLCE` prints an unsigned 32-bit number. Both results
have that much storage. The difference is in the addition.

In `a+b` both operands are 16-bit `CARD` values. Adding 1 to
`$FFFF` sets all sixteen bits to zero and carries a 1 out of
the word. The sum has already wrapped to zero when you store it
in `narrow`. In `LONGCARD(a)+b` the first operand is 32 bits wide
before the addition, so the carry fits.

![The 16-bit sum is zero. The 32-bit sum has a single 1 in bit 16.](../images/widening.svg)

**Figure 6–1.** Each group is one byte, most significant first. The
extra 1 is worth 65,536. The Atari stores the low byte first.

> **Try it.** Replace `LONGCARD(a)+b` with `LONGCARD(a+b)`.
> Now both lines read 0. The parentheses put the addition inside
> the conversion, so the carry is lost before you widen the result.

## Converting a value

Write the destination type around the value you want to convert.
`BYTE($1234)` keeps the low eight bits, `$34`. `CARD($FF)` fills
the upper byte with zero. `LONGINT(INT(-1))` copies the sign bit
into the new high bits and stays negative.

An assignment, parameter, return type or `LET` annotation converts
the completed expression. To widen the operation itself, convert
an operand.

## Division and remainder

Your ship must move seven pixels to the left. Each full step
covers three pixels. How many full steps can you take, and how
far do you still have to go?

### **Listing 6–2.** Moving seven pixels to the left

```action
MODULE DIVISION
USE SYS

PROC Main()
  LET INT deltaX=-7
  LET INT stepSize=3
  SYS.PrintIE(deltaX/stepSize)
  SYS.PrintIE(deltaX MOD stepSize)
RETURN

ENDMODULE
```

```output
-2
-1
```

The x coordinate decreases to the left. Integer division drops
the fractional part toward zero. The quotient −2 gives two full
steps to the left. `MOD` gives the remaining distance, one pixel
in the same direction. Put the two parts back together to check
your answer. Two steps of −3 pixels and one of −1 make −7.

| Distance | Step size | Quotient | Remainder |
| ---: | ---: | ---: | ---: |
| −7 | 3 | −2 | −1 |
| 7 | 3 | 2 | 1 |
| −7 | −3 | 2 | −1 |

A nonzero remainder has the sign of the number being divided.
In the last row, changing the sign of the divisor reverses the
sign of the quotient but leaves the remainder alone. Whenever
the quotient and intermediate results fit, you can recover the
original distance `a` with `(a/b)*b + (a MOD b)`.

> **Try it.** Set `stepSize=4`. The ship takes one full step and
> still has three pixels to go. The lines read −1 and −3.

## Moving bits

`LSH` shifts left and `RSH` shifts right. Both insert zero bits,
even for signed data. Bits shifted out are lost. A count of zero
keeps the value. A count at least as large as the operation width
leaves zero. Choose the width before shifting. `CARD(1) LSH 8`
sets bit 8 of a word.

An arithmetic right shift repeats the sign bit. With
`USE MATH.INTEGER AS BITS`, `BITS.AsrI(-3,1)` gives −2. Integer
division of −3 by 2 gives −1. Use `BITS.AsrLI` for a signed long.
See [docs/INTEGER_SHIFTS.md](../../docs/INTEGER_SHIFTS.md).

## Testing two conditions

To earn a medal you must take at least one shot and score at
least five points per shot. What happens at the start of the game?
Enter 0 at each prompt. Press RETURN after each number.

### **Listing 6–3.** Guard a division

```action
MODULE MEDALS
USE SYS

PROC Main()
  SYS.PrintE("POINTS?")
  LET points=SYS.InputC()
  SYS.PrintE("SHOTS?")
  LET shots=SYS.InputB()
  IF shots#0 AND points/shots>=5 THEN
    SYS.PrintE("MEDAL")
  ELSE
    SYS.PrintE("PLAY ON")
  FI
RETURN

ENDMODULE
```

```output
POINTS?
```

```input
0
```

```output
SHOTS?
```

```input
0
```

```output
PLAY ON
```

Here `IF` awards a medal only when both tests pass. Otherwise
the game prints PLAY ON. [Chapter 7](07-control.md#if-as-a-statement-or-a-value)
explains `IF` in full.

The first test asks whether the number of shots is unequal to zero.
With no shots, `shots#0` is false. That settles the whole question.
The Atari skips the division. This is **short-circuit evaluation**.

| Points | Shots | First test | Points per shot | Result |
| ---: | ---: | --- | --- | --- |
| 0 | 0 | False | Skipped | PLAY ON |
| 14 | 3 | True | 4 | PLAY ON |
| 15 | 3 | True | 5 | MEDAL |

> **Try it.** Run the program with 14 points and 3 shots. Then
> raise just the score to 15. The last line changes from PLAY ON
> to MEDAL.

Put the test that makes the division safe on the left. The
compiler rejects a known zero divisor. At run time division by
zero stops the program with [Error 101](../../docs/ATARI_RUNTIME_ERRORS.md).

| First comparison | In an AND condition | In an OR condition |
| --- | --- | --- |
| False | Stop. The answer is false. | Use the second test. |
| True | Use the second test. | Stop. The answer is true. |

A skipped test can include a call. If you need the call to run
every time, save its result with `LET` before testing it.

## Testing two bits

One button sets bit 0 and another sets bit 1. With both pressed,
`buttons` is 3. If both buttons are down, why does `first AND second`
give zero?

### **Listing 6–4.** Check both buttons

```action
MODULE BUTTONS
USE SYS

PROC Main()
  BYTE buttons
  buttons=3
  LET first=buttons & 1
  LET second=buttons & 2
  SYS.PrintBE(first)
  SYS.PrintBE(second)
  SYS.PrintBE(first AND second)
  SYS.PrintBE((buttons & 3)=3)
RETURN

ENDMODULE
```

```output
1
2
0
1
```

A **mask** selects the bits you want to inspect. In a calculation,
`AND` and `&` keep only the bits set in both numbers. The first
mask picks out bit 0, worth 1. The second picks out bit 1, worth 2.
In binary, 01 and 10 have no set bit in common. That explains
the third line.

The last line uses the mask 3, binary 11, to keep both bits.
Comparing the result with 3 gives 1 only when both are set.

> **Try it.** Set `buttons=2` to release the first button. The
> four lines now read 0, 2, 0 and 0.

## Tests and bit masks

Suppose `flags` holds `$A4`, or 10100100 in binary. Count bits
from zero at the right.

| Expression | Result |
| --- | --- |
| `flags & $0F` | `$04`, the low four bits |
| `flags % $02` | `$A6`, with bit 1 set |
| `flags ! $80` | `$24`, with bit 7 inverted |
| `(flags & $80)#0` | 1, because bit 7 is set |
| `flags & $80#0` | 0, because bit 0 is clear |

In the last row the comparison `$80#0` runs first. It gives 1,
so the expression becomes `flags & 1`. Put parentheses around
the mask operation to test the intended bit.

## How Action! chooses an integer type

A literal already has a type when it appears in a calculation.
Decimal and hexadecimal values from 0 through 255 are `BYTE`.
From 256 through 65,535, decimal uses `INT` and hexadecimal uses
`CARD`. The same sixteen bits can mean two different numbers.

| Literal | Type | Value |
| --- | --- | ---: |
| `65535` | `INT` | −1 |
| `$FFFF` | `CARD` | 65,535 |
| `70000` | `LONGINT` | 70,000 |
| `$FFFFFFFF` | `LONGCARD` | 4,294,967,295 |

For mixed integer operands, take the first applicable type in
this order. `LONGCARD` comes first, then `LONGINT`, `CARD`, `INT`
and the byte types. A negative `INT` combined with a `CARD` can
become a large unsigned number. Convert deliberately before a
comparison.

Watch two exceptions. Multiplication of two integers of 16 bits
or less gives an `INT`. A constant byte sum or difference that
no longer fits can widen to `INT`. For example, `200+100` gives
300. If two `BYTE` variables hold 200 and 100, their sum gives
44. Converting either variable to `CARD` before adding restores
the 300.

## Syntax and rules

| Form | Rule |
| --- | --- |
| [`(a+b)*c`](#order-of-operations) | Parentheses group the addition first. Operators on the same level group from left to right when they take two operands. |
| [`LONGCARD(a)+b`](#choosing-the-arithmetic-width) | Widen an operand before adding. Widening the sum afterwards cannot recover a lost carry. |
| [`a/b`, `a MOD b`](#division-and-remainder) | Divide toward zero. The remainder is zero or has the sign of `a`. Guard against a zero divisor. |
| [`x LSH n`, `x RSH n`](#moving-bits) | Shift left or right, filling with zeros. A shift by the full width or more gives zero. |
| [`x#y`, `x<>y`](#comparing-values) | Both mean unequal. A comparison gives 0 or 1. In a condition zero is false and any nonzero integer is true. |
| [`left AND right`](#testing-two-conditions) | In a condition, a false first comparison skips the second. With `OR`, a true first comparison skips the second. |
| [`(flags & mask)#0`](#tests-and-bit-masks) | Test whether any selected bit is set. Use `(flags & mask)=mask` to require all of them. |
| `x & y`, `x % y`, `x ! y` | In a calculation, evaluate both operands for bitwise AND, OR or XOR. |

**Signed division.** Dividing the most negative signed integer
by −1 wraps back to that integer and leaves remainder zero.
Compare [samples/long-integers/long-integers.act](../../samples/long-integers/long-integers.act)
with the [expected output in its README](../../samples/long-integers/README.md).
