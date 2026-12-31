"""Instrument only the temporary study worktrees, never the timed builds."""
import sys

from qualify_callees import HERE, REV, old

import phases


def stages(name):
    phases.ROOT = old.ROOT
    if name == "candidate":
        phases.audit.ENV = dict(old.ENV, ACTIONC_MIR6502_SELECTION="callee-first")
        phases.build.HOOKS["mir6502/selection/ordered"] = "prepare"
        phases.build.HOOKS["mir6502/materialize/inlining_plan"] = "apply"
        phases.build.HOOKS["mir6502/materialize/bottom_up"] = "lower"
        phases.build.HOOKS["mir6502/parameter_homes/initial"] += " preserves_bindings"
        phases.build.HOOKS["mir6502/parameter_homes/spills"] += " scheduled"
    phases.instrument(name)


def report():
    phases.ROOT = old.ROOT
    phases.audit.STAGE.update({"materialize/bottom_up.lower": "bind_and_lower",
                               "parameter_homes/initial.preserves_bindings": "check_bindings",
                               "parameter_homes/spills.scheduled": "spill_placement"})
    rows = []
    for name in ("base", "order", "candidate"):
        rows.extend(phases.measure(name))
    phases.audit.save(HERE / "phases.csv", rows)


if __name__ == "__main__":
    if sys.argv[1] == "report":
        report()
    else:
        stages(sys.argv[1])
