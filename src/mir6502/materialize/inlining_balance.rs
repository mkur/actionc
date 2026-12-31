//! Fallback after a local timing miss. Only a complete, single-entry DAG
//! can transfer a saving from one region to a later region.
use super::*;
use crate::mir6502::trace::Trace;

const MAX_EDGES: usize = 4096;
const BYPASS: usize = 0;
const SITE: usize = 1;

#[derive(Clone, Copy)]
struct Edge {
    to: Option<MirBlockId>,
    saved: i64,
    sites: u32,
}

#[derive(Default)]
pub(super) struct Graph {
    outgoing: BTreeMap<MirBlockId, Vec<Edge>>,
    edges: usize,
}

#[derive(Clone, Copy, Default)]
struct Score {
    // These minima can come from different predecessors. The witness
    // follows the limiting balance, never a sum of credits at a join.
    saving: i64,
    balance: i64,
    previous: Option<(MirBlockId, usize)>,
}

type Scores = [Option<Score>; 2];

impl Score {
    fn merge(self, slot: &mut Option<Self>) {
        if let Some(old) = slot {
            old.saving = old.saving.min(self.saving);
            if self.balance < old.balance {
                old.balance = self.balance;
                old.previous = self.previous;
            }
        } else {
            *slot = Some(self);
        }
    }
}

impl Graph {
    pub(super) fn record(
        &mut self,
        from: MirBlockId,
        to: Option<MirBlockId>,
        saved: i64,
        sites: u32,
    ) {
        if self.edges <= MAX_EDGES {
            self.edges += 1;
            self.outgoing
                .entry(from)
                .or_default()
                .push(Edge { to, saved, sites });
        }
    }

    fn propagate(
        &self,
        entry: MirBlockId,
        balanced: bool,
    ) -> Option<(Scores, BTreeMap<MirBlockId, Scores>)> {
        if self.edges > MAX_EDGES {
            return None;
        }
        let mut degree: BTreeMap<_, usize> = self.outgoing.keys().map(|b| (*b, 0)).collect();
        for edge in self.outgoing.values().flatten() {
            if let Some(to) = edge.to {
                *degree.get_mut(&to)? += 1;
            }
        }
        if *degree.get(&entry)? != 0 {
            return None;
        }
        let mut ready = vec![entry];
        let mut scores = BTreeMap::from([(entry, [Some(Score::default()), None])]);
        let mut terminals = [None; 2];
        let mut visited = 0;
        while let Some(from) = ready.pop() {
            visited += 1;
            let input = scores[&from];
            for edge in &self.outgoing[&from] {
                let charge = if balanced {
                    i64::from(edge.sites) * i64::from(MIN_CYCLES_PER_SITE)
                } else {
                    0
                };
                let output = if let Some(to) = edge.to {
                    let incoming = degree.get_mut(&to)?;
                    *incoming = incoming.checked_sub(1)?;
                    if *incoming == 0 {
                        ready.push(to);
                    }
                    scores.entry(to).or_default()
                } else {
                    &mut terminals
                };
                for (class, score) in input.into_iter().enumerate() {
                    let Some(score) = score else { continue };
                    let next = if edge.sites > 0 { SITE } else { class };
                    Score {
                        saving: score.saving.checked_add(edge.saved)?,
                        balance: score.balance.checked_add(edge.saved)?.checked_sub(charge)?,
                        previous: Some((from, class)),
                    }
                    .merge(&mut output[next]);
                }
            }
        }
        // Unvisited regions include cycles, foreign entries and disconnected sites.
        (visited == degree.len() && terminals[SITE].is_some()).then_some((terminals, scores))
    }

    pub(super) fn timing(
        &self,
        entry: MirBlockId,
        balanced: bool,
        caller: RoutineId,
        leaf: RoutineId,
        trace: &Trace,
    ) -> Option<Timing> {
        trace.count("inline_graph_edges", self.edges.min(MAX_EDGES));
        let (terminals, scores) = self.propagate(entry, balanced)?;
        for (class, score) in terminals.iter().enumerate() {
            let Some(score) = score else { continue };
            trace.event("inline-path-balance",||{
                let mut path=Vec::new();
                let mut previous=score.previous;
                while let Some((id,k))=previous {
                    path.push(id.0);
                    previous=scores[&id][k].and_then(|s|s.previous);
                }
                path.reverse();
                serde_json::json!({"caller":caller.0,"callee":leaf.0,"class":if class==BYPASS {"bypass"}else{"site"},
                    "minimum_saved":score.saving,"balance":score.balance,"path":path})
            });
        }
        let minimum = terminals[SITE]?.saving;
        Some(
            if terminals.iter().flatten().any(|score| score.balance < 0) {
                Timing::Uncertain
            } else if minimum == 0 {
                Timing::NoWorse
            } else {
                Timing::Faster(u32::try_from(minimum).ok()?)
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    type Row = (u32, Option<u32>, i64, u32);

    fn graph(rows: &[Row]) -> Graph {
        let mut g = Graph::default();
        for &(from, to, saved, sites) in rows {
            g.record(MirBlockId(from), to.map(MirBlockId), saved, sites);
        }
        g
    }

    fn price(g: &Graph, balanced: bool) -> Option<Timing> {
        g.timing(
            MirBlockId(0),
            balanced,
            RoutineId(0),
            RoutineId(1),
            &Trace::disabled(),
        )
    }

    #[test]
    fn credits_are_path_local_and_charged_once() {
        let covered = graph(&[(0, Some(1), 5, 1), (1, None, -1, 0)]);
        assert_eq!(price(&covered, true), Some(Timing::Faster(4)));
        let bypass = graph(&[
            (0, Some(1), 5, 1),
            (0, Some(2), 0, 0),
            (2, Some(1), 0, 0),
            (1, None, -1, 0),
        ]);
        for balanced in [true, false] {
            assert_eq!(price(&bypass, balanced), Some(Timing::Uncertain));
        }
        let twice = graph(&[(0, Some(1), 5, 1), (1, Some(2), -1, 0), (2, None, -1, 0)]);
        assert_eq!(price(&twice, true), Some(Timing::Uncertain));
        assert_eq!(price(&twice, false), Some(Timing::Faster(3)));
        let early = graph(&[
            (0, Some(1), 20, 1),
            (0, Some(2), 0, 0),
            (1, None, 0, 0),
            (2, None, -2, 0),
        ]);
        assert_eq!(price(&early, false), Some(Timing::Uncertain));
        assert_eq!(
            price(&graph(&[(0, None, 0, 1)]), false),
            Some(Timing::NoWorse)
        );
    }

    #[test]
    fn loops_multiple_entries_missing_targets_and_exhaustion_cannot_donate() {
        for g in [
            graph(&[(0, Some(1), 9, 1), (1, Some(1), 1, 0), (1, None, 0, 0)]),
            graph(&[(0, None, 9, 1), (1, None, 1, 1)]),
            graph(&[(0, None, 9, 1), (0, Some(1), 0, 0)]),
            graph(&[(0, None, 9, 0)]),
            graph(&[(0, Some(1), i64::MAX, 1), (1, None, 1, 0)]),
            graph(&vec![(0, None, 10, 1); MAX_EDGES + 1]),
        ] {
            assert_eq!(price(&g, true), None);
        }
    }

    #[test]
    fn joined_minima_match_exhaustive_routes_with_different_site_counts() {
        // Four paths per diamond pair. Compare both independent minima
        // against direct enumeration, including ties and zero-site paths.
        for a in -1..=6 {
            for b in 0..=9 {
                for c in -2..=2 {
                    let g = graph(&[
                        (0, Some(1), a, 1),
                        (0, Some(2), b, 0),
                        (1, Some(3), 0, 0),
                        (2, Some(3), 0, 0),
                        (3, Some(4), c, 0),
                        (3, Some(5), 7, 2),
                        (4, None, 0, 0),
                        (5, None, 0, 0),
                    ]);
                    for balanced in [false, true] {
                        let (scores, _) = g.propagate(MirBlockId(0), balanced).unwrap();
                        let paths = [(a + c, 1), (a + 7, 3), (b + c, 0), (b + 7, 2)];
                        for class in [BYPASS, SITE] {
                            let routes = paths.iter().filter(|(_, n)| usize::from(*n > 0) == class);
                            let score = scores[class].unwrap();
                            assert_eq!(Some(score.saving), routes.clone().map(|(s, _)| *s).min());
                            assert_eq!(
                                Some(score.balance),
                                routes
                                    .map(|(s, n)| s - if balanced { 4 * n } else { 0 })
                                    .min()
                            );
                        }
                    }
                }
            }
        }
    }
}
