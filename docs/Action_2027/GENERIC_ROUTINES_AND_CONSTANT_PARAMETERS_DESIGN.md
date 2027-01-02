# Generic routines and constant parameters

[Implementation plan](GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_IMPLEMENTATION_PLAN.md)

**Implemented for modern Atari MIR6502.** See the
[standalone measurements](GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_RESULTS.md)
and [runnable example](../../samples/generic-routines/game.act).
[Type-only applications](../tutorials/VARIANTS.md#generic-records-and-variants)
retain their earlier target coverage.

**Decision.** Let a programmer write an operation once for a family of
types and choose storage capacity at compile time. Specialize each requested
`PROC` or `FUNC` in the frontend. A call has the same arguments, storage
rules and calling convention as its handwritten concrete equivalent.

## A stack with a known size

In the [generic types sample](../../samples/generic-types.act), every
`Buffer<T>` holds three elements. Changing the element type is easy.
Choosing two capacities requires two definitions. Writing a routine to
operate on both buffers requires another pair of definitions.

The [stack library](../../samples/generic-routines/stacks.act) defines
the following operations and the `Map` callback shown later.

```action
MODULE STACKS

PUBLIC TYPE Option<T>=VARIANT [NONE SOME [T value]]
PUBLIC TYPE Stack<T,CONST BYTE N>=[BYTE count T ARRAY items(N)]

PUBLIC PROC Clear<T,CONST BYTE N>(Stack<T,N> POINTER s)
  s^.count=0
RETURN

PUBLIC BYTE FUNC Push<T,CONST BYTE N>(Stack<T,N> POINTER s T item)
  IF s^.count>=N THEN RETURN(0) FI
  s^.items(s^.count)=item
  s^.count==+1
RETURN(1)

PUBLIC Option<T> FUNC Pop<T,CONST BYTE N>(Stack<T,N> POINTER s)
  IF s^.count=0 THEN RETURN(Option<T>.NONE) FI
  s^.count==-1
RETURN(Option<T>.SOME(s^.items(s^.count)))

ENDMODULE
```

The caller owns the storage. The library touches only the count and the
elements it has pushed. Clearing a stack leaves the old bytes in place.
Popping an empty stack never reads those bytes. A second file, `game.act`,
uses the library with two different stacks.

```action
MODULE GAME
USE STACKS AS S
USE SYS

CONST BYTE DEPTH=16
S.Stack<BYTE,DEPTH> keys
S.Stack<CARD,8> addresses

PROC Main()
  S.Clear(@keys)
  S.Clear(@addresses)
  IF S.Push(@keys,27)=0 THEN RETURN FI
  IF S.Push(@addresses,$4000)=0 THEN RETURN FI
  CASE S.Pop(@addresses) OF
    WHEN S.Option<CARD>.SOME(addr) THEN SYS.PrintCE(addr)
    WHEN S.Option<CARD>.NONE THEN SYS.PrintE("EMPTY")
  ESAC
RETURN
ENDMODULE
```

The program prints 16384. Each stack occupies 17 bytes on Atari.
The byte stack holds 16 keys and the word stack holds eight addresses.
The two `Push` routines have different limits, element strides and value
parameter widths. Passing the wrong stack to a concrete specialization
is a type error even though the sizes agree. The example requests five
routine instances, two each of `Clear` and `Push` and only the word version
of `Pop`. Its result is the ordinary `Option<CARD>`.

## Declarations and applications

Use the existing angle brackets after the definition name. A bare parameter
name declares a type. Each constant parameter gives its own scalar type.
Both kinds may appear in any order in a single list.

```text
parameters    = "<" parameter { "," parameter } ">"
parameter     = identifier | CONST ( BYTE | CARD ) identifier
arguments     = "<" argument { "," argument } ">"
argument      = type-reference | integer-literal | qualified-name
              | "(" constant-expression ")"
routine-head  = qualified-name [ "::" arguments ]
```

* Allow parameters on modern `TYPE` records, unions and variants and on
  source-defined `PROC` and `FUNC` bodies. A list can contain only constants.
  Existing declarations such as `TYPE Option<T>` keep their meaning.
* Bind the whole list before resolving the result type. In
  `T FUNC Identity<T>(T value)`, both occurrences of `T` denote the same
  parameter. Parameters are in scope throughout the signature, local
  declarations and body. Reject duplicate names under ordinary Action!
  name comparison, including collisions with value parameters.
* Type applications always supply every argument. Write `Stack<BYTE,16>`,
  `Stack<BYTE,DEPTH>` or `Stack<BYTE,(BASE+4)>`. A simple name can denote
  either a type or a constant. Resolve it against the declared parameter
  kind. Parentheses delimit a compound constant expression.
* Call a routine with inferred arguments, as in `S.Push(@keys,27)`, or
  supply the entire list, as in `S.Push::<BYTE,16>(@keys,27)`. There are
  no defaults, partial lists or overload sets. Supply all ordinary value
  arguments to generic routines.

The `::` marker applies only to explicit routine specializations.
It lets the parser distinguish `f::<T>(x)` from the comparison tokens in
`a<b>(c)` without consulting a symbol table or depending on whitespace.
The same marker identifies a routine value in `@S.Pop::<CARD,8>`.
Ordinary type applications and constructors retain their current spelling.
Keep the existing type-context split of `>=` in `Stack<T,N>=[...]`.
Do not change expression tokenization or introduce a speculative parse at
every comparison.

## Constant parameters

Start with `CONST BYTE` and `CONST CARD`. These cover small counters,
capacities, dimensions, strides and masks. The parameter is a typed
compile-time value. It has no address, occupies no argument slot and cannot
be assigned to. A routine can use it in ordinary expressions, including a
comparison with a runtime value.

```action
TYPE Grid<T,CONST BYTE W,CONST BYTE H>=[T ARRAY cells(H,W)]
TYPE Queue<T,CONST CARD N>=[CARD head,tail,count T ARRAY items(N)]
Grid<BYTE,40,24> screen
Queue<BYTE,256> events
```

Evaluate an argument in the caller's scope using the
[existing constant evaluator](CONST_EXPRESSIONS_IMPLEMENTATION_PLAN.md#language-contract).
Within a template, earlier bindings and the defining module's constants
are visible under the ordinary scope rules. A forwarded parameter such
as `N` in `Stack<T,N>` is already a constant.

1. Evaluate the expression with ordinary Action! integer semantics, including
   explicit casts and the language's existing arithmetic wrapping rules.
2. Require the resulting integer to fit the declared parameter type before
   conversion. Reject `Stack<BYTE,257>` at the argument. An implicit
   narrowing here would silently allocate a one-element stack. Existing
   `CONST` declaration semantics stay unchanged.
3. Use the resulting typed value everywhere in the instance. Check each
   use after substitution. Zero is a valid mask and an invalid embedded
   array extent. Reject a zero bound, an overflowing dimension product or
   an unrepresentable layout before allocating storage. Compute layout
   sizes and offsets with checked arithmetic independent of the widths of
   the source constants.

The grid has 24 rows of 40 bytes. The
[last index varies fastest](../SYNTAX_EXTENSIONS.md#fixed-multidimensional-arrays).
Multiplying the two dimensions in a byte would lose most of the 960
elements. A 256-entry queue needs a count
that can represent 256. A `BYTE` bound cannot express that capacity.

## Inferring routine arguments

Use exact evidence from the arguments of a direct call. Matching walks
the formal type and the known type of the corresponding actual value.
It does not execute arguments or select a backend.

| Call or formal | Evidence and outcome |
| --- | --- |
| `Push(@keys,27)` | Matching the pointer to `Stack<BYTE,16>` fixes `T=BYTE` and `N=16`. Check the literal as the concrete item argument. |
| `Push(@addresses,1)` | The stack fixes `T=CARD` even though 1 fits in a byte. |
| `Pop(@addresses)` | The stack determines both parameters. The result follows from substitution. |
| `Identity(score)` | A value declared as `CARD score` fixes `T=CARD`. |
| `Identity(0)` | A bare literal supplies no unique type. Use `Identity::<CARD>(0)` or `Identity(CARD(0))`. |
| `Make::<BYTE,16>()` | Explicit arguments can supply parameters that appear only in the result or body. |
| `Grid<T,W,H> POINTER p` | Match the defining type identity, then bind the element type and both dimensions by position. |

Collect bindings from typed actuals before checking context-dependent
expressions such as literals and `NULL`. Every occurrence that supplies
evidence must agree. For example, a formal `T` matched to a typed `BYTE`
and a typed `CARD` in one inferred call gives a conflict. An explicit
specialization fixes the signature first and uses normal concrete call
conversions. No widening search is needed.

Infer a constant from a direct parameter position in a concrete type
application. For a formal `Buffer<T,(N+1)>`, obtain `N` elsewhere and check
the expression after substitution. Never solve for it from the bound.
Keep result context, array decay, pointer conversions and implicit casts
out of inference. If any parameter remains unknown, identify it in the
diagnostic and show the explicit call form.

After binding, run the ordinary concrete call checks. Preserve the existing
evaluation order and capture every actual exactly once. A failed `Push`
still evaluates its item argument before entering the routine.

## What a specialization owns

The [generic facts](../../src/semantic/generics.rs) distinguish type arguments
from constant arguments. Each definition and ordered argument list identifies
one concrete instance per compilation.

```text
InstanceKey = (definition SymbolId, ordered arguments)
Argument    = Type(canonical ValueType) | Constant(declared scalar type, value)
```

The definition identity includes its module. Two aliases of `STACKS`
share the same `Push<BYTE,16>` instance. Different declarations with the
same spelling remain distinct. A named constant equal to 16, `16`, `$10`
and `(8+8)` produce the same key at a `CONST BYTE` position. Equal layouts
never equate `BYTE` with `CHAR` or two different nominal records.

Each routine instance owns a concrete routine symbol, parameter and local
identities and its own persistent storage. This is observable on Atari.

```action
BYTE FUNC Next<CONST BYTE Channel>()
  OWN BYTE count=[0]
  count==+1
RETURN(count)
```

Calls to `Next::<1>()`, `Next::<2>()` and `Next::<1>()` yield 1, 1 and 2.
The distinction survives even though the body never reads `Channel`.
Calls through an imported alias or a pointer to the same instance share
its counter. Module globals remain shared across all instances.
Existing rules for [persistent locals and re-entry](../../manual/chapters/08-routines.md#keeping-state-across-calls)
apply. Instantiation creates no runtime stack or implicit heap allocation.

Taking a routine address requires a fully explicit specialization.
`@S.Pop::<CARD,8>` produces an ordinary typed routine pointer. A bare
`@S.Pop` is ambiguous. A callback signature must match the concrete ABI.
An indirect call uses its existing concrete signature. No template or
compile-time argument crosses the call boundary.

### A callback remains an ordinary value

The same mechanism can support a library operation on `Option<T>`. For
example, a routine in `STACKS` could transform a present value and leave
an empty option alone.

```action
PUBLIC Option<U> FUNC Map<T,U>(Option<T> input U FUNC POINTER apply(T item))
  Option<U> result
  CASE input OF
    WHEN Option<T>.SOME(x) THEN result=Option<U>.SOME(apply(x))
    WHEN Option<T>.NONE THEN result=Option<U>.NONE
  ESAC
RETURN(result)
```

In `S.Map::<BYTE,CARD>(key,@Score)`, `Score` must accept a byte and
return a word. Passing another callback of the same type reuses this
instance. The callback address is a value argument, so it stays out of
the instance key. Turning a known indirect call into a direct call is a
separate optimization. No special treatment of `Map` or `Option` is needed.

## Checking definitions and controlling expansion

**At declaration time**, check the parameter list, syntax, visibility,
unambiguous names, known application arities and parameter kinds, including
in unused templates. Bind free names in the definition's lexical scope.
A public routine may call a private helper in its own module. A caller
cannot supply a replacement by declaring a helper with the same name.
Public signatures obey the ordinary module visibility rules.

**At first use**, substitute the arguments, resolve dependent operations
and check the concrete declaration and body. For example, an operation
using `a+b` must be legal for the actual operands. Instantiating it with
a record lacking that operation reports an error at the expression and
shows the requesting call. Both arms of an ordinary `IF` must type-check
even when the condition folds to a constant.

Type arguments retain the [existing value-type restrictions](../tutorials/VARIANTS.md#generic-records-and-variants).
Check pointer depth, callable and variant payload eligibility, union member
legality, inline array layout, assignability and aggregate ABI rules on
the substituted types. A bounds check on the stack count does not prove
the validity of arbitrary variant bytes. Apply the same
[validity rules](../VARIANT_VALIDITY_IMPLEMENTATION_PLAN.md) as for
handwritten code.

Register a pending instance before following its dependencies. Reuse an
existing key, including a pending signature referenced by a recursive
call. Retain the current finite layout rules for types, including recursion
through pointers and rejection of inline cycles. For routines, reject a
dependency cycle that re-enters the same definition with different
arguments. This keeps `F::<(N+1)>()` from generating an unbounded family.
Same-instance calls still obey ordinary target recursion restrictions.

Keep the existing 64-level type syntax limit and the existing type budget
of 1,024 instances. Give routine instances a separate 1,024-entry budget
and cap active expansion across types and routines at 64. Count each new
key once. Report a short chain of concrete applications on expansion or
layout failure. A repeated request for a failed instance reuses its
diagnostic.

## Compiler boundaries

| Owner | Responsibility |
| --- | --- |
| Parser and AST | Represent parameter kinds, argument syntax, spans and explicit routine applications. Keep ambiguous simple names available for semantic resolution. |
| Semantic analysis | Resolve declaration identities, match arguments, evaluate constants, intern instances and check each concrete body in its own scope. |
| SemIR | Publish concrete declarations, layouts, routine signatures, storage and direct call targets. Select the program entry from eligible root source procedures. A template or generated instance can never become the entry by being appended last. |
| NIR | Lower concrete calls, typed constants, aggregate copies, addresses and control flow to existing forms. Verify them before optimization. |
| MIR6502 and emission | Apply the usual ABI, placement, inlining, helper selection and label generation. Show the concrete arguments in maps and diagnostics. |

Store semantic facts for a template body under the instance's scope or
identity as well as the source node. Two instantiations share source spans
and can have different field offsets, call targets and result widths.
Do not key executable facts by generated names. Keep deterministic discovery
order for diagnostics and output and use keyed lookup for repeat requests.

[Routine specialization](../../src/semantic/routine_instances.rs) registers
the concrete signature on the first request. A queue checks bodies in
discovery order, including requests made by other instances. A call to a
pending instance can use its signature. Each body has its own routine and
lexical scopes. A template declaration alone creates no code
or local storage. [Module inclusion](../tutorials/MODULES.md#understand-code-inclusion)
stays unchanged. A reference in an included ordinary routine can request
an instance even if the program never calls that routine. Specialization
requires no trial emission, runtime dictionary, extra argument, wrapper or
new generic NIR operation. Existing `INLINE` rules apply independently to
the concrete calls.

## First release and acceptance

Keep existing generic type programs and ordinary comparison syntax working.
Initially enable the new forms for modern Atari MIR6502. Other profiles and
backends retain their current capabilities and diagnose unsupported new
forms explicitly. Limit generic routines to ordinary Action! bodies.
Exclude external or fixed-address entries, machine-code bodies and
target-specific ABI annotations whose proofs apply to a single concrete
implementation.

Qualify the design with a stack and a circular queue. Compare each to a
handwritten concrete version using the same storage, operations and inputs.

| Check | Expected evidence |
| --- | --- |
| Stack | Empty pop, exact capacity, overflow, clear and reuse. Exercise byte, word and record values, two capacities and guards around the storage. |
| Queue | Capacity one, wraparound, full and empty transitions, and a 256-entry byte queue with word counters. Verify FIFO order and untouched guard bytes. |
| Sharing | Repeated calls, equivalent constants, module aliases and a typed callback select one routine identity. Distinct arguments preserve distinct `OWN` state. An unrequested specialization has no linked body. |
| Diagnostics | Wrong argument kind or count, out-of-range constants, runtime bounds, invalid layouts, conflicting inference, illegal substituted operations and expanding recursion identify the offending source and instance. |
| Frontend | Check imported and local definitions, nested applications, unchanged comparisons and entry selection. Verify concrete SemIR and NIR with stable printed names and no executable template data. |
| Standalone MIR6502 | At `-O2` and `-Os`, compare linked bytes, private storage and cycles for successful and failing operations. Inspect any extra copies, checks or calls. Record compilation time and instance counts for repeated uses versus distinct specializations. |

The principal cost is code growth as distinct specializations accumulate.
Measure it separately from the cost of calling one specialization many
times. A routine needing many runtime capacities can still take a pointer
and a length as ordinary arguments.

The stack and queue are acceptance examples. The
[expression and type syntax design](MODERN_EXPRESSION_AND_TYPE_SYNTAX_DESIGN.md)
covers transparent aliases, contextual constructors, callback arguments,
pipelines and option propagation. Generic routines can use
[typed propagation](TYPED_ERROR_PROPAGATION_DESIGN.md) once the relevant
types are concrete. Constraints and lambdas remain outside this design.
