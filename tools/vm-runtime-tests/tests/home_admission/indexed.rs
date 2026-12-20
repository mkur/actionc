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
