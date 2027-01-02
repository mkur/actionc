# Part V. Library reference (planned)

## 28. The system library

Look up [SYS routines](../embedded/modules/sys.act) by task. Find the
parameter types, return value, side effects and runtime availability
for text, files, memory, graphics, sound and controller input.

## 29. Mathematics

Select a [MATH routine](../embedded/modules/math.act), choose a rounding
rule, convert between representations and compare signed
[integer shifts](../docs/INTEGER_SHIFTS.md) with fixed-point scaling.

## 30. Atari hardware and OS modules

Find OS variables, device registers and constants in
[ATARI.OS](../embedded/modules/atari/os.act), ANTIC, GTIA, PIA and POKEY.
Distinguish read and write meanings at shared addresses.

## 31. Devices and expanded hardware

Read a [disk sector](../samples/sio/README.md), open a
[FujiNet stream](../samples/fujinet/README.md) and detect a
[VBXE board](../samples/vbxe/README.md). Check device requirements
and handle an unavailable peripheral.

# Part VI. Practical programming (planned)

## 32. Making a program fit

Budget bytes for data, code and runtime routines. Inspect a load file,
compare a cartridge build with a [standalone program](../samples/standalone/standalone-runtime.act)
and reserve room for screen buffers.

## 33. Loops and arithmetic on the 6502

Move work out of a loop, trade calculation for a table and choose an
index width. Compare listings and measure a change with the
[benchmark programs](../samples/benchmarks/README.md).

## 34. Porting a cartridge program

Preserve text encoding and original addresses, establish a working
compatibility build and modernize one routine at a time. Follow the
[Toolkit](../samples/toolkit/README.md) and
[TOMS Navigator](../samples/tn/README.md) ports.

## 35. Worked programs

Precompute animation frames in [Boing](../samples/reaction/boing.act),
restore a background with XOR in [Lander](../samples/reaction/README.md)
and follow the organization of [Mr. Robot](../samples/mr-robot/README.md).

# Appendices A–E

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
| `ASM` | Begin a block of assembly language. | [27](chapters/27-machine-code.md#writing-the-instruction-by-name) |
| `BYTE` | Unsigned 8-bit integer. | [5](chapters/05-variables.md#integer-types) |
| `CARD` | Unsigned 16-bit integer. | [5](chapters/05-variables.md#integer-types) |
| `CHAR` | A byte used for a character. | [5](chapters/05-variables.md#integer-types) |
| `DEFINE` | Give a name to a quoted definition. | [12](chapters/12-source-files.md#define-and-const) |
| `DO` | Begin a loop body. | [7](chapters/07-control.md#testing-before-or-after-a-pass) |
| `ELSE` | Select the fallback arm of `IF` or `CASE`. | [7](chapters/07-control.md#if-as-a-statement-or-a-value) |
| `ELSEIF` | Test another condition if earlier tests failed. | [7](chapters/07-control.md#if-as-a-statement-or-a-value) |
| `EXIT` | Leave the innermost loop. | [7](chapters/07-control.md#testing-before-or-after-a-pass) |
| `FI` | End an `IF`. | [7](chapters/07-control.md#if-as-a-statement-or-a-value) |
| `FOR` | Set the counter, then read the inclusive limit once on entry. | [7](chapters/07-control.md#counting-with-for) |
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

In `OWN BYTE wave`, `OWN` qualifies a local variable. In `BYTE own`, `own` names it.

| Word | Meaning | See |
| --- | --- | ---: |
| `ADDRESS` | Unsigned integer wide enough for a target address. | [5](chapters/05-variables.md#integer-types) |
| `ALIGNOF` | Find the required alignment in bytes. | [11](chapters/11-records.md#fields-and-layout) |
| `ALL` | In `USE ALL FROM`, bring names into scope without a prefix. | [19](chapters/19-modules.md#choosing-a-name-for-an-import) |
| `AS` | Choose a local name for an imported module. | [19](chapters/19-modules.md#choosing-a-name-for-an-import) |
| `AT` | Place an initialized array at a fixed address in an Atari load file. | [9](chapters/09-arrays.md#choosing-an-atari-address) |
| `BEGIN` | Open a block with its own local names. | [5](chapters/05-variables.md#which-name-is-visible) |
| `CASE` | Select an arm by value or pattern. | [7](chapters/07-control.md#selecting-with-case) |
| `CONST` | Name a compile-time value or declare a read-only array. | [5](chapters/05-variables.md#three-kinds-of-name), [9](chapters/09-arrays.md#generating-a-table) |
| `COS256` | Calculate a scaled cosine at compile time. One turn is 256 phases. | [9](chapters/09-arrays.md#generating-a-table) |
| `DATA` | Name a block of bytes and addresses. | [27](chapters/27-machine-code.md#addresses-in-data) |
| `ELEMENTS` | Count the elements in an array of known dimensions. | [9](chapters/09-arrays.md#indexing-and-measuring) |
| `END` | Close a `BEGIN` block. | [5](chapters/05-variables.md#which-name-is-visible) |
| `ENDASM` | Close an assembly block on a line of its own. | [27](chapters/27-machine-code.md#writing-the-instruction-by-name) |
| `ENDMODULE` | Close a named module. | [4](chapters/04-structure.md#calling-the-system-library) |
| `ENUM` | Define a set of named byte values. | [11](chapters/11-records.md#states-with-names) |
| `ESAC` | End a `CASE`. | [7](chapters/07-control.md#selecting-with-case) |
| `EXTERNAL` | Declare a public routine supplied by the runtime. | [20](chapters/20-interfaces.md#reading-a-library-interface) |
| `FALSE` | Supply zero in an initializer list. | [9](chapters/09-arrays.md#indexing-and-measuring) |
| `FROM` | Import one type (`USE T FROM M`) or all public names (`USE ALL FROM M`). | [19](chapters/19-modules.md#choosing-a-name-for-an-import) |
| `GENERATOR` | Declare a routine that supplies array elements at compile time. | [9](chapters/09-arrays.md#generating-a-table) |
| `INLINE` | Request expansion of a routine at its call site. | [8](chapters/08-routines.md#a-note-on-inline) |
| `LET` | Give a result an immutable local name. | [5](chapters/05-variables.md#three-kinds-of-name) |
| `LONGCARD` | Unsigned 32-bit integer. | [5](chapters/05-variables.md#integer-types) |
| `LONGINT` | Signed 32-bit integer. | [5](chapters/05-variables.md#integer-types) |
| `NIL` | Supply a null address in an initializer list. | [9](chapters/09-arrays.md#indexing-and-measuring) |
| `NULL` | Denote an absent pointer. | [10](chapters/10-pointers.md#an-absent-pointer) |
| `OF` | Separate the `CASE` selector from its arms. | [7](chapters/07-control.md#selecting-with-case) |
| `OFFSETOF` | Find a field’s byte offset from the start of its record. | [11](chapters/11-records.md#fields-and-layout) |
| `ON` | Handle a failed `?` by error type in this routine. | [18](chapters/18-errors.md#where-a-failed-check-goes) |
| `OPAQUE` | Use `ASM OPAQUE` to block optimization across the code. | [27](chapters/27-machine-code.md#writing-the-instruction-by-name) |
| `ORG` | Set the program’s load address. | [12](chapters/12-source-files.md#choosing-the-load-address) |
| `OWN` | Share one local object across calls to a routine. | [8](chapters/08-routines.md#keeping-state-across-calls) |
| `PUBLIC` | Make a declaration available to other modules. | [19](chapters/19-modules.md#building-the-project) |
| `REAL` | Store a floating-point number. | [13](chapters/13-numbers.md#writing-a-real-number) |
| `REM` | In a compound update, `==REM` means `==MOD`. | [7](chapters/07-control.md#updating-a-value) |
| `SIN256` | Calculate a scaled sine at compile time. One turn is 256 phases. | [9](chapters/09-arrays.md#generating-a-table) |
| `SIZE` | Unsigned integer for sizes on the target machine. | [5](chapters/05-variables.md#integer-types) |
| `SIZEOF` | Find the size of a type or object in bytes. | [11](chapters/11-records.md#fields-and-layout) |
| `STRING` | Refer to a length-prefixed Action! string. | [9](chapters/09-arrays.md#strings-carry-their-length) |
| `TRUE` | Supply one in an initializer list. | [9](chapters/09-arrays.md#indexing-and-measuring) |
| `UNION` | Give several views of the same bytes. | [15](chapters/15-unions.md#where-the-members-start) |
| `USE` | Import a module or open a set of names. | [4](chapters/04-structure.md#calling-the-system-library) |
| `VARIANT` | Define alternatives distinguished by a tag. | [16](chapters/16-variants.md#constructing-a-value) |
| `VOLATILE` | Preserve each read and write in program order. | [10](chapters/10-pointers.md#working-with-known-addresses) |
| `WHEN` | Introduce a label, range or pattern in `CASE`. | [7](chapters/07-control.md#selecting-with-case) |
| `YIELD` | Supply the next array element and continue the generator. | [9](chapters/09-arrays.md#building-an-antic-display-list) |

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
| `=*` | Mark a machine routine with its first argument bytes in A, X, Y. | [27](chapters/27-machine-code.md#how-arguments-reach-the-6502) |
| `==` | Follow with an operator to update a value, as in `x==+1`. | [7](chapters/07-control.md#updating-a-value) |
| `#` `<>` | Test for inequality. | [6](chapters/06-expressions.md#order-of-operations) |
| `#` in `ASM` | Use an immediate operand, as in `lda #40`. | [27](chapters/27-machine-code.md#writing-the-instruction-by-name) |
| `<` `<=` | Less than, less than or equal to. | [6](chapters/06-expressions.md#order-of-operations) |
| `>` `>=` | Greater than, greater than or equal to. | [6](chapters/06-expressions.md#order-of-operations) |
| `<…>` | Enclose type and constant parameters or their arguments. | [17](chapters/17-generics.md#supplying-a-type) |
| `::<…>` | Supply generic arguments on a routine call or address. | [17](chapters/17-generics.md#choosing-a-capacity) |
| `<name` `>name` | Emit the low or high address byte in a machine block. | [27](chapters/27-machine-code.md#reading-a-code-block) |
| `@` | Take the address of an object or routine. | [10](chapters/10-pointers.md#following-an-address) |
| `^` | Follow a pointer to its object. | [10](chapters/10-pointers.md#following-an-address) |
| `?` | Extract a success value, handle or forward an error, or [return absence](chapters/18-errors.md#returning-an-absent-value). | [18](chapters/18-errors.md#checking-a-result) |
| `.` | Select a field, qualify a name or [use the expected type](chapters/17-generics.md#reading-a-nested-type) in `.SOME(n)`. | [4](chapters/04-structure.md#names-and-punctuation) |
| `,` | Separate names, arguments, subscripts or labels. | [4](chapters/04-structure.md#names-and-punctuation) |
| `( )` | Group, call, convert a value or select an array element. | [4](chapters/04-structure.md#names-and-punctuation) |
| `[ ]` | Enclose fields, initial data or machine bytes. | [4](chapters/04-structure.md#names-and-punctuation) |
| `_` | Ignore a value in a variant pattern, as in `KEY(_)`. | [16](chapters/16-variants.md#trying-the-most-specific-case-first) |
| `$` | Begin a hexadecimal number. | [4](chapters/04-structure.md#writing-literal-values) |
| `'` | Take the following character as a literal. | [4](chapters/04-structure.md#writing-literal-values) |
| `"…"` | Enclose a string. Double a quote to include it. | [4](chapters/04-structure.md#writing-literal-values) |
| `\{…}` | Insert a character by name or code in a literal. | [4](chapters/04-structure.md#writing-literal-values) |
| `:` | Separate statements explicitly. | [4](chapters/04-structure.md#lines-and-spacing) |
| `;` | Begin a comment that runs to the end of the line. | [4](chapters/04-structure.md#names-and-punctuation) |
| `;@actionc` | Introduce a compiler annotation in a comment. | [4](chapters/04-structure.md#names-and-punctuation) |

## B. Operator precedence

Read from highest to lowest. Binary operators on the same row
group from left to right. See [Chapter 6](chapters/06-expressions.md#order-of-operations)
for examples.

| Operators | Operation |
| --- | --- |
| `( )` after a name, `.`, `^`, [`?`](chapters/18-errors.md#checking-a-result) | Call, convert, index, select, dereference or check |
| Prefix `+` `-` `@` | Keep the sign, negate or take an address |
| `*` `/` `MOD` `LSH` `RSH` | Multiply, divide, take a remainder or shift |
| `+` `-` | Add or subtract |
| `=` `#` `<>` `<` `<=` `>` `>=` | Compare |
| `AND` or `&` | Keep bits set in both operands |
| `OR` or `%` | Keep bits set in either operand |
| `XOR` or `!` | Keep bits set in exactly one operand |
| `\|>` | [Pass a value as the first argument of a call](chapters/17-generics.md#passing-a-value-to-the-next-call) |

## C. Sizes, ranges and conversions

| Atari integer | Bytes | Range |
| --- | ---: | ---: |
| `BYTE`, `CHAR` | 1 | 0 to 255 |
| `CARD` | 2 | 0 to 65,535 |
| `INT` | 2 | −32,768 to 32,767 |
| `LONGCARD` | 4 | 0 to 4,294,967,295 |
| `LONGINT` | 4 | −2,147,483,648 to 2,147,483,647 |

To avoid overflow, [convert an operand before the calculation](chapters/06-expressions.md#choosing-the-arithmetic-width).
See [Chapter 5](chapters/05-variables.md#integer-types) for address and size types.

## D. Library index (planned)

For now, look up routine declarations in the [`SYS` interface](../embedded/modules/sys.act)
and [`MATH` interface](../embedded/modules/math.act).

## E. Errors and recovery

For the full rules see [Chapter 18](chapters/18-errors.md#syntax-and-rules).

| Symptom | What to check |
| --- | --- |
| A check has no handler | Match the error field’s type exactly. A function can also [forward a failure](chapters/18-errors.md#where-a-failed-check-goes). |
| The compiler rejects a statement ending in `?` | Check whether `OK` carries a value. If it does, [use the check in an expression](chapters/18-errors.md#choosing-the-form-of-a-check). |
| A failed move changes one coordinate | [Check both keys](chapters/18-errors.md#handling-an-error-in-a-procedure) before storing either coordinate. |
| A file ends early | [Distinguish a short read from a device error](chapters/18-errors.md#reading-a-score-with-cio). Close the channel before reporting the result. |
| Atari error 105 | [Check the variant tag](chapters/16-variants.md#what-the-tag-protects). Construct a value before reading or copying it. |
