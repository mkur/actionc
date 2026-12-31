// Build against each control's own release library. The derived Debug of
// CompiledProgram includes its private CodegenOutput (map, proof attempts,
// accepted proofs and relocations). Compare the entire record opaquely.
use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, Runtime, compile_file};
use std::{env, fs, io::Write, path::PathBuf};

fn main() {
    let mut args = env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap());
    assert_eq!(
        args.by_ref().take(5).collect::<Vec<_>>(),
        ["--mode", "mir6502", "--runtime", "standalone", "--origin"]
    );
    let origin = args.next().unwrap();
    let goal = match args.next().unwrap().as_str() {
        "-O2" => OptimizationGoal::Balanced,
        "-Os" => OptimizationGoal::Size,
        "-O3" => OptimizationGoal::Speed,
        _ => panic!("unexpected optimization goal"),
    };
    let mut options = CompileOptions::for_mode(CompileMode::Mir6502)
        .with_runtime(Runtime::Standalone)
        .with_origin(u16::from_str_radix(&origin[2..], 16).unwrap())
        .with_optimization_goal(goal);
    let mut source = args.next().unwrap();
    while source == "--module-path" {
        options = options.with_module_path(args.next().unwrap());
        source = args.next().unwrap();
    }
    assert!(args.next().is_none());
    let compiled = compile_file(source, &options).unwrap();
    assert_eq!(compiled.object_bytes(), fs::read(out.join("xex")).unwrap());
    let mut file = std::io::BufWriter::new(fs::File::create(out.join("output")).unwrap());
    writeln!(file, "{compiled:?}").unwrap();
    file.flush().unwrap();
}
