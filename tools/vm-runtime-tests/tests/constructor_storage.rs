//! Constructor storage elision preserves complete returned values and effects.
use actionc::{codegen, compiler::Runtime};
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
#[path = "support/pass_images.rs"]
mod pass_images;
struct NoHooks;
impl VmRunHooks for NoHooks {
    type Error = String;
    fn before_step(&mut self, _: &mut CompilerVm) -> Result<(), String> {
        Ok(())
    }
}
#[atari_test::case]
fn constructor_payload_loads_preserve_mixed_bytes_and_words() {
    let source = "TYPE Choice=VARIANT [EMPTY FOUND [BYTE first CARD second]]\nChoice result\nChoice FUNC Make(CARD n BYTE flag)\nBYTE POINTER saved\nsaved=BYTE POINTER(n)\nIF n=0 THEN RETURN(Choice.EMPTY) FI\nRETURN(Choice.FOUND(flag,CARD(saved)))\nPROC Run(CARD n BYTE flag)\nresult=Make(n,flag)\nRETURN\nPROC Main()\nRETURN\n";
    for runtime in atari_test::runtimes!(Runtime) {
        for optimized in [false, true] {
            let images = pass_images::compare(source, runtime, optimized, 0x3000, |config| {
                config.enable_constructor_payload_forwarding = false;
            });
            assert!(
                images.after.bytes.len() < images.before.bytes.len(),
                "{runtime:?}, optimized={optimized}"
            );
            for output in images.outputs() {
                let mut vm = load(&output, runtime);
                for (n, flag) in [(0x12FFu16, 0x7B), (0, 0xFF), (0xAB00, 0x81), (0xFFFF, 0)] {
                    let result = storage(&output, "result");
                    vm.bus_mut().ram_mut().map(result, &[0xCC; 4]).unwrap();
                    vm = machine::call(
                        vm,
                        &mut NoHooks,
                        routine(&output, "Run"),
                        &[n as u8, (n >> 8) as u8, flag],
                    );
                    assert_eq!(
                        machine::bytes(&vm, result, 4),
                        if n == 0 {
                            vec![1, 0, 0, 0]
                        } else {
                            vec![2, flag, n as u8, (n >> 8) as u8]
                        }
                    );
                }
            }
        }
    }
}
fn storage(output: &codegen::CodegenOutput, name: &str) -> u16 {
    output
        .map
        .storage_symbols
        .iter()
        .find(|s| s.name == name)
        .unwrap()
        .address
}
fn routine(output: &codegen::CodegenOutput, name: &str) -> u16 {
    output
        .routine_addresses
        .iter()
        .find(|r| r.name == name)
        .unwrap()
        .address
}
fn load(output: &codegen::CodegenOutput, runtime: Runtime) -> CompilerVm {
    let (mut vm, profile) = support::vm_for(runtime);
    vm.load_atari_object_for_execution(profile, &codegen::format_load_file(output))
        .unwrap();
    vm
}

#[atari_test::case]
fn constructor_storage_preserves_complete_images_at_size_boundaries() {
    for (definition, constructed, payload) in [
        (
            "TYPE Choice=VARIANT [EMPTY FOUND]",
            "Choice.FOUND",
            Vec::<u8>::new(),
        ),
        (
            "TYPE Choice=VARIANT [EMPTY FOUND [CARD address]]",
            "Choice.FOUND(n)",
            vec![0x34, 0x12],
        ),
        (
            "TYPE Inner=VARIANT [NO YES [BYTE x]]\nTYPE Choice=VARIANT [EMPTY FOUND [Inner item CARD number]]",
            "Choice.FOUND(Inner.YES(42),n)",
            vec![2, 42, 0x34, 0x12],
        ),
        (
            "TYPE Choice=VARIANT [EMPTY FOUND [CARD a,b,c BYTE d]]",
            "Choice.FOUND(n,n,n,42)",
            vec![0x34, 0x12, 0x34, 0x12, 0x34, 0x12, 42],
        ),
        (
            "TYPE Choice=VARIANT [EMPTY FOUND [CARD a,b,c,d]]",
            "Choice.FOUND(n,n,n,n)",
            vec![0x34, 0x12, 0x34, 0x12, 0x34, 0x12, 0x34, 0x12],
        ),
    ] {
        let source = format!(
            "{definition}\nChoice result\nChoice FUNC Make(CARD n)\nIF n=0 THEN RETURN(Choice.EMPTY) FI\nRETURN({constructed})\nPROC Run(CARD n)\nresult=Make(n)\nRETURN\nPROC Main()\nRETURN\n"
        );
        for runtime in atari_test::runtimes!(Runtime) {
            for optimized in [false, true] {
                let images = pass_images::compare(&source, runtime, optimized, 0x3000, |config| {
                    config.enable_constructor_store_elision = false;
                });
                if payload.len() < 8 {
                    assert!(
                        images.after.bytes.len() < images.before.bytes.len(),
                        "{definition}: {runtime:?} {optimized}: {} -> {}",
                        images.before.bytes.len(),
                        images.after.bytes.len()
                    );
                } else {
                    assert_eq!(
                        codegen::format_load_file(&images.before),
                        codegen::format_load_file(&images.after),
                        "larger copies retain the fallback"
                    );
                }
                for output in images.outputs() {
                    let mut vm = load(&output, runtime);
                    for populated in [true, false, true, false] {
                        let result = storage(&output, "result");
                        vm.bus_mut()
                            .ram_mut()
                            .map(result, &vec![0xCC; payload.len() + 1])
                            .unwrap();
                        vm = machine::call(
                            vm,
                            &mut NoHooks,
                            routine(&output, "Run"),
                            &if populated { 0x1234u16 } else { 0 }.to_le_bytes(),
                        );
                        let mut expected = vec![if populated { 2 } else { 1 }];
                        expected.extend(if populated {
                            payload.clone()
                        } else {
                            vec![0; payload.len()]
                        });
                        assert_eq!(machine::bytes(&vm, result, expected.len()), expected);
                    }
                }
            }
        }
    }
}

#[atari_test::case]
fn constructor_storage_keeps_effectful_payload_order_and_reentry() {
    let source = "TYPE Choice=VARIANT [EMPTY FOUND [BYTE a,b]]\nChoice result\nBYTE value,calls,depth\nPROC POINTER callback()\nBYTE FUNC Change()\ncalls==+1\nvalue=99\nIF depth=0 THEN\ndepth=1\ncallback()\ndepth=0\nFI\nRETURN(7)\nChoice FUNC Make()\nRETURN(Choice.FOUND(value,Change()))\nPROC Run()\nresult=Make()\nRETURN\nPROC Main()\ncallback=Run\nvalue=42\nRun()\nRETURN\n";
    for runtime in atari_test::runtimes!(Runtime) {
        for optimized in [false, true] {
            let mut expected = None;
            let images = pass_images::compare(source, runtime, optimized, 0x3000, |config| {
                config.enable_constructor_store_elision = false;
            });
            for output in images.outputs() {
                let mut vm = load(&output, runtime);
                vm = machine::call(vm, &mut NoHooks, routine(&output, "Main"), &[]);
                assert_eq!(vm.bus().ram().read(storage(&output, "calls")), 2);
                assert_eq!(vm.bus().ram().read(storage(&output, "depth")), 0);
                let observed = machine::bytes(&vm, storage(&output, "result"), 3);
                assert_eq!((observed[0], observed[2]), (2, 7));
                if let Some(expected) = &expected {
                    assert_eq!(&observed, expected);
                } else {
                    expected = Some(observed);
                }
            }
        }
    }
}
