# 6. Expressions and operators

An expression combines values to give a result. Read a calculation in
two passes. First group its operations. Then find the type of each
intermediate result, starting with the innermost group.

## Order of operations

The highest row binds first. Within a row, binary operations group from
left to right. Parentheses override this order.

| Operators | Meaning |
| --- | --- |
| `( )` after a name, `.`, `^` and [`?`](../reference.md#checking-a-result) | Call, convert, index, select a field, follow a pointer or check a result |
| Prefix `+` `-` `@` | Keep the sign, negate or take an address |
| `*` `/` `MOD` `LSH` `RSH` | Multiply, divide, take a remainder or shift |
| `+` `-` | Add or subtract |
| `=` `#` `<>` `<` `<=` `>` `>=` | Compare. Both `#` and `<>` mean unequal. |
| `AND` or `&` | Keep bits set in both operands |
| `OR` or `%` | Keep bits set in either operand |
| `XOR` or `!` | Keep bits set in exactly one operand |

`2+3 LSH 1` gives 8. The shift doubles 3 before the addition. Write
`(2+3) LSH 1` for 10. Division and multiplication share a row, so
`12/3*2` gives 8. Write `12/(3*2)` for 2.

## Tests and bit masks

In a condition zero is false and a nonzero integer is true. A comparison
used as a number produces a `BYTE`, either 0 or 1. Thus `LET alive=lives>0`
saves the answer to a question. Write `low<=x AND x<=high` for a range.
A chained comparison would compare the first answer with `high`.

In a condition made of comparisons joined by `AND` and `OR`, evaluation
stops as soon as the answer is known. In `IF n#0 AND total/n>5 THEN`
the division is skipped when `n` is zero. In a calculation these operators
act on all the bits and evaluate both operands. `2 AND 1` gives zero.

Take `flags=$A5`, or 10100101 in binary. Count bits from zero at the right.

| Expression | Result |
| --- | --- |
| `flags & $0F` | `$05`, the low four bits |
| `flags % $02` | `$A7`, with bit 1 set |
| `flags ! $80` | `$25`, with bit 7 inverted |
| `(flags & $80)#0` | 1, the result of testing bit 7 |

> **Parenthesize a mask.** In `flags & $80#0` the comparison runs first.
> The resulting expression tests bit 0, even though the mask says `$80`.

## Choosing the arithmetic width

An integer literal has a type before you store it. From 0 through 255,
decimal and hexadecimal literals are `BYTE`. From 256 through 65,535 the
decimal form uses `INT` and the hexadecimal form uses `CARD`. Thus `65535`
denotes −1 as an `INT`, while `$FFFF` denotes 65,535. Larger literals use
32 bits. Write `70000` for a positive `LONGINT` or `$FFFFFFFF` for the
largest `LONGCARD`.

For mixed integer operands, take the first applicable type in this list.
`LONGCARD` takes priority over `LONGINT`, then `CARD`, then `INT`, then
the byte types. A negative `INT` combined with a `CARD` can therefore
become a large unsigned number. Convert deliberately before a comparison.

Watch two special cases. Multiplying two operands of 16 bits or less gives
an `INT`. Adding or subtracting two variable bytes stays byte-sized, but
a constant byte sum or difference that no longer fits can widen to `INT`.
For example, `200+100` gives 300. If two `BYTE` variables hold 200 and
100, their sum gives 44. Converting either variable to `CARD` before
adding restores the 300.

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

Both operands in `a+b` are 16 bits wide. Their sum wraps to zero before
the assignment. `LONGCARD(a)` converts the first operand before the
addition. Now there is room for the carry.

![The 16-bit sum is zero. The 32-bit sum has a single 1 in bit 16.](../images/widening.svg)

**Figure 6–1.** Each group is one byte, most significant first. The extra
1 is worth 65,536. Memory holds the bytes in the reverse order on Atari.

## Converting a value

Write the destination type around an expression. `BYTE($1234)` keeps the
low eight bits, `$34`. `CARD($FF)` fills the upper byte with zero.
`LONGINT(INT(-1))` copies the sign bit into the new high bits and stays
negative. With equal widths a conversion can change the interpretation
without changing any bits.

An assignment, parameter, return type or `LET` annotation converts the
completed expression. `LONGCARD(a+b)` is too late to recover the lost
carry in Listing 6–1. To widen the operation itself, convert an operand.

## Division and remainder

Integer division drops the fractional part toward zero. `MOD` gives the
remainder with the dividend’s sign. For values whose quotient fits,
`(a/b)*b + (a MOD b)` recovers `a` when the intermediate operations
also fit. The most negative signed integer divided by −1 wraps back to
itself and has remainder zero.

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

The player’s x coordinate decreases when moving left. The quotient `-2`
means two full steps to the left, three pixels each. The remainder `-1`
means one more pixel in the same direction.

A zero divisor known at compile time is an error. A zero encountered at
run time stops the operation with [Error 101](../../docs/ATARI_RUNTIME_ERRORS.md).
If the step size comes from the player, you can guard the division with
`IF stepSize=0 THEN INT(0) ELSE deltaX/stepSize FI`.
Only the chosen expression runs.

## Moving bits

`LSH` shifts left and `RSH` shifts right. Both insert zero bits, even for
signed data. Bits shifted out are lost. A count of zero keeps the value.
A count at least as large as the operation width leaves zero. Choose the
width before shifting. `CARD(1) LSH 8` sets bit 8 of a word.

An arithmetic right shift repeats the sign bit. With
`USE MATH.INTEGER AS BITS`, `BITS.AsrI(-3,1)` gives −2. Integer division
of −3 by 2 gives −1. Use `BITS.AsrLI` for a signed long. See
[signed shifts](../../docs/INTEGER_SHIFTS.md) and compare the
[complete integer program](../../samples/long-integers/long-integers.act)
with its [expected output](../../samples/long-integers/README.md).

> **Try it.** Replace `LONGCARD(a)+b` with `LONGCARD(a+b)` in Listing 6–1.
> Both lines now read zero. Move the cast to `b` alone to recover 65,536.

## Testing two conditions

To earn a medal a player must have taken at least one shot and scored
at least five points per shot. What happens when the game has just
started and the player has taken no shots?

### **Listing 6–3.** Guard a division

```action
MODULE MEDALS
USE SYS

PROC Medal(CARD points BYTE shots)
  IF shots#0 AND points/shots>=5 THEN
    SYS.PrintE("MEDAL")
  ELSE
    SYS.PrintE("PLAY ON")
  FI
RETURN

PROC Main()
  Medal(0,0)
  Medal(14,3)
  Medal(15,3)
RETURN

ENDMODULE
```

```output
PLAY ON
PLAY ON
MEDAL
```

Here `IF` awards a medal only if both tests pass. In the first call
`shots#0` is false, so the division never runs. In the next two calls
the quotients are 4 and 5. Only the last call earns a medal.
[Chapter 7](07-control.md#if-as-a-statement-or-a-value) explains `IF` in full.

| Left test | Right test | AND | OR |
| --- | --- | --- | --- |
| False | False | False | False |
| False | True | False | True |
| True | False | False | True |
| True | True | True | True |

Read down the first two rows. With a false left test, `AND` can stop.
In the last two rows `OR` can stop. This is called **short-circuit
evaluation**. Put the test that makes an operation safe on the left.
A call on the right can be skipped along with the rest of that test.

## Testing two bits

A player holds two buttons. One sets bit 0 and the other sets bit 1.
With both pressed, `buttons` is 3. The masks `buttons & 1` and
`buttons & 2` give 1 and 2. Their bitwise AND gives zero because those
numbers share no set bits. To ask whether both buttons are down, write
`(buttons & 1)#0 AND (buttons & 2)#0` or simply `(buttons & 3)=3`.

> **Try it.** Give the player a medal for any score of 100 or more
> as well. Add `points>=100 OR` before the first test. `Medal(100,30)`
> now earns a medal without evaluating either of the other tests.
