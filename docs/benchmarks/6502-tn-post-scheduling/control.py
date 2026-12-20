"""Generate an uninstrumented counterfactual for the TN pre-home profile."""
from pathlib import Path
import re
import shutil
import sys


def generate(dest):
    root = Path.cwd()
    if dest == root or root in dest.parents:
        raise ValueError("use a new temporary directory outside the checkout")
    dest.mkdir()
    shutil.copytree(root / "src", dest / "src")
    for item in ("Cargo.toml Cargo.lock build.rs build_support crates embedded corpora "
                 "roms fixtures runtime samples tools docs").split():
        (dest / item).symlink_to(root / item, target_is_directory=Path(item).is_dir())
    path = dest / "src/mir6502/analysis/prehome.rs"
    text = path.read_text()

    def edit(old, new):
        nonlocal text
        if text.count(old) != 1:
            raise ValueError(old)
        text = text.replace(old, new)

    edit("        let cfg = routine_snapshot.cfg();\n", "")
    for name in ["use_def", "reaching_definitions", "home_liveness", "temp_liveness",
                 "param_availability", "dominance"]:
        field, = re.findall(r"^    " + name + r": (\w+),$", text, flags=re.M)
        expr, = re.findall(r"^            " + name + r": (.+),$", text, flags=re.M)
        edit(f"    {name}: {field},", f"    {name}: std::cell::OnceCell<{field}>,")
        edit(f"            {name}: {expr},", f"            {name}: std::cell::OnceCell::new(),")
        lazy = re.sub(r"\bcfg\b", "self.cfg()", re.sub(r"\broutine\b", "self.source", expr))
        edit(f"        &self.{name}\n", f"        self.{name}.get_or_init(|| {lazy})\n")
    path.write_text(text)


if __name__ == "__main__":
    generate(Path(sys.argv[1]).resolve())
