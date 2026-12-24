//! Isolate rule families with the real compiler. Production builds have
//! only the combined switch. The mask is confined to this test thread.
use super::*;
use std::cell::Cell;

thread_local! {
    static RULES: Cell<Option<&'static [Rule]>> = const { Cell::new(None) };
}

pub(super) fn allowed(rule: Rule) -> bool {
    RULES.get().is_none_or(|rules| rules.contains(&rule))
}

pub(super) fn enabled(default: bool) -> bool {
    RULES.get().map_or(default, |rules| !rules.is_empty())
}

#[test]
#[ignore = "writes paired suite images under ACTIONC_REUSE_QUALIFY"]
fn register_reuse_matrix() {
    use crate::runtime::Runtime;
    use Rule::*;
    let root = std::path::PathBuf::from(std::env::var_os("ACTIONC_REUSE_QUALIFY").unwrap());
    use crate::compiler::{CompileMode, CompileOptions, compile_file};
    let modes: &[(&str, &'static [Rule])] = &[
        ("control", &[]),
        ("a", &[Indexed]),
        ("zero", &[Zero]),
        ("y", &[Low, Add]),
        ("zero-y", &[Zero, Low, Add]),
        ("all", &[Zero, Indexed, Low, Add]),
    ];
    for (mode, rules) in modes {
        RULES.set(Some(rules));
        for origin in [0x2000, 0x20f2] {
            let path = root
                .join(format!("{origin:04x}"))
                .join(mode)
                .join("mir6502");
            std::fs::create_dir_all(&path).unwrap();
            for (name, runtime) in [
                ("cart", Runtime::ActionCart),
                ("standalone", Runtime::Standalone),
            ] {
                let options = CompileOptions::for_mode(CompileMode::Mir6502)
                    .with_origin(origin)
                    .with_runtime(runtime);
                let output = compile_file("samples/benchmarks/suite-compat.act", &options).unwrap();
                let stem = path.join(format!("bench-{name}"));
                std::fs::write(stem.with_extension("xex"), output.object_bytes()).unwrap();
                std::fs::write(stem.with_extension("asm"), output.source_listing()).unwrap();
            }
        }
    }
    RULES.set(None);
}
