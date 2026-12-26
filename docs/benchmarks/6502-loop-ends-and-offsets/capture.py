"""Observe the selected MIR and linked positions only in a clean disposable archive."""

import csv
import json
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from pathlib import Path

sys.path.insert(0, "docs/benchmarks/6502-address-across-calls")
from collect import extras, matrix, options, work
from focused import cases

old = Path("docs/benchmarks/6502-branch-destinations")
reference = {r["case"]: r["sha256"] for r in csv.DictReader((old / "release/production.csv").open())}
assert Path.cwd() == work / "tree" and not Path(".git").exists()
files = [Path("src/mir6502") / f for f in ["mod.rs", "emit.rs", "preparation.rs"]]
saved = [path.read_bytes() for path in files] + [(old / "probe.rs").read_bytes()]


def inject(data):
    main, emit, prep, audit = [s.decode().replace("\r\n", "\n") for s in data]

    def change(text, before, after):
        assert text.count(before) == 1, before
        return text.replace(before, after)

    field = "    pub terminators: Vec<Option<usize>>,"
    more = field + "\n    pub spans: Vec<(RoutineId,MirBlockId,usize,usize,usize)>,"
    emit = change(emit, field, more)
    prep = change(prep, field, more)
    line = "            terminators: std::mem::take(&mut summary.terminators),"
    prep = change(prep, line, line + "\n            spans: std::mem::take(&mut summary.spans),")
    needle = "            emit_op(ctx, routine.id, block.id, op, emitter);"
    emit = change(
        emit,
        needle,
        needle
        + """
            if physical { ctx.summary.spans.push((routine.id,block.id,op_index,start,emitter.position())); }""",
    )
    audit = change(
        audit,
        "    let mut blocks = Vec::new();",
        """
    use analysis::{cfg::MirCfg, known_callees::MirKnownCalleeSummaries,
        machine_liveness::{MirMachineLiveness,MirMachineLiveSet}, sites::MirSite};
    let known = MirKnownCalleeSummaries::analyze_for_rewriting(&image.program);
    let mut facts = std::collections::BTreeMap::new();
    let live = |s: MirMachineLiveSet| {
        let r = s.registers;
        let f = s.flags;
        [(r.a,'A'),(r.x,'X'),(r.y,'Y'),(f.c,'C'),(f.n,'N'),(f.z,'Z'),(f.v,'V')]
          .into_iter().filter_map(|(v,c)|v.then_some(c)).collect::<String>()
    };
    let mut blocks = Vec::new();""",
    )
    key = "        blocks.push(json!({"
    audit = change(
        audit,
        key,
        """
        let facts = facts.entry(r.id).or_insert_with(|| {
            let cfg = MirCfg::from_routine(r).unwrap();
            let protect = !matches!(r.direct_result_abi,Some(ir::MirDirectResultAbi::Void));
            let ret = ir::MirRegisterSet{a:protect,x:protect,y:protect,..Default::default()};
            MirMachineLiveness::analyze_with_return_registers_and_known_callees(r,&cfg,ret,&known)
        });
        let after = (0..b.ops.len()).map(|op_index|
            live(facts.live_after(MirSite::Op{block:*bid,op_index}).unwrap())).collect::<Vec<_>>();
        blocks.push(json!({
            "after":after, "entry":live(facts.live_in(*bid).unwrap()),
            "abi":format!("{:?}",r.abi), "result":format!("{:?}",r.direct_result_abi),""",
    )
    key = '            "term":term,'
    audit = change(
        audit,
        key,
        """            "ops":b.ops.iter().map(|op| format!("{:?}",op)).collect::<Vec<_>>(),
            "transfer":format!("{:?}",b.terminator),
            "protected":outline.is_some_and(|p|p.owns_terminator(*id,*bid)),
"""
        + key,
    )
    audit = change(
        audit,
        "image: &preparation::Executable)",
        "image: &preparation::Executable, outline: Option<&outline::Plan>)",
    )
    audit = change(
        audit,
        '"fixups":fixups,',
        """"spans":layout.spans.iter().map(|(r,b,i,p,q)| [r.0 as usize,b.0 as usize,*i,*p,*q]).collect::<Vec<_>>(),
        "fixups":fixups,""",
    )
    key = "    Ok(selected.output)"
    main = change(
        main, key, "    audit_branches(&selected,outline.as_ref().map(|o|o.plan.as_ref()));\n" + key
    )
    return [main + "\n" + audit, emit, prep]


edited = inject(saved)
assert edited == inject([s.replace(b"\r\n", b"\n").replace(b"\n", b"\r\n") for s in saved])
try:
    for path, data in zip(files, edited):
        path.write_text(data)
    subprocess.run(
        ["cargo", "build", "--release", "--locked", "--bin", "actionc", "--target-dir", work / "cargo"],
        check=True,
    )
finally:
    for path, data in zip(files, saved):
        path.write_bytes(data)


def collect(row):
    name = row["case"]
    path = work / "images" / name
    subprocess.run(
        [
            work / "cargo/release/actionc",
            "--mode",
            "mir6502",
            *options(row, "Os"),
            "--listing",
            path.with_suffix(".asm"),
            "-o",
            path.with_suffix(".xex"),
            row["source"],
        ],
        check=True,
        env={**os.environ, "BRANCH_INVENTORY": str(path.with_suffix(".json"))},
    )
    data = path.with_suffix(".xex").read_bytes()
    assert sha256(data).hexdigest() == reference[name], name
    inventory = json.loads(path.with_suffix(".json").read_text())
    assert bytes(inventory["bytes"]) == data[6:-6], name
    print(name, len(data), flush=True)


rows = list(reversed(matrix)) + extras + list(cases())
assert len(rows) == len(reference) == 62 and {r["case"] for r in rows} == reference.keys()
(work / "images").mkdir(exist_ok=True)
with ThreadPoolExecutor(4) as pool:
    list(pool.map(collect, rows))
