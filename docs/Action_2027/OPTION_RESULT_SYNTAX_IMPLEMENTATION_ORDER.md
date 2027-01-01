# Modern Action! implementation order for Option and Result syntax

**Proposed.** Start from a revision containing the bundled `OPTIONS` and
`RESULTS` modules and generic routines, such as `41b278ad` on `main`.
The examples below show intended syntax. Each slice should work on its
own with the existing explicit spellings.

## Delivery order

| Slice | Feature | First acceptance check |
| --- | --- | --- |
| 0 | Diagnostics and reference programs | Invalid callback and constructor expressions produce source diagnostics without a compiler panic. |
| 1 | Local module opening | Inside a routine or block, `USE ALL FROM R` makes `Map` available until the scope ends. |
| 2 | Implicit callback addresses | `R.AndThen(x,F)` infers the same specialization as `R.AndThen(x,@F)`. |
| 3 | Pipeline operator | `x \|> R.AndThen(F) \|> R.Map(G)` agrees with the nested calls, including side effects. |
| 4 | Selective imports of generic types | `USE Result FROM RESULTS` brings in the type template and leaves `Map` out of scope. |
| 5 | Concrete type aliases | `TYPE MaybeDigit=Option<BYTE>` makes `MaybeDigit.SOME(7)` a value of the original type. |
| 6 | Generic type aliases | `TYPE Checked<T>=Result<T,BYTE>` makes `Checked<CARD>` share the underlying specialization. |
| 7 | Contextual constructors in expressions | `RETURN(.OK(.SOME(7)))` resolves both variants from the declared result type. |
| 8 | Contextual constructors in patterns | `WHEN .OK(.SOME(n)) THEN` binds the same payload as the qualified pattern. |
| 9 | Option propagation with `?` | A function returning `Option<CARD>` can check an `Option<BYTE>` and return its own `NONE` early. |
| 10 | Combined example and manual | Run the example below beside its fully qualified equivalent. |

The first three features deliver shorter calls. Slices 4–6 shorten type
signatures before slices 7–8 remove repeated types at construction and
matching sites. Slice 9 has a separate control-flow contract and can be
tested with qualified constructors as soon as slice 0 lands.

## 0. Establish the baseline

Keep two positive controls. Use explicit callbacks in a chain of
`R.AndThen` and `R.Map`. For the example below use fully qualified types,
`R.Map(input,@Points)` and an exhaustive `CASE` in `Points`.

Exercise missing type evidence in a nested aggregate return, a mismatched
callback and an unresolved leading dot in a return or pattern. Stop on
semantic errors before lowering incomplete calls. Keep the existing
successful explicit specialization with a bare callback working. Update
each temporary rejection test when its syntax becomes valid.

## 1–3. Calls and pipelines

1. Extend [local variant opening](../tutorials/VARIANTS.md) to accept
   an existing module alias. Keep module loading in the header. Open only
   public names from that statement to the end of the routine or
   `BEGIN` block. Coalesce identical symbols. Diagnose conflicting
   `Map` declarations when both modules are opened together. Test sibling
   blocks, qualified access, and unchanged variant openings.
2. Recognize a named routine in a callback parameter position before
   collecting generic type evidence. Use its signature to infer the output
   type as well as the input type. Preserve `@F`, explicit specialization
   of generic callbacks, pointer variables and ordinary calls such as
   `F()`. Reject incompatible signatures at the argument.
3. Give `|>` the lowest expression precedence and group left to right.
   Translate `x |> F(a,b)` to `F(x,a,b)` before ordinary call checking.
   Evaluate the input once, before the other arguments. Test an effectful
   input, a failing `?`, qualified calls, explicit specializations and
   conditions ending in `THEN`. Passing an error to `UnwrapOr` must
   still run that call. Only the library decides which callbacks to skip.

## 4–6. Imports and transparent aliases

4. Add selective type imports to the [module header](../tutorials/MODULES.md)
   so signatures can use them. Import the public definition by identity
   before applying type arguments. Allow a separate qualified import of
   the same module. Check privacy, collisions, wrong arity and two
   import paths reaching one template. Importing a type alone introduces
   neither its constructors as bare names nor unrelated routines.
5. Add a type reference on the right of `TYPE Name=...` alongside the
   existing definitions. Resolve alias chains to the target identity for
   signatures, layouts, constructor lookup, patterns and generic inference.
   Diagnose cycles and retain alias spellings in diagnostics. Distinct
   nominal types with equal layouts must remain distinct.
6. Reuse that resolution after substituting generic parameters in the
   alias's defining scope. Test nesting, parameter order, visibility,
   expanding cycles and inference through a formal `Checked<T>`. Verify
   that using both spellings creates just one concrete type and one
   instance of a routine specialized on it.

## 7–9. Variant context and early return

7. Resolve a leading dot within the expected concrete variant. Start with
   returns, assignments and annotated `LET`, then known parameter types
   and nested payloads. An unresolved `LET x=.NONE` needs a type annotation
   or a qualified constructor. Test user-defined variants and ordinary
   `Error(...)` calls alongside `.ERROR(...)`.
8. Reuse constructor resolution with the `CASE` selector type, then each
   enclosing payload type. Apply it to statements and expressions. Keep
   existing binder, wildcard, guard, reachability and exhaustiveness rules.
   Compare qualified and dotted nested patterns, including missing arms.
9. Extend [checked propagation](TYPED_ERROR_PROPAGATION_DESIGN.md) on
   modern Atari MIR6502. Proposed rule for an option is exactly one
   `SOME(value)` and a nullary `NONE`. Evaluate once. On absence, return
   the destination option's `NONE` without reading a payload or invoking
   `ON`. Reject implicit conversion between absence and a Result error.
   Test different tag orders, `SOME(0)`, skipped effects, invalid tags,
   non-option destinations and existing Result handlers.

## 10. Qualify the combined syntax

This proposed program exercises all nine features. The two imports from
`RESULTS` deliberately test that the same public type can be reached twice.

```text
MODULE SCORES
USE RESULTS AS R
USE Result FROM RESULTS
USE Option FROM OPTIONS
USE SYS

TYPE MaybeDigit=Option<BYTE>
TYPE Checked<T>=Result<T,BYTE>

Option<CARD> FUNC Points(MaybeDigit digit)
  LET n=digit?
RETURN(.SOME(CARD(n)*100))

Checked<Option<CARD>> FUNC Score(Checked<MaybeDigit> input)
  USE ALL FROM R
RETURN(input |> Map(Points))

PROC Show(Checked<MaybeDigit> item)
  CASE Score(item) OF
    WHEN .OK(.SOME(n)) THEN SYS.PrintCE(n)
    WHEN .OK(.NONE) THEN SYS.PrintE("No digit")
    WHEN .ERROR(code) THEN SYS.PrintBE(code)
  ESAC
RETURN

PROC Main()
  Show(.OK(.SOME(7)))
  Show(.OK(.SOME(0)))
  Show(.OK(.NONE))
  Show(.ERROR(42))
RETURN
ENDMODULE
```

Expect four lines, `700`, `0`, `No digit` and `42`. Compare callback counts,
output and storage with the control at `-O2` and `-Os`. Check the first
three calls enter `Points` and the fourth skips it. Update the manual and
library examples as the corresponding slices land.

Keep resolution, typing and propagation decisions in semantic analysis
and SemIR. Lower to existing concrete calls, constructor identities and
control flow. Preserve verifier-clean NIR and existing backend coverage.
Run focused integration and VM tests per slice. For shared compiler
contract changes also run `cargo test nir_fixtures_match_snapshots`,
`cargo run --bin actionc-nir-sweep -- fixtures/nir` and `cargo test`.
