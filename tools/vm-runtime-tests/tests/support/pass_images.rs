//! Compare one MIR6502 pass with placement fixed and execute the default too.
use super::support::Source;
use actionc::{
    codegen::{CodegenOutput, format_load_file},
    compiler::Runtime,
    mir6502::{self, Mir6502Config},
};

pub fn preset(optimized: bool) -> Mir6502Config {
    if optimized {
        Mir6502Config::optimized()
    } else {
        Mir6502Config::default()
    }
}

pub fn compile_config(
    source: &str,
    runtime: Runtime,
    optimized: bool,
    config: &Mir6502Config,
    origin: u16,
) -> CodegenOutput {
    let file = Source::new(source);
    let loaded = actionc::includes::load_program_with_expanded_source(&file.0).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &loaded.program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let raw = actionc::nir::lower_program(&actionc::semantic::ir::lower_program(
        &loaded.program,
        &model,
    ));
    let nir = if optimized {
        actionc::nir::optimize_program(&raw).unwrap()
    } else {
        raw
    };
    mir6502::generate_output_with_config_and_runtime(&nir, origin, config, runtime).unwrap()
}

pub struct PassImages {
    pub before: CodegenOutput,
    pub after: CodegenOutput,
    scheduled: Option<CodegenOutput>,
}

impl PassImages {
    pub fn outputs(self) -> impl Iterator<Item = CodegenOutput> {
        [self.before, self.after].into_iter().chain(self.scheduled)
    }
}

/// A custom switch disables the standalone -O2 scheduler. Only compare
/// sizes across the linked images, then check all images in the VM.
pub fn compare(
    source: &str,
    runtime: Runtime,
    optimized: bool,
    origin: u16,
    disable: impl FnOnce(&mut Mir6502Config),
) -> PassImages {
    let checked = |config: &Mir6502Config| {
        let lf = compile_config(source, runtime, optimized, config, origin);
        let crlf = compile_config(
            &source.replace('\n', "\r\n"),
            runtime,
            optimized,
            config,
            origin,
        );
        assert_eq!(format_load_file(&lf), format_load_file(&crlf));
        lf
    };
    let mut config = preset(optimized);
    let scheduled = (optimized && runtime == Runtime::Standalone).then(|| checked(&config));
    if scheduled.is_some() {
        config.enable_placement_consolidation = false;
    }
    let after = checked(&config);
    disable(&mut config);
    let before = compile_config(source, runtime, optimized, &config, origin);
    PassImages {
        before,
        after,
        scheduled,
    }
}
