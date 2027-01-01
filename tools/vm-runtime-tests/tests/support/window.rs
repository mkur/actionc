//! Check the screen writes of TN Window. The separate Y experiment below
//! replays a historical image twice, skipping proven loads in the VM.
use super::{Direct, load_tn, machine, routine_address, selection};
use actionc_vm::{BusAccess, CompilerVm, VmRunHooks};
use std::collections::{BTreeMap, BTreeSet};

/// The top, sides and bottom use successive captured limits. Their loop
/// bodies advance an indirect screen pointer and must keep the bound intact.
pub(super) fn check_borders(compiled: &actionc::compiler::CompiledProgram) {
    let listing = compiled.source_listing();
    let init = routine_address(&listing, "Init");
    let window = routine_address(&listing, "Window");
    for (dx, dy) in [(1, 1), (2, 2), (12, 6), (37, 4)] {
        let mut vm = load_tn(compiled);
        let base = 0x8000u16;
        vm.bus_mut()
            .ram_mut()
            .map(0x58, &base.to_le_bytes())
            .unwrap();
        vm = machine::call(vm, &mut Direct, init, &[]);
        vm.bus_mut().add_watch_range(actionc_vm::AddressRange {
            start: base,
            end: base + 959,
        });
        vm = machine::call(vm, &mut Direct, window, &[2, 3, dx, dy]);
        let writes = vm
            .bus()
            .events()
            .iter()
            .filter(|e| e.access == BusAccess::Write && (base..base + 960).contains(&e.address))
            .map(|e| (e.address, e.value))
            .collect::<Vec<_>>();

        let (w, h) = (u16::from(dx), u16::from(dy));
        let top = base + 3 * 40 + 2;
        let bottom = top + h * 40;
        let mut expected = Vec::new();
        // Clear the rectangle, then draw the frame in Atari screen codes.
        for y in 0..=h {
            expected.extend((0..=w).rev().map(|x| (top + y * 40 + x, 0)));
        }
        expected.push((top, 81));
        expected.extend((1..w).map(|x| (top + x, 82)));
        expected.push((top + w, 69));
        for y in 1..h {
            let left = top + y * 40;
            expected.extend([(left, 124), (left + w, 124)]);
        }
        expected.push((bottom, 90));
        expected.extend((1..w).map(|x| (bottom + x, 82)));
        expected.push((bottom + w, 67));
        assert_eq!(writes, expected, "Window dx={dx} dy={dy}");
    }
}

fn candidates(code: &[u8]) -> BTreeMap<usize, bool> {
    let mut incoming = BTreeMap::<usize, Option<u8>>::new();
    let mut pending = vec![(0usize, None)];
    while let Some((pc, mut y)) = pending.pop() {
        if let Some(old) = incoming.get(&pc) {
            if old.is_none() || *old == y {
                continue;
            }
            y = None;
        }
        incoming.insert(pc, y);
        let op = code[pc];
        match op {
            0xa0 => y = Some(code[pc + 1]),
            0x20 | 0xa4 | 0xa8 | 0xc8 | 0x88 => y = None,
            0x90 | 0xb0 | 0xd0 | 0xf0 => {
                let target = (pc + 2)
                    .checked_add_signed(code[pc + 1] as i8 as isize)
                    .unwrap();
                pending.push((target, y));
            }
            0x60 => continue,
            0x4c => {
                assert_eq!(pc + 3, code.len(), "only a terminal tail jump");
                continue;
            }
            _ => {}
        }
        let len = match op {
            0x18 | 0x38 | 0xa8 | 0xc8 | 0x88 => 1,
            0x20 | 0xad | 0xee => 3,
            0x65 | 0x69 | 0x84 | 0x85 | 0x86 | 0x90 | 0x91 | 0xa0 | 0xa2 | 0xa4 | 0xa5 | 0xa6
            | 0xa9 | 0xb0 | 0xc5 | 0xc6 | 0xc9 | 0xd0 | 0xe5 | 0xe6 | 0xf0 => 2,
            _ => panic!("unreviewed opcode {op:02x}"),
        };
        pending.push((pc + len, y));
    }
    incoming
        .into_iter()
        .filter_map(|(pc, y)| {
            // STA (zp),Y preserves both flags. Require the next instruction
            // to define both before a branch, call or observation of N/Z.
            let [0xa0, k, 0x91, _, next, ..] = &code[pc..] else {
                return None;
            };
            Some((
                pc,
                y == Some(*k) && matches!(next, 0xa9 | 0xa5 | 0xad | 0xe6),
            ))
        })
        .collect()
}

#[atari_test::case]
fn standalone_window_meet_checks_entry_back_edges_flags_and_calls() {
    let test = |mut prefix: Vec<u8>, next: u8, mut suffix: Vec<u8>| {
        let at = prefix.len();
        prefix.extend([0xa0, 0, 0x91, 0xe6, next, 0]);
        prefix.append(&mut suffix);
        prefix.push(0x60);
        candidates(&prefix)[&at]
    };
    assert!(test(vec![0xa0, 0], 0xa9, vec![0xd0, 0xf8]));
    assert!(!test(vec![], 0xa9, vec![0xd0, 0xf8]));
    assert!(!test(vec![0xa0, 0], 0xa9, vec![0xc8, 0xd0, 0xf7]));
    assert!(!test(vec![0xa0, 0, 0xd0, 2, 0xa0, 1], 0xa9, vec![]));
    assert!(!test(vec![0xa0, 0], 0xd0, vec![]));
    assert!(!test(vec![0xa0, 0, 0x20, 0, 0], 0xa9, vec![]));
    assert!(!test(vec![0xd0, 2, 0xa0, 0], 0xa9, vec![]));
}

struct Skip {
    loads: BTreeSet<u16>,
    visits: usize,
}
impl VmRunHooks for Skip {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let r = vm.cpu().registers();
        if self.loads.contains(&r.pc) {
            assert_eq!(r.y, 0);
            self.visits += 1;
            vm.set_pc(r.pc + 2);
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires the captured standalone B -O2 TN image"]
fn standalone_window_observe_y() {
    let compiled = selection::image("tn-standalone");
    let listing = compiled.source_listing();
    let start = routine_address(&listing, "Window");
    let end = routine_address(&listing, "CloseWindow");
    let vm = load_tn(&compiled);
    let code = machine::bytes(&vm, start, usize::from(end - start));
    let sites = candidates(&code);
    let loads = sites
        .iter()
        .filter_map(|(&pc, &ok)| ok.then_some(start + pc as u16))
        .collect::<BTreeSet<_>>();
    assert_eq!((sites.len(), loads.len()), (8, 7));
    let run = |omit: bool| {
        let mut vm = load_tn(&compiled);
        vm.bus_mut()
            .ram_mut()
            .map(0x58, &0x8000u16.to_le_bytes())
            .unwrap();
        vm = machine::call(vm, &mut Direct, routine_address(&listing, "Init"), &[]);
        for address in 0x8000..0x83c0 {
            vm.bus_mut().add_watchpoint(address);
        }
        vm.bus_mut().add_watchpoint(0xe6);
        vm.bus_mut().add_watchpoint(0xe7);
        let mut hooks = Skip {
            loads: if omit { loads.clone() } else { BTreeSet::new() },
            visits: 0,
        };
        let cycles = vm.cpu().cycles();
        vm = machine::call(vm, &mut hooks, start, &[2, 3, 12, 6]);
        let writes = vm
            .bus()
            .events()
            .iter()
            .filter(|e| e.access == BusAccess::Write && (0x8000..0x83c0).contains(&e.address))
            .map(|e| (e.address, e.value))
            .collect::<Vec<_>>();
        assert!(!writes.is_empty());
        let pointer_reads = vm
            .bus()
            .events()
            .iter()
            .filter(|e| e.access == BusAccess::Read && matches!(e.address, 0xe6 | 0xe7))
            .map(|e| (e.address, e.value))
            .collect::<Vec<_>>();
        let state = (
            vm.cpu().registers(),
            machine::bytes(&vm, 0, 0xc000),
            writes,
            pointer_reads,
        );
        (vm.cpu().cycles() - cycles, hooks.visits, state)
    };
    let (a, _, base) = run(false);
    let (b, n, other) = run(true);
    assert_eq!(a - b, 2 * n as u64);
    assert!(n >= loads.len());
    assert_eq!(base.0, other.0);
    assert!(base.1 == other.1);
    assert_eq!(base.2, other.2);
    assert!(!base.3.is_empty());
    assert_eq!(base.3, other.3);
    println!(
        "Window {loads:x?} visits={n} writes={} cycles={a}/{b}",
        base.2.len()
    );
}
