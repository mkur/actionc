# 16. Variants and pattern matching

In a drawing program the joystick moves the pen and the keyboard
selects a command. A move supplies two distances. A key supplies one
character code. When the controls are idle there’s nothing to send.
A **variant** lets one routine handle all three cases.

### **Listing 16–1.** Move a pen

```action
MODULE PEN
USE SYS

TYPE Event=VARIANT [
  NONE
  KEY [BYTE code]
  MOVE [INT dx,dy]
]
INT x=[20],y=[10]

PROC Handle(Event input)
  CASE input OF
    WHEN Event.MOVE(across,down) THEN
      x==+across
      y==+down
    WHEN Event.KEY(k) THEN SYS.PrintBE(k)
    WHEN Event.NONE THEN RETURN
  ESAC
RETURN

PROC Main()
  Handle(Event.MOVE(12,-3))
  SYS.PrintIE(x)
  SYS.PrintIE(y)
RETURN

ENDMODULE
```

```output
32
7
```

The pen starts at column 20, row 10. A positive horizontal distance
takes it to the right. A negative vertical distance moves it up.
The output gives the new column and row.

## Constructing a value

`Event.MOVE(12,-3)` constructs one value. The arguments supply
`dx` and `dy` in declaration order. The pattern after `WHEN`
works in the opposite direction. It checks for a move and gives
names to the distances. Those names are local to the arm and
you can only read them.

Write `Event.NONE` without parentheses. That alternative needs no
extra data. To change an event, assign a complete new value such as
`next=Event.KEY(65)` to an `Event` variable.

> **Try it.** Add `Handle(Event.KEY(65))` after the move.
> The program prints 65 first. The pen stays at 32, 7.

## Trying the most specific case first

Use the space bar to lift the pen, a digit to pick a color and
any other key to ask for help. All three commands arrive as key
events. The first can be recognized by a literal. For the second,
add a condition to the pattern. This condition is called a **guard**.

### **Listing 16–2.** Interpret a keystroke

```action
MODULE KEYS
USE SYS

TYPE Event=VARIANT [NONE KEY [BYTE code] MOVE [INT dx,dy]]

PROC Command(Event input)
  USE ALL FROM Event
  CASE input OF
    WHEN KEY(32) THEN SYS.PrintE("PEN UP")
    WHEN KEY(k) IF k>=48 AND k<=57 THEN
      SYS.Print("COLOR ")
      SYS.PrintBE(k-48)
    WHEN KEY(_) THEN SYS.PrintE("HELP")
    ELSE RETURN
  ESAC
RETURN

PROC Main()
  Command(Event.KEY(32))
  Command(Event.KEY(51))
  Command(Event.KEY(63))
RETURN

ENDMODULE
```

```output
PEN UP
COLOR 3
HELP
```

The number codes for 0 through 9 run from 48 through 57. The second
call binds `k` to 51. The guard succeeds, so the program subtracts 48.
With 63 the guard fails and matching continues. The underscore in
`KEY(_)` accepts the code without naming it.

## Order and coverage

Action! takes the selector once and tries arms in order. A guard
runs only after its pattern matches. Put `KEY(_)` first and the other
key arms become unreachable. The compiler reports this as an error.

Cover every alternative with unguarded patterns or supply an `ELSE`.
A guard might fail, so it cannot complete the coverage. Here `ELSE`
returns for moves and idle events.

`USE ALL FROM Event` lets us omit `Event.` within `Command`.
This form opens the constructors of a named, non-generic variant
until the end of the routine or enclosing `BEGIN` block. The calls
in `Main` still use their full names.

## Matching a value inside another value

A drawing program can save a command for later playback. Each entry
in the recording is either a wait or an event. To find the moves,
look inside the recorded event in the same pattern.

### **Listing 16–3.** Inspect a recorded move

```action
MODULE PLAYBACK
USE SYS

TYPE Event=VARIANT [NONE KEY [BYTE code] MOVE [INT dx,dy]]
TYPE Command=VARIANT [WAIT [BYTE ticks] SEND [Event item]]
Command next

PROC Main()
  next=Command.SEND(Event.MOVE(-4,0))
  LET saved=next
  next=Command.WAIT(2)
  CASE saved OF
    WHEN Command.SEND(Event.MOVE(dx,0)) THEN
      SYS.Print("HORIZONTAL ")
      SYS.PrintIE(dx)
    WHEN Command.SEND(Event.MOVE(_,_)) THEN
      SYS.PrintE("OTHER MOVE")
    WHEN Command.SEND(_) THEN SYS.PrintE("KEY OR IDLE")
    WHEN Command.WAIT(n) THEN SYS.PrintBE(n)
  ESAC
RETURN

ENDMODULE
```

```output
HORIZONTAL -4
```

The first arm looks inside `SEND` for a move with a vertical distance
of zero. The next accepts any other move. The third handles all
remaining events. `LET` kept a copy of the move when `next` became
a wait.

## What the tag protects

A one-byte **tag** identifies the alternative. The accompanying data,
or **payload**, shares the same space across alternatives. On the
Atari, `Event` needs one tag byte and room for two integers, five
bytes in all.

![Five bytes per event. NONE uses only its tag. KEY uses one more byte for the code. MOVE uses two bytes per distance.](../images/event-bytes.svg)

**Figure 16–1.** Event bytes in hexadecimal. A dash marks an unused
byte of [unspecified value](../../docs/VARIANT_STORAGE_CONTRACT.md).
The two distances are `$000C` and `$FFFD`, or 12 and −3.

Construct the value before reading or copying it. Zero is an invalid
tag. Even `NONE` has a tag of its own. On the Atari an invalid tag
raises `Error(105)` before an arm can run. `ELSE` handles remaining
valid cases. See the [matching guide](../../docs/tutorials/VARIANTS.md)
for copies involving pointers and nested values.

> **Try it.** Replace `CASE saved OF` with `CASE next OF`.
> Which pattern now matches? The program prints the wait time, 2.
