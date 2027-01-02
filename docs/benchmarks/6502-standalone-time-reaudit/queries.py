"""Count actual reaching-definition queries in a separate, untimed checkout."""
import csv
from collections import defaultdict
from statistics import median

from refresh import audit, build, REV, WORK

# Use the solver's actual answer. A definition later in the same block can
# arrive via a backedge, so matching block IDs alone is insufficient.
QUERY = """
        let answer = self.state_before(site).map(|state| state.definitions(lane).clone());
        let local = answer.as_ref().is_ok_and(|defs| defs.len() == 1 && defs.iter().all(|d| {
            d.site.block() == site.block() && match (d.site, site) {
                (_, MirSite::BlockEntry { .. }) => false,
                (MirSite::BlockEntry { .. }, _) => true,
                (MirSite::Op { op_index: i, .. }, MirSite::Op { op_index: j, .. }) => i < j,
                (MirSite::Op { .. }, MirSite::Terminator { .. }) => true,
                _ => false,
            }
        }));
        println!("ask,{},{},{},{},{}", self.audit, lane.temp.0, lane.byte, u8::from(local),
                 answer.as_ref().map_or(-1, |defs| defs.len() as i32));
        answer
"""

SOLVE = """
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let audit = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let lanes = blocks.values().flat_map(|b| b.entry.iter().chain(b.ops.iter().flatten()))
            .map(|d| d.lane).collect::<BTreeSet<_>>();
        println!("solve,{},{},{},{}", audit, routine.id.0, blocks.len(), lanes.len());
        Self { result, blocks, audit }
"""


def prepare(src):
    def instrument(text):
        for old, new in [
            ("struct MirReachingDefinitions {", "struct MirReachingDefinitions {\n    audit: usize,"),
            ("Self { result, blocks }", SOLVE),
            ("Ok(self.state_before(site)?.definitions(lane).clone())", QUERY),
        ]:
            if text.count(old) != 1:
                raise ValueError(f"probe site changed: {old}")
            text = text.replace(old, new)
        return text
    build.patch(src / "mir6502/analysis/reaching_defs.rs", instrument)


def measure():
    build.REV = REV
    build.PROBE = WORK / "queries/release"
    build.HOOKS = {"cli": "run_compiler"}
    build.build(prepare)
    for case in audit.CASES:
        out, _ = audit.run(case, build.PROBE / "actionc")
        (WORK / case / "queries.csv").write_bytes(out)


def collect(case):
    root = WORK / case
    events = audit.tree(root / "census.csv")
    stages, order = [], []
    for i, (p, label, *_) in enumerate(events):
        stage = audit.STAGE.get(label, stages[p] if p >= 0 else None)
        stages.append("core_trials" if label.startswith("core.") else stage)
        if label == "analysis/reaching_defs.analyze":
            order.append(i)

    with (root / "inputs.csv").open(newline="") as stream:
        keys = {int(i): key for i, mode, _, key, _ in csv.reader(stream) if mode == "local"}
    queries = defaultdict(list)
    solves = {}
    with (root / "queries.csv").open(newline="") as stream:
        for kind, n, *values in csv.reader(stream):
            if kind == "solve":
                rid, blocks, lanes = values
                i = order[int(n)]
                assert keys[i].split(".")[0] == rid
                solves[i] = (rid, int(blocks), int(lanes))
            elif kind == "ask":
                queries[order[int(n)]].append(tuple(map(int, values)))
            elif kind != "-1":
                raise ValueError(f"{case}: unknown query entry")
    if list(solves) != order:
        raise ValueError(f"{case}: different solve sequence")

    timings = [audit.tree(root / f"timed{n}.csv") for n in range(6)]
    allocations = audit.tree(root / "alloc.csv")
    def cost(ids):
        ns = median(sum(sample[i][2] for i in ids) for sample in timings)
        return round(ns / 1e6, 3), sum(allocations[i][3] for i in ids)

    with (WORK / "routines.csv").open(newline="") as stream:
        top = next(r for r in csv.DictReader(stream)
                   if r["case"] == case and r["analysis"] == "reaching_defs")
    groups = defaultdict(list)
    local, seen, repeated = set(), set(), set()
    for i, (rid, _, _) in solves.items():
        if keys[i] in seen:
            repeated.add(i)
        seen.add(keys[i])
        if queries[i] and all(q[2] for q in queries[i]):
            local.add(i)
        for group in (["all", top["routine"]] if rid == top["id"] else ["all"]):
            for stage in ("all", stages[i]):
                groups[group, stage].append(i)

    for (group, stage), ids in groups.items():
        answers = [a for i in ids for a in queries[i]]
        ms, requests = cost(ids)
        local_ms, local_requests = cost(local.intersection(ids))
        yield dict(case=case, routine=group, stage=stage, solves=len(ids), ms=ms, requests=requests,
                   repeats=len(repeated.intersection(ids)), repeat_ms=cost(repeated.intersection(ids))[0],
                   queries=len(answers), local_answers=sum(a[2] for a in answers),
                   other_single=sum(not a[2] and a[3] == 1 for a in answers),
                   empty=sum(a[3] == 0 for a in answers), multiple=sum(a[3] > 1 for a in answers),
                   errors=sum(a[3] < 0 for a in answers), no_queries=sum(not queries[i] for i in ids),
                   only_local=len(local.intersection(ids)), only_local_ms=local_ms,
                   only_local_requests=local_requests, max_blocks=max(solves[i][1] for i in ids),
                   defined_lanes=sum(solves[i][2] for i in ids),
                   queried_lanes=sum(len({a[:2] for a in queries[i]}) for i in ids))


if __name__ == "__main__":
    import sys
    if "--report-only" not in sys.argv:
        measure()
    audit.save("queries.csv", [row for case in audit.CASES for row in collect(case)])
