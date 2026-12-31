"""Join a separate comparison of analysis inputs to the timed events."""
import sys
from measure import HERE, REV, WORK, audit, build

sys.path.insert(0, str(HERE.parent / "6502-standalone-time-reaudit"))
import refresh
import repeated

# The older probe sets its own output defaults when imported. Keep the
# census binary separate from both the ordinary and timed binaries.
audit.WORK = refresh.WORK = WORK
audit.PROBE = build.PROBE = WORK / "equality/target/release"
build.REV = REV


if __name__ == "__main__":
    commands = {"build": lambda: build.build(refresh.prepare), "census": refresh.census,
                "report": repeated.summarize}
    for task in sys.argv[1:] or commands:
        commands[task]()
