# Part V. Library reference

## 27. The system library

Look up [SYS routines](../embedded/modules/sys.act) by task. Find the
parameter types, return value, side effects and runtime availability
for text, files, memory, graphics, sound and controller input.

## 28. Mathematics

Select a [MATH routine](../embedded/modules/math.act), choose a rounding
rule, convert between representations and compare signed
[integer shifts](../docs/INTEGER_SHIFTS.md) with fixed-point scaling.

## 29. Atari hardware and OS modules

Find OS variables, device registers and constants in
[ATARI.OS](../embedded/modules/atari/os.act), ANTIC, GTIA, PIA and POKEY.
Distinguish read and write meanings at shared addresses.

## 30. Devices and expanded hardware

Read a [disk sector](../samples/sio/README.md), open a
[FujiNet stream](../samples/fujinet/README.md) and detect a
[VBXE board](../samples/vbxe/README.md). Check device requirements
and handle an unavailable peripheral.

# Part VI. Practical programming

## 31. Making a program fit

Budget bytes for data, code and runtime routines. Inspect a load file,
compare a cartridge build with a [standalone program](../samples/standalone/standalone-runtime.act)
and reserve room for screen buffers.

## 32. Loops and arithmetic on the 6502

Move work out of a loop, trade calculation for a table and choose an
index width. Compare listings and measure a change with the
[benchmark programs](../samples/benchmarks/README.md).

## 33. Porting a cartridge program

Preserve text encoding and original addresses, establish a working
compatibility build and modernize one routine at a time. Follow the
[Toolkit](../samples/toolkit/README.md) and
[TOMS Navigator](../samples/tn/README.md) ports.

## 34. Worked programs

Precompute animation frames in [Boing](../samples/reaction/boing.act),
restore a background with XOR in [Lander](../samples/reaction/README.md)
and follow the organization of [Mr. Robot](../samples/mr-robot/README.md).

# Appendices

## A. Keywords and identifiers

Look up a [reserved keyword](#reserved-keywords), a [contextual keyword](#contextual-keywords-and-built-in-names)
or an [operator or symbol](#operators-and-special-symbols). Follow the
chapter number or appendix letter to the passage that explains it.

Start an [identifier](chapters/04-structure.md#names-and-punctuation) with
an English letter or an underscore. Continue with letters, digits or
underscores. The compiler reads `Score2` and `SCORE2` as the same name.

### Reserved keywords

You can name a variable `format` because `FOR` is only part of that name.
The whole word `FOR` is reserved, even when written `for`.

| Keyword | Meaning | See |
| --- | --- | ---: |
| `AND` | Keep bits set in both operands. Also written `&`. | [6](chapters/06-expressions.md#tests-and-bit-masks) |
| `ARRAY` | Declare a sequence of elements of one type. | [9](chapters/09-arrays.md#indexing-and-measuring) |
| `ASM` | Begin a block of assembly language. | [26](chapters/26-machine-code.md#writing-the-instruction-by-name) |
| `BYTE` | Unsigned 8-bit integer. | [5](chapters/05-variables.md#integer-types) |
| `CARD` | Unsigned 16-bit integer. | [5](chapters/05-variables.md#integer-types) |
| `CHAR` | A byte used for a character. | [5](chapters/05-variables.md#integer-types) |
| `DEFINE` | Give a name to a quoted definition. | [12](chapters/12-source-files.md#define-and-const) |
| `DO` | Begin a loop body. | [7](chapters/07-control.md#testing-before-or-after-a-pass) |
| `ELSE` | Select the fallback arm of `IF` or `CASE`. | [7](chapters/07-control.md#if-as-a-statement-or-a-value) |
| `ELSEIF` | Test another condition if earlier tests failed. | [7](chapters/07-control.md#if-as-a-statement-or-a-value) |
| `EXIT` | Leave the innermost loop. | [7](chapters/07-control.md#testing-before-or-after-a-pass) |
| `FI` | End an `IF`. | [7](chapters/07-control.md#if-as-a-statement-or-a-value) |
| `FOR` | Count from a starting value to a limit. | [7](chapters/07-control.md#counting-with-for) |
| `FUNC` | Declare a routine that returns a value. | [8](chapters/08-routines.md#reading-a-header) |
| `IF` | Test a condition or guard a `WHEN` arm. | [7](chapters/07-control.md#if-as-a-statement-or-a-value) |
| `INCLUDE` | Read another source file at this point. | [12](chapters/12-source-files.md#including-source-text) |
| `INT` | Signed 16-bit integer. | [5](chapters/05-variables.md#integer-types) |
| `LSH` | Shift bits to the left. | [6](chapters/06-expressions.md#moving-bits) |
| `MOD` | Take the remainder after division. | [6](chapters/06-expressions.md#division-and-remainder) |
| `MODULE` | Begin a named module or a traditional source section. | [4](chapters/04-structure.md#calling-the-system-library), [12](chapters/12-source-files.md#splitting-a-working-program) |
| `OD` | End a loop body. | [7](chapters/07-control.md#testing-before-or-after-a-pass) |
| `OR` | Keep bits set in either operand. Also written `%`. | [6](chapters/06-expressions.md#tests-and-bit-masks) |
| `POINTER` | Hold the address of an object or routine. | [10](chapters/10-pointers.md#following-an-address) |
| `PROC` | Declare a routine called as a statement. | [8](chapters/08-routines.md#reading-a-header) |
| `RECORD` | Declare a record type. The usual spelling is `TYPE`. | [11](chapters/11-records.md#fields-and-layout) |
| `RETURN` | Leave a routine. A function supplies its result in parentheses. | [8](chapters/08-routines.md#reading-a-header) |
| `RSH` | Shift bits to the right. | [6](chapters/06-expressions.md#moving-bits) |
| `SET` | Supply a traditional compiler setting. | [12](chapters/12-source-files.md#syntax-and-rules) |
| `STEP` | Set the amount added to a `FOR` counter each time. | [7](chapters/07-control.md#counting-with-for) |
| `THEN` | Begin the selected arm of an `IF` or `WHEN`. | [7](chapters/07-control.md#selecting-with-case) |
| `TO` | Give the inclusive limit of a loop or a `WHEN` range. | [7](chapters/07-control.md#counting-with-for) |
| `TYPE` | Define a named data type. | [11](chapters/11-records.md#fields-and-layout) |
| `UNTIL` | Stop a loop when the test at the end succeeds. | [7](chapters/07-control.md#asking-until-the-answer-is-valid) |
| `WHILE` | Test before each pass through a loop. | [7](chapters/07-control.md#testing-before-or-after-a-pass) |
| `XOR` | Keep bits set in exactly one operand. Also written `!`. | [6](chapters/06-expressions.md#tests-and-bit-masks) |

### Contextual keywords and built-in names

Position matters. In `OWN BYTE round`, `OWN` qualifies a local variable.
In `BYTE own`, `own` names the variable. This list also includes built-in
types, literal values and layout queries such as `SIZEOF`.

| Word | Meaning | See |
| --- | --- | ---: |
| `ADDRESS` | Unsigned integer wide enough for a target address. | [5](chapters/05-variables.md#integer-types) |
| `ALIGNOF` | Find the required alignment in bytes. | [11](chapters/11-records.md#fields-and-layout) |
| `ALL` | In `USE ALL FROM`, bring names into scope without a prefix. | [18](chapters/18-modules.md#choosing-a-name-for-an-import) |
| `AS` | Choose a local name for an imported module. | [18](chapters/18-modules.md#choosing-a-name-for-an-import) |
| `BEGIN` | Open a block with its own local names. | [5](chapters/05-variables.md#which-name-is-visible) |
| `CASE` | Select an arm by value or pattern. | [7](chapters/07-control.md#selecting-with-case) |
| `CONST` | Name a value calculated at compile time. | [5](chapters/05-variables.md#three-kinds-of-name) |
| `CSTRING` | Read a zero-terminated string on native 65816. | [9](chapters/09-arrays.md#strings-carry-their-length) |
| `DATA` | Name a block of [bytes and addresses](chapters/26-machine-code.md#addresses-in-data). | [9](chapters/09-arrays.md#a-sine-table-with-data) |
| `ELEMENTS` | Count the elements in an array of known dimensions. | [9](chapters/09-arrays.md#indexing-and-measuring) |
| `END` | Close a `BEGIN` block. | [5](chapters/05-variables.md#which-name-is-visible) |
| `ENDASM` | Close an assembly block on a line of its own. | [26](chapters/26-machine-code.md#writing-the-instruction-by-name) |
| `ENDMODULE` | Close a named module. | [4](chapters/04-structure.md#calling-the-system-library) |
| `ENUM` | Define a set of named byte values. | [11](chapters/11-records.md#states-with-names) |
| `ESAC` | End a `CASE`. | [7](chapters/07-control.md#selecting-with-case) |
| `EXTERNAL` | Declare a public routine supplied by the runtime. | [19](chapters/19-interfaces.md#reading-a-library-interface) |
| `FALSE` | Supply zero in an initializer list. | [9](chapters/09-arrays.md#indexing-and-measuring) |
| `FROM` | Specify which module or type to open in `USE ALL FROM`. | [18](chapters/18-modules.md#choosing-a-name-for-an-import) |
| `INLINE` | Request expansion of a routine at its call site. | [8](chapters/08-routines.md#a-note-on-inline) |
| `LET` | Give a result an immutable local name. | [5](chapters/05-variables.md#three-kinds-of-name) |
| `LONGCARD` | Unsigned 32-bit integer. | [5](chapters/05-variables.md#integer-types) |
| `LONGINT` | Signed 32-bit integer. | [5](chapters/05-variables.md#integer-types) |
| `NIL` | Supply a null address in an initializer list. | [9](chapters/09-arrays.md#indexing-and-measuring) |
| `NULL` | Denote an absent pointer. | [10](chapters/10-pointers.md#an-absent-pointer) |
| `OF` | Separate the `CASE` selector from its arms. | [7](chapters/07-control.md#selecting-with-case) |
| `OFFSETOF` | Find a field’s byte offset from the start of its record. | [11](chapters/11-records.md#fields-and-layout) |
| `ON` | Handle a failed `?` by error type in this routine. | [E](#where-a-failed-check-goes) |
| `OPAQUE` | Use `ASM OPAQUE` to block optimization across the code. | [26](chapters/26-machine-code.md#writing-the-instruction-by-name) |
| `ORG` | Set the program’s load address. | [12](chapters/12-source-files.md#choosing-the-load-address) |
| `OWN` | Share one local object across calls to a routine. | [8](chapters/08-routines.md#keeping-state-across-calls) |
| `PUBLIC` | Make a declaration available to other modules. | [18](chapters/18-modules.md#building-the-project) |
| `REAL` | Store a floating-point number. | [13](chapters/13-numbers.md#writing-a-real-number) |
| `REM` | In a compound update, `==REM` means `==MOD`. | [7](chapters/07-control.md#updating-a-value) |
| `SIZE` | Unsigned integer for sizes on the target machine. | [5](chapters/05-variables.md#integer-types) |
| `SIZEOF` | Find the size of a type or object in bytes. | [11](chapters/11-records.md#fields-and-layout) |
| `STRING` | Refer to a length-prefixed Action! string. | [9](chapters/09-arrays.md#strings-carry-their-length) |
| `TRUE` | Supply one in an initializer list. | [9](chapters/09-arrays.md#indexing-and-measuring) |
| `UNION` | Give several views of the same bytes. | [15](chapters/15-unions.md#where-the-members-start) |
| `USE` | Import a module or open a set of names. | [4](chapters/04-structure.md#calling-the-system-library) |
| `VARIANT` | Define alternatives distinguished by a tag. | [16](chapters/16-variants.md#constructing-a-value) |
| `VOLATILE` | Preserve each read and write in program order. | [10](chapters/10-pointers.md#working-with-known-addresses) |
| `WHEN` | Introduce a label, range or pattern in `CASE`. | [7](chapters/07-control.md#selecting-with-case) |

### Operators and special symbols

Read each mark in context. In `IF x=0 THEN x=1 FI`, the first `=`
tests a value and the second stores one. In the table, `…` stands for
text you supply. See [Appendix B](#b-operator-precedence) for precedence.

| Mark | Meaning | See |
| --- | --- | ---: |
| `+` `-` | Add or subtract. A leading sign applies to one value. | [6](chapters/06-expressions.md#order-of-operations) |
| `*` `/` | Multiply or divide. | [6](chapters/06-expressions.md#division-and-remainder) |
| `&` `%` `!` | Bitwise `AND`, `OR` and `XOR`, respectively. | [6](chapters/06-expressions.md#tests-and-bit-masks) |
| `=` | Assign a value or test for equality. | [7](chapters/07-control.md#updating-a-value) |
| `=[…]` | Supply initial data in a declaration. | [5](chapters/05-variables.md#choosing-storage) |
| `=$…` | Place a variable at the given hexadecimal address. | [5](chapters/05-variables.md#choosing-storage) |
| `=*` | Mark a machine routine with its first argument bytes in A, X, Y. | [26](chapters/26-machine-code.md#how-arguments-reach-the-6502) |
| `==` | Follow with an operator to update a value, as in `x==+1`. | [7](chapters/07-control.md#updating-a-value) |
| `#` `<>` | Test for inequality. | [6](chapters/06-expressions.md#order-of-operations) |
| `#` in `ASM` | Use an immediate operand, as in `lda #40`. | [26](chapters/26-machine-code.md#writing-the-instruction-by-name) |
| `<` `<=` | Less than, less than or equal to. | [6](chapters/06-expressions.md#order-of-operations) |
| `>` `>=` | Greater than, greater than or equal to. | [6](chapters/06-expressions.md#order-of-operations) |
| `<…>` | Enclose type parameters or arguments in a generic type. | [17](chapters/17-generics.md#supplying-a-type) |
| `<name` `>name` | Emit the low or high address byte in a machine block. | [26](chapters/26-machine-code.md#reading-a-code-block) |
| `@` | Take the address of an object or routine. | [10](chapters/10-pointers.md#following-an-address) |
| `^` | Follow a pointer to its object. | [10](chapters/10-pointers.md#following-an-address) |
| `?` | Check a result. Continue on `OK` or return early on `FAILED`. | [E](#checking-a-result) |
| `.` | Select a field or qualify a name, as in `SYS.Print`. | [4](chapters/04-structure.md#names-and-punctuation) |
| `,` | Separate names, arguments, subscripts or labels. | [4](chapters/04-structure.md#names-and-punctuation) |
| `( )` | Group, call, convert a value or select an array element. | [4](chapters/04-structure.md#names-and-punctuation) |
| `[ ]` | Enclose fields, initial data or machine bytes. | [4](chapters/04-structure.md#names-and-punctuation) |
| `_` | Ignore a value in a variant pattern, as in `KEY(_)`. | [16](chapters/16-variants.md#trying-the-most-specific-case-first) |
| `$` | Begin a hexadecimal number. | [4](chapters/04-structure.md#writing-literal-values) |
| `'` | Take the following character as a literal. | [4](chapters/04-structure.md#writing-literal-values) |
| `"…"` | Enclose a string. Double a quote to include it. | [4](chapters/04-structure.md#writing-literal-values) |
| `c"…"` | Write a zero-terminated string on native 65816. | [9](chapters/09-arrays.md#strings-carry-their-length) |
| `\{…}` | Insert a character by name or code in a literal. | [4](chapters/04-structure.md#writing-literal-values) |
| `:` | Separate statements explicitly. | [4](chapters/04-structure.md#lines-and-spacing) |
| `;` | Begin a comment that runs to the end of the line. | [4](chapters/04-structure.md#names-and-punctuation) |
| `;@actionc` | Introduce a compiler annotation in a comment. | [4](chapters/04-structure.md#names-and-punctuation) |

## B. Operator precedence

Use the [precedence table](chapters/06-expressions.md#order-of-operations)
to group an expression before working out its type.

## C. Sizes, ranges and conversions

Look up [integer ranges](chapters/05-variables.md#integer-types) and
[conversions](chapters/06-expressions.md#converting-a-value).

## D. Library index

An alphabetical lookup by routine name, module, signature and runtime.

## E. Errors and recovery

### Where a failed check goes

On modern Atari MIR6502, a [checked result](#checking-a-result)
is a variant with exactly two alternatives named `OK` and `FAILED`.
The name of the type and the order of its alternatives are up to you.
`FAILED` carries one error. With `OK(value)`, use `?` in an expression.
With an empty `OK`, use it as a statement.

| What the routine declares | What happens on failure |
| --- | --- |
| A matching `ON` | Run the handler, even if the function could forward the error. |
| No match, but a checked function result with the same error type | [Forward the error](chapters/17-generics.md#following-the-missing-byte) in the function’s own `FAILED` alternative. |
| Neither | The compiler rejects the check. Supply a handler or use `CASE`. |

Put `ON` after local declarations and any initial `USE ALL FROM`
lines, before the first executable statement. You may declare one
handler per error type. Types must match exactly. For example,
`ON CARD(n)` cannot handle a `BYTE` error.

The handler is one statement. Use `BEGIN` and `END` to group several.
It can read the error and names visible at the declaration. Initialize
any local it reads before the first check that can reach it. Every
path must end in `RETURN` for a procedure or `RETURN(value)` for a
function. Inside a handler, use `CASE` for another operation that
can fail. Nested `ON` declarations and `?` are illegal there.

Write `?` after the expression to check. It evaluates that expression
once. In `n=Next()?+1` a failure skips
both the addition and the assignment. A skipped branch performs
no check. The value extracted from `OK` is a copy. You cannot assign
to it or take its address. Checks require a run-time expression, so
you cannot use them in constants, static initializers or `SIZEOF`.

`ON` handles errors returned as values. An invalid variant tag
still raises [Atari runtime error 105](../docs/ATARI_RUNTIME_ERRORS.md).

### Checking a result

[Listing 16–6](chapters/16-variants.md#returning-a-variant-from-a-function)
lets a good column through even when the row is wrong. Suppose the
ship must stay where it is unless **both** keys are digits.

> **Build setting.** On Atari, `?` and `ON` require MIR6502. With the
> classic backend, use `CASE` to examine each result.

### **Listing E–1.** Move only if both keys are digits

```action
; MIR6502
MODULE GRID
USE SYS

TYPE Digit=VARIANT [
  OK [BYTE value]
  FAILED [CHAR key]
]
BYTE x,y

Digit FUNC Decode(CHAR key)
  IF key<'0 OR key>'9 THEN
    RETURN(Digit.FAILED(key))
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

Each `?` checks one result from `Decode`. On the first move, both checks
succeed. The program stores 3 in `x` and 7 in `y`.

On the next move, `across` gets 5. The second check finds
`Digit.FAILED('X)`. The matching `ON CHAR(key)` handler receives a
read-only copy of X. It prints the message and returns to `Main`.
Both assignments are skipped, so the ship stays at 3,7.

> **Try it.** Move `x=across` just above `LET down=Decode(row)?`.
> The last line becomes `5,7`. An early return leaves earlier
> assignments in place.

### Reading a score with CIO

Suppose a saved game starts with a one-byte version followed by
the two-byte [score from Chapter 17](chapters/17-generics.md#returning-early-on-a-failed-read).
Use this fragment in a module with `USE ATARI.CIO`. The caller
opens the channel, calls [`CIO.InitReader`](../embedded/modules/atari/cio.act)
and passes the address of the reader.

```text
TYPE Score=VARIANT [POINTS [CARD n] SHORT_FILE IO_ERROR [BYTE status]]

Score FUNC ReadScore(CIO.Reader POINTER input)
  ON CIO.ReadError(reason)
    CASE reason OF
      WHEN CIO.ReadError.END_OF_FILE THEN RETURN(Score.SHORT_FILE)
      WHEN CIO.ReadError.FAILED(status) THEN RETURN(Score.IO_ERROR(status))
    ESAC

  CIO.SkipExact(input,1)?
  LET high=CIO.NextByte(input)?
  LET low=CIO.NextByte(input)?
RETURN(Score.POINTS((CARD(high) LSH 8)%low))
```

`SkipExact` and `ReadExact` return `CIO.ReadStatus` with an empty
`OK`. Check them as statements. The older `SkipBytes` and `ReadBytes`
return a flag, so use `IF` with those routines.

After the version byte, each successful `NextByte` supplies one byte.
All three checks can fail with a `CIO.ReadError`. The handler uses
`CASE` to distinguish a premature end of file from a device error.
An `ON BYTE(status)` handler would miss both. The status byte is
inside the error variant.

Save the result of `ReadScore`, close the channel and then use
`CASE` on the saved result. It has three alternatives, so
`ReadScore(input)?` would be an error. An early return does no
cleanup. The [Koala loader](../samples/graphics/koala/koala.act)
shows how to preserve a read error if closing the file also fails.

When the end of the file is a normal way to finish, you may need
the final bytes. Use `CASE` on `CIO.BGet`. Both `DATA(n)` and
`END_OF_FILE(n)` supply a count of usable bytes. Process those
`n` bytes before stopping at EOF.

## F. Differences from Action! 3.6

[Find a topic from the original Part IV](action-36.md) and check
[differences that can change an answer](action-36.md#differences-that-can-change-an-answer).

## G. Modes and targets

Atari modes and runtimes, [65816](../docs/MIR65816_EMISSION_CONTRACT.md),
[MC68000](../docs/MIR68K_CHECKPOINT.md) and [Amiga](../docs/AMIGA.md) support.

## H. Known limits

**Traditional load addresses.** With `--mode optimized --runtime standalone`
and `--wait-for-key`, inferring the origin from `SET` can produce
“classic standalone output lost application entry `Main`”. Keep
`Main` in place. Replace the code pointer and code base settings
with one [`ORG` directive in the root file](chapters/12-source-files.md#choosing-the-load-address).
For example, `SET $E=$4000` and `SET $491=$4000` become `ORG $4000`.

## I. Command-line options

[Compiler flags](../USAGE.md), [runner options](../docs/ACTIONC_RUN.md)
and [source annotations](../docs/ACTIONC_ANNOTATIONS.md).

## J. Example programs

[Programs by topic](../samples/README.md) with build settings, hardware requirements and expected results.
