// Build this against each release library to compare the complete public result.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use std::env;

fn main() {
    let args: Vec<_> = env::args().collect();
    let runtime = match args[2].as_str() {
        "cart" => Runtime::ActionCart,
        "standalone" => Runtime::Standalone,
        _ => panic!("invalid runtime"),
    };
    let origin = u16::from_str_radix(args[3].trim_start_matches("0x"), 16).unwrap();
    let mut options = CompileOptions::for_mode(CompileMode::Mir6502)
        .with_runtime(runtime)
        .with_origin(origin);
    if let Some(module) = args.get(5) {
        options = options.with_module_path(module);
    }
    let program = compile_file(&args[1], &options).unwrap();
    assert_eq!(program.object_bytes(), std::fs::read(&args[4]).unwrap());
    print!("{program:?}");
}
