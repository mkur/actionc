# 18. Error handling

Each target hit earns ten points. Try two keys for the hit count,
5 and X. Can you pass the bad key back to the caller before doing
the multiplication?

> **Build setting.** On Atari, `?` and `ON` require MIR6502. Both
> runtimes work. With the classic backend, use
> [`CASE` as in Listing 16–6](16-variants.md#returning-a-variant-from-a-function).

### **Listing 18–1.** Award points only for a digit

```action
MODULE TARGETS
USE SYS

TYPE Number=VARIANT [
  OK [BYTE value]
  ERROR [CHAR key]
]

Number FUNC Decode(CHAR key)
  IF key<'0 OR key>'9 THEN
    RETURN(Number.ERROR(key))
  FI
RETURN(Number.OK(key-'0))

Number FUNC Points(CHAR key)
  LET hits=Decode(key)?
RETURN(Number.OK(hits*10))

PROC Show(CHAR key)
  CASE Points(key) OF
    WHEN Number.OK(n) THEN
      SYS.PrintBE(n)
    WHEN Number.ERROR(bad) THEN
      SYS.Print("BAD KEY ")
      SYS.Put(bad)
      SYS.PutE()
  ESAC
RETURN

PROC Main()
  Show('5)
  Show('X)
RETURN

ENDMODULE
```

```output
50
BAD KEY X
```

## Checking a result

The question mark checks the value returned by `Decode`. On
`OK(5)`, `hits` gets 5 and `Points` returns `OK(50)`. On
`ERROR('X)`, `Points` immediately returns a failure carrying X.
Passing the error to the caller this way is called **forwarding**.
The caller uses `CASE` to decide what to print.

> **Try it.** Replace `Show('X)` with `Show('0)`. Zero is a valid
> hit count. The second line becomes 0.

## Handling an error in a procedure

Two keys set the ship’s column and row. In
[Listing 16–6](16-variants.md#returning-a-variant-from-a-function)
a bad row still let the ship move across. This time require **both**
digits before moving. A procedure has no result to carry a failure
back to its caller, so give it a **handler** with `ON`.

### **Listing 18–2.** Move only if both keys are digits

```action
MODULE GRID
USE SYS

TYPE Digit=VARIANT [
  OK [BYTE value]
  ERROR [CHAR key]
]
BYTE x,y

Digit FUNC Decode(CHAR key)
  IF key<'0 OR key>'9 THEN
    RETURN(Digit.ERROR(key))
  FI
RETURN(Digit.OK(key-'0))

PROC MoveTo(CHAR column,row)
  ON CHAR(key)
    BEGIN
      SYS.Print("BAD DIGIT ")
      SYS.Put(key)
      SYS.PutE()
      RETURN
    END

  LET across=Decode(column)?
  LET down=Decode(row)?
  x=across
  y=down
RETURN

PROC Main()
  MoveTo('3,'7)
  MoveTo('5,'X)
  SYS.PrintB(x)
  SYS.Print(",")
  SYS.PrintBE(y)
RETURN

ENDMODULE
```

```output
BAD DIGIT X
3,7
```

The handler is one statement. Here `BEGIN` and `END` group four
statements so you can print the bad key before returning.

The first call stores 3 and 7. On the second call `across` gets 5.
The row check fails. The `ON CHAR(key)` handler receives X, prints
the message and returns from `MoveTo`. Neither assignment runs.

> **Try it.** Move `x=across` just above `LET down=Decode(row)?`.
> The last line becomes 5,7. An early return leaves earlier
> assignments in place.

## Checking a statement

Only waves 1 through 3 are available. If the player asks for wave 4,
keep the current wave. The check needs to tell you only whether you
can proceed, so its `OK` alternative carries no value.

### **Listing 18–3.** Keep the last valid wave

```action
MODULE WAVES
USE SYS

TYPE Status=VARIANT [
  OK
  ERROR [BYTE wave]
]
BYTE current=[1]

Status FUNC Check(BYTE n)
  IF n<1 OR n>3 THEN
    RETURN(Status.ERROR(n))
  FI
RETURN(Status.OK)

PROC SelectWave(BYTE n)
  ON BYTE(bad) RETURN

  Check(n)?
  current=n
RETURN

PROC Main()
  SelectWave(2)
  SYS.PrintBE(current)
  SelectWave(4)
  SYS.PrintBE(current)
RETURN

ENDMODULE
```

```output
2
2
```

Read `Check(n)?` as a complete statement. On success, continue
with the assignment. On failure, run the matching handler. Here
its single statement is `RETURN`. The second call therefore leaves
`current` at 2 and `Main` prints it again.

## Choosing the form of a check

| Success alternative | Where the check belongs |
| --- | --- |
| `OK [BYTE value]` | In an expression such as `LET hits=Decode(key)?`. |
| `OK` | On its own, as in `Check(n)?`. |

Use `CASE` when you want to recover and continue in the same routine.
Every path through an `ON` handler must return.

> **Try it.** Change `SelectWave(4)` to `SelectWave(3)`.
> Both checks now succeed. You see 2 followed by 3.

## Returning early on a failed read

A saved game uses two bytes per score, **high byte first**. Try
reading two scores from a three-byte array. You need no disk.

### **Listing 18–4.** Read a score one byte at a time

```action
MODULE SCORES
USE SYS

TYPE Read<T>=VARIANT [
  OK [T value]
  ERROR [BYTE offset]
]
BYTE ARRAY data(3)=[1 44 2]
BYTE pos=[0]

Read<BYTE> FUNC Next()
  IF pos>=ELEMENTS(data) THEN
    RETURN(Read<BYTE>.ERROR(pos))
  FI
  LET b=data(pos)
  pos==+1
RETURN(Read<BYTE>.OK(b))

Read<CARD> FUNC Score()
  LET high=Next()?
  LET low=Next()?
  LET n=(CARD(high) LSH 8)%low
RETURN(Read<CARD>.OK(n))

PROC Show()
  ON BYTE(offset)
    BEGIN
      SYS.Print("MISSING BYTE AT ")
      SYS.PrintBE(offset)
      RETURN
    END

  SYS.PrintCE(Score()?)
RETURN

PROC Main()
  Show()
  Show()
  SYS.PrintE("DONE")
RETURN

ENDMODULE
```

```output
300
MISSING BYTE AT 3
DONE
```

The first call reads 1 and 44. Shifting 1 left eight places gives
256. The bitwise `%` combines it with 44 to give 300.

> **Try it.** Use `BYTE ARRAY data(4)=[1 44 2 0]`. The second score
> is now 512. The zero is a perfectly good low byte.

## Following the missing byte

Return to the three bytes in Listing 18–4. The first call to `Show`
has left `pos` at 2. The second call gets the high byte of the next
score and advances `pos` to 3. What happens when it asks for the
low byte?

![The first score uses bytes 1 and 44 at offsets 0 and 1. The second starts with 2 at offset 2. Its low byte at offset 3 is missing.](../images/short-read.svg)

**Figure 18–1.** The dashed box marks the next byte the reader needs.
The bounds check in `Next` stops the read before it touches `data(3)`.

| Routine | Where control goes | Result or output |
| --- | --- | --- |
| `Next` | The index has reached the end of the array. | `Read<BYTE>.ERROR(3)` |
| `Score` | The second `Next()?` returns early. | `Read<CARD>.ERROR(3)` |
| `Show` | `Score()?` runs the handler and skips `SYS.PrintCE`. | `MISSING BYTE AT 3` |
| `Main` | Execution continues after the second `Show()`. | `DONE` |

## Which type has to match?

`Score` can forward the failure because both result types carry
exactly the same error type, `BYTE`. Their success types differ.
`Next` reads a byte and `Score` assembles a word.

`Show` declares `ON BYTE(offset)`. The type after `ON` describes
the error field. Writing `ON CARD(offset)` because a score is a
`CARD` would leave this check without a handler. The compiler
rejects that change.

## What has already happened?

Each `?` checks one result in its own routine. The first `Next()`
of the second score has already advanced `pos`. The next call
to `Show` would try offset 3 again. It would fail on the **first**
check in `Score` and skip the second read entirely.

If you want to retry from the beginning of a score, save `pos`
before calling `Score`. Use `CASE Score() OF` in the caller and
restore that saved position on failure. For a real file you also
need a way to reposition the device.

## Reading a score with CIO

A real file can end early or a device can report an error.
The [Atari CIO module](../../embedded/modules/atari/cio.act) gives
each failure a one-byte `CIO.IOError` code.

Suppose the file starts with a one-byte version followed by the
high byte and low byte from Listing 18–4. This fragment belongs
in a module with `USE ATARI.CIO` and `USE ATARI.CIO.BUFFER AS Buf`.
The caller opens the channel, calls `Buf.InitReader` and passes
the address of the reader.

```text
TYPE Score=VARIANT [
  POINTS [CARD n]
  SHORT_FILE
  IO_ERROR [BYTE status]
]

Score FUNC ReadScore(Buf.Reader POINTER input)
  ON CIO.IOError(reason)
    CASE reason OF
      WHEN CIO.IOError.END_OF_FILE THEN
        RETURN(Score.SHORT_FILE)
      ELSE
        RETURN(Score.IO_ERROR(BYTE(reason)))
    ESAC

  Buf.SkipBytes(input,1)?
  LET high=Buf.ReadByte(input)?
  LET low=Buf.ReadByte(input)?
RETURN(Score.POINTS((CARD(high) LSH 8)%low))
```

`Buf.SkipBytes` and `Buf.ReadBytes` return `CIO.Result` with an empty
`OK`. Check them as statements. Both operations require the full
byte count and can span several refills.

After the version byte, each successful `Buf.ReadByte` supplies one
byte. All three checks report failures as `CIO.IOError`. The handler
recognizes end of file by name. Its `ELSE` arm preserves every other
status, including device-specific codes. An `ON BYTE(status)` handler
would miss both failures because the enum has its own type.

| File bytes in hexadecimal | Result |
| --- | --- |
| `01 01 2C` | `Score.POINTS(300)`. Skip version 1 and read 1 × 256 + 44. |
| `01 01` | `Score.SHORT_FILE`. The low byte is missing. |

## Closing the file

Save the result of `ReadScore`, close the channel and then use
`CASE` on the saved result. It has three alternatives, so
`ReadScore(input)?` would be an error. An early return does no
cleanup. The [Koala loader in `samples/graphics/koala/koala.act`](../../samples/graphics/koala/koala.act)
preserves a read error if closing the file also fails.

For one character, use `CIO.GetD` directly. This function owns
channel 2 after a successful open. It saves both results before
checking either one.

```text
CIO.Value<CHAR> FUNC FirstCharacter(STRING path)
  CIO.Open(2,path,CIO.READ_ONLY,0)?
  LET input=CIO.GetD(2)
  LET closed=CIO.Close(2)
  LET ch=input?
  closed?
RETURN(.OK(ch))
```

If the file is empty, `input?` forwards `.END_OF_FILE`. If it
contains the byte `$88`, the function can return that character.
Only the device status marks the end of the file. The
[digit example](../../samples/option-result/main.act) shows how
one `ON CIO.IOError(e)` handler covers open, read and close.

On an open output channel, `CIO.PutD(channel,ch)?` writes one
character. For a special command taking a string specification,
use `CIO.XIO(channel,command,aux1,aux2,spec)?`. Commands start at
`$0E`. Both calls return `CIO.Result`, so check them as statements.

When the end of the file is a normal way to finish, you may need
the final bytes. Use `CIO.BGet` for a block, replacing the former
`CIO.ReadBlock`. Match `.OK(part)` and `.ERROR(e)` or write
`LET part=CIO.BGet(channel,dest,size)?`. Process `part.count` bytes
before stopping when `part.atEnd` is set.

## Returning an absent value

A missing digit may be an ordinary answer. If the function also
returns an option, a single `?` can pass that answer back.

### **Listing 18–5.** Score an optional digit

```action mir6502
MODULE DIGITS
USE SYS
USE Option FROM OPTIONS

Option<CARD> FUNC Points(Option<BYTE> digit)
  LET n=digit?
RETURN(.SOME(CARD(n)*100))

PROC Show(Option<BYTE> digit)
  CASE Points(digit) OF
    WHEN .SOME(n) THEN SYS.PrintCE(n)
    WHEN .NONE THEN SYS.PrintE("NO DIGIT")
  ESAC
RETURN

PROC Main()
  Show(.SOME(7))
  Show(.SOME(0))
  Show(.NONE)
RETURN
ENDMODULE
```

```output
700
0
NO DIGIT
```

On the second call, `n` is zero and the multiplication runs. On
the third, `Points` returns the `NONE` of `Option<CARD>` immediately.
There is no error to pass to an `ON` handler.

You can define your own option with exactly two alternatives,
`SOME` with one field and `NONE` with no fields. The input and result
can hold different types. In a procedure or a function that returns
another kind of value, use `CASE` to decide what absence means.

## Syntax and rules

On Atari the MIR6502 backend supports checked results. A checked
result is a variant with exactly two alternatives named `OK` and
`ERROR`. The type name, field names and order of the alternatives
are up to you. Older programs can also use `FAILED` in place of
`ERROR`. The standard library uses `ERROR`.

| Form | Rule |
| --- | --- |
| [`OK [T value]`](#checking-a-result) | Carry one success value of type `T`. Check it in an expression. |
| [`OK`](#checking-a-statement) | Carry no success value. Check it as a statement. |
| `ERROR [E error]` | Carry exactly one error of type `E`. |
| `LET n=Next()?` | Evaluate the call once. On success bind a copy of the value. |
| [`Check(n)?`](#choosing-the-form-of-a-check) | Continue to the next statement on an empty `OK`. |
| `n=Next()?+1` | A failure skips the addition and the assignment. Earlier effects remain. |
| [`ON E(err) RETURN`](#handling-an-error-in-a-procedure) | In a procedure, return to the caller on an error of type `E`. |
| `ON E(err) BEGIN … END` | Group several statements in one handler. Every path must return. |
| [`ON E(err) CASE err OF … ESAC`](#reading-a-score-with-cio) | Match an error variant. A function must return a value of its declared result type on every path. |

### Where a failed check goes

For a result carrying an error, use the following rules.

| What the routine declares | What happens on failure |
| --- | --- |
| A matching `ON` | Run the handler, even if the function could forward the error. |
| No match, but a checked function result with the same error type | [Forward the error](#following-the-missing-byte) in the function’s own `ERROR` alternative. |
| Neither | The compiler rejects the check. Supply a handler or use `CASE`. |

**Handlers.** Put `ON` after local declarations and any initial
`USE ALL FROM` lines, before the first executable statement. Declare
at most one handler per error type. The error name is read-only.
A handler can use names visible at its declaration. Initialize any
local it reads before the first check that can reach it. Inside a
handler, use `CASE` for another operation that can fail. Nested
`ON` declarations and `?` are illegal there.

**Checks.** A skipped branch performs no check. You cannot assign
to an extracted value or take its address. Constants, static
initializers and `SIZEOF` operands cannot perform checks.
An invalid variant tag still raises [Atari runtime error 105](../../docs/ATARI_RUNTIME_ERRORS.md).
