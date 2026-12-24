# Direct use of incoming parameter bytes

The [before images](before.csv) use the compiler at `abc2d908`, the
[neutral fixture](../../../fixtures/runtime/direct_parameter_bytes.act)
and both Toolkit SORT demos. The four SORT hashes match the [previous
optimized images](../6502-branching-tail-calls/after.csv). The [site
inventory](sites-before.csv) records the final pre-emission operands,
actual parameter bindings and stores. The entry load from `$A3` in
Matching and both string bodies precedes the store to `p1+1` through A.

Run [measure.py](measure.py) from the root with a release compiler
directory and a fresh output directory. It compares traced and untraced
output, assembles LF and CRLF listings, and exports labels and images for
the measured VM tests. Snapshot numbers are local to the trace filters.
The site inventory uses the body filters. The work counters include all
placement attempts.
