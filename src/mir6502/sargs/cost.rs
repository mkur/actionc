//! Count a cold and a hot callee once each. No profiles, no layout search.
use super::Form;

pub(super) const BODY: usize = 64;
// Three descriptor bytes per entry pay for the JMP at each non-final
// copy. The last falls through. Strict improvement excludes equality.
const TAIL: usize = 12;
const LIMIT: usize = BODY + 3 - TAIL;
pub(super) fn possible(entries: usize) -> bool {
    // Even a direct five-byte ZP copy takes 16 bytes.
    entries > 0 && entries <= (LIMIT - 1) / 16
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Choice {
    pub form: Form,
    pub bytes: usize,
    pub cycles: usize,
}
pub(super) fn generic(n: usize) -> usize {
    85 + 15 * n
}

pub(super) fn choices(n: usize, zp: bool, fallthrough: bool, direct: bool) -> Vec<Choice> {
    let store = if zp { 2 } else { 3 };
    // JSR + CLC/CLV + LDA/BNE/RTS including a possible page crossing.
    let common = 6 + 16 + 1 + if fallthrough { 0 } else { 3 };
    let mut row = vec![Choice {
        form: Form::Loop,
        bytes: 17,
        // Three stores, LDY, indexed loop. Budget a crossing for every
        // taken BPL. $A0..$FF cannot cross for the approved extent.
        cycles: common + 9 + 2 + 14 * n - 1 + (n - 1),
    }];
    if direct {
        row.push(Choice {
            form: Form::Direct,
            bytes: n * store + (n - 3) * 2 + 2,
            cycles: common + n * (store + 1) + (n - 3) * 3 + 2,
        });
    }
    row.retain(|c| c.cycles < generic(n) && c.bytes < LIMIT);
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
    let mut plans = vec![Plan::default()];
    for row in rows {
        let mut table: [Option<Plan>; LIMIT] = std::array::from_fn(|_| None);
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
    let rows = [choices(5, false, false, true), choices(6, true, true, true)];
    let plan = choose(&rows).unwrap();
    assert_eq!(
        plan.iter().map(|c| (c.form, c.bytes)).collect::<Vec<_>>(),
        [(Form::Direct, 21), (Form::Direct, 20)]
    );
    assert!(plan[0].cycles < generic(5) && plan[1].cycles < generic(6));
    let large = choices(96, false, true, true);
    assert_eq!(large.len(), 1);
    assert_eq!(large[0].form, Form::Loop);
    assert!(!possible(4));
}
