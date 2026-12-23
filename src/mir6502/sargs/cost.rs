//! Count a cold and a hot callee once each. No profiles, no layout search.
use super::Form;

pub(super) const BODY: usize = crate::capture6502::COPY_BODY.len() + 1;
// Only a complete replacement can pay for any inline copy. Each retired
// JSR and its descriptor contribute six bytes to the strict linked budget.
const CALL: usize = 6;
fn budget(entries: usize) -> usize {
    BODY + CALL * entries
}
pub(super) fn possible(entries: usize) -> bool {
    // Even a direct five-byte ZP copy takes 16 bytes.
    entries > 0 && entries <= (BODY - 1) / (16 - CALL)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Choice {
    pub form: Form,
    pub bytes: usize,
    pub cycles: usize,
}
pub(super) fn generic(n: usize) -> usize {
    // JSR (6), setup (68), descending moves (15n - 1), RTS (6).
    // Page crossings can only increase the cost of the generic path.
    79 + 15 * n
}

pub(super) fn choices(
    n: usize,
    zp: bool,
    direct: bool,
    unrolled: bool,
    restore: usize,
) -> Vec<Choice> {
    let store = if zp { 2 } else { 3 };
    let mut row = vec![Choice {
        form: Form::Loop,
        bytes: 17,
        // Three stores, LDY, indexed loop. Budget a crossing for every
        // taken BPL. $A0..$FF cannot cross for the approved extent.
        cycles: 9 + 2 + 14 * n - 1 + (n - 1),
    }];
    if direct {
        row.push(Choice {
            form: Form::Direct,
            bytes: n * store + (n - 3) * 2 + 2,
            cycles: n * (store + 1) + (n - 3) * 3 + 2,
        });
    }
    if unrolled {
        row.push(Choice {
            form: Form::Unrolled,
            bytes: 6 + n * (2 + store) + 2,
            cycles: 9 + n * (3 + store + 1) + 2,
        });
    }
    for choice in &mut row {
        choice.bytes += restore;
        choice.cycles += 2 * restore;
    }
    row.retain(|c| c.cycles < generic(n));
    row
}

#[derive(Default, Clone, PartialEq, Eq, Debug)]
struct Plan {
    cycles: usize,
    bytes: usize,
    copies: Vec<Choice>,
}

impl Plan {
    fn rank(&self) -> (usize, usize, Vec<Form>) {
        (
            self.cycles,
            self.bytes,
            self.copies.iter().map(|c| c.form).collect(),
        )
    }
    fn add(&self, c: Choice) -> Self {
        let mut next = self.clone();
        next.cycles += c.cycles;
        next.bytes += c.bytes;
        next.copies.push(c);
        next
    }
}

pub(super) fn choose(rows: &[Vec<Choice>]) -> Option<Vec<Choice>> {
    if !possible(rows.len()) {
        return None;
    }
    let limit = budget(rows.len());
    let mut plans = vec![Plan::default()];
    for row in rows {
        let mut table: Vec<Option<Plan>> = vec![None; limit];
        for plan in &plans {
            for &c in row {
                let Some(slot) = table.get_mut(plan.bytes + c.bytes) else {
                    continue;
                };
                let next = plan.add(c);
                if slot.as_ref().is_none_or(|old| next.rank() < old.rank()) {
                    *slot = Some(next);
                }
            }
        }
        let mut best = usize::MAX;
        plans = table
            .into_iter()
            .flatten()
            .filter(|p| {
                if p.cycles >= best {
                    return false;
                }
                best = p.cycles;
                true
            })
            .collect();
    }
    // Costs strictly decrease with increasing size after dominance filtering.
    plans.pop().map(|p| p.copies)
}

#[test]
fn sargs_direct_copy_pays_for_all_lanes_and_the_transfer() {
    let rows = [
        choices(5, false, true, true, 0),
        choices(6, true, true, true, 0),
    ];
    let plan = choose(&rows).unwrap();
    assert_eq!(
        plan.iter().map(|c| (c.form, c.bytes)).collect::<Vec<_>>(),
        [(Form::Direct, 21), (Form::Direct, 20)]
    );
    assert!(plan[0].cycles < generic(5) && plan[1].cycles < generic(6));
    let large = choose(&[choices(96, false, true, true, 0)]).unwrap();
    assert_eq!(large.len(), 1);
    assert_eq!(large[0].form, Form::Loop);
    assert!(possible(4));
    let loops = vec![choices(5, false, false, false, 0); 4];
    assert_eq!(
        choose(&loops)
            .unwrap()
            .iter()
            .map(|c| c.bytes)
            .sum::<usize>()
            + 1,
        budget(4)
    );
    let mut tied = loops.clone();
    tied[0] = choices(5, false, false, false, 1);
    assert_eq!(tied[0][0].cycles, loops[0][0].cycles + 2);
    assert!(choose(&tied).is_none());
    assert!(!possible(5));
}

#[test]
fn sargs_mixed_copies_match_exhaustive_search() {
    fn exhaustive(rows: &[Vec<Choice>], plan: Plan) -> Option<Plan> {
        let Some((row, rest)) = rows.split_first() else {
            return (plan.bytes < budget(plan.copies.len())).then_some(plan);
        };
        row.iter()
            .filter_map(|&c| exhaustive(rest, plan.add(c)))
            .min_by_key(Plan::rank)
    }
    for n in 5..=12 {
        for mask in 0..256 {
            for count in 1..=4 {
                let rows = (0..count)
                    .map(|i| choices(n + i, mask & (1 << i) != 0, mask & (16 << i) != 0, true, 0))
                    .collect::<Vec<_>>();
                assert_eq!(
                    choose(&rows),
                    exhaustive(&rows, Plan::default()).map(|p| p.copies)
                );
            }
        }
    }
    // Both unrolled copies would cost 65 bytes. Unroll the six-byte one.
    let rows = [
        choices(5, false, false, true, 0),
        choices(6, true, false, true, 0),
    ];
    let plan = choose(&rows).unwrap();
    assert_eq!([plan[0].form, plan[1].form], [Form::Loop, Form::Unrolled]);
    let tie = Choice {
        form: Form::Direct,
        bytes: budget(1),
        cycles: 1,
    };
    assert!(choose(&[vec![tie]]).is_none());
}
