# MIR6502 Boolean returns

## Baseline

[Plan and source controls](../../MIR6502_BOOLEAN_EXPRESSION_LOWERING_IMPLEMENTATION_PLAN.md#evidence-from-mr-robot)
at `234bd31d`, modern profile, practice module, origin $3000.

| Procedure | Parameter | Typed suffix before value expansion | Final spill bytes | Procedure bytes |
|---|---|---|---:|---:|
| ROOM.Known | p0 | 11 loads, 11 compares, 3 AND, 7 OR, result store | 3 | 293 |
| PLAY.Ladder | p0 | 2 loads, 2 compares, 1 OR, result store | 2 | 47 |

Each leaf loads p0 at offset zero, compares with a byte immediate
and defines a private temp. Each logical operation consumes two temps
with no carry input and ignored carry output. The root feeds the single
store to $A0 before return. The linked routines first save the incoming
A to $A0. All thirteen comparisons produce separate 0/1 stores before
the final bitwise combinations. Six calls to Ladder remain, including
one from Jump. The [image matrix](../6502-codegen-refresh/images.py)
reports 12,591 cart bytes and 12,937 standalone bytes. Both use five
materializations, 31 emissions, 248 inner probes, two parameter home
trials and one cross-call home trial.

Generate the separate early returns and shared exits with
`python3 docs/benchmarks/6502-boolean-returns/controls.py "$out/controls"`.
Use a fresh output directory. For each of `early` and `shared`, compile
its `main.act` with its own `practice` module path.
