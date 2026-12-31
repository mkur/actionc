# Generic routines for modern Action!

**Recommendation.** For recoverable I/O, start with the generic variants
already available. A library can return a typed result and let its caller
decide how to recover. Generic routines are a separate proposal for sharing
algorithms like the calculator’s stack operations.

## Recoverable reads with today's compiler

A file checksum has two valid outcomes on the way to success. Each read
can supply another byte or reach the end of the file. A device failure
must reach the caller without presenting a partial sum as a good result.

```action
TYPE IOResult<T>=VARIANT [OK [T value] FAILED [BYTE status]]
TYPE NextByte=VARIANT [DATA [BYTE value] END_OF_FILE]
```

The [Atari reader](../../tools/vm-runtime-tests/fixtures/io-result.act)
returns `IOResult<NextByte>`. The checksum routine returns
`IOResult<CARD>`. Both carry the same status on failure. Only the
reader needs to represent end of file.

```action
IOResult<CARD> FUNC Checksum(BYTE channel)
  CARD sum
  sum=0
  DO
    CASE ReadByte(channel) OF
    WHEN IOResult<NextByte>.OK(NextByte.DATA(b)) THEN sum==+b
    WHEN IOResult<NextByte>.OK(NextByte.END_OF_FILE) THEN EXIT
    WHEN IOResult<NextByte>.FAILED(code) THEN
      RETURN(IOResult<CARD>.FAILED(code))
    ESAC
  OD
RETURN(IOResult<CARD>.OK(sum))
```

The important library change is where the read returns control.
`ReadByte` calls CIOV directly and captures the byte in A and the status
in Y. The status `$88` means EOF. The same value in A can be data.
Wrapping a legacy call after it has already transferred control to the
[runtime error handler](../ATARI_RUNTIME_ERRORS.md) cannot recover the status.

The [VM test](../../tools/vm-runtime-tests/tests/io_result.rs) reads an
empty file and a file containing `00 88 FF 01`. Their sums are 0 and
392. After closing each file, the program deliberately reads again,
reports status 133 and reaches its final print call. The VM supplies
the files and the Atari OS handles the closed channel. Run the test with
`cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml --test io_result`.

This experiment covers read failures. It still uses legacy `Open` and
`Close` on their success paths. A complete I/O library would return
statuses for those operations too. Preserve the first failure if cleanup
also fails.

## Proposed LET* for recoverable errors

Borrow the idea of [OCaml binding operators](https://ocaml.org/manual/5.3/bindingops.html)
and give the library a small choice. It can designate the constructor
that continues the computation. For example, the following proposed
declaration selects `OK` for `IOResult`.

```text
TYPE IOResult<T>=VARIANT [OK [T value] FAILED [BYTE status]] BIND OK
```

In the checksum loop, a successful read still leaves a question for the
program. Did we get another byte or reach the end of the file?

```text
IOResult<CARD> FUNC Checksum(BYTE channel)
  CARD sum
  sum=0
  DO
    BEGIN
      LET* next=ReadByte(channel)
      CASE next OF
      WHEN DATA(b) THEN sum==+b
      WHEN END_OF_FILE THEN EXIT
      ESAC
    END
  OD
RETURN(OK(sum))
```

Two independent rules make this work.

1. **Infer constructors from the expected type.** The selector `next`
   has type `NextByte`. Look up `DATA` and `END_OF_FILE` in that type.
   The function result determines which `OK` to construct. Keep qualified
   spellings available and require them when the context is ambiguous.
2. **Propagate failure with `LET*`.** Evaluate the read once. On `OK`,
   bind its payload with the usual immutable `LET` scope. On `FAILED`,
   return `IOResult<CARD>.FAILED(code)` immediately. Reconstruct the
   failure in the destination type because the two success payloads can
   have different sizes. Plain `LET` keeps the whole result for retry,
   cleanup or error reporting.

Start with two-alternative variants. The designated constructor must
carry one value. The other may carry a fixed error or no payload at
all, so `Option<T>` could opt in with `BIND SOME` and propagate `NONE`.
Require the same variant definition and identical failure payload types
at both ends. For conversion between error types, use an explicit `CASE`.

The semantic analyzer can lower this to the existing match and early
return shown above. A failure returns from the enclosing function, even
inside a loop. The caller that opened the channel still owns closing it.
This needs neither a closure nor stack unwinding. The current VM test
exercises the explicit version. Both `BIND` and `LET*` remain proposals.

## A calculator with two stacks

The compiler today accepts `Stack<INT>`. The `Push<T>` and `Pop<T>`
definitions below are proposed syntax.

Evaluating `2+3*4` requires saving the addition until the multiplication
is done. Operator characters fit in a byte. Intermediate results such as
`9*9*9` and `2-9` need a signed word. Both stacks need the same checks
for overflow and underflow.

```text
TYPE Stack<T>=[BYTE used T ARRAY items(8)]
Stack<BYTE> operators
Stack<INT> numbers

BYTE FUNC Push<T>(Stack<T> POINTER stk T item)
  IF stk.used>=ELEMENTS(stk.items) THEN RETURN(0) FI
  stk.items(stk.used)=item
  stk.used==+1
RETURN(1)

BYTE FUNC Pop<T>(Stack<T> POINTER stk T POINTER dest)
  IF stk.used=0 THEN RETURN(0) FI
  stk.used==-1
  dest^=stk.items(stk.used)
RETURN(1)
```

After zeroing the counts, the calculator can use ordinary calls. Here
is part of the routine that applies an operator.

```text
BYTE op
INT left,right
IF Pop(@operators,@op)=0 THEN RETURN(0) FI
IF Pop(@numbers,@right)=0 THEN RETURN(0) FI
IF Pop(@numbers,@left)=0 THEN RETURN(0) FI
IF op='- THEN RETURN(Push(@numbers,left-right)) FI
```

The first call selects `Pop` for `BYTE`. Both following calls select
the same `Pop` for `INT`. In `Pop(@numbers,@op)` the second argument
would point to a single byte. Reject the call before a two-byte store
can overwrite its neighbor.

The [complete calculator](../../tools/vm-runtime-tests/fixtures/stack-calculator.act.in)
uses two bytes of counts, eight operator bytes and sixteen operand
bytes on the Atari. The same declarations also work in today’s compiler
with hand-written concrete routines. A generic record already solves the
layout problem. The missing feature is reuse of the checked operations.

## What to specialize

Use **one routine per concrete type combination** as the language rule.
Two `Stack<INT>` objects share one `Push` and one `Pop`. An Atari
routine’s persistent locals, including `OWN` variables, belong to that
instance. Store per-stack state like `used` inside the stack. Calls on
two stacks of the same type share the routine’s locals.

Treat a known storage address as a separate optimization opportunity.
If every call to a private concrete routine supplies the same fixed
`@operators`, the compiler may be able to access that storage directly.
Two callers supplying different stacks can save space by sharing a body.
Expose the costs in a listing before adding a source annotation for this.

## Atari measurements

The [VM experiment](../../tools/vm-runtime-tests/tests/generic_routine_design.rs)
uses the current semantic analyzer to look up each global stack’s
definition and concrete element type. A test helper expands the two
known signatures and their direct calls into ordinary Action! source.
The real compiler builds and runs the following alternatives.

- **Global** gives each stack its own routine pair. Each pair names its
  stack directly, as in hand-written code for fixed storage.
- **Pointer** gives each distinct element type a pair. The stack address
  is an ordinary argument. There is no runtime type argument.
- **Inline** adds the existing `INLINE` preference to Pointer.

The calculator has one stack of each type. The editor saves a cursor
position, undoes a move, redoes it and checks an empty pop. Its undo and
redo stacks both hold `INT` values.

Each cell gives **XEX bytes / CPU cycles** for compiler revision
`dfc294b8`. Bytes include the entire
program and load-file framing. Cycles cover execution from entry through
the success flag store for `2+3*4` or the full editor sequence. The idle
loop is excluded. These measurements apply to the two programs below.

| Workload | Mode | Runtime | Global | Pointer |
| --- | --- | --- | ---: | ---: |
| Calculator | optimized | cart | 1035 / 3421 | 1305 / 4699 |
| Calculator | optimized | standalone | 1180 / 3424 | 1450 / 4702 |
| Calculator | mir6502 | cart | 713 / 2313 | 886 / 2949 |
| Calculator | mir6502 | standalone | 857 / 2316 | 1030 / 2952 |
| Editor | optimized | both | 620 / 1014 | 570 / 1513 |
| Editor | mir6502 | both | 472 / 711 | 405 / 906 |

`INLINE` gave the same sizes and measured cycles as Pointer in every
row. On MIR6502 the calculator paid 173 bytes and 636 cycles for passing
the stack addresses. The editor saved 67 bytes by sharing one pair and
spent 195 more cycles. The global and pointer versions use the same
generic record declarations. The differences come from how they access
storage and how many bodies are emitted.

Run from the repository root with the pinned VM dependency.

```sh
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test generic_routine_design -- --nocapture
```

The test runs 15 calculator inputs covering precedence, associativity,
negative and multi-byte results, the last free slot, overflow and malformed
expressions. It also checks the editor, input bytes, output guards and
unchanged answers on failure. A separate negative test asks the semantic
analyzer to reject a byte destination for the word pop. The harness
models only calls on named global stacks. Parsing the proposed definitions,
general inference and automatic optimization remain compiler work.

## First language increment

1. **Declare parameters after the routine name.** Use the type parameter
   grammar from `TYPE`. Make parameters visible in the whole signature,
   including the result, and in the body. Permit ordinary compiler-defined
   routines in the modern profile. Keep the existing grammar for calls,
   comparisons and array subscripts.
2. **Infer from typed arguments.** Match a formal such as `Stack<T> POINTER`
   against a pointer to a concrete stack. Check the original `Stack`
   definition identity before binding `T` to its concrete argument.
   A typed formal `T POINTER` can also bind `T`. Repeated bindings must
   agree exactly, even for types of equal width. Resolve aliases by
   identity and give no preference to the first argument in a conflict.
3. **Check the concrete call.** After binding the parameters, check value
   arguments against the substituted signature. A bare literal cannot
   choose a type on its own. Allow a fitting literal when another argument
   establishes the type. Require every argument. Report unbound parameters
   and conflicting bindings at the call with a note at the definition.
   For example, `Pop(@numbers,@op)` should identify `numbers` as a
   stack of `INT` and `op` as a `BYTE` destination.
   A type that occurs only in the result cannot be inferred in this increment.
4. **Preserve Action! behavior.** Evaluate actual arguments once, in source
   order. Keep the ordinary calling convention and the existing rules for
   data pointers, aggregate copies, allowed return types and target storage.
   Reject a specialization that would require an unsupported type such
   as a pointer to a pointer. A recursive data type does not make an
   Atari routine reentrant.

Defer explicit type arguments on call expressions, generic callbacks,
`EXTERNAL` and fixed-address templates, value parameters such as array
capacities, and overloading. A concrete wrapper can provide a callback
with an ordinary signature. Keep the existing explicit arguments on type
names. This leaves `a<b` and `b>c` untouched.

## Compiler boundaries

- **Parser and semantic model.** Keep the template’s AST and defining
  scope. Resolve free names there. Bind actual types in the caller’s
  scope. Reuse the [generic type instance model](../../src/semantic/generics.rs)
  for identity and limits. Key each routine instance by the declaration’s
  `SymbolId` and the ordered canonical `ValueType` arguments. Allocate a
  fresh routine symbol, parameter and local symbols, and scope. The same
  source span in two instances must have distinct semantic facts.
- **Semantic checking and SemIR.** Check declarations even when unused.
  Check operations that depend on type arguments for each requested
  instance. Cache signatures before visiting bodies, process requests in a
  deterministic order and diagnose expanding specialization. Bound depth
  and instance count as for generic types. Emit ordinary concrete
  signatures, direct calls and bodies for requested instances only. Keep
  root entry selection independent of the order of generated routines.
- **NIR and targets.** No new generic operation, runtime type descriptor
  or backend name lookup is needed. Verify NIR before any optimization.
  A later optimization can exploit a constant pointer argument only with
  proof of a closed set of callers, stable storage, no observable parameter
  cell and preserved evaluation, aliasing, volatile access and persistent
  local behavior. Fall back to the ordinary call when proof is incomplete.
  Keep target-specific addressing and cost decisions in the backend.

For compiler acceptance, build the proposed calculator directly and
compare with the same VM answers. Add coverage for module aliases,
shadowed types, duplicate instantiations, mismatched pointers, result-only
parameters, unused bodies, persistent locals, comparison parsing and
the entry procedure. Check ordinary typed calls in verified NIR before
considering any storage optimization.
