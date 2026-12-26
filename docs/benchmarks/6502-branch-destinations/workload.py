"""Run the maintained TN menu, dispatch, directory, panel and copy oracles on MADS images."""
from pathlib import Path
import subprocess
import sys

work = Path(sys.argv[1]).resolve()
harness = Path("docs/benchmarks/6502-outline-pair/workload.rs")
dispatch = Path("tools/vm-runtime-tests/tests/tn_dispatch.rs")


def adapt(runner, source):
    runner = runner.replace("\r\n", "\n")
    source = source.replace("\r\n", "\n")

    def part(start, end):
        return start + source.split(start, 1)[1].split(end, 1)[0]

    runner = runner.replace("../../../tools/", Path("tools").resolve().as_posix() + "/")
    runner = runner.replace("menus::check(&program);",
                            "menus::check(&program, load_tn); check_dispatch(&program, debug);")
    hooks = part("struct DispatchHooks", "fn check_conversion_leaf")
    # Use the runtime-specific loader from the shared workload instead of the cart-only loader.
    hooks = (hooks.split("let mut vm = CompilerVm::default();")[0] + "let mut vm = load_tn(compiled);\n"
             + "let ram = vm.bus_mut()" + hooks.split("let ram = vm.bus_mut()", 1)[1])
    return runner + """
use compiler::CompiledProgram;
use std::collections::{BTreeMap, VecDeque};
use actionc_vm::{VmRunHooks, VmRunner, RunRequest, StopReason};
""" + part("const ENTRY:", "fn root()") + hooks + """
fn check_dispatch(compiled: &CompiledProgram, debug: bool) {
    let listing = compiled.source_listing();
""" + part('let handle = routine_address(&listing, "Handle");', '            eprintln!(') + part(
        "for files in [0, 2] {", "panels::check(&compiled, debug);") + "}\n"


a, b = harness.read_text(), dispatch.read_text()
text = adapt(a, b)
assert text == adapt(a.replace("\n", "\r\n"), b.replace("\n", "\r\n"))
(work / "runner.rs").write_text(text)
deps = work / "vm/release"
subprocess.run(["rustc", "--edition", "2024", "-O", "-L", "dependency=" + str(deps / "deps"),
                "--extern", "actionc_vm=" + str(deps / "libactionc_vm.rlib"),
                work / "runner.rs", "-o", work / "runner"], check=True)
