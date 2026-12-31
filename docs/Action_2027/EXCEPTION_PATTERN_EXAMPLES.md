# Matching values and exceptions in Action!

**Language proposal.** These examples use the proposed `THROW`, `CATCH`
and `TRY … YRT` syntax. Today's compiler supports the [variants and
patterns](../tutorials/VARIANTS.md). It cannot yet compile the exception
examples. The [Atari reader and main procedure](#putting-the-file-examples-together)
complete the first three examples. For a runnable checksum, see the
[explicit result example](GENERIC_ROUTINES_DESIGN.md#recoverable-reads-with-todays-compiler).

## 1. Read until EOF

Sum every byte in a file. An empty file has a sum of zero. If a read
fails halfway through, discard the partial sum.

The caller supplies an open channel and is responsible for closing it.
The first three examples share these declarations and a proposed
library routine, `ReadByte(channel)`.

```text
MODULE SCORES
USE SYS

TYPE NextByte=VARIANT [DATA [BYTE value] END_OF_FILE]
TYPE IOError=VARIANT [CHANNEL_CLOSED DEVICE_ERROR [BYTE code]]
TYPE ScoreError=VARIANT [MISSING_BYTE [BYTE offset]]
```

`ReadByte` returns a `NextByte`. A failed read throws an `IOError`.
The distinction comes from the status returned by Atari CIO.

| What the reader sees | What the caller gets |
| --- | --- |
| Successful read, byte `$88` | `NextByte.DATA($88)` |
| Status `$88` (136) | `NextByte.END_OF_FILE` |
| Status 133 on a closed channel | `THROW IOError.CHANNEL_CLOSED` |
| Another read failure | `THROW IOError.DEVICE_ERROR(status)` |

```text
PROC ShowChecksum(BYTE channel)
  CARD sum
  sum=0
  DO
    CASE ReadByte(channel) OF
    WHEN NextByte.DATA(b) THEN sum==+b
    WHEN NextByte.END_OF_FILE THEN EXIT
    CATCH IOError.CHANNEL_CLOSED THEN
      SYS.PrintE("CHANNEL CLOSED")
      RETURN
    CATCH IOError.DEVICE_ERROR(code) THEN
      SYS.Print("READ ERROR ") SYS.PrintBE(code)
      RETURN
    ESAC
  OD
  SYS.Print("SUM ") SYS.PrintCE(sum)
RETURN
```

The two exits do different jobs. `EXIT` leaves the loop and prints the
sum. `RETURN` leaves the procedure before it can print a misleading sum.
Only the call to `ReadByte` is protected by this `CASE`. A failure in a
handler's print call would go to an outer handler.

| Input, in hexadecimal | Output |
| --- | --- |
| Empty file | `SUM 0` |
| `00 88 FF 01` | `SUM 392` |
| Channel already closed | `CHANNEL CLOSED` |
| `2A` followed by a device failure with status 144 | `READ ERROR 144` |

The [Atari reader](#putting-the-file-examples-together) captures the byte in A and the
status in Y immediately after CIOV. An ordinary call to `SYS.GetD` can
already have transferred control to the [runtime error handler](../ATARI_RUNTIME_ERRORS.md)
before the caller gets a chance to examine the status.

## 2. Require both bytes of a saved score

A high score occupies two bytes, low byte first. Here the file format
decides what EOF means. The reader knows it reached the end. Only the
caller knows which byte it still needed.

```text
BYTE FUNC RequiredByte(BYTE channel,offset)
  BYTE value
  CASE ReadByte(channel) OF
  WHEN NextByte.DATA(b) THEN value=b
  WHEN NextByte.END_OF_FILE THEN
    THROW ScoreError.MISSING_BYTE(offset)
  ESAC
RETURN(value)

CARD FUNC ReadScore(BYTE channel)
  LET lo=RequiredByte(channel,0)
  LET hi=RequiredByte(channel,1)
RETURN(CARD(lo)+(CARD(hi) LSH 8))
```

With just `84` in the file, the first call succeeds and the second
throws `ScoreError.MISSING_BYTE(1)`. A device failure on the second
read still travels out as an `IOError`. No routine turns it into EOF.

## 3. Supply a default only for an empty file

The first time a game runs, its newly created score file can be empty.
Accept that one case as a starting score of zero. A file containing
half a score needs attention.

```text
CARD FUNC StartingScore(BYTE channel)
  LET score=TRY ReadScore(channel)
            CATCH ScoreError.MISSING_BYTE(0) THEN CARD(0)
            YRT
RETURN(score)

PROC ShowScore(BYTE channel)
  CARD score
  TRY
    score=StartingScore(channel)
    SYS.Print("HIGH ") SYS.PrintCE(score)
  CATCH ScoreError.MISSING_BYTE(offset) THEN
    SYS.Print("MISSING BYTE ") SYS.PrintBE(offset)
  CATCH IOError.CHANNEL_CLOSED THEN
    SYS.PrintE("CHANNEL CLOSED")
  CATCH IOError.DEVICE_ERROR(code) THEN
    SYS.Print("READ ERROR ") SYS.PrintBE(code)
  YRT
RETURN
```

The inner `TRY` is an expression. Both `ReadScore` and `CARD(0)` give
a `CARD`, following the [existing expression rules](../tutorials/IF_CASE_EXPRESSIONS.md#exact-result-types-and-conversions).
The literal pattern `MISSING_BYTE(0)` accepts only offset zero. Any
other exception passes to the outer `TRY`. It skips the line that
would have printed the score.

| File contents, in hexadecimal | Output from `ShowScore` |
| --- | --- |
| Empty file | `HIGH 0` |
| `84` | `MISSING BYTE 1` |
| `84 03` | `HIGH 900` |
| `88 00` | `HIGH 136` |
| `84` followed by a device failure with status 144 | `READ ERROR 144` |

## 4. Match an exception with a guard

This independent program uses the same rules in a shop. A failed
purchase tells the player how many coins are missing. The first
handler gives a special message when the player is one coin short.

```text
MODULE SHOP
USE SYS

TYPE ShopError=VARIANT [SOLD_OUT SHORT_BY [BYTE coins]]
BYTE purse,stock

PROC Buy(BYTE price)
  IF stock=0 THEN THROW ShopError.SOLD_OUT FI
  IF purse<price THEN THROW ShopError.SHORT_BY(price-purse) FI
  purse==-price
  stock==-1
RETURN

PROC Offer(BYTE price)
  TRY
    Buy(price)
    SYS.PrintE("SOLD")
  CATCH ShopError.SHORT_BY(n) IF n=1 THEN
    SYS.PrintE("ONE MORE COIN")
  CATCH ShopError.SHORT_BY(n) THEN
    SYS.Print("COINS NEEDED ") SYS.PrintBE(n)
  CATCH ShopError.SOLD_OUT THEN
    SYS.PrintE("SOLD OUT")
  YRT
RETURN

PROC Main()
  purse=4
  stock=1
  Offer(5)
  Offer(7)
  Offer(4)
  Offer(1)
RETURN

ENDMODULE
```

Expected output

```output
ONE MORE COIN
COINS NEEDED 3
SOLD
SOLD OUT
```

On the second offer the first pattern matches, but its guard fails.
Matching continues with the next handler. The first two offers leave
the four coins available for the third because `Buy` checks both
conditions before changing anything. Throwing does not undo a store.

## Putting the file examples together

For a complete proposed `SCORES` program, insert this Atari reader after
the type declarations, before `ShowChecksum`. It adapts the
[existing CIOV code](../../tools/vm-runtime-tests/fixtures/io-result.act).
The status tests are local to this example. They leave the system
library's own error and BREAK handling unchanged.

```text
NextByte FUNC ReadByte(BYTE channel)
  BYTE data,status
  IF channel>7 THEN THROW IOError.DEVICE_ERROR(134) FI
  ; Select the IOCB at channel * 16. A zero length requests one byte
  ; in A. CIOV returns its status separately in Y.
  ASM
    lda channel
    asl a
    asl a
    asl a
    asl a
    tax
    lda #0
    sta $0348,x
    sta $0349,x
    lda #7
    sta $0342,x
    jsr $E456
    sta data
    sty status
  ENDASM
  IF status=$88 THEN RETURN(NextByte.END_OF_FILE) FI
  IF status=133 THEN THROW IOError.CHANNEL_CLOSED FI
  IF status>=128 THEN THROW IOError.DEVICE_ERROR(status) FI
RETURN(NextByte.DATA(data))
```

End the module with this caller after `ShowScore`. Open the file again
to read its first two bytes after the checksum has consumed the stream.
The caller closes the channel after each operation, including a handled
read failure. The example assumes that opening and closing succeed.

```text
PROC Main()
  SYS.Open(1,"D:SCORE.BIN",4,0)
  ShowChecksum(1)
  SYS.Close(1)
  SYS.Open(1,"D:SCORE.BIN",4,0)
  ShowScore(1)
  SYS.Close(1)
RETURN

ENDMODULE
```

With a two-byte `D:SCORE.BIN` containing `84 03`, the same bytes
give a sum of 135 and a score of 900.

```output
SUM 135
HIGH 900
```

## What the examples assume

- Evaluate the `CASE` selector once. Match a returned value against
  `WHEN` arms and a thrown value against `CATCH` arms. The usual coverage
  rules still apply to returned variants.
- Try handlers in source order. Each payload binding belongs to its
  own arm. A failed guard continues the search. If no handler accepts
  the exception, propagate it unchanged.
- Only the selector or the protected `TRY` body is covered. Guards,
  selected arms and handlers run outside that handler's scope.
- These examples catch explicitly thrown variants. They leave the
  existing fatal behavior of `SYS.Panic` and invalid variant tags intact.
