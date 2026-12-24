//! Indexed record addresses checked independently of the Action! layout.
use actionc::compiler::Runtime;
use actionc::mir6502::{self, Mir6502Config};
use actionc_vm::{CompilerVm, VmRunHooks};

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
#[allow(dead_code)]
#[path = "support/tn_machine.rs"]
mod machine;
#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

#[derive(Default)]
struct Accesses(Vec<(bool, u16)>, Vec<std::ops::Range<u16>>);
impl VmRunHooks for Accesses {
    type Error = String;
    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
        let r = vm.cpu().registers();
        let ram = vm.bus().ram();
        let op = ram.read(r.pc);
        let operand = r.pc.wrapping_add(1);
        let address = match op {
            0xB1 | 0x91 | 0x11 | 0x51 => ram
                .read_word(u16::from(ram.read(operand)))
                .wrapping_add(u16::from(r.y)),
            0xBD | 0x9D | 0x3D | 0x1D => ram.read_word(operand).wrapping_add(u16::from(r.x)),
            0xB9 | 0x99 => ram.read_word(operand).wrapping_add(u16::from(r.y)),
            0xAD | 0x8D => ram.read_word(operand),
            _ => return Ok(()),
        };
        if (0x4F00..0x5900).contains(&address) || self.1.iter().any(|r| r.contains(&address)) {
            self.0
                .push((matches!(op, 0x91 | 0x8D | 0x9D | 0x99), address));
        }
        Ok(())
    }
}

fn compile(
    text: &str,
    runtime: Runtime,
    raw: bool,
    config: &Mir6502Config,
) -> (Vec<u8>, std::collections::BTreeMap<String, u16>) {
    let output = generate(
        text,
        runtime,
        raw,
        config,
        if raw { 0x3200 } else { 0x3000 },
    );
    (
        actionc::codegen::format_load_file(&output),
        output
            .routine_addresses
            .iter()
            .map(|r| (r.name.clone(), r.address))
            .collect(),
    )
}

fn generate(
    text: &str,
    runtime: Runtime,
    raw: bool,
    config: &Mir6502Config,
    origin: u16,
) -> actionc::codegen::CodegenOutput {
    let file = support::Source::new(text);
    let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &loaded.program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let sem = actionc::semantic::ir::lower_program(&loaded.program, &model);
    let nir = actionc::nir::lower_program(&sem);
    let nir = if raw {
        nir
    } else {
        actionc::nir::optimize_program(&nir).unwrap()
    };
    mir6502::generate_output_with_config_and_runtime(&nir, origin, config, runtime).unwrap()
}

const RECORDS: &str = "TYPE Item=[BYTE x,y,tag CARD first,last]
Item ARRAY items(4)=$50FF
BYTE slot=$0800,seen=$0801
CARD result=$0802
PROC Read()
 result=items(slot).last
RETURN
PROC Masked()
 result=items(slot & 3).last
RETURN
PROC Update()
 items(slot).tag=$37
 items(slot).last=$B327
 result=items(slot).last
RETURN
PROC Fresh()
 seen=items(slot).x
 slot==+1
 result=items(slot).last
RETURN
PROC Wide(CARD i)
 result=items(i).last
RETURN
PROC Fields()
 seen=items(slot).x
 result=items(slot).first
RETURN
PROC Walk()
 BYTE i
 FOR i=0 TO 3 DO
   items(i).x=i
 OD
RETURN
PROC Main()
RETURN
";

#[test]
fn seven_byte_records_preserve_full_offsets_and_order() {
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        for raw in [false, true] {
            for config in [Mir6502Config::default(), Mir6502Config::optimized()] {
                let (image, entry) = compile(RECORDS, runtime, raw, &config);
                assert_eq!(
                    image,
                    compile(&RECORDS.replace('\n', "\r\n"), runtime, raw, &config).0
                );
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, &image).unwrap();
                for i in 0..=255u16 {
                    let base = 0x50FF + i * 7;
                    let masked = 0x50FF + (i & 3) * 7;
                    let next = 0x50FF + ((i + 1) & 255) * 7;
                    let ram = vm.bus_mut().ram_mut();
                    ram.write(0x800, i as u8);
                    ram.write(base, 0x63);
                    ram.map(base + 3, &[1, 2, 3, 4]).unwrap();
                    for (name, addr) in [("Read", base + 5), ("Masked", masked + 5)] {
                        let mut accesses = Accesses::default();
                        vm = machine::call(vm, &mut accesses, entry[name], &[]);
                        assert_eq!(accesses.0, [(false, addr), (false, addr + 1)], "{name} {i}");
                        assert_eq!(machine::bytes(&vm, 0x802, 2), machine::bytes(&vm, addr, 2));
                    }
                    let mut accesses = Accesses::default();
                    vm = machine::call(vm, &mut accesses, entry["Update"], &[]);
                    assert_eq!(
                        accesses.0,
                        [
                            (true, base + 2),
                            (true, base + 5),
                            (true, base + 6),
                            (false, base + 5),
                            (false, base + 6)
                        ]
                    );
                    assert_eq!(machine::bytes(&vm, base + 2, 5), [0x37, 1, 2, 0x27, 0xB3]);
                    for (name, addr) in [("Fields", base + 3), ("Fresh", next + 5)] {
                        let mut accesses = Accesses::default();
                        vm = machine::call(vm, &mut accesses, entry[name], &[]);
                        assert_eq!(
                            accesses.0,
                            [(false, base), (false, addr), (false, addr + 1)],
                            "{name} {i}"
                        );
                        assert_eq!(machine::bytes(&vm, 0x801, 1), [0x63]);
                    }
                }
                for i in [255u16, 256, 65535] {
                    let at = 0x5104u16.wrapping_add(i.wrapping_mul(7));
                    let mut accesses = Accesses::default();
                    vm = machine::call(vm, &mut accesses, entry["Wide"], &i.to_le_bytes());
                    assert_eq!(accesses.0, [(false, at), (false, at + 1)]);
                }
                let mut accesses = Accesses::default();
                vm = machine::call(vm, &mut accesses, entry["Walk"], &[]);
                for i in 0..4 {
                    assert_eq!(vm.bus().ram().read(0x50FF + 7 * i), i as u8);
                }
            }
        }
    }
}

#[test]
fn single_record_reads_pay_for_their_complete_setup() {
    let source = "TYPE Item=[BYTE x,y,tag CARD first,last]
Item ARRAY items(4)=$50FF
BYTE slot=$0800
CARD result=$0802
PROC Read()
 result=items(slot).last
RETURN
PROC Masked()
 result=items(slot & 3).last
RETURN
PROC Main()
RETURN
";
    let config = Mir6502Config::optimized();
    let mut before = config.clone();
    before.enable_indexed_address_values = false;
    let (old, old_pc) = compile(source, Runtime::Standalone, false, &before);
    let (new, new_pc) = compile(source, Runtime::Standalone, false, &config);
    let size = |entries: &std::collections::BTreeMap<String, u16>, a: &str, b: &str| {
        entries[b] - entries[a]
    };
    assert!(new.len() < old.len(), "{} -> {}", old.len(), new.len());
    for (a, b) in [("Read", "Masked"), ("Masked", "Main")] {
        assert!(size(&new_pc, a, b) < size(&old_pc, a, b), "{a}");
    }
    assert!(size(&new_pc, "Masked", "Main") < size(&new_pc, "Read", "Masked"));
}

#[test]
fn record_store_keeps_destination_capture_and_rhs_order() {
    let source = "TYPE Item=[BYTE x,y,tag CARD first,last]
Item ARRAY items(4)=$50FF
BYTE slot=$0800,calls=$0801
CARD FUNC Change()
 calls==+1
 slot==+1
RETURN($4275)
PROC Update()
 items(slot).first=Change()
 items(slot).last=items(slot).first
 items(slot).tag=slot
RETURN
PROC Main()
RETURN
";
    let config = Mir6502Config::optimized();
    let mut before = config.clone();
    before.enable_indexed_address_values = false;
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        let run = |options: &Mir6502Config| {
            let (image, entry) = compile(source, runtime, false, options);
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &image).unwrap();
            let ram = vm.bus_mut().ram_mut();
            ram.map(0x800, &[36, 0]).unwrap();
            ram.map(0x51FA, &[0x5A; 16]).unwrap();
            let mut accesses = Accesses::default();
            vm = machine::call(vm, &mut accesses, entry["Update"], &[]);
            assert_eq!(machine::bytes(&vm, 0x800, 2), [37, 1]);
            assert_eq!(vm.bus().ram().read(0x5101 + 37 * 7), 37);
            (image.len(), (accesses.0, machine::bytes(&vm, 0x51FA, 16)))
        };
        let (original, reference) = run(&before);
        let (candidate, actual) = run(&config);
        assert_eq!(actual, reference);
        assert!(candidate < original);
    }
}

#[test]
fn assigned_zp_pointer_reads_keep_page_carry_and_alias_order() {
    let source = "BYTE result=$800
PROC Test(BYTE POINTER src, mask, dest)
 result=src(1)
 dest(0)=src(0) % mask(0)
 dest(1)=src(1) ! mask(1)
RETURN
PROC Main()
 Test($5000,$5200,$5300)
RETURN
";
    let config = Mir6502Config::optimized();
    let mut before = config.clone();
    before.enable_pointer_loop_retention = false;
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        let run = |options: &Mir6502Config| {
            let output = generate(source, runtime, false, options, 0x3000);
            let image = actionc::codegen::format_load_file(&output);
            let entry = |name| output.routine_addresses.iter()
                .find(|r| r.name == name).unwrap().address;
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &image).unwrap();
            let ram = vm.bus_mut().ram_mut();
            ram.map(0x50FF, &[0x42, 0x24, 0x11, 0xBB]).unwrap();
            ram.map(0x52FF, &[1, 8]).unwrap();
            let mut accesses = Accesses::default();
            vm = machine::call(
                vm,
                &mut accesses,
                entry("Test"),
                &[0xff, 0x50, 0xff, 0x52, 0x00, 0x51],
            );
            assert_eq!(machine::bytes(&vm, 0x800, 1), [0x24]);
            assert_eq!(machine::bytes(&vm, 0x50ff, 4), [0x42, 0x43, 0x4b, 0xbb]);
            // Repoint the first parameter by writing its own low byte.
            // Use the actual parameter address for both inline and shared copies.
            let frame = output.map.storage_symbols.iter()
                .find(|symbol| symbol.name.eq_ignore_ascii_case("src"))
                .expect("source parameter").address;
            assert!((0xe0..=0xea).contains(&frame));
            vm.bus_mut().ram_mut().write(0x5044, 0x77);
            vm = machine::call(
                vm,
                &mut accesses,
                entry("Test"),
                &[0xff, 0x50, 0xff, 0x52, frame as u8, 0],
            );
            assert_eq!(machine::bytes(&vm, frame, 2), [0x43, 0x7f]);
            if options.enable_pointer_loop_retention {
                let body = machine::bytes(
                    &vm,
                    entry("Test"),
                    usize::from(entry("Main") - entry("Test")),
                );
                assert!(body.windows(2).any(|w| w == [0x11, frame as u8 + 2]));
                assert!(body.windows(2).any(|w| w == [0x51, frame as u8 + 2]));
            }
            (image.len(), accesses.0)
        };
        let (original, reference) = run(&before);
        let (candidate, actual) = run(&config);
        assert_eq!(actual, reference);
        assert!(
            candidate < original,
            "{runtime:?} {original} -> {candidate}"
        );
    }
}

#[test]
fn row_copy_reloads_an_ordinary_base_after_a_possible_alias() {
    let source = "BYTE POINTER dest=$5000,src=$0800
BYTE rows=$0802,limit=$0803
PROC Copy()
 BYTE row,col
 row=0
 WHILE row<rows DO
   col=0
   WHILE col<3 DO
     IF col=limit THEN RETURN FI
     dest(col)=src(col)
     col==+1
   OD
   dest==+40
   src==+3
   row==+1
 OD
RETURN
PROC Main()
RETURN
";
    let config = Mir6502Config::optimized();
    let mut before = config.clone();
    before.enable_pointer_loop_retention = false;
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        for options in [&before, &config] {
            let (image, entry) = compile(source, runtime, false, options);
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &image).unwrap();
            for (dest, rows, limit) in [
                (0x50F0u16, 0, 3),
                (0x50F0, 1, 1),
                (0x50F0, 1, 3),
                (0x50F0, 3, 3),
                (0x5000, 2, 3),
                (0x5001, 1, 3),
            ] {
                let ram = vm.bus_mut().ram_mut();
                ram.map(0x0800, &[0xFF, 0x55, rows, limit]).unwrap();
                ram.map(0x5000, &[0xA5; 0x600]).unwrap();
                ram.map(0x5000, &dest.to_le_bytes()).unwrap();
                // Writing $51 into either lane redirects the next column.
                ram.map(0x55FF, &[0x51, 2, 3, 4, 5, 6, 7, 8, 9]).unwrap();
                let mut expected = machine::bytes(&vm, 0x5000, 0x600);
                let pointer = |bytes: &[u8]| u16::from_le_bytes([bytes[0], bytes[1]]);
                let mut src = 0x55FFu16;
                'rows: for _ in 0..rows {
                    for col in 0..3 {
                        if col == limit {
                            break 'rows;
                        }
                        let offset = usize::from(pointer(&expected) - 0x5000) + usize::from(col);
                        expected[offset] = vm.bus().ram().read(src + u16::from(col));
                    }
                    let next = pointer(&expected) + 40;
                    expected[..2].copy_from_slice(&next.to_le_bytes());
                    src += 3;
                }
                vm = machine::call(vm, &mut Accesses::default(), entry["Copy"], &[]);
                assert_eq!(machine::bytes(&vm, 0x5000, expected.len()), expected);
                assert_eq!(vm.bus().ram().read_word(0x0800), src);
            }
        }
    }
}

#[test]
fn row_products_preserve_width_and_reload_a_rebound_array() {
    let source = "BYTE ARRAY view(8,40),first(8,40)=$5000,second(8,40)=$5400
BYTE row=$800,col=$801,one=$802,two=$803
INT delta=$804,signedOffset=$806
CARD wrapped=$808
PROC Probe()
 view=first
 one=view(row,col)
 view=second
 two=view(row,col)
 signedOffset=delta*40
 wrapped=CARD(BYTE(row+1))*40
RETURN
PROC Main()
RETURN
";
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        for raw in [false, true] {
            let (image, entry) = compile(source, runtime, raw, &Mir6502Config::optimized());
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &image).unwrap();
            for (row, col) in [(6u8, 15u8), (6, 16), (6, 39), (7, 0), (7, 39), (255, 39)] {
                let offset = u16::from(row) * 40 + u16::from(col);
                let ram = vm.bus_mut().ram_mut();
                ram.map(0x800, &[row, col, 0, 0, 0xFE, 0xFF]).unwrap();
                ram.write(0x5000 + offset, 0x15);
                ram.write(0x5400 + offset, 0xB6);
                vm = machine::call(vm, &mut Accesses::default(), entry["Probe"], &[]);
                let ram = vm.bus().ram();
                assert_eq!(ram.read_word(0x802), 0xB615, "{runtime:?} {row} {col}");
                assert_eq!(ram.read_word(0x806) as i16, -80);
                assert_eq!(ram.read_word(0x808), u16::from(row.wrapping_add(1)) * 40);
            }
        }
    }
}

#[test]
fn guarded_rows_use_the_current_descriptor_and_an_unsigned_column() {
    let source = "BYTE ARRAY cells(20,40)
BYTE c
BYTE FUNC First(INT row)
 IF row<0 OR row>=10 THEN RETURN(0) FI
 RETURN(cells(row,c))
BYTE FUNC Second(INT row)
 IF row<0 OR row>=11 THEN RETURN(0) FI
 RETURN(cells(row,c))
PROC Main()
RETURN
";
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        let mut crossing = None;
        for (origin, enabled) in [(Some(0x3000), false), (Some(0x3000), true), (None, true)] {
            let origin = origin.or(crossing).unwrap();
            let config = Mir6502Config {
                enable_small_leaf_inlining: false,
                enable_row_address: enabled,
                ..Mir6502Config::optimized()
            };
            let output = generate(source, runtime, false, &config, origin);
            let symbol = |name: &str| {
                output
                    .map
                    .storage_symbols
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(name))
                    .unwrap()
                    .address
            };
            let table: Vec<_> = (0..11)
                .map(|r| (r * 40) as u8)
                .chain((0..11).map(|r| (r * 40 >> 8) as u8))
                .collect();
            assert_eq!(
                output
                    .bytes
                    .windows(table.len())
                    .filter(|w| *w == table)
                    .count(),
                usize::from(enabled)
            );
            if enabled {
                // Relocate the same image so the low plane straddles a page.
                let offset = output
                    .bytes
                    .windows(table.len())
                    .position(|w| w == table)
                    .unwrap() as u16;
                if crossing.is_some() {
                    assert_eq!(origin + offset, 0x40fc);
                } else {
                    crossing = Some(0x40fc - offset);
                }
            }
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(
                profile,
                &actionc::codegen::format_load_file(&output),
            )
            .unwrap();
            for (name, limit) in [("First", 10), ("Second", 11)] {
                let entry = output
                    .routine_addresses
                    .iter()
                    .find(|r| r.name == name)
                    .unwrap()
                    .address;
                for row in [0u16, 6, 7, 9, 10, 11, 0x100, 0x8001, 0xffff] {
                    for col in [0u8, 15, 16, 39, 128, 255] {
                        let base = if col & 1 != 0 { 0x50ff } else { 0x54f0 };
                        let addr = base + (row % 12) * 40 + u16::from(col);
                        let ram = vm.bus_mut().ram_mut();
                        ram.write_word(symbol("cells"), base);
                        ram.write(symbol("c"), col);
                        ram.write(addr, 0xb7);
                        ram.write(addr - 1, 0x22);
                        ram.write(addr + 1, 0x33);
                        let mut accesses = Accesses::default();
                        vm = machine::call(vm, &mut accesses, entry, &row.to_le_bytes());
                        let ram = vm.bus().ram();
                        assert_eq!(ram.read(0xa0), if row < limit { 0xb7 } else { 0 });
                        assert_eq!(
                            accesses.0,
                            if row < limit {
                                vec![(false, addr)]
                            } else {
                                vec![]
                            }
                        );
                        assert_eq!([ram.read(addr - 1), ram.read(addr + 1)], [0x22, 0x33]);
                    }
                }
            }
        }
    }
}

#[test]
fn final_word_lane_wraps_at_the_end_of_address_space() {
    let source = "TYPE Item=[BYTE x,y,tag CARD first,last]
Item ARRAY items(1)=$FEFE
BYTE slot=$800
CARD value=$802
PROC Read()
 value=items(slot).last
RETURN
PROC Main()
RETURN
";
    for config in [Mir6502Config::default(), Mir6502Config::optimized()] {
        let (image, entry) = compile(source, Runtime::Standalone, false, &config);
        let (mut vm, profile) = support::vm_for(Runtime::Standalone);
        vm.load_atari_object_for_execution(profile, &image).unwrap();
        let ram = vm.bus_mut().ram_mut();
        ram.write(0x800, 36);
        ram.write(0xFFFF, 0x2B);
        ram.write(0, 0x57);
        vm = machine::call(vm, &mut Accesses::default(), entry["Read"], &[]);
        assert_eq!(vm.bus().ram().read_word(0x802), 0x572B);
    }
}

const INDEXED_BYTES: &str = "BYTE index=$800
PROC Copy(BYTE POINTER dest, src)
 BYTE i,row
 FOR row=1 TO 2 DO
  FOR i=0 TO 6 DO
   dest(i)=src(i)
  OD
  dest==+23
  src==+7
 OD
RETURN
PROC Mix(BYTE POINTER src, dest)
 BYTE i
 FOR i=0 TO 4 DO
  dest(i)==!src(i)
 OD
RETURN
PROC One(BYTE POINTER dest, src)
 BYTE i
 i=index
 dest(i)=src(i)
RETURN
PROC Main()
 Copy($5100,$5500)
 Mix($5500,$5100)
 One($5100,$5500)
RETURN
";

#[test]
fn shared_index_preserves_order_for_overlapping_byte_buffers() {
    // Exercise row strides on runtime addresses. A literal followed by
    // repeated arithmetic would require a bound on the resulting pages.
    let dynamic = INDEXED_BYTES.replace(
        "PROC Main()\n Copy($5100,$5500)",
        "VOLATILE CARD d=$820, s=$822\nPROC Main()\n Copy(d,s)",
    );
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        for raw in [false, true] {
            for enabled in [false, true] {
                let mut config = Mir6502Config::optimized();
                config.enable_pointer_loop_retention = enabled;
                config.enable_native_indexed_copy = true;
                let (image, entry) = compile(&dynamic, runtime, raw, &config);
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, &image).unwrap();
                if !raw && enabled {
                    // Ordinary runtime bases use both resident pairs directly.
                    let copy = machine::bytes(
                        &vm,
                        entry["Copy"],
                        usize::from(entry["Mix"] - entry["Copy"]),
                    );
                    assert!(
                        copy.windows(4).any(|w| w == [0xb1, 0xa2, 0x91, 0xa0]),
                        "{runtime:?} {copy:02x?}"
                    );
                    // With no external observers the index and payload stores
                    // should both be gone. Source must be read before dest.
                    let mix =
                        machine::bytes(&vm, entry["Mix"], usize::from(entry["One"] - entry["Mix"]));
                    assert!(mix.windows(11).any(|ops|
                        matches!(ops, [0xa0,0,0xb1,src,0x51,dst,0x91,out,0xc8,0xc0,5]
                            if src!=dst && dst==out)),
                        "{runtime:?} {mix:02x?}");
                }
                for (name, rows, width, start) in
                    [("Copy", 2, 7, 0), ("Mix", 1, 5, 0), ("One", 1, 1, 255)]
                {
                    for dest in [0x5102u16, 0x54fd, 0x54fe, 0x54ff] {
                        let src = 0x54feu16;
                        let mut bytes: Vec<_> = (0..0x600).map(|i| (17 * i + 3) as u8).collect();
                        vm.bus_mut().ram_mut().map(0x5000, &bytes).unwrap();
                        vm.bus_mut().ram_mut().write(0x800, start as u8);
                        let mut expected = Vec::new();
                        for row in 0..rows {
                            for col in start..start + width {
                                let from = src + row * width + col;
                                let to = dest + row * 23 + col;
                                expected.push((false, from));
                                let mut value = bytes[usize::from(from - 0x5000)];
                                if name == "Mix" {
                                    expected.push((false, to));
                                    value ^= bytes[usize::from(to - 0x5000)];
                                }
                                expected.push((true, to));
                                bytes[usize::from(to - 0x5000)] = value;
                            }
                        }
                        let args = if name == "Mix" {
                            [src, dest]
                        } else {
                            [dest, src]
                        };
                        let mut actual = Accesses::default();
                        vm = machine::call(
                            vm,
                            &mut actual,
                            entry[name],
                            &args.map(u16::to_le_bytes).concat(),
                        );
                        assert_eq!(actual.0, expected, "{runtime:?} {name} {dest:x}");
                        assert_eq!(machine::bytes(&vm, 0x5000, bytes.len()), bytes);
                    }
                }
            }
        }
    }
}

const RAM_INDEX: &str = "PROC Copy(BYTE POINTER dest,src)
 BYTE i
 dest=$50FF
 src=$54FE
 FOR i=0 TO 255 DO
  dest(i)=src(i)
 OD
RETURN
PROC Main()
 Copy(0,0)
RETURN
";

#[test]
fn shared_index_copies_every_byte_offset_with_page_carry() {
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        let run = |enabled| {
            let mut config = Mir6502Config::optimized();
            config.enable_pointer_loop_retention = enabled;
            let (image, entry) = compile(RAM_INDEX, runtime, false, &config);
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &image).unwrap();
            let input: Vec<_> = (0..=255u8).map(|x| x.wrapping_mul(17)).collect();
            vm.bus_mut().ram_mut().map(0x54fe, &input).unwrap();
            let mut trace = Accesses::default();
            vm = machine::call(vm, &mut trace, entry["Copy"], &[0, 0, 0, 0]);
            let expected: Vec<_> = (0..256)
                .flat_map(|i| [(false, 0x54fe + i), (true, 0x50ff + i)])
                .collect();
            assert_eq!(trace.0, expected);
            assert_eq!(machine::bytes(&vm, 0x50ff, 256), input);
            let body = machine::bytes(
                &vm,
                entry["Copy"],
                usize::from(entry["Main"] - entry["Copy"]),
            );
            assert_eq!(
                body.windows(5)
                    .any(|w| matches!(w, [0xa8, 0xb1, _, 0x91, _])),
                enabled
            );
            image.len()
        };
        assert!(run(true) < run(false));
    }
}

#[test]
fn shared_index_captures_an_inline_destination_before_the_source_read() {
    let source = "CARD address=$800
PROC Copy(BYTE POINTER dest,src)
 BYTE i
 address=@dest
 dest=$54FF
 src=$54FE
 FOR i=0 TO 7 DO
  dest(i)=src(i)
 OD
RETURN
PROC Main()
 Copy(0,0)
RETURN
";
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        let run = |enabled| {
            let config = Mir6502Config {
                enable_pointer_loop_retention: enabled,
                ..Mir6502Config::optimized()
            };
            let (image, entry) = compile(source, runtime, false, &config);
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &image).unwrap();
            let input = [0x11, 2, 3, 4, 5, 6, 7, 8];
            vm.bus_mut().ram_mut().map(0x54fe, &input).unwrap();
            let mut trace = Accesses::default();
            vm = machine::call(vm, &mut trace, entry["Copy"], &[0, 0, 0, 0]);
            let frame = vm.bus().ram().read_word(0x800);
            assert!(frame >= 0x3000);
            assert_eq!(vm.bus().ram().read_word(frame), 0x54ff);
            // Each store overwrites the next source byte, even across the page.
            assert_eq!(machine::bytes(&vm, 0x54ff, 8), [input[0]; 8]);
            let ordered: Vec<_> = (0..8)
                .flat_map(|i| [(false, 0x54fe + i), (true, 0x54ff + i)])
                .collect();
            assert_eq!(trace.0, ordered);
            let body = machine::bytes(
                &vm,
                entry["Copy"],
                usize::from(entry["Main"] - entry["Copy"]),
            );
            let [lo, hi] = frame.to_le_bytes();
            let [lo1, hi1] = (frame + 1).to_le_bytes();
            let pattern = [
                0xa8, 0xad, lo, hi, 0x85, 0xaa, 0xad, lo1, hi1, 0x85, 0xab, 0xb1,
            ];
            assert_eq!(body.windows(pattern.len()).any(|w| w == pattern), enabled);
            (image.len(), trace.0)
        };
        let (before, expected) = run(false);
        let (after, actual) = run(true);
        assert!(after < before);
        assert_eq!(actual, expected);
    }
}

#[test]
fn provider_capture_in_a_sibling_preserves_indexed_xor_order() {
    for with_capture in [false, true] {
        let (sibling, call) = if with_capture {
            (
                "PROC Capture(BYTE a,b,c,d,e) seen=e RETURN",
                "Capture(1,2,3,4,91)",
            )
        } else {
            ("", "")
        };
        let source = format!(
            "BYTE seen=$800
PROC Mix(BYTE POINTER src,dest)
 BYTE i
 FOR i=0 TO 4 DO
  dest(i)==!src(i)
 OD
RETURN
{sibling}
PROC Main()
 Mix($54FE,$50FF)
 {call}
RETURN"
        );
        let config = Mir6502Config {
            // Exercise the linked provider even when the frame could inline.
            enable_sargs_specialization: false,
            enable_small_leaf_inlining: false,
            ..Mir6502Config::optimized()
        };
        for runtime in [Runtime::Standalone, Runtime::ActionCart] {
            for raw in [false, true] {
                let (image, entry) = compile(&source, runtime, raw, &config);
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, &image).unwrap();
                let ram = vm.bus_mut().ram_mut();
                ram.write(0x800, 0);
                ram.map(0x54fe, &[1, 2, 3, 4, 5]).unwrap();
                ram.map(0x50ff, &[0xf0; 5]).unwrap();
                let mut trace = Accesses::default();
                vm = machine::call(vm, &mut trace, entry["Main"], &[]);
                let expected: Vec<_> = (0..5)
                    .flat_map(|i| [(false, 0x54fe + i), (false, 0x50ff + i), (true, 0x50ff + i)])
                    .collect();
                assert_eq!(trace.0, expected);
                assert_eq!(machine::bytes(&vm, 0x50ff, 5), [241, 242, 243, 244, 245]);
                assert_eq!(
                    vm.bus().ram().read(0x800),
                    if with_capture { 91 } else { 0 }
                );
                if !raw {
                    let end = entry.get("Capture").unwrap_or(&entry["Main"]);
                    let code = machine::bytes(&vm, entry["Mix"], usize::from(*end - entry["Mix"]));
                    assert!(code.windows(6).any(|ops|
                        matches!(ops, [0xb1,src,0x51,dst,0x91,out] if src!=dst && dst==out)),
                        "{runtime:?} capture={with_capture} {code:02x?}");
                }
                if with_capture {
                    assert_eq!(vm.bus().ram().read(entry["Capture"]), 0x20);
                }
            }
        }
    }
}

#[test]
fn rotated_row_counter_preserves_both_arms_and_crossing_writes() {
    let source =
        include_str!("../../../fixtures/runtime/conditional_constants.act").replace("\r\n", "\n");
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        for (enabled, select) in [(false, true), (true, false), (true, true)] {
            let mut config = Mir6502Config::optimized();
            config.enable_pointer_loop_retention = enabled;
            config.enable_branchless_constant_selection = select;
            let (image, entry) = compile(&source, runtime, false, &config);
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &image).unwrap();
            let code = machine::bytes(
                &vm,
                entry["WriteRows"],
                usize::from(entry["Main"] - entry["WriteRows"]),
            );
            assert_eq!(
                code.windows(3).any(|w| w == [0xbd, 1, 0x53]),
                enabled,
                "{runtime:?} {code:02x?}"
            );
            assert_eq!(
                code.windows(7)
                    .any(|w| w == [0x29, 1, 0x09, 96, 0xa0, 2, 0x91]),
                enabled && select,
                "{runtime:?} {code:02x?}"
            );
            for seed in [0u8, 160] {
                let mut bytes = vec![0x5a; 0x900];
                let mut expected = Vec::new();
                for i in 0..160u16 {
                    let value = seed.wrapping_add(i as u8);
                    bytes[0x301 + usize::from(i)] = value;
                    expected.extend([
                        (false, 0x5301 + i),
                        (true, 0x54ff + 3 * i),
                        (true, 0x54fe + 3 * i),
                    ]);
                }
                vm.bus_mut().ram_mut().map(0x5000, &bytes).unwrap();
                vm.bus_mut().ram_mut().map(0x800, &[0xfd, 0x54]).unwrap();
                for i in 0..160usize {
                    let pixels = bytes[0x301 + i] >> 2;
                    bytes[0x4fe + i * 3] = pixels >> 1;
                    bytes[0x4ff + i * 3] = 96 + (pixels & 1);
                }
                let mut actual = Accesses::default();
                vm = machine::call(vm, &mut actual, entry["WriteRows"], &[]);
                assert_eq!(actual.0, expected);
                assert_eq!(machine::bytes(&vm, 0x5000, bytes.len()), bytes);
            }
        }
    }
}

#[test]
fn masked_merge_keeps_read_order_row_resets_and_wrapping_table_index() {
    let source = "BYTE ARRAY masks(256)=$500B, pixels(256)=$510B
BYTE start=$0800
PROC Merge(BYTE POINTER dest)
 BYTE row,col,index,mask,pixel
 index=start
 FOR row=1 TO 16 DO
  FOR col=0 TO 2 DO
   mask=masks(index)
   pixel=pixels(index)
   dest(col)=(dest(col) AND mask) OR pixel
   index==+1
  OD
  dest==+40
 OD
RETURN
PROC Main()
 Merge($54FE)
RETURN
";
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        for enabled in [false, true] {
            let mut config = Mir6502Config::optimized();
            config.enable_pointer_loop_retention = enabled;
            let (image, entry) = compile(source, runtime, false, &config);
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &image).unwrap();
            let code = machine::bytes(
                &vm,
                entry["Merge"],
                usize::from(entry["Main"] - entry["Merge"]),
            );
            if enabled {
                assert!(
                    code.windows(2).any(|w| w[0] == 0xb1 && w[1] != 0xac),
                    "{runtime:?} {code:02x?}"
                );
            }
            for instruction in [[0xbd, 0x0b, 0x50], [0xbd, 0x0b, 0x51], [0xc8, 0xc0, 3]] {
                assert_eq!(
                    code.windows(3).any(|w| w == instruction), enabled,
                    "{runtime:?} {code:02x?}"
                );
            }
            for start in [0u8, 64, 128, 192, 240] {
                let mut bytes: Vec<_> = (0..0x900).map(|i| (i * 37 + i / 256) as u8).collect();
                vm.bus_mut().ram_mut().map(0x5000, &bytes).unwrap();
                vm.bus_mut().ram_mut().write(0x800, start);
                let mut expected = Vec::new();
                for i in 0..48u16 {
                    let index = u16::from(start.wrapping_add(i as u8));
                    let dest = 0x54fe + i / 3 * 40 + i % 3;
                    expected.extend([
                        (false, 0x500b + index),
                        (false, 0x510b + index),
                        (false, dest),
                        (true, dest),
                    ]);
                    let mask = bytes[usize::from(0x0b + index)];
                    let pixel = bytes[usize::from(0x10b + index)];
                    let out = &mut bytes[usize::from(dest - 0x5000)];
                    *out = (*out & mask) | pixel;
                }
                let mut actual = Accesses::default();
                vm = machine::call(vm, &mut actual, entry["Merge"], &[0xfe, 0x54]);
                assert_eq!(actual.0, expected, "{runtime:?} {enabled} {start}");
                assert_eq!(machine::bytes(&vm, 0x5000, bytes.len()), bytes);
            }
        }
    }
}

#[test]
fn guarded_masked_rows_preserve_each_merge_and_rejected_destinations() {
    let source = include_str!("fixtures/masked_rows.act").replace("\r\n", "\n");
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        for (peepholes, retention, calls) in [
            (false, false, false),
            (false, true, false),
            (true, false, false),
            (true, false, true),
            (true, true, true),
        ] {
            let enabled = peepholes && retention;
            let mut config = Mir6502Config::optimized();
            config.enable_peepholes = peepholes;
            config.enable_pointer_loop_retention = retention;
            config.enable_bounded_call_pointer_retention = calls;
            let output = generate(&source, runtime, false, &config, 0x3000);
            let symbol = |name: &str| {
                output
                    .map
                    .storage_symbols
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(name))
                    .unwrap_or_else(|| panic!("missing {name}: {:?}", output.map.storage_symbols))
                    .address
            };
            let masks = symbol("masks");
            let pixels = symbol("pixels");
            let entry = output
                .routine_addresses
                .iter()
                .find(|r| r.name == "Merge")
                .unwrap()
                .address;
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(
                profile,
                &actionc::codegen::format_load_file(&output),
            )
            .unwrap();
            let mask: Vec<_> = (0..=255u8).map(|i| i.wrapping_mul(37) ^ 0x5a).collect();
            let pixel: Vec<_> = (0..=255u8).map(|i| i.rotate_left(3) ^ 0x35).collect();
            vm.bus_mut().ram_mut().map(masks, &mask).unwrap();
            vm.bus_mut().ram_mut().map(pixels, &pixel).unwrap();
            let mut expected: Vec<_> = (0..0xa00).map(|i| (i * 117 + 11) as u8).collect();
            vm.bus_mut().ram_mut().map(0x4f00, &expected).unwrap();
            let mut accesses = Accesses(vec![], vec![masks..masks + 256, pixels..pixels + 256]);
            for start in 0..=255u8 {
                let base = [0x5000u16, 0x52fe, 0x53ff][usize::from(start) % 3];
                for dest in [base, if start & 1 == 0 { 0x4fff } else { 0x5400 }] {
                    let ram = vm.bus_mut().ram_mut();
                    ram.write_word(symbol("destination"), dest);
                    ram.write(symbol("start"), start);
                    accesses.0.clear();
                    vm = machine::call(vm, &mut accesses, entry, &[]);
                    let mut order = Vec::new();
                    if dest == base {
                        for i in 0..48u16 {
                            let idx = u16::from(start.wrapping_add(i as u8));
                            let addr = dest + i / 3 * 40 + i % 3;
                            if enabled {
                                order.push((false, addr));
                            }
                            order.extend([(false, masks + idx), (false, pixels + idx)]);
                            if !enabled {
                                order.push((false, addr));
                            }
                            order.push((true, addr));
                            let byte = &mut expected[usize::from(addr - 0x4f00)];
                            *byte = (*byte & mask[usize::from(idx)]) | pixel[usize::from(idx)];
                        }
                        if enabled {
                            let r = vm.cpu().registers();
                            assert_eq!((r.a, r.x, r.y), (17, start.wrapping_add(48), 3));
                            assert_eq!(r.status & 0x83, 3); // CMP #17 leaves C and Z set.
                        }
                        let ram = vm.bus().ram();
                        for (name, value) in
                            [("index", start.wrapping_add(48)), ("col", 3), ("row", 17)]
                        {
                            assert_eq!(ram.read(symbol(name)), value, "{name}");
                        }
                        assert_eq!(ram.read_word(symbol("dest")), dest + 640);
                    }
                    assert_eq!(accesses.0, order, "{runtime:?} {enabled} {start} {dest:x}");
                    assert_eq!(machine::bytes(&vm, 0x4f00, expected.len()), expected);
                }
            }
            assert_eq!(machine::bytes(&vm, masks, 256), mask);
            assert_eq!(machine::bytes(&vm, pixels, 256), pixel);
        }
    }
}

#[test]
fn conditional_byte_constants_use_the_correct_edge_and_store_order() {
    let source =
        include_str!("../../../fixtures/runtime/conditional_constants.act").replace("\r\n", "\n");
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        for select in [false, true] {
            let config = Mir6502Config {
                enable_branchless_constant_selection: select,
                ..Mir6502Config::optimized()
            };
            let output = generate(&source, runtime, false, &config, 0x3000);
            let [seed, choice, rev, bit, top] =
                ["seed", "choice", "rev", "bitValue", "top"].map(|name| {
                    output
                        .map
                        .storage_symbols
                        .iter()
                        .find(|s| s.name.eq_ignore_ascii_case(name))
                        .unwrap()
                        .address
                });
            let entry = output
                .routine_addresses
                .iter()
                .find(|r| r.name == "Pick")
                .unwrap()
                .address;
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(
                profile,
                &actionc::codegen::format_load_file(&output),
            )
            .unwrap();
            for n in 0..=255u8 {
                vm.bus_mut().ram_mut().map(seed, &[n]).unwrap();
                let destinations = [choice, rev, bit, top];
                let mut accesses = Accesses(
                    Vec::new(),
                    [seed, choice, rev, bit, top].map(|a| a..a + 1).to_vec(),
                );
                vm = machine::call(vm, &mut accesses, entry, &[]);
                assert_eq!(
                    accesses.0,
                    destinations
                        .into_iter()
                        .flat_map(|a| [(false, seed), (true, a)])
                        .collect::<Vec<_>>()
                );
                assert_eq!(
                    destinations.map(|a| vm.bus().ram().read(a)),
                    [
                        96 + (n & 1),
                        if n & 4 == 0 { 20 } else { 16 },
                        n & 2,
                        3 + (n & 128)
                    ]
                );
            }
        }
    }
}

const SINGLE_ROW_COPY: &str = "PROC Copy(BYTE POINTER dest,src)
    BYTE i
    FOR i=0 TO 3 DO dest(i)=src(i) OD
    RETURN
    PROC Main()
      Copy($5100,$5500)
    RETURN";

#[test]
fn shared_index_keeps_full_addresses_for_forwarded_device_and_volatile_operands() {
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        let config = Mir6502Config {
            enable_native_indexed_copy: true,
            ..Mir6502Config::optimized()
        };
        // Preserve the full-address control with two changing literal bases.
        let mut cases = vec![INDEXED_BYTES.to_string()];
        for call in [
            "Copy($D0FF,$5500)",
            "Copy($5100,$D500)",
            "Copy(regs,$5500)",
            "Copy($5100,regs)",
        ] {
            cases.push(format!(
                "VOLATILE BYTE ARRAY regs(16)=$6000\n{}",
                SINGLE_ROW_COPY.replace("Copy($5100,$5500)", call)
            ));
        }
        for alias in ["BYTE high=slot+1", "BYTE high=$821"] {
            cases.push(format!(
                "VOLATILE CARD slot=$820 {alias}\n{}",
                SINGLE_ROW_COPY.replace("Copy($5100,$5500)", "high=$D0 Copy(slot,$5500)")
            ));
        }
        for (setup, call) in [
            ("VOLATILE CARD slot", "slot=$D0FF Copy(slot,$5500)"),
            ("BYTE POINTER q", "q=$5100 q==+$7FFF Copy(q,$5500)"),
            (
                "BYTE POINTER q CARD alias=q",
                "q=$5100 alias=$D0FF Copy(q,$5500)",
            ),
            (
                "BYTE POINTER q BYTE high=q+1",
                "q=$51FF high=$D0 Copy(q,$5500)",
            ),
            (
                "PROC POINTER callback(BYTE POINTER d,s)",
                "callback=@Copy callback($D0FF,$5500)",
            ),
        ] {
            cases.push(SINGLE_ROW_COPY.replace("Copy($5100,$5500)", &format!("{setup}\n {call}")));
        }
        for text in cases {
            let (image, entry) = compile(&text, runtime, false, &config);
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &image).unwrap();
            let copy = machine::bytes(
                &vm,
                entry["Copy"],
                usize::from(entry.get("Mix").unwrap_or(&entry["Main"]) - entry["Copy"]),
            );
            // An effective-address trace would miss incidental bus reads.
            assert!(
                copy.windows(6)
                    .any(|w| w == [0xa0, 0, 0xb1, 0xac, 0x91, 0xaa])
                    || copy
                        .windows(8)
                        .any(|w| w == [0xa0, 0, 0xb1, 0xac, 0xa0, 0, 0x91, 0xaa]),
                "{runtime:?} {text} {copy:02x?}"
            );
        }
    }
}

#[test]
fn shared_index_fetches_both_pointer_lanes_again_after_each_store() {
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let mut config = Mir6502Config::optimized();
        for enabled in [false, true] {
            config.enable_native_indexed_copy = enabled;
            let (image, entry) = compile(SINGLE_ROW_COPY, runtime, false, &config);
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &image).unwrap();
            let body = machine::bytes(
                &vm,
                entry["Copy"],
                usize::from(entry["Main"] - entry["Copy"]),
            );
            assert_eq!(
                body.windows(4).any(|w| w == [0xb1, 0xa2, 0x91, 0xa0]),
                enabled,
                "{body:02x?}"
            );
            // First store redirects dest from $00A0 to $00C0. Remaining
            // stores must use the changed low byte even with Y resident.
            vm.bus_mut()
                .ram_mut()
                .map(0x54fe, &[0xc0, 0x21, 0x22, 0x23])
                .unwrap();
            vm = machine::call(
                vm,
                &mut Accesses::default(),
                entry["Copy"],
                &[0xa0, 0, 0xfe, 0x54],
            );
            assert_eq!(machine::bytes(&vm, 0xc1, 3), [0x21, 0x22, 0x23]);
        }
    }
}

#[test]
fn shared_index_runtime_address_wraps_modulo_65536() {
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        let config = Mir6502Config {
            enable_native_indexed_copy: true,
            ..Mir6502Config::optimized()
        };
        let (image, entry) = compile(INDEXED_BYTES, runtime, false, &config);
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &image).unwrap();
        vm.bus_mut().ram_mut().write(0x800, 1);
        vm.bus_mut().ram_mut().write(0, 0x75);
        let mut accesses = Accesses(vec![], vec![0..1]);
        let vm = machine::call(vm, &mut accesses, entry["One"], &[0xff, 0x50, 0xff, 0xff]);
        assert_eq!(accesses.0, [(false, 0), (true, 0x5100)]);
        assert_eq!(vm.bus().ram().read(0x5100), 0x75);
    }
}

#[test]
fn scaled_bytes_keep_captures_word_results_and_low_projections() {
    let source = "VOLATILE BYTE port=$5000
BYTE input=$800,low=$810,above=$811
CARD shifted=$802,power=$804,seven=$806,twenty=$808,forty=$80A,wrapped=$80C,saved=$80E
PROC Save(CARD n)
 saved=n
RETURN
PROC Scale()
 shifted=CARD(input) LSH 3
 power=CARD(input)*8
 seven=CARD(port)*7
 twenty=20*CARD(input)
 forty=CARD(input)*40+257
 wrapped=CARD(input+1) LSH 2
 Save(CARD(input)*7)
 low=input*20
 IF CARD(CARD(input)*7)>255 THEN above=1 ELSE above=0 FI
RETURN
PROC Main()
RETURN
";
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        let (image, entry) = compile(source, runtime, false, &Mir6502Config::optimized());
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &image).unwrap();
        for n in 0..=255u16 {
            let ram = vm.bus_mut().ram_mut();
            ram.write(0x800, n as u8);
            ram.write(0x5000, 255 - n as u8);
            ram.write(0x801, 0xA5);
            ram.write(0x812, 0x5A);
            let mut accesses = Accesses::default();
            vm = machine::call(vm, &mut accesses, entry["Scale"], &[]);
            assert_eq!(accesses.0, [(false, 0x5000)]);
            let ram = vm.bus().ram();
            let expected = [
                n * 8, n * 8, (255 - n) * 7, n * 20, n * 40 + 257, ((n + 1) & 255) * 4, n * 7,
            ];
            for (i, want) in expected.into_iter().enumerate() {
                assert_eq!(ram.read_word(0x802 + 2 * i as u16), want, "{runtime:?} {n} lane {i}");
            }
            assert_eq!(ram.read(0x810), (n * 20) as u8);
            assert_eq!(ram.read(0x811), u8::from(n * 7 > 255));
            assert_eq!((ram.read(0x801), ram.read(0x812)), (0xA5, 0x5A));
        }
    }
}

#[test]
fn linked_inline_products_preserve_captured_reads_and_result_width() {
    for (runtime, statement, factor, full) in [
        (Runtime::Standalone, "wide=7*CARD(input)", 7u16, true),
        (Runtime::Standalone, "wide=CARD(input)*255", 255, true),
        (Runtime::Standalone, "low=input*20+1", 20, false),
        (Runtime::ActionCart, "low=CARD(input)*20+1", 20, false),
    ] {
        let source = format!(
            "BYTE input=$800,low=$804 CARD wide=$802
             PROC Scale() {statement} RETURN
             PROC Main() RETURN"
        );
        let mut config = Mir6502Config::optimized();
        config.enable_inline_byte_products = false;
        let (control, _) = compile(&source, runtime, false, &config);
        config.enable_inline_byte_products = true;
        let (image, entry) = compile(&source, runtime, false, &config);
        assert!(image.len() < control.len(), "{runtime:?} {statement}");
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, &image).unwrap();
        for n in 0..=255u16 {
            vm.bus_mut().ram_mut().map(0x800, &[n as u8, 29, 0x5A, 0xA5, 37, 91]).unwrap();
            let mut reads = Accesses(vec![], vec![0x800..0x801]);
            vm = machine::call(vm, &mut reads, entry["Scale"], &[]);
            assert_eq!(reads.0, [(false, 0x800)]);
            let ram = vm.bus().ram();
            assert_eq!((ram.read(0x801), ram.read(0x805)), (29, 91));
            assert_eq!(ram.read_word(0x802), if full { n * factor } else { 0xA55A });
            assert_eq!(ram.read(0x804), if full { 37 } else { (n * factor + 1) as u8 });
        }
    }
}

#[test]
fn inline_subtraction_reuses_the_first_volatile_capture_only() {
    struct Port(u8, usize);
    impl VmRunHooks for Port {
        type Error = String;

        fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), String> {
            let pc = vm.cpu().registers().pc;
            let ram = vm.bus_mut().ram_mut();
            if ram.read(pc) == 0xAD && ram.read_word(pc.wrapping_add(1)) == 0x5000 {
                ram.write(0x5000, if self.1 == 0 { self.0 } else { !self.0 });
                self.1 += 1;
            }
            Ok(())
        }
    }

    let source = "VOLATILE BYTE port=$5000 BYTE after=$4600 CARD wide=$4602
        PROC Scale() wide=7*CARD(port) after=port RETURN
        PROC Main() RETURN";
    let runtime = Runtime::Standalone;
    let mut config = Mir6502Config::optimized();
    let (image, entry) = compile(source, runtime, false, &config);
    config.enable_inline_byte_products = false;
    assert!(image.len() < compile(source, runtime, false, &config).0.len());
    let (mut vm, profile) = support::vm_for(runtime);
    vm.load_atari_object_for_execution(profile, &image).unwrap();
    for n in 0..=u8::MAX {
        let mut port = Port(n, 0);
        vm = machine::call(vm, &mut port, entry["Scale"], &[]);
        assert_eq!(port.1, 2);
        assert_eq!(vm.bus().ram().read_word(0x4602), u16::from(n) * 7);
        assert_eq!(vm.bus().ram().read(0x4600), !n);
    }
}
