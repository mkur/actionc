# 8. Procedures and functions

A procedure performs a task. A function supplies a value. Give each
routine a header, any declarations it needs and the statements to
execute. In the header, parentheses enclose the parameter list. In a
call, they enclose the actual arguments. Keep the parentheses even when
the list is empty.

### **Listing 8–1.** Add a bonus without changing the base score

```action
CARD FUNC Award(CARD base BYTE targets,rate)
RETURN(base+targets*rate)

PROC Show(CARD amount)
  Print("POINTS ")
  PrintCE(amount)
RETURN

PROC Main()
  LET CARD total=300
  Show(Award(total,4,25))
  Show(total)
RETURN
```

```output
POINTS 400
POINTS 300
```

## Reading a header

In `CARD FUNC Award`, the first `CARD` gives the result type. Inside
the parentheses, `CARD base` declares one parameter. `BYTE targets,rate`
declares the next two. Repeat the type when the group changes. The
arguments in a call follow the declared order and are separated by commas.

The first `Show` needs the result of `Award`. The program first computes
4 × 25, adds the 300 and passes 400 to `Show`. Each scalar parameter
receives a converted copy. Changing `base` inside `Award` would leave
`total` alone.

Write `RETURN` to leave a procedure and `RETURN(expression)` to leave
a function. A routine can have several exits. Give every path through
a function a result. An early return inside a loop also leaves the routine.
A procedure call has no result to put in an expression.

## Passing storage

To let a routine change a caller’s byte, declare a `BYTE POINTER`
parameter, pass `@lives` and assign through the pointer. To work on a
sequence, declare a `BYTE ARRAY` parameter and pass its length separately.
The elements remain in the caller’s storage. See [arrays](09-arrays.md)
and [pointers](10-pointers.md).

Supply every declared argument in new code. Some traditional scalar calls
allow trailing arguments to be omitted. An omitted argument supplies no
reliable default. Calls with record values require all their arguments.

## Keeping state across calls

Use `OWN` when a local belongs to the routine itself and should be shared
across calls. Put an assignment in the body when the calculation should
start afresh each time. Use `LET` to name a result for the current call.

### **Listing 8–2.** Number the rounds

```action
BYTE FUNC NextRound()
  OWN BYTE round=[0]
  round==+1
RETURN(round)

PROC Main()
  LET first=NextRound()
  LET second=NextRound()
  PrintBE(first)
  PrintBE(second)
  PrintBE(first)
RETURN
```

```output
1
2
1
```

The initial value is set once. The second call finds 1 in `round` and
leaves 2 there. The first binding still contains its own result.
After 255 the byte will wrap. Change the local, result and print routine
together if you need more rounds.

On Atari, ordinary locals can also retain values across calls. A block
limits where the name is visible. It does not allocate a fresh stack of
local variables. Avoid recursion and calling an active routine again from
an interrupt. A later invocation can overwrite the earlier one’s working
storage. See [routine locals on other targets](../../USAGE.md#persistent-routine-locals).

## Calling through a pointer

Declare `BYTE FUNC POINTER reader()` to hold the address of a function
like `NextRound`. Assign `reader=@NextRound` and call `reader()`.
For a procedure use `PROC POINTER`. Include the parameter types when
the routine takes arguments. The signature tells the compiler how to
pass them and how to interpret the result.

The address operator selects the routine itself. The parentheses in
`NextRound()` run it and give you the next number. Store the address in a
separate pointer and test it against `NULL` before a call if it may be
empty. [Chapter 10](10-pointers.md#choosing-a-routine-at-run-time) uses
this technique to change a calculation.

## A note on INLINE

`INLINE` before a routine header requests expansion at a call site.
Callers use the same syntax. The optimized classic compiler retains an
ordinary call. The experimental MIR6502 backend can expand suitable
routines. A program must give the same answer either way.

> **Try it.** Replace the final `PrintBE(first)` with `PrintBE(NextRound())`.
> The third line becomes 3. Reading a binding never repeats its initializer.
