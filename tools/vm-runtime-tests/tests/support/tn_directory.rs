//! Independent MyDOS text/row/name oracle, executed against the complete TN.
use super::{global_address, machine, routine_address};
use actionc::compiler::CompiledProgram;
use actionc_vm::{CompilerVm, RunRequest, StopReason, VmRunHooks, VmRunner};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct File {
    pub name: String,
    pub extension: String,
    pub directory: bool,
    pub protected: bool,
    pub sectors: u16,
    pub long_row: bool,
}

pub fn files(count: usize) -> Vec<File> {
    (0..count)
        .rev()
        .map(|i| File {
            name: if i == 0 {
                "A".into()
            } else {
                format!("FILE{i:04}")
            },
            extension: if i % 9 == 0 {
                ""
            } else if i % 2 == 0 {
                "BIN"
            } else {
                "TXT"
            }
            .into(),
            directory: i % 9 == 0,
            protected: i % 5 == 0 && i % 9 != 0,
            sectors: (i * 13 + 1) as u16,
            long_row: i % 2 == 0,
        })
        .collect()
}

impl File {
    pub fn input(&self) -> Vec<u8> {
        let text = format!(
            "{}{}{:<8}{:<3}{}{:03}",
            if self.protected { '*' } else { ' ' },
            if self.directory { ':' } else { ' ' },
            self.name,
            self.extension,
            if self.long_row { "  " } else { " " },
            self.sectors
        );
        let mut bytes = text.into_bytes();
        bytes.push(155);
        bytes.resize(19, 155);
        bytes
    }

    pub fn row(&self, tagged: bool) -> Vec<u8> {
        let text = format!(
            "{}{:<8}|{:<3}|{:03}",
            if self.directory {
                ':'
            } else if self.protected {
                '*'
            } else {
                ' '
            },
            self.name,
            self.extension,
            self.sectors
        );
        let mut row = vec![if tagged { 0x7F } else { 0 }];
        row.extend(text.bytes().map(screen));
        row
    }

    pub fn filename(&self) -> Vec<u8> {
        format!("D:{}.{}", self.name, self.extension).into_bytes()
    }
}

pub fn screen(byte: u8) -> u8 {
    (byte & 0x9F) | [0x40, 0, 0x20, 0x60][((byte >> 5) & 3) as usize]
}

pub struct Directory {
    pub entries: BTreeMap<u16, &'static str>,
    pub ioerr: u16,
    pub input: Vec<Vec<u8>>,
    pub row: usize,
    pub images: Vec<Vec<u8>>,
    pub names: Vec<(u8, Vec<u8>)>,
}

impl VmRunHooks for Directory {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let Some(&name) = self.entries.get(&vm.cpu().registers().pc) else {
            return Ok(());
        };
        let r = vm.cpu().registers();
        let (a, x, y) = (r.a, r.x, r.y);
        match name {
            "Range" => {
                // Return EOL in A and $A0 to enter the selected directory.
                vm.bus_mut()
                    .ram_mut()
                    .map(machine::ENTRY, &[0xA9, 155, 0x85, 0xA0, 0x60])?;
                vm.set_pc(machine::ENTRY);
                return Ok(());
            }
            "Open" => {
                let mode = vm.bus().ram().read(0xA3);
                self.names
                    .push((mode, machine::counted(vm, u16::from_le_bytes([x, y]))));
                if mode == 6 {
                    self.row = 0;
                }
            }
            "Input" => {
                assert_eq!(vm.bus().ram().read(0xA3), 19);
                let ram = vm.bus_mut().ram_mut();
                if let Some(row) = self.input.get(self.row) {
                    ram.map(u16::from_le_bytes([x, y]), row)?;
                    ram.write(self.ioerr, 1);
                } else {
                    ram.write(self.ioerr, 136);
                }
                self.row += 1;
            }
            "PutImage" => self.images.push(machine::bytes(
                vm,
                u16::from_le_bytes([a, x]),
                y as usize + 1,
            )),
            _ => {}
        }
        vm.set_pc(machine::RETURN);
        Ok(())
    }
}

// The pinned VM charges taken branches but omits their page-cross cycle.
// Exclude the caller in page six from the directory timing.
struct Timed<'a> {
    directory: &'a mut Directory,
    previous: u64,
    cycles: u64,
    initial_sp: u8,
    peak_stack: u8,
}

impl VmRunHooks for Timed<'_> {
    type Error = String;

    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        self.directory.before_step(vm)
    }

    fn after_step(&mut self, _: &CompilerVm, step: &actionc_vm::CpuStep) -> Result<(), String> {
        let depth = self.initial_sp.wrapping_sub(step.registers_after.sp);
        self.peak_stack = self.peak_stack.max(depth);
        let elapsed = step.cycles - self.previous;
        self.previous = step.cycles;
        if !(machine::ENTRY..=machine::STOP).contains(&step.pc) {
            self.cycles += elapsed;
            if step.opcode & 0x1f == 0x10
                && (step.pc.wrapping_add(2) ^ step.registers_after.pc) & 0xff00 != 0
            {
                self.cycles += 1;
            }
        }
        Ok(())
    }
}

pub fn check(compiled: &CompiledProgram, load: fn(&CompiledProgram) -> CompilerVm) {
    let listing = compiled.source_listing();
    let global = |s| global_address(&listing, s);
    let routine = |s| routine_address(&listing, s);
    for count in [0, 1, 63, 64] {
        let input_files = files(count);
        let mut expected = input_files.clone();
        expected.sort_by_key(|f| (!f.directory, f.name.clone(), f.extension.clone()));
        let mut input: Vec<_> = input_files.iter().map(File::input).collect();
        let mut summary = b"999 FREE SECTORS\x9B".to_vec();
        summary.resize(19, 155);
        input.push(summary);
        let mut hooks = Directory {
            entries: [
                "Path",
                "DrawWinFrame",
                "Inv",
                "Close",
                "Open",
                "Input",
                "PutImage",
            ]
            .into_iter()
            .map(|s| (routine(s), s))
            .collect(),
            ioerr: global("ioerr"),
            input,
            row: 0,
            images: vec![],
            names: vec![],
        };
        let mut vm = load(compiled);
        for (address, value) in [(0x700, b'M'), (0x76F, 0xA9), (0x70A, 0xFF), (0x70B, 2)] {
            vm.bus_mut().ram_mut().write(address, value);
        }
        if count == 64 && std::env::var_os("ACTIONC_TN_HOME_CYCLES").is_some() {
            let mut timed = Timed {
                directory: &mut hooks,
                previous: vm.cpu().cycles(),
                initial_sp: vm.cpu().registers().sp,
                peak_stack: 0,
                cycles: 0,
            };
            vm = machine::call(vm, &mut timed, routine("InitPanels"), &[]);
            eprintln!("TN InitPanels 64 files {} cycles", timed.cycles);
            eprintln!("TN InitPanels peak stack {} bytes", timed.peak_stack);
        } else {
            vm = machine::call(vm, &mut hooks, routine("InitPanels"), &[]);
        }
        assert_eq!(vm.bus().ram().read(global("active")), count as u8);
        assert_eq!(hooks.row, count + 2, "files plus summary plus EOF");
        assert!(hooks.names.iter().all(|n| n == &(6, b"D:*.*".to_vec())));
        let table = vm.bus().ram().read_word(global("v"));
        for (i, file) in expected.iter().enumerate() {
            let address = vm.bus().ram().read_word(table + i as u16 * 2);
            assert_eq!(
                machine::bytes(&vm, address, 18),
                file.row(false),
                "{file:?}"
            );
            // The typed views must read the existing row's tag/marker bytes,
            // preserve the raw tag mask, and leave display storage untouched.
            for (name, result) in [
                ("IsTagged", 0),
                ("IsProtected", u8::from(file.protected)),
                ("IsDirectory", u8::from(file.directory)),
            ] {
                vm = machine::call(vm, &mut hooks, routine(name), &[i as u8]);
                assert_eq!(vm.bus().ram().read(0xA0), result, "{name}: {file:?}");
            }
            assert_eq!(machine::bytes(&vm, address, 18), file.row(false));
            vm = machine::call(vm, &mut hooks, routine("Convert"), &address.to_le_bytes());
            assert_eq!(machine::counted(&vm, global("fname")), file.filename());
        }
        let mut expected_summary: Vec<_> =
            b"999 FREE SECTORS".iter().copied().map(screen).collect();
        expected_summary.resize(17, 0);
        assert!(hooks.images.iter().any(|row| row == &expected_summary));
        for start in [0, count.saturating_sub(16)] {
            hooks.images.clear();
            vm = machine::call(vm, &mut hooks, routine("Draw"), &[start as u8]);
            let rows: Vec<_> = expected
                .iter()
                .skip(start)
                .take(16)
                .map(|f| f.row(false))
                .collect();
            assert_eq!(&hooks.images[1..], rows);
        }
        if count != 0 {
            // Mixed tagging from none selects all, while mixed tagging from all
            // clears all: retain this remembered toggle-all direction.
            for (routine_name, arguments, selected) in [
                ("Tag", vec![0], 1),
                ("TagAll", vec![], if count == 1 { 0 } else { count }),
            ] {
                vm = machine::call(vm, &mut hooks, routine(routine_name), &arguments);
                assert_eq!(vm.bus().ram().read(global("active") + 8), selected as u8);
                vm = machine::call(vm, &mut hooks, routine("IsTagged"), &[0]);
                assert_eq!(
                    vm.bus().ram().read(0xA0),
                    if selected == 0 { 0 } else { 0x7F },
                    "IsTagged must return the mask used by Tag's XOR"
                );
            }
            if count > 1 {
                vm = machine::call(vm, &mut hooks, routine("Tag"), &[0]);
                assert_eq!(vm.bus().ram().read(global("active") + 8), count as u8 - 1);
                vm = machine::call(vm, &mut hooks, routine("TagAll"), &[]);
                assert_eq!(vm.bus().ram().read(global("active") + 8), 0);
            }
        }
        if count == 1 || count == 64 {
            // Enter a short name and a full eight-character name at the last
            // path level. The dot belongs in the CIO filename only.
            let width = if count == 1 { 1 } else { 8 };
            let selected = expected
                .iter()
                .position(|f| f.directory && f.name.len() == width)
                .unwrap();
            let active = global("active");
            let ram = vm.bus_mut().ram_mut();
            ram.write(active + 1, 3); // nestLevel before entering
            ram.write(active + 4, selected as u8);
            let slot = ram.read_word(ram.read_word(global("dirnames")) + 4 * 2);
            ram.map(slot, &[0xA5; 10]).unwrap(); // nine bytes and a guard
            hooks.entries.insert(routine("Range"), "Range");
            vm.set_pc(routine("Handle"));
            let xio = routine("Xio");
            let run = VmRunner::new(vm)
                .run_with_hooks(
                    RunRequest {
                        max_steps: 20_000,
                        stop_after_pc: Some(xio),
                        history_len: 8,
                    },
                    &mut hooks,
                )
                .unwrap();
            assert_eq!(
                run.stop_reason(),
                StopReason::PcReached { pc: xio },
                "{:?}",
                run.report
            );
            let vm = run.into_vm();
            let file = &expected[selected];
            assert_eq!(vm.bus().ram().read(active + 1), 4);
            assert_eq!(machine::counted(&vm, global("fname")), file.filename());
            assert_eq!(machine::counted(&vm, slot), file.name.as_bytes());
            assert_eq!(vm.bus().ram().read(slot + 1 + width as u16), 0xA5);
        }
    }
}
