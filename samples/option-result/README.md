# Optional values and checked results

The compiler includes [OPTIONS](../../embedded/modules/options.act) and
[RESULTS](../../embedded/modules/results.act). Import them with
`USE OPTIONS AS O` and `USE RESULTS AS R`. See the [operation tables](../../docs/Action_2027/OPTION_RESULT_LIBRARY_DESIGN.md#operations)
for signatures and callback behavior.

Build the examples from the repository root for standalone Atari MIR6502.

```sh
actionc --mode mir6502 --runtime standalone -o digit.xex samples/option-result/main.act
actionc --mode mir6502 --runtime standalone -o stack.xex samples/option-result/stack.act
```

[The reader](main.act) reads the first byte of `D:DIGIT.TXT` through CIO
channel 2. A file starting with `0` prints `0`. A file starting with `A`
prints `No digit`. An empty file prints `Empty file`. A device failure
prints `CIO error` and the Atari status.

`ReadDigit` borrows the reader and can return early with `?`.
`FirstDigit` owns the channel. It saves the result, closes the channel,
then checks the close status only if the read succeeded. That preserves
the first error when both operations fail.

[The stack](stack.act) runs without a file. It converts each popped
digit into a score with `O.Map`. Only `NONE` ends the loop.

```text
700
0
Empty stack
```
