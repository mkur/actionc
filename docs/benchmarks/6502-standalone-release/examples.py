"""Replay matrix XEXs with the existing standalone sample VM assertions."""
from pathlib import Path
import re
import subprocess as sp

from qualify import BUILDS, ENV, GOALS, ROOT, save, vm_compiler

SUITES = {
    "reaction": ("boing_matches_reaction_through_bounces_and_both_wall_turns",
                 "lander_matches_reaction_during_flight_with_rotation_and_thrust"),
    "music": ("standalone_music_installs_the_antic_display_list",),
    "kalscope": ("standalone_size_kalscope_preserves_the_display_and_joystick_across_calls",),
}


def adapt(suite, source):
    # Keep the VM checks intact. Change only the selected configurations and
    # require the image to match the one measured in this round.
    source = source.replace("\r\n", "\n")
    source = source.replace("CompileOptions, OptimizationGoal, Runtime", "CompileOptions, Runtime")
    goal = "matrix_goal()"
    if suite == "reaction":
        source = source.replace("[CompileMode::Optimized, CompileMode::Mir6502]", "[CompileMode::Mir6502]")
        source = source.replace("[Runtime::ActionCart, Runtime::Standalone]", "[Runtime::Standalone]")
        source = source.replace(".with_origin(0x3000);", f".with_origin(0x3000).with_optimization_goal({goal});")
        assert "Runtime::ActionCart" not in source and "CompileMode::Optimized" not in source
        image, case = "image", 'sample.trim_end_matches(".act")'
    elif suite == "music":
        start = source.index("for (goal, origin) in [")
        end = source.index("] {", start)
        source = source[:start] + f"for (goal, origin) in [({goal}, 0x3000)" + source[end:]
        image, case = "image", '"music"'
    else:
        source = source.replace(".with_optimization_goal(OptimizationGoal::Size)",
                                f".with_optimization_goal({goal})")
        image, case = "compiled", '"kalscope"'
    anchor = f"let listing = {image}.source_listing();"
    assert source.count(anchor) == 1 and source.count(goal) == 1
    check = f'''let folder = std::path::PathBuf::from(std::env::var_os("MATRIX_IMAGES").unwrap());
        let target = folder.join(format!("{{}}-standalone/xex", {case}));
        assert_eq!({image}.object_bytes(), std::fs::read(target).unwrap());
        '''
    return source.replace(anchor, check + anchor) + '''
fn matrix_goal() -> actionc::compiler::OptimizationGoal {
    match std::env::var("MATRIX_GOAL").unwrap().as_str() {
        "O2" => actionc::compiler::OptimizationGoal::Balanced,
        "Os" => actionc::compiler::OptimizationGoal::Size,
        _ => panic!("missing matrix goal"),
    }
}
'''


def examples():
    tests = Path("tools/vm-runtime-tests/tests").resolve()
    src = ROOT / "examples"
    src.mkdir(exist_ok=True)
    if not (src / "support").exists():
        (src / "support").symlink_to(tests / "support")
    for suite in SUITES:
        text = (tests / (suite + ".rs")).read_text().replace("\r\n", "\n")
        code = adapt(suite, text)
        assert code == adapt(suite, text.replace("\n", "\r\n"))
        (src / (suite + ".rs")).write_text(code)
    rows = []
    for name in BUILDS:
        vm_compiler(name, src, SUITES)
        for goal in GOALS:
            folder = ROOT / name / goal
            for suite, cases in SUITES.items():
                for test in cases:
                    run = sp.run([ROOT / name / suite, "--exact", test, "--nocapture"],
                                 stdout=sp.PIPE, stderr=sp.STDOUT, text=True,
                                 env=dict(ENV, MATRIX_IMAGES=str(folder), MATRIX_GOAL=goal))
                    sample = test.split("_")[0] if suite == "reaction" else suite
                    out = folder / (sample + "-standalone")
                    (out / "vm.log").write_text(run.stdout)
                    if run.returncode or "test result: ok. 1 passed" not in run.stdout:
                        raise ValueError(out / "vm.log")
                    row = dict(sample=sample, goal=goal, build=name, passed=True, first="", updates_119="")
                    if suite == "reaction":
                        match = re.search(r"first frame (\d+) cycles +next 119 updates (\d+) cycles", run.stdout)
                        row.update(first=int(match[1]), updates_119=int(match[2]))
                    rows.append(row)
                    print(row, flush=True)
                    save("examples", rows)


if __name__ == "__main__":
    examples()
