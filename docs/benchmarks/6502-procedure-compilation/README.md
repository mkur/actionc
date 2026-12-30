# MIR6502 procedure compilation measurements

[Design](../../MIR6502_PROCEDURE_COMPILATION_DESIGN.md) · [Plan](../../MIR6502_PROCEDURE_COMPILATION_IMPLEMENTATION_PLAN.md)
· Modern standalone Atari 6502 on Apple M4 Pro

## Controls

Both [fresh builds](controls.csv) at `6a6e739a` reproduced the
[previous qualification](../6502-whole-program-planning/README.md).
The two standalone `-O2` workloads match their respective controls in
inputs, ordered decisions, diagnostics, XEX, listing, map, relocations
and VM observations. B uses the unset build setting. Priority uses
`ACTIONC_MIR6502_SELECTION=priority`. Both use planned measurement.
The directory check still takes 638,758 cycles under B and 668,640 under
Priority. Reducing the number of solves alone leaves that loss.

[Worker samples and separate allocation probes](profile.csv) show where
to investigate. Callee analysis accounts for 410 of 1,123 samples on
TN under Priority. Expansion accounts for 893 of 2,299 samples on the
game. The innermost matching stack frame owns each sample. Inlined
functions are charged to the surviving symbol, so zero samples in a
category cannot establish zero work. Clone samples include all visible
clone frames. These are diagnostic samples, separate from release timing.

## Reproduction

Follow the [standalone capture procedure](../6502-whole-program-planning/README.md#reproduction)
at the control revision with fresh labels B and Priority in a new work
directory. Omit `--final` to capture the two controls. Preserve the
previous captures in OLD. Use the same input paths for both. Run the
exact standalone VM tests for the four captured images. On macOS, run
the following from the repository root with the new scripts available.

```sh
t=docs/benchmarks/6502-procedure-compilation
python3 "$t/controls.py" WORK audit OLD
python3 "$t/controls.py" WORK profile B
python3 "$t/controls.py" WORK profile Priority
```

The audit writes `WORK/controls.csv`. Combine the two per-build
`profile.csv` files in B, Priority order with one header.
