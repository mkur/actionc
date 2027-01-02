//! Exercise PopUp and its actual lookup/bar routines; stub input and drawing.
use super::{global_address, machine, routine_address};
use actionc::compiler::CompiledProgram;
use actionc_vm::{CompilerVm, VmRunHooks};
use std::collections::{BTreeMap, VecDeque};

const KEY_RESULT: u16 = 0x0630;
const ARENA: u16 = 0x2000;
type Input = (u8, Option<u8>);

struct MenuHooks {
    entries: BTreeMap<u16, &'static str>,
    input: VecDeque<Input>,
    limit: u8,
    real_range: bool,
    lookups: Vec<u8>,
    bars: Vec<u8>,
}

impl VmRunHooks for MenuHooks {
    type Error = String;

    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let Some(&name) = self.entries.get(&vm.cpu().registers().pc) else {
            return Ok(());
        };
        match name {
            "FindItem" => self.lookups.push(vm.cpu().registers().y),
            "MoveMenuBar" => self.bars.push(vm.cpu().registers().y),
            "Range" | "Getchar" => {
                if name == "Range" {
                    assert_eq!(vm.cpu().registers().y, self.limit);
                    if self.real_range {
                        return Ok(());
                    }
                }
                let (key, selected) = self.input.pop_front().ok_or("unexpected menu input")?;
                let ram = vm.bus_mut().ram_mut();
                // Only the simulated Range writes to the selected byte.
                if name == "Range"
                    && let Some(selected) = selected
                {
                    let address = ram.read_word(0xA3);
                    ram.write(address, selected);
                }
                ram.map(KEY_RESULT, &[0xA9, key, 0x85, 0xA0, 0x60])?;
                vm.set_pc(KEY_RESULT);
            }
            _ => vm.set_pc(machine::RETURN),
        }
        Ok(())
    }
}

pub fn check(compiled: &CompiledProgram, load: fn(&CompiledProgram) -> CompilerVm) {
    run(compiled, load, false);
}

pub fn check_range(compiled: &CompiledProgram, load: fn(&CompiledProgram) -> CompilerVm) {
    run(compiled, load, true);
}

fn run(compiled: &CompiledProgram, load: fn(&CompiledProgram) -> CompilerVm, real_range: bool) {
    let listing = compiled.source_listing();
    let routine = |name| routine_address(&listing, name);
    let mut hooks = MenuHooks {
        entries: [
            "FindItem",
            "MoveMenuBar",
            "Range",
            "Print",
            "Relpos",
            "Block",
        ]
        .into_iter()
        .map(|name| (routine(name), name))
        .collect(),
        input: VecDeque::new(),
        limit: 0,
        real_range,
        lookups: vec![],
        bars: vec![],
    };
    if real_range {
        hooks.entries.insert(routine("Getchar"), "Getchar");
    }
    let mut vm = load(compiled);
    // Keep PopUp's real Push/SavePos/RestorePos/Pull path active.
    vm.bus_mut()
        .ram_mut()
        .map(0xE8, &ARENA.to_le_bytes())
        .unwrap();
    let position = [3, 5, 12, 7];
    vm.bus_mut().ram_mut().map(0x5A, &position).unwrap();

    struct Case {
        menu: &'static str,
        initial: u8,
        input: &'static [Input],
        result: u8,
        bars: &'static [u8],
    }
    // Reuse the VM across calls to expose stale persistent-local values.
    let cases = [
        Case {
            menu: "density",
            initial: 4,
            input: &[(b'S', None)],
            result: b'S',
            bars: &[4, 4, 0],
        },
        Case {
            menu: "density",
            initial: 0,
            input: &[(b'7', None)],
            result: b'7',
            bars: &[0, 0, 4],
        },
        Case {
            menu: "density",
            initial: 2,
            input: &[(b'D', None)],
            result: b'D',
            bars: &[2],
        },
        Case {
            menu: "density",
            initial: 3,
            input: &[(155, None)],
            result: b'3',
            bars: &[3],
        },
        Case {
            menu: "density",
            initial: 1,
            input: &[(27, None)],
            result: 27,
            bars: &[1],
        },
        Case {
            menu: "density",
            initial: 0,
            input: &[(b'?', None), (b'*', Some(1)), (155, None)],
            result: b'M',
            bars: &[0, 0, 1],
        },
        Case {
            menu: "density",
            initial: 4,
            input: &[(0x1E, Some(3)), (b'?', None), (b'D', None)],
            result: b'D',
            bars: &[4, 4, 3, 3, 2],
        },
        Case {
            menu: "delcancel",
            initial: 1,
            input: &[(b'D', None)],
            result: b'D',
            bars: &[1, 1, 0],
        },
        Case {
            menu: "delcancel",
            initial: 1,
            input: &[(b'?', None), (155, None)],
            result: b'C',
            bars: &[1],
        },
    ];
    // Range consumes a blocked key internally, without a new FindItem call.
    let navigation = [
        (
            Some(b'+'),
            Case {
                menu: "density",
                initial: 0,
                input: &[(b'*', None), (155, None)],
                result: b'M',
                bars: &[0, 0, 1],
            },
        ),
        (
            Some(0x1F),
            Case {
                menu: "density",
                initial: 4,
                input: &[(b'+', None), (155, None)],
                result: b'3',
                bars: &[4, 4, 3],
            },
        ),
        (
            None,
            Case {
                menu: "density",
                initial: 1,
                input: &[(0x1F, None), (0x1E, None), (27, None)],
                result: 27,
                bars: &[1, 1, 2, 2, 1],
            },
        ),
    ];
    let timed = real_range && std::env::var_os("ACTIONC_TN_HOME_CYCLES").is_some();
    let mut total = 0;
    for (blocked, case) in cases
        .into_iter()
        .map(|case| (None, case))
        .chain(navigation.into_iter().filter(|_| real_range))
    {
        hooks.input = case.input.iter().copied().collect();
        if let Some(key) = blocked {
            hooks.input.push_front((key, None));
        }
        hooks.limit = if case.menu == "density" { 4 } else { 1 };
        hooks.lookups.clear();
        hooks.bars.clear();
        let menu = global_address(&listing, case.menu);
        let args = [menu as u8, (menu >> 8) as u8, case.initial, 2];
        if timed {
            let keys: Vec<_> = hooks.input.iter().map(|&(key, _)| key).collect();
            let (after, cycles, _) = machine::timed_call(vm, &mut hooks, routine("PopUp"), &args);
            vm = after;
            eprintln!(
                "TN PopUp {} {} {keys:02X?} {cycles} cycles",
                case.menu, case.initial
            );
            total += cycles;
        } else {
            vm = machine::call(vm, &mut hooks, routine("PopUp"), &args);
        }
        assert_eq!(
            vm.bus().ram().read(0xA0),
            case.result,
            "{} {:?}",
            case.menu,
            case.input
        );
        assert!(hooks.input.is_empty(), "menu exited before consuming input");
        assert_eq!(
            hooks.lookups,
            case.input.iter().map(|&(key, _)| key).collect::<Vec<_>>(),
            "one fresh lookup per key returned by Range"
        );
        assert_eq!(hooks.bars, case.bars, "menu highlight transitions");
        assert_eq!(
            vm.bus().ram().read_word(0xE8),
            ARENA,
            "menu leaked arena storage"
        );
        assert_eq!(
            machine::bytes(&vm, 0x5A, 4),
            position,
            "menu position restoration"
        );
    }
    if timed {
        eprintln!("TN PopUp total {total} cycles");
    }
}
