# Optional values and checked results

The compiler includes [OPTIONS](../../embedded/modules/options.act) and
[RESULTS](../../embedded/modules/results.act). Import them with
`USE OPTIONS AS O` and `USE RESULTS AS R`. See the [operation tables](../../docs/Action_2027/OPTION_RESULT_LIBRARY_DESIGN.md#operations)
for signatures and callback behavior.

Build the examples from the repository root for standalone Atari MIR6502.

```sh
actionc --mode mir6502 --runtime standalone -o score.xex samples/option-result/score.act
actionc --mode mir6502 --runtime standalone -o digit.xex samples/option-result/main.act
actionc --mode mir6502 --runtime standalone -o stack.xex samples/option-result/stack.act
```

[The score example](score.act) runs without a file. It passes a result
through `Map(Points)`. A missing digit returns `.NONE` from `Points`.
An error skips `Points` altogether. The four lines distinguish a score,
zero, absence and error 42.

```text
700
0
No digit
42
```

[The reader](main.act) reads the first byte of `D:DIGIT.TXT` through CIO
channel 2. A file starting with `0` prints `0`. A file starting with `A`
prints `No digit`. An empty file prints `Empty file`. A device failure
prints `CIO error` and the Atari status.

`DigitRead` names `CIO.Value<Option<BYTE>>`. Its error has type
`CIO.IOError`. `FirstDigit` opens the channel, reads a character with
`CIO.GetD` and saves the result. It closes the channel before checking
the read with `?`. That preserves the first error when both operations
fail. A successful read calls `Digit` once, even if the close failed.

`Main` handles all three operations with `ON CIO.IOError(e)`. On
success, the option distinguishes a zero digit from a non-digit.

[The stack](stack.act) runs without a file. It converts each popped
digit into a score with `Pop(@digits) |> Map(Score)`. Only `.NONE` ends
the loop.

```text
700
0
Empty stack
```
