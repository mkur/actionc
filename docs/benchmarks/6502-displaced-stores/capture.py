"""Reuse the loop audit probe in an archived tree, adding optimized NIR operands."""

import subprocess
import sys
from pathlib import Path

work = Path(sys.argv[1]).resolve()
assert Path.cwd() == work / "tree" and not Path(".git").exists()
old = Path("docs/benchmarks/6502-loop-ends-and-offsets/capture.py")
backend = Path("src/mir6502/mod.rs")
original = backend.read_bytes()


def instrument(driver, source):
    driver = driver.decode().replace("\r\n", "\n")
    source = source.decode().replace("\r\n", "\n")
    previous = 'old / "release/production.csv"'
    assert driver.count(previous) == 1
    driver = driver.replace(
        previous, 'old.parent / "6502-loop-ends-and-offsets/release/production.csv"'
    )
    key = '            "after":after,'
    assert driver.count(key) == 1
    driver = driver.replace(
        key, '            "flags":store_entry_flags(r,b), "after":after,'
    )
    # Model lost C/V definitions only. Keep every operation position stable.
    # This clone never enters selection or emission.
    source += """
fn store_entry_flags(r: &ir::MirRoutine,b: &ir::MirBlock) -> Option<[String;2]> {
    use ir::{MirOp,MirWidth,MirDef,MirReg,MirBinaryOp,MirValue};
    use analysis::entry_flags::MirKnownCalleeEntryFlags as Entry;
    let advance = |op: &MirOp| matches!(op,MirOp::AdvanceAddress {scale:1,..});
    if !b.ops.iter().any(advance) { return None }
    let mut trial = r.clone();
    for block in &mut trial.blocks {
        for i in 0..block.ops.len() {
            if !advance(&block.ops[i]) { continue }
            let clear = MirOp::LoadImm { dst:MirDef::Reg(MirReg::A), value:0,width:MirWidth::Byte };
            if i>0 && matches!(block.ops[i-1],MirOp::Binary {
                op:MirBinaryOp::Sub, right:MirValue::ConstU8(_), width:MirWidth::Byte,..}) {
                block.ops[i-1]=clear.clone();
            }
            block.ops[i]=clear;
        }
    }
    let flags = |routine: &ir::MirRoutine| match Entry::analyze(routine) {
        Entry::Unknown => "unknown".to_string(),
        Entry::Known{may_observe:f} => match (f.c,f.v) {
            (true,true)=>"CV", (true,false)=>"C", (false,true)=>"V", _=>"none",
        }.to_string(),
    };
    Some([flags(r),flags(&trial)])
}
"""
    key = "    Ok(selected.output)"
    assert source.count(key) == 1
    record = """
    if let Some(path) = std::env::var_os("BRANCH_INVENTORY") {
        let mut blocks = Vec::new();
        for r in &nir.routines {
            for b in &r.blocks {
                blocks.push(serde_json::json!({
                    "routine": r.name, "block": b.id.0,
                    "params": b.params.iter().map(|p| p.dest.0).collect::<Vec<_>>(),
                    "ops": b.ops.iter().map(|op| format!("{op:?}")).collect::<Vec<_>>()
                }));
            }
        }
        let output = serde_json::json!({"blocks":blocks});
        std::fs::write(std::path::Path::new(&path).with_extension("nir"),output.to_string()).unwrap();
    }
"""
    return driver, source.replace(key, record + key)


def crlf(raw):
    return raw.replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")


driver, source = instrument(old.read_bytes(), original)
assert (driver, source) == instrument(crlf(old.read_bytes()), crlf(original))
script = work / "capture-release.py"
script.write_text(driver)
try:
    backend.write_text(source)
    subprocess.run([sys.executable, script, work], check=True)
finally:
    backend.write_bytes(original)
