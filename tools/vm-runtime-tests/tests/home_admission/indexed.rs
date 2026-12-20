use super::*;
use actionc::codegen::{CodegenOutput, CodegenSymbolScope};

fn build(source: &str, runtime: Runtime, cross_call: bool) -> CodegenOutput {
    let cfg = Mir6502Config {
        enable_parameter_argument_handoff: false,
        enable_cross_call_home_selection: cross_call,
        ..config()
    };
    mir6502::generate_output_with_config_and_runtime(&nir(source), 0x3000, &cfg, runtime).unwrap()
}

fn home(output: &CodegenOutput) -> u16 {
    output
        .map
        .storage_symbols
        .iter()
        .find(|s| s.scope == CodegenSymbolScope::Routine("Runner".into()) && s.name == "keep")
        .unwrap()
        .address
}

fn run(output: &CodegenOutput, runtime: Runtime, name: &str) -> CompilerVm {
    let entry = output
        .routine_addresses
        .iter()
        .find(|r| r.name == name)
        .unwrap()
        .address;
    let (mut vm, profile) = support::vm_for(runtime);
    vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(output))
        .unwrap();
    // A runtime CARD subscript on the second page of the array.
    vm.bus_mut().ram_mut().write_word(0x0904, 301);
    let vm = machine::call(vm, &mut Observe, entry, &[0x34, 0x12]);
    assert_eq!(machine::bytes(&vm, 0x0900, 4), [0x34, 0x12, 0x35, 0x12]);
    vm
}

#[test]
fn private_word_survives_an_ordinary_array_store_with_a_runtime_index() {
    for statement in ["table(idx)=42", "Write(idx)", "Relay(idx)"] {
        let source = format!(
            "BYTE ARRAY table(512)
            CARD seen=$0900, next=$0902, idx=$0904
            PROC Write(CARD i) table(i)=42 RETURN
            PROC Relay(CARD i) Write(i) RETURN
            PROC Runner(CARD keep) {statement} seen=keep next=keep+1 RETURN
            PROC Main() Runner(1) RETURN"
        );
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let placed = build(&source, runtime, true);
            if statement != "table(idx)=42" {
                let inline = build(&source, runtime, false);
                assert!(home(&inline) >= 256);
                assert!(placed.bytes.len() < inline.bytes.len());
            }
            assert!(home(&placed) < 255, "{statement} {runtime:?}");
            let table = placed
                .map
                .storage_symbols
                .iter()
                .find(|s| s.name == "table")
                .unwrap()
                .address;
            let vm = run(&placed, runtime, "Runner");
            assert_eq!(machine::bytes(&vm, table + 300, 3), [0, 42, 0]);
        }
    }
}

#[test]
fn runtime_subscript_uses_the_actual_pointer_from_each_caller() {
    let source = "BYTE ARRAY table(512), ptr
        CARD seen=$0900, next=$0902, idx=$0904
        PROC Write(CARD i) ptr(i)=42 RETURN
        PROC Relay(CARD i) Write(i) RETURN
        PROC Numeric(CARD other)
          ptr=$7000 Relay(idx) seen=other next=other+1
        RETURN
        PROC Runner(CARD keep)
          ptr=table Relay(idx) seen=keep next=keep+1
        RETURN
        PROC Main() Numeric(2) Runner(1) RETURN";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let placed = build(source, runtime, true);
        let numeric = placed
            .map
            .storage_symbols
            .iter()
            .find(|s| s.name == "other")
            .unwrap();
        assert!(numeric.address >= 256, "{numeric:?}");
        let disabled = build(source, runtime, false);
        assert!(home(&disabled) >= 256);
        assert!(placed.bytes.len() < disabled.bytes.len());
        assert!(home(&placed) < 255, "{runtime:?}");
        let table = placed
            .map
            .storage_symbols
            .iter()
            .find(|s| s.name == "table")
            .unwrap()
            .address;
        let numeric_vm = run(&placed, runtime, "Numeric");
        assert_eq!(machine::bytes(&numeric_vm, 0x7000 + 300, 3), [0, 42, 0]);
        let vm = run(&placed, runtime, "Runner");
        assert_eq!(machine::bytes(&vm, table + 300, 3), [0, 42, 0]);
    }
}

#[test]
fn repeated_stores_check_the_reload_and_both_lanes_before_sharing() {
    for (width, statements, arguments, expected) in [
        ("BYTE", "ptr(i)=21 ptr(j)=42", "1,idx", [42, 0]),
        ("CARD", "ptr(i)=$1234 ptr(j)=$432A", "1,150", [42, 0x43]),
    ] {
        let source = format!(
            "{width} ARRAY table(512), ptr
            CARD seen=$0900, next=$0902, idx=$0904
            PROC Write(CARD i,j) {statements} RETURN
            PROC Runner(CARD keep)
              ptr=table Write({arguments}) seen=keep next=keep+1
            RETURN
            PROC Main() Runner(1) RETURN"
        );
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let placed = build(&source, runtime, true);
            assert!(home(&placed) < 255, "{width} {runtime:?}");
            let table = placed
                .map
                .storage_symbols
                .iter()
                .find(|s| s.name == "table")
                .unwrap()
                .address;
            let vm = run(&placed, runtime, "Runner");
            if width == "BYTE" {
                assert_eq!(machine::bytes(&vm, table, 3), [0, 21, 0]);
            } else {
                assert_eq!(machine::bytes(&vm, table + 1, 4), [0, 0x34, 0x12, 0]);
            }
            let offset = if width == "BYTE" { 301 } else { 300 };
            assert_eq!(
                machine::bytes(&vm, table + offset - 1, 4),
                [0, expected[0], expected[1], 0]
            );
        }
    }
}

#[test]
fn byte_swap_needs_a_proven_reload_after_the_first_store() {
    for (args, resident) in [("1,idx", true), ("idx,1", false)] {
        let source = format!(
            "BYTE ARRAY table(512), ptr
            CARD seen=$0900, next=$0902, idx=$0904
            PROC Swap(CARD i,j)
              BYTE t
              t=ptr(i) ptr(i)=ptr(j) ptr(j)=t
            RETURN
            PROC Runner(CARD keep)
              table(1)=21 table(301)=42 ptr=table
              Swap({args}) seen=keep next=keep+1
            RETURN
            PROC Main() Runner(1) RETURN"
        );
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let placed = build(&source, runtime, true);
            assert_eq!(home(&placed) < 255, resident, "{runtime:?} {args}");
            let table = placed
                .map
                .storage_symbols
                .iter()
                .find(|s| s.name == "table")
                .unwrap()
                .address;
            let vm = run(&placed, runtime, "Runner");
            assert_eq!(machine::bytes(&vm, table, 3), [0, 42, 0]);
            assert_eq!(machine::bytes(&vm, table + 300, 3), [0, 21, 0]);
        }
    }
}

#[test]
fn ordinary_write_preserves_later_descendant_conflicts_and_sibling_exposure() {
    for (after, opaque) in [
        ("PROC After() Poke($A3) RETURN", false),
        (
            "PROC After=*()\nASM\n  lda #99\n  sta $A3\n  rts\nENDASM",
            true,
        ),
    ] {
        let source = format!(
            "BYTE ARRAY table(512)
            CARD seen=$0900, next=$0902, idx=$0904
            BYTE copied=$0906
            PROC Poke(BYTE POINTER dst) dst^=99 RETURN
            {after}
            PROC Write(CARD i) table(i)=42 After() RETURN
            PROC Relay(CARD i) Write(i) RETURN
            PROC Runner(CARD keep)
              BYTE sibling
              Relay(idx) Poke(@sibling) copied=sibling seen=keep next=keep+1
            RETURN
            PROC Main() Runner(1) RETURN"
        );
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let placed = build(&source, runtime, true);
            let addr = |name| {
                placed
                    .map
                    .storage_symbols
                    .iter()
                    .find(|s| s.name == name)
                    .unwrap()
                    .address
            };
            let keep = home(&placed);
            assert_eq!(keep >= 256, opaque, "{runtime:?} {after} {keep:04x}");
            assert!(!(keep..=keep + 1).contains(&0xa3));
            assert!(addr("sibling") >= 256);
            let vm = run(&placed, runtime, "Runner");
            assert_eq!(machine::bytes(&vm, addr("table") + 300, 3), [0, 42, 0]);
            assert_eq!(machine::bytes(&vm, 0x0906, 1), [99]);
        }
    }
}

#[test]
fn numeric_pointer_read_protects_the_byte_even_after_caller_locals_die() {
    // The destination is reloaded from program state. The literal in Work
    // independently identifies the byte that must survive caller placement.
    let source = "BYTE result=$0712,seen=$0713,raw=$0714
        CARD start=$0710
        PROC Work()
          BYTE POINTER p
          p=$E0
          result=p^
        RETURN
        PROC Main()
          BYTE x,y,z
          BYTE POINTER dest
          start=$E0 dest=start dest^=77
          x=raw y=raw+1 z=raw+2
          seen=x+y+z
          Work()
        RETURN";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let output = mir6502::generate_output_with_config_and_runtime(
            &nir(source),
            0x3000,
            &Mir6502Config::optimized(),
            runtime,
        )
        .unwrap();
        let (mut vm, profile) = support::vm_for(runtime);
        let entry = vm
            .load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&output))
            .unwrap()
            .run_address
            .unwrap();
        for raw in [5u8, 0, 255] {
            vm.bus_mut().ram_mut().write(0x714, raw);
            vm = machine::call(vm, &mut Observe, entry, &[]);
            assert_eq!(
                machine::bytes(&vm, 0x712, 2),
                [77, raw.wrapping_mul(3).wrapping_add(3)],
                "{runtime:?} raw={raw}"
            );
        }
    }
}

#[test]
fn reviewed_buffer_homes_depend_on_the_pointer_origin() {
    // Same reviewed copy as the Toolkit. The raw pointer can observe a
    // preceding caller store even though the caller locals are dead.
    for (pointer, init, ordinary) in [
        ("start", "start=$E0 dest=start dest^=77", false),
        ("table", "table(0)=77", true),
    ] {
        let source = format!(
            "BYTE result=$0712,seen=$0713,raw=$0714
            CARD start=$0710
            BYTE ARRAY table(256)
            PROC Work()
              BYTE plLength,mask1
              BYTE ARRAY temp(256),PlPtr
              PlPtr={pointer}
              plLength=1 mask1=$FF
              ASM OPAQUE
              ;@actionc reviewed-block-6502 2d4099a28392b808 clobbers A Y
              ;@actionc reads-through PlPtr[0..255]
                ldy #0
                lda.a PlPtr
                sta.z $A0
                lda.a PlPtr+1
                sta.z $A1
              copy:
                lda ($A0),y
                and.a mask1
                sta.a temp,y
                iny
                cpy.a plLength
                bne copy
              ENDASM
              result=temp(0)
            RETURN
            PROC Main()
              BYTE x,y,z
              BYTE POINTER dest
              {init}
              x=raw y=raw+1 z=raw+2
              seen=x+y+z
              Work()
            RETURN"
        );
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let output = build(&source, runtime, true);
            let z = output
                .map
                .storage_symbols
                .iter()
                .find(|s| s.scope == CodegenSymbolScope::Routine("Main".into()) && s.name == "z")
                .unwrap()
                .address;
            assert_eq!(z < 256, ordinary, "{runtime:?} {pointer} z={z:04x}");
            let (mut vm, profile) = support::vm_for(runtime);
            let entry = vm
                .load_atari_object_for_execution(
                    profile,
                    &actionc::codegen::format_load_file(&output),
                )
                .unwrap()
                .run_address
                .unwrap();
            vm.bus_mut().ram_mut().write(0x714, 5);
            let vm = machine::call(vm, &mut Observe, entry, &[]);
            assert_eq!(
                machine::bytes(&vm, 0x712, 2),
                [77, 18],
                "{runtime:?} {pointer}"
            );
        }
    }
}

#[test]
fn read_only_numeric_pointers_protect_memory_supplied_by_the_environment() {
    for (reader, call, on_zero) in [
        ("Work() BYTE POINTER p p=start result=p^", "Work()", 77),
        ("Work() BYTE ARRAY p p=$E0 result=p(0)", "Work()", 77),
        ("Work(BYTE POINTER p) result=p^", "Work($E0)", 77),
        (
            "Work() BYTE POINTER p IF raw#0 THEN p=$E0 ELSE p=$0800 FI result=p^",
            "Work()",
            99,
        ),
    ] {
        let source = format!(
            "BYTE result=$0712,seen=$0713,raw=$0714
            CARD start=$0710
            PROC {reader} RETURN
            PROC Main()
              BYTE x,y,z
              start=$E0
              x=raw y=raw+1 z=raw+2
              seen=x+y+z
              {call}
            RETURN"
        );
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let output = mir6502::generate_output_with_config_and_runtime(
                &nir(&source),
                0x3000,
                &Mir6502Config::optimized(),
                runtime,
            )
            .unwrap();
            let (mut vm, profile) = support::vm_for(runtime);
            let entry = vm
                .load_atari_object_for_execution(
                    profile,
                    &actionc::codegen::format_load_file(&output),
                )
                .unwrap()
                .run_address
                .unwrap();
            for (raw, expected) in [(0, on_zero), (5, 77)] {
                let ram = vm.bus_mut().ram_mut();
                ram.write(0xe0, 77);
                ram.write(0x800, 99);
                ram.write(0x714, raw);
                vm = machine::call(vm, &mut Observe, entry, &[]);
                assert_eq!(
                    machine::bytes(&vm, 0x712, 2),
                    [expected, raw * 3 + 3],
                    "{runtime:?} {reader} raw={raw}"
                );
            }
        }
    }
}
