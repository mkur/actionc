"""Count actual builds and first queries per pre-home snapshot in a scratch compiler."""
from pathlib import Path
import re
import runpy
import shutil
import sys


def generate(destination):
    root = Path.cwd()
    if destination == root or root in destination.parents:
        raise ValueError("use a new scratch directory outside the checkout")
    destination.mkdir()
    src = destination / "src"
    shutil.copytree(root / "src", src)
    for name in ("Cargo.toml Cargo.lock build.rs build_support crates embedded corpora "
                 "roms fixtures runtime samples tools docs").split():
        (destination / name).symlink_to(root / name, target_is_directory=Path(name).is_dir())
    with (src / "lib.rs").open("a") as out:
        out.write("""
pub mod pre_counts {
    use std::{cell::RefCell, collections::BTreeMap};
    thread_local! {
        static COUNTS: RefCell<BTreeMap<&'static str, usize>> = RefCell::default();
    }
    pub fn count(name: &'static str) {
        COUNTS.with_borrow_mut(|v| *v.entry(name).or_default() += 1);
    }
    pub fn finish() {
        COUNTS.with_borrow(|v| println!("{}", serde_json::to_string(v).unwrap()));
    }
}
""")
    path = src / "mir6502/analysis/prehome.rs"
    text = path.read_text()

    def edit(old, new):
        nonlocal text
        if text.count(old) != 1:
            raise ValueError(old)
        text = text.replace(old, new)

    edit("    source: &'a MirRoutine,", "    queried: std::cell::Cell<u8>,\n    source: &'a MirRoutine,")
    edit("        Ok(Self {", """        crate::pre_counts::count("snapshots");
        Ok(Self {
            queried: Default::default(),""")
    fields = ("reaching_definitions", "home_liveness", "temp_liveness", "param_availability",
              "use_def", "dominance", "machine_liveness")
    for bit, field in enumerate(fields):
        signature, = [s for s in text.splitlines() if f"fn {field}(&self)" in s]
        edit(signature, signature + f"""
        if self.queried.get() & (1 << {bit}) == 0 {{
            self.queried.set(self.queried.get() | (1 << {bit}));
            crate::pre_counts::count("query/{field}");
        }}""")
        prefix = "            " + field + ": "
        line, = [s for s in text.splitlines() if s.startswith(prefix)]
        count = f'crate::pre_counts::count("build/{field}");'
        if "OnceCell" in line:
            start = text.index(signature)
            body = text[start:text.index("\n    }", start)]
            expr, = re.findall(r"\.get_or_init\(\|\| (.+)\)", body)
            edit(body, body.replace(expr, "{ " + count + " " + expr + " }"))
        else:
            edit(line, prefix + "{ " + count + " " + line[len(prefix):-1] + " },")
    path.write_text(text)
    bench = Path(__file__).resolve().parents[1]
    text = runpy.run_path(str(bench / "6502-analysis-reuse/driver.py"))["driver"]()
    edit('println!("{seconds:.6}");', 'let _ = seconds; actionc::pre_counts::finish();')
    (destination / "driver.rs").write_text(text)


if __name__ == "__main__":
    generate(Path(sys.argv[1]).resolve())
