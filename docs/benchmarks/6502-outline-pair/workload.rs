//! Exercise the linked audit images using the maintained TN workload oracles.
use actionc_vm::{CompilerVm, ExecutionProfile};
use std::path::{Path, PathBuf};

extern crate self as actionc;
pub mod compiler {
    pub struct CompiledProgram {
        pub image: Vec<u8>,
        pub listing: String,
        pub runtime: String,
    }

    impl CompiledProgram {
        pub fn source_listing(&self) -> &str {
            &self.listing
        }
        pub fn object_bytes(&self) -> &[u8] {
            &self.image
        }
        pub fn runtime(&self) -> &str {
            &self.runtime
        }
    }
}

#[path = "../../../tools/vm-runtime-tests/tests/support/tn_copy.rs"]
mod copy;
#[path = "../../../tools/vm-runtime-tests/tests/support/tn_directory.rs"]
mod directory;
#[path = "../../../tools/vm-runtime-tests/tests/support/tn_machine.rs"]
mod machine;
#[path = "../../../tools/vm-runtime-tests/tests/support/tn_menus.rs"]
mod menus;
#[path = "../../../tools/vm-runtime-tests/tests/support/tn_panels.rs"]
mod panels;
#[path = "../../../tools/vm-runtime-tests/tests/support/tn_symbols.rs"]
mod symbols;
use symbols::{global_address, routine_address};

fn root() -> PathBuf {
    std::env::current_dir().unwrap()
}

fn load_tn(program: &compiler::CompiledProgram) -> CompilerVm {
    if program.runtime() == "cart" {
        return machine::load(program);
    }
    let mut vm = CompilerVm::default();
    vm.load_bundled_altirra_os().unwrap();
    vm.load_atari_object_for_execution(ExecutionProfile::StandaloneObject, program.object_bytes())
        .unwrap();
    vm.bus_mut().ram_mut().write(machine::RETURN, 0x60);
    vm
}

fn main() {
    let path = std::env::args().nth(1).unwrap();
    let stem = Path::new(&path);
    let case = stem.file_name().unwrap().to_str().unwrap();
    let debug = case.starts_with("tndbg-");
    let program = compiler::CompiledProgram {
        image: std::fs::read(stem.with_extension("xex")).unwrap(),
        listing: std::fs::read_to_string(stem.with_extension("asm"))
            .unwrap()
            .replace("\r\n", "\n"),
        runtime: case.rsplit_once('-').unwrap().1.to_owned(),
    };
    directory::check(&program, load_tn);
    panels::check(&program, debug);
    copy::check(&program, debug);
    menus::check(&program);
}
