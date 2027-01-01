//! Address values, retained source pointer stores, and public result lanes.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{BusAccess, CompilerVm, ExecutionProfile, VmRunHooks};
use std::path::{Path, PathBuf};
#[allow(dead_code)]
#[path = "support/tn_machine.rs"]
mod machine;
#[path = "support/tn_symbols.rs"]
mod symbols;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Hooks;
impl VmRunHooks for Hooks {
    type Error = String;
}
struct Source(PathBuf);
impl Drop for Source {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn named_address(listing: &str, label: &str) -> u16 {
    if let Some(address) = listing
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{label} = $")))
    {
        return u16::from_str_radix(address, 16).unwrap();
    }
    listing
        .lines()
        .skip_while(|line| *line != format!("{label}:"))
        .find_map(|line| {
            line.split_once("; $")
                .and_then(|(_, rest)| rest.split_once(':'))
                .and_then(|(address, _)| u16::from_str_radix(address, 16).ok())
        })
        .unwrap_or_else(|| panic!("missing {label}"))
}

#[atari_test::case]
fn procedure_pointer_calls_and_null_tests_across_a_page_boundary() {
    let path = Source(std::env::temp_dir().join(format!(
        "actionc-procedure-pointers-{}.act",
        std::process::id()
    )));
    std::fs::write(
        &path.0,
        "BYTE calls=$0680, value=$0681
         PROC POINTER tick()
         PROC POINTER draw(BYTE x)
         PROC Mark(BYTE x) value=x RETURN
         PROC Count() calls==+1 RETURN
         PROC Main()
           calls=0 value=0
           tick=@Count
           tick()
           IF tick#NULL THEN tick() FI
           draw=@Mark
           IF draw#NULL THEN draw(7) FI
           draw=NULL
           IF draw#NULL THEN value=99 FI
         RETURN",
    )
    .unwrap();
    for mode in [CompileMode::Mir6502, CompileMode::Optimized] {
        for runtime in atari_test::runtimes!(Runtime) {
            let compile = |origin| {
                let options = CompileOptions::for_mode(mode)
                    .with_runtime(runtime)
                    .with_origin(origin);
                compile_file(&path.0, &options).unwrap()
            };
            // Derive the offset from this build so changes in data placement
            // cannot silently move the test off the zero-low-byte case.
            let offset =
                symbols::routine_address(&compile(0x3000).source_listing(), "Mark") - 0x3000;
            for mark in [0x30FF, 0x3100] {
                let compiled = compile(mark - offset);
                let listing = compiled.source_listing();
                assert_eq!(symbols::routine_address(&listing, "Mark"), mark);
                let vm = if runtime == Runtime::ActionCart {
                    machine::load(&compiled)
                } else {
                    let mut vm = CompilerVm::default();
                    vm.load_atari_object_for_execution(
                        ExecutionProfile::StandaloneObject,
                        compiled.object_bytes(),
                    )
                    .unwrap();
                    vm
                };
                let vm = machine::call(
                    vm,
                    &mut Hooks,
                    symbols::routine_address(&listing, "Main"),
                    &[],
                );
                assert_eq!(
                    machine::bytes(&vm, 0x0680, 2),
                    [2, 7],
                    "{mode:?}/{runtime:?} at ${mark:04X}"
                );
            }
        }
    }
}

// The return value can reuse p's zero-page bytes after its last use.
// Check both stores from this call before the first access to Pair.value.
fn assert_pointer_assignment(vm: &CompilerVm, p: u16, record: u16, label: &str) {
    let mut bytes = [None; 2];
    for event in vm.bus().events() {
        if (record + 1..=record + 2).contains(&event.address) {
            assert_eq!(
                bytes,
                record.to_le_bytes().map(Some),
                "{label}: p at ${p:04X}"
            );
            return;
        }
        if event.access == BusAccess::Write && (p..=p + 1).contains(&event.address) {
            bytes[usize::from(event.address - p)] = Some(event.value);
        }
    }
    panic!("{label}: missing access to Pair.value");
}

#[atari_test::case]
fn known_record_addresses_preserve_locals_fields_and_neighbors() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text =
        std::fs::read_to_string(root.join("surveys/tn/reproducers/known-record-address.act"))
            .unwrap()
            .replace("\r\n", "\n");
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in atari_test::runtimes!(Runtime) {
            for crlf in [false, true] {
                let source = Source(std::env::temp_dir().join(format!(
                    "actionc-known-address-{}-{mode:?}-{runtime:?}-{crlf}.act",
                    std::process::id()
                )));
                std::fs::write(
                    &source.0,
                    if crlf {
                        text.replace('\n', "\r\n")
                    } else {
                        text.clone()
                    },
                )
                .unwrap();
                let compiled = compile_file(
                    &source.0,
                    &CompileOptions::for_mode(mode).with_runtime(runtime),
                )
                .unwrap();
                let listing = compiled.source_listing();
                let mut vm = if runtime == Runtime::ActionCart {
                    machine::load(&compiled)
                } else {
                    let mut vm = CompilerVm::default();
                    vm.load_atari_object_for_execution(
                        ExecutionProfile::StandaloneObject,
                        compiled.object_bytes(),
                    )
                    .unwrap();
                    vm
                };
                let ordinary = symbols::global_address(&listing, "ordinary");
                let read_local = named_address(&listing, "local_ReadLocal_p");
                let read_ordinary = named_address(&listing, "local_ReadOrdinary_p");
                let write_local = named_address(&listing, "local_WriteLocal_p");
                for word in [read_local, read_ordinary, write_local, 0x6001, ordinary + 1] {
                    vm.bus_mut().add_watchpoint(word);
                    vm.bus_mut().add_watchpoint(word + 1);
                }
                let label = format!("{mode:?}/{runtime:?}/crlf={crlf}");
                for value in [0u16, 1, 0x00FF, 0x0100, 0xFEDC] {
                    let mut guarded = vec![0xA5; 35];
                    guarded[17..19].copy_from_slice(&value.to_le_bytes());
                    vm.bus_mut().ram_mut().map(0x5FF0, &guarded).unwrap();
                    vm.bus_mut()
                        .ram_mut()
                        .map(ordinary, &[0xA5, value as u8, (value >> 8) as u8])
                        .unwrap();
                    for (name, expected, pointer) in [
                        ("ReadFixed", 0xA5, None),
                        ("ReadFixedWord", value, None),
                        ("ReadLocal", value, Some((read_local, 0x6000))),
                        ("ReadOrdinary", value, Some((read_ordinary, ordinary))),
                        ("FieldAddress", 0x6001, None),
                    ] {
                        vm.bus_mut().clear_events();
                        vm = machine::call(
                            vm,
                            &mut Hooks,
                            symbols::routine_address(&listing, name),
                            &[],
                        );
                        if name == "ReadFixed" {
                            assert_eq!(vm.bus().ram().read(0xA0), expected as u8);
                        } else {
                            assert_eq!(vm.bus().ram().read_word(0xA0), expected, "{label}/{name}");
                        }
                        if let Some((p, record)) = pointer {
                            assert_pointer_assignment(&vm, p, record, &format!("{label}/{name}"));
                        }
                        assert_eq!(machine::bytes(&vm, 0x5FF0, 35), guarded);
                    }
                    let written = value ^ 0x55AA;
                    guarded[17..19].copy_from_slice(&written.to_le_bytes());
                    vm.bus_mut().clear_events();
                    vm = machine::call(
                        vm,
                        &mut Hooks,
                        symbols::routine_address(&listing, "WriteLocal"),
                        &written.to_le_bytes(),
                    );
                    assert_pointer_assignment(
                        &vm,
                        write_local,
                        0x6000,
                        &format!("{label}/WriteLocal"),
                    );
                    assert_eq!(machine::bytes(&vm, 0x5FF0, 35), guarded);
                }
            }
        }
    }
}

#[atari_test::case]
fn dynamic_local_addresses_preserve_pointer_bytes_and_byte_word_fields() {
    for (stride, prefix, displacement, ty) in [
        (1u16, 38u16, 0u16, "BYTE"),
        (2, 0, 254, "CARD"),
        (20, 38, 255, "CARD"),
        (20, 0, 38, "CARD"),
        (20, 256, 256, "BYTE"),
        (255, 254, 38, "CARD"),
        (256, 255, 0, "CARD"),
    ] {
        let pad = if displacement == 0 {
            String::new()
        } else {
            format!("BYTE ARRAY pad({displacement})")
        };
        let prefix_declaration = if prefix == 0 {
            String::new()
        } else {
            format!("BYTE ARRAY prefix({prefix})")
        };
        let source = format!(
            "TYPE E=[BYTE ARRAY space({stride})]
TYPE R=[{pad} {ty} value]
TYPE T=[{prefix_declaration} E ARRAY rows(2)]
T POINTER base=$0800
CARD indexValue=$0802,input=$0804,observed=$0806
BYTE calls=$0808
CARD readPointer=$0809,writePointer=$080B
CARD FUNC Index() calls==+1 RETURN(indexValue)
CARD FUNC Read(T POINTER table CARD index)
  R POINTER item
  item=R POINTER(@table.rows(index))
  readPointer=CARD(item)
RETURN(item.value)
PROC Write(T POINTER table CARD index)
  R POINTER item
  item=R POINTER(@table.rows(index))
  item.value=input
  writePointer=CARD(item)
RETURN
PROC Main() observed=Read(base,Index()) Write(base,indexValue) RETURN
"
        );
        for runtime in atari_test::runtimes!(Runtime) {
            for crlf in [false, true] {
                let path = Source(std::env::temp_dir().join(format!(
                    "actionc-address-fields-{}-{stride}-{displacement}-{runtime:?}-{crlf}.act",
                    std::process::id()
                )));
                // Exercise the actual LF and CRLF compiler input paths.
                std::fs::write(
                    &path.0,
                    if crlf {
                        source.replace('\n', "\r\n")
                    } else {
                        source.clone()
                    },
                )
                .unwrap();
                let options = CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime);

                let compiled = compile_file(&path.0, &options).unwrap();
                let listing = compiled.source_listing();
                let entry = symbols::routine_address(&listing, "Main");
                let mut vm = if runtime == Runtime::ActionCart {
                    machine::load(&compiled)
                } else {
                    let mut vm = CompilerVm::default();
                    vm.load_atari_object_for_execution(
                        ExecutionProfile::StandaloneObject,
                        compiled.object_bytes(),
                    )
                    .unwrap();
                    vm
                };
                for base in [0x5000u16, 0x50F1] {
                    for index in [0u16, 1, 127, 255, 256, 257, 65535] {
                        let pointer = base
                            .wrapping_add(prefix)
                            .wrapping_add(index.wrapping_mul(stride));
                        let field = pointer.wrapping_add(displacement);
                        if !(0x4500..0x7FFE).contains(&field) {
                            continue;
                        }
                        let mut expected = vec![0xA5; 0x3B00];
                        let location = usize::from(field - 0x4500);
                        let width = if ty == "BYTE" { 1 } else { 2 };
                        let initial = 0x73D9u16.to_le_bytes();
                        expected[location..location + width].copy_from_slice(&initial[..width]);
                        vm.bus_mut().ram_mut().map(0x4500, &expected).unwrap();
                        vm.bus_mut()
                            .ram_mut()
                            .map(0x800, &base.to_le_bytes())
                            .unwrap();
                        vm.bus_mut()
                            .ram_mut()
                            .map(0x802, &index.to_le_bytes())
                            .unwrap();
                        vm.bus_mut()
                            .ram_mut()
                            .map(0x804, &0xB327u16.to_le_bytes())
                            .unwrap();
                        vm.bus_mut().ram_mut().write(0x808, 0);
                        vm = machine::call(vm, &mut Hooks, entry, &[]);
                        let label = format!(
                            "{stride}/{displacement}/{ty}/{runtime:?}/{crlf}/{base:04X}/{index}"
                        );
                        assert_eq!(
                            vm.bus().ram().read_word(0x806),
                            if width == 1 { 0xD9 } else { 0x73D9 },
                            "{label}"
                        );
                        assert_eq!(
                            vm.bus().ram().read(0x808),
                            1,
                            "{label}: effectful index once"
                        );
                        // The routines can reuse each other's zero-page homes after return.
                        for (routine, snapshot) in [("Read", 0x0809), ("Write", 0x080B)] {
                            assert_eq!(
                                vm.bus().ram().read_word(snapshot),
                                pointer,
                                "{label}: pointer observed by {routine}"
                            );
                        }
                        expected[location..location + width]
                            .copy_from_slice(&0xB327u16.to_le_bytes()[..width]);
                        assert_eq!(
                            machine::bytes(&vm, 0x4500, 0x3B00),
                            expected,
                            "{label}: fields and guards"
                        );
                    }
                }
            }
        }
    }
}

#[atari_test::case]
fn pointer_mutations_calls_and_self_aliases_end_address_reuse() {
    let text = r#"
TYPE E=[CARD value BYTE ARRAY pad(18)]
TYPE T=[BYTE ARRAY prefix(38) E ARRAY rows(2)]
CARD POINTER wordAlias
BYTE POINTER byteAlias
PROC Change() wordAlias(0)=$5100 RETURN
CARD FUNC Called(T POINTER table CARD index)
  E POINTER item
  item=@table.rows(index)
  wordAlias=CARD POINTER(@item)
  Change()
RETURN(item.value)
CARD FUNC Aliased(T POINTER table CARD index)
  E POINTER item
  item=@table.rows(index)
  wordAlias=CARD POINTER(@item)
  wordAlias(0)=$5100
RETURN(item.value)
CARD FUNC HighLane(T POINTER table CARD index)
  E POINTER item
  item=@table.rows(index)
  byteAlias=BYTE POINTER(@item)
  byteAlias(1)=$51
RETURN(item.value)
CARD FUNC OwnCell(CARD index)
  E POINTER item
  T POINTER table
  table=T POINTER(CARD(@item)-38)
  item=@table.rows(index)
  item.value=$5100
RETURN(item.value)
PROC Main()
  CARD value
  value=Called($5000,0) value=Aliased($5000,0)
  value=HighLane($5000,0) value=OwnCell(0)
RETURN
"#;
    for runtime in atari_test::runtimes!(Runtime) {
        let path = Source(std::env::temp_dir().join(format!(
            "actionc-address-aliases-{}-{runtime:?}.act",
            std::process::id()
        )));
        std::fs::write(&path.0, text).unwrap();
        let compiled = compile_file(
            &path.0,
            &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(runtime),
        )
        .unwrap();
        let listing = compiled.source_listing();
        let mut vm = if runtime == Runtime::ActionCart {
            machine::load(&compiled)
        } else {
            let mut vm = CompilerVm::default();
            vm.load_atari_object_for_execution(
                ExecutionProfile::StandaloneObject,
                compiled.object_bytes(),
            )
            .unwrap();
            vm
        };
        vm.bus_mut()
            .ram_mut()
            .map(0x5026, &0x1234u16.to_le_bytes())
            .unwrap();
        vm.bus_mut()
            .ram_mut()
            .map(0x5100, &0xABCDu16.to_le_bytes())
            .unwrap();
        vm.bus_mut()
            .ram_mut()
            .map(0x5126, &0x5678u16.to_le_bytes())
            .unwrap();
        for (name, expected, pointer) in [
            ("Called", 0xABCD, 0x5100),
            ("Aliased", 0xABCD, 0x5100),
            ("HighLane", 0x5678, 0x5126),
            ("OwnCell", 0xABCD, 0x5100),
        ] {
            let args: &[u8] = if name == "OwnCell" {
                &[0, 0]
            } else {
                &[0, 0x50, 0, 0]
            };
            vm = machine::call(
                vm,
                &mut Hooks,
                symbols::routine_address(&listing, name),
                args,
            );
            assert_eq!(
                vm.bus().ram().read_word(0xA0),
                expected,
                "{runtime:?}/{name}"
            );
            assert_eq!(
                vm.bus()
                    .ram()
                    .read_word(named_address(&listing, &format!("local_{name}_item"))),
                pointer,
                "{runtime:?}/{name}: mutated pointer bytes"
            );
        }
    }
}
