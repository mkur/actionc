pub(crate) mod artifacts;
mod diagnostics;
pub(crate) mod linked;
pub mod native;
pub mod native65816;
pub(crate) mod settings;
pub(crate) mod validation;

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::codegen::{
    CODE_ORIGIN, CodeOrigin, CodegenOutput, CodegenProfile, format_load_file,
    generate_profile_with_origin_and_semir_facts, generate_semir_profile_at_origin,
    generate_semir_profile_with_origin, generate_semir_standalone_profile_at_origin,
};
use crate::includes::{ModuleLoadOptions, load_compilation};
use crate::mir6502;
use crate::nir;
use crate::semantic::{
    SemanticOptions, analyze_compilation_with_options, ir, materialize::materialize_constants,
};
use crate::source::decode_source;
use crate::target::TargetId;

use self::validation::{legacy_routine_retargeting_diagnostics, standalone_resident_diagnostics};

pub use crate::runtime::Runtime;
pub use diagnostics::{
    CompileError, CompileErrorKind, CompilerDiagnostic, CompilerPhase, DiagnosticSite,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum CompileMode {
    Compatibility,
    Optimized,
    #[default]
    Mir6502,
}

/// Target selection preference, independent of the language profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OptimizationGoal {
    Size,
    #[default]
    Balanced,
    Speed,
}

pub(crate) fn semantic_options(profile: CodegenProfile, backend: Backend, target: TargetId) -> SemanticOptions {
    let mut options = if profile == CodegenProfile::Modern {
        SemanticOptions::modern()
    } else {
        SemanticOptions::default()
    }.with_target(target);
    // Backend selects an Atari emitter. Native IR inspection uses Classic
    // as a placeholder and shares the native compiler's target capabilities.
    if target == TargetId::Atari6502 {
        options.typed_error_propagation &= backend == Backend::Mir6502;
    }
    options.generic_parameters &= backend == Backend::Mir6502;
    options
}

pub(crate) fn resolve_goal(
    goal: Option<OptimizationGoal>,
    profile: CodegenProfile,
    backend: Backend,
    target: TargetId,
) -> Result<OptimizationGoal, &'static str> {
    if goal.is_some()
        && (profile != CodegenProfile::Modern
            || backend != Backend::Mir6502
            || target != TargetId::Atari6502)
    {
        return Err("--optimize-for requires modern Atari MIR6502");
    }
    Ok(goal.unwrap_or_default())
}

pub(crate) fn mir6502_config(
    profile: CodegenProfile,
    (initial_error_handler_exits, default_error_vector): (bool, bool),
    integer_card_output: bool,
    optimization_goal: OptimizationGoal,
) -> mir6502::Mir6502Config {
    mir6502::Mir6502Config {
        initial_error_handler_exits,
        default_error_vector,
        integer_card_output,
        optimization_goal,
        ..if profile == CodegenProfile::Modern {
            mir6502::Mir6502Config::optimized()
        } else {
            mir6502::Mir6502Config::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Backend {
    Classic,
    Mir6502,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CodegenSource {
    Ast,
    SemIr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompileRequest {
    pub(crate) profile: CodegenProfile,
    pub(crate) profile_explicit: bool,
    pub(crate) backend: Backend,
    pub(crate) backend_explicit: bool,
    pub(crate) runtime: Runtime,
    pub(crate) runtime_explicit: bool,
    pub(crate) initial_error_handler_exits: Option<bool>,
    pub(crate) integer_card_output: bool,
    pub(crate) wait_for_key: bool,
    pub(crate) optimization_goal: Option<OptimizationGoal>,
    pub(crate) codegen_source: CodegenSource,
    pub(crate) origin: Option<u16>,
    pub(crate) project_root: Option<PathBuf>,
    pub(crate) module_paths: Vec<PathBuf>,
    pub(crate) target: TargetId,
    pub(crate) target_explicit: bool,
}

impl Default for CompileRequest {
    fn default() -> Self {
        let (profile, backend) = mode_profile_backend(CompileMode::default());
        Self {
            profile,
            profile_explicit: false,
            backend,
            backend_explicit: false,
            runtime: Runtime::default(),
            runtime_explicit: false,
            initial_error_handler_exits: None,
            integer_card_output: false,
            wait_for_key: false,
            optimization_goal: None,
            codegen_source: CodegenSource::Ast,
            origin: None,
            project_root: None,
            module_paths: Vec::new(),
            target: TargetId::Atari6502,
            target_explicit: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ResolvedCompileRequest {
    optimization_goal: OptimizationGoal,
    default_error_vector: bool,
    profile: CodegenProfile,
    backend: Backend,
    runtime: Runtime,
    initial_error_handler_exits: bool,
    integer_card_output: bool,
    wait_for_key: bool,
    codegen_source: CodegenSource,
    origin: Option<CodeOrigin>,
    target: TargetId,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompileOptions {
    optimization_goal: Option<OptimizationGoal>,
    mode: Option<CompileMode>,
    origin: Option<u16>,
    project_root: Option<PathBuf>,
    module_paths: Vec<PathBuf>,
    runtime: Runtime,
    initial_error_handler_exits: Option<bool>,
    integer_card_output: bool,
    wait_for_key: bool,
    target: TargetId,
}

impl CompileOptions {
    pub fn for_mode(mode: CompileMode) -> Self {
        Self {
            mode: Some(mode),
            ..Self::default()
        }
    }

    /// Whether the loader-supplied Error handler exits until the vector is replaced.
    /// Atari MIR6502 defaults to an exiting launch handler. Passing false also
    /// overrides a root declaration of the stock exiting vector.
    pub fn with_initial_error_handler_exits(mut self, exits: bool) -> Self {
        self.initial_error_handler_exits = Some(exits);
        self
    }

    /// Use a compiler-owned integer formatter for Atari MIR6502 CARD output.
    pub fn with_integer_card_output(mut self, enabled: bool) -> Self {
        self.integer_card_output = enabled;
        self
    }

    /// Pause after the Atari program returns, consuming one new keyboard event.
    pub fn with_wait_for_key(mut self, enabled: bool) -> Self {
        self.wait_for_key = enabled;
        self
    }

    /// Select a program-wide objective for modern Atari MIR6502.
    pub fn with_optimization_goal(mut self, goal: OptimizationGoal) -> Self {
        self.optimization_goal = Some(goal);
        self
    }

    pub fn with_origin(mut self, origin: u16) -> Self {
        self.origin = Some(origin);
        self
    }

    /// The explicit mode, if any. With no override, source settings take
    /// precedence over the default Atari mode.
    pub fn mode(&self) -> Option<CompileMode> {
        self.mode
    }

    pub fn origin(&self) -> Option<u16> {
        self.origin
    }

    pub fn with_runtime(mut self, runtime: Runtime) -> Self {
        self.runtime = runtime;
        self
    }

    pub fn runtime(&self) -> Runtime {
        self.runtime
    }

    pub fn with_target(mut self, target: TargetId) -> Self {
        self.target = target;
        self
    }

    pub fn target(&self) -> TargetId {
        self.target
    }

    pub fn with_project_root(mut self, path: impl Into<PathBuf>) -> Self {
        self.project_root = Some(path.into());
        self
    }

    pub fn with_module_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.module_paths.push(path.into());
        self
    }

    pub fn project_root(&self) -> Option<&Path> {
        self.project_root.as_deref()
    }

    pub fn module_paths(&self) -> &[PathBuf] {
        &self.module_paths
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileWarning {
    StandaloneGplRuntime {
        sys_routines: Vec<String>,
        helpers: Vec<String>,
    },
}

impl fmt::Display for CompileWarning {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StandaloneGplRuntime {
                sys_routines,
                helpers,
            } => {
                let mut selected = Vec::new();
                if !sys_routines.is_empty() {
                    selected.push(format!("SYS procedures {}", sys_routines.join(", ")));
                }
                if !helpers.is_empty() {
                    selected.push(format!("compiler helpers {}", helpers.join(", ")));
                }
                write!(
                    formatter,
                    "standalone output links GPL-3.0-or-later runtime code: {}; the required runtime dependencies are included; distribution must comply with the GPL",
                    selected.join("; ")
                )
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledProgram {
    object: Vec<u8>,
    pub(crate) output: CodegenOutput,
    pub(crate) expanded_source: String,
    warnings: Vec<CompileWarning>,
}

impl CompiledProgram {
    pub fn object_bytes(&self) -> &[u8] {
        &self.object
    }

    pub fn source_listing(&self) -> String {
        artifacts::format_listing_with_source(&self.output, &self.expanded_source)
    }

    pub fn origin(&self) -> u16 {
        self.output.origin
    }

    pub fn run_address(&self) -> u16 {
        self.output.run_address
    }

    pub fn runtime(&self) -> Runtime {
        self.output.map.runtime
    }

    pub fn warnings(&self) -> &[CompileWarning] {
        &self.warnings
    }
}

pub fn compile_file(
    path: impl AsRef<Path>,
    options: &CompileOptions,
) -> Result<CompiledProgram, CompileError> {
    let request = compile_request_from_options(options);
    compile_file_with_request(path.as_ref(), &request)
}

pub(crate) fn compile_file_with_request(
    path: &Path,
    request: &CompileRequest,
) -> Result<CompiledProgram, CompileError> {
    compile_file_with_request_and_link_policy(path, request, None).map(|(compiled, _)| compiled)
}

pub(crate) fn compile_file_with_request_and_link_policy(
    path: &Path,
    request: &CompileRequest,
    link_policy: Option<crate::linker::SemLinkPolicy>,
) -> Result<(CompiledProgram, crate::linker::LinkSelection<crate::linker::SemLinkNode>), CompileError> {
    let module_options = ModuleLoadOptions {
        project_root: request.project_root.clone(),
        module_paths: request.module_paths.clone(),
    };
    let loaded = load_compilation(path, &module_options).map_err(|diagnostics| {
        let source = fs::read(path)
            .map(|bytes| decode_source(&bytes))
            .unwrap_or_default();
        CompileError::from_source_diagnostics(
            CompilerPhase::Frontend,
            diagnostics,
            &source,
            path,
            None,
        )
    })?;
    let program = &loaded.root_module().program;

    let mut request = resolve_request(&loaded.source, loaded.root_source(), request)?;
    let semantic_options = semantic_options(request.profile, request.backend, request.target);
    let model =
        analyze_compilation_with_options(&loaded, semantic_options).map_err(|diagnostics| {
            CompileError::from_source_diagnostics(
                CompilerPhase::Semantic,
                diagnostics,
                &loaded.source,
                path,
                Some(&loaded.source_map),
            )
        })?;
    let semir = ir::lower_compilation(&loaded, &model);
    let link_policy = link_policy.unwrap_or_else(|| {
        if request.profile == CodegenProfile::Modern {
            crate::linker::SemLinkPolicy::EntryReachable
        } else {
            crate::linker::SemLinkPolicy::RetainAll
        }
    });
    let (semir, mut plan) = crate::linker::select_semir_with_plan(&semir, link_policy).map_err(|message| {
        CompileError::from_source_diagnostics(
            CompilerPhase::Semantic,
            vec![crate::diagnostic::Diagnostic::new(
                crate::source::Span::new(0, 0),
                message,
            )],
            &loaded.source,
            path,
            Some(&loaded.source_map),
        )
    })?;
    let uses_native_real = first_native_real_codegen_use(&model).is_some();
    let uses_lexical_blocks = !model.lexical_blocks.is_empty();
    if request.runtime == Runtime::Standalone {
        let diagnostics = standalone_resident_diagnostics(&semir);
        if !diagnostics.is_empty() {
            return Err(CompileError::from_source_diagnostics(
                CompilerPhase::Codegen,
                diagnostics,
                &loaded.source,
                path,
                Some(&loaded.source_map),
            ));
        }
    }
    let named = matches!(program.source_kind, crate::ast::SourceUnitKind::Named(_));

    if request.target != TargetId::Atari6502 {
        let nir = nir::lower_program(&semir);
        nir::verify_program(&nir).map_err(CompileError::from_nir_diagnostics)?;
        return Err(CompileError::configuration(format!(
            "code generation backend for target `{}` is not implemented; inspect it with actionc-emit --emit-nir",
            request.target
        )));
    }

    if semir.entry_routine.is_none() {
        return Err(CompileError::from_source_diagnostics(
            CompilerPhase::Codegen,
            vec![crate::diagnostic::Diagnostic::new(
                crate::source::Span::new(0, 0),
                "cannot build an Atari executable: root source has no executable PROC; library modules must be imported by a program",
            )],
            &loaded.source,
            path,
            Some(&loaded.source_map),
        ));
    }

    let launcher = if request.wait_for_key {
        let origin = request
            .origin
            .map(|origin| origin.load)
            .unwrap_or_else(|| program_default_origin_from_semir(&semir, CODE_ORIGIN));
        let launcher = crate::codegen::WaitForKey::new(origin);
        let start = launcher.program_origin().map_err(CompileError::configuration)?;
        request.origin = Some(start);
        Some(launcher)
    } else {
        None
    };
    let mut output = match request.backend {
        Backend::Classic => compile_classic(
            program,
            &semir,
            &model,
            named,
            uses_native_real,
            uses_lexical_blocks,
            request,
            &loaded.source,
            path,
            &loaded.source_map,
        )?,
        Backend::Mir6502 => compile_mir6502(
            program,
            &mut plan,
            &semir,
            request,
            &loaded.source,
            path,
            &loaded.source_map,
        )?,
    };
    if let Some(launcher) = launcher {
        launcher
            .prepend(&mut output)
            .map_err(CompileError::configuration)?;
    }
    output.validate_load_ranges().map_err(CompileError::configuration)?;
    artifacts::record_declaration_names(&mut output, &semir);
    let warnings = compile_warnings(&semir, &output);
    let object = format_load_file(&output);

    Ok((CompiledProgram {
        object,
        output,
        expanded_source: loaded.source,
        warnings,
    }, plan.selection))
}

fn compile_warnings(program: &ir::SemProgram, output: &CodegenOutput) -> Vec<CompileWarning> {
    if output.map.runtime != Runtime::Standalone {
        return Vec::new();
    }
    let sys_routines = program
        .modules
        .iter()
        .flat_map(|module| &module.items)
        .filter_map(|item| match item {
            ir::SemItem::Routine(routine)
                if routine.is_external
                    && routine
                        .symbol
                        .qualified_name
                        .to_ascii_uppercase()
                        .starts_with("SYS.") =>
            {
                Some(routine.symbol.qualified_name.clone())
            }
            _ => None,
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let helpers = output
        .map
        .runtime_bindings
        .iter()
        .filter(|binding| {
            binding.kind == crate::codegen::CodegenRuntimeBindingKind::CompilerHelper
                && binding.license == Some(crate::codegen::CodegenRuntimeLicense::Gpl3OrLater)
        })
        .map(|binding| binding.helper.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    if sys_routines.is_empty() && helpers.is_empty() {
        Vec::new()
    } else {
        vec![CompileWarning::StandaloneGplRuntime {
            sys_routines,
            helpers,
        }]
    }
}

fn first_native_real_codegen_use(
    model: &crate::semantic::SemanticModel,
) -> Option<crate::source::Span> {
    model
        .symbols
        .symbols
        .iter()
        .find_map(|symbol| {
            let uses_real = symbol
                .ty
                .as_ref()
                .is_some_and(|ty| matches!(ty.base, crate::semantic::ValueTypeBase::Real));
            (uses_real && symbol.class != crate::semantic::SymbolClass::Type).then_some(symbol.span)
        })
        .or_else(|| {
            model.expression_observations.iter().find_map(|expr| {
                expr.ty
                    .as_ref()
                    .is_some_and(|ty| matches!(ty.base, crate::semantic::ValueTypeBase::Real))
                    .then_some(expr.span)
            })
        })
}

fn compile_request_from_options(options: &CompileOptions) -> CompileRequest {
    let mut request = CompileRequest {
        origin: options.origin,
        project_root: options.project_root.clone(),
        module_paths: options.module_paths.clone(),
        runtime: options.runtime,
        initial_error_handler_exits: options.initial_error_handler_exits,
        integer_card_output: options.integer_card_output,
        wait_for_key: options.wait_for_key,
        optimization_goal: options.optimization_goal,
        runtime_explicit: options.runtime != Runtime::default(),
        target: options.target,
        target_explicit: options.target != TargetId::Atari6502,
        ..CompileRequest::default()
    };
    if let Some(mode) = options.mode {
        (request.profile, request.backend) = mode_profile_backend(mode);
        request.profile_explicit = true;
        request.backend_explicit = true;
    }
    request
}

pub(crate) fn mode_profile_backend(mode: CompileMode) -> (CodegenProfile, Backend) {
    match mode {
        CompileMode::Compatibility => (CodegenProfile::Compat, Backend::Classic),
        CompileMode::Optimized => (CodegenProfile::Modern, Backend::Classic),
        CompileMode::Mir6502 => (CodegenProfile::Modern, Backend::Mir6502),
    }
}

fn compile_classic(
    program: &crate::ast::Program,
    semir: &ir::SemProgram,
    model: &crate::semantic::SemanticModel,
    named: bool,
    uses_native_real: bool,
    uses_lexical_blocks: bool,
    request: ResolvedCompileRequest,
    source: &str,
    path: &Path,
    source_map: &crate::includes::SourceMap,
) -> Result<CodegenOutput, CompileError> {
    let uses_wide_integers = validation::classic_requires_wide_integer_projection(model, semir);
    if request.runtime == Runtime::Standalone {
        let origin = request
            .origin
            .unwrap_or_else(|| program_default_origin_from_semir(semir, CODE_ORIGIN).into());
        let mut output =
            generate_semir_standalone_profile_at_origin(semir, origin, request.profile).map_err(
                |diagnostics| {
                    CompileError::from_source_diagnostics(
                        CompilerPhase::Codegen,
                        diagnostics,
                        source,
                        path,
                        Some(source_map),
                    )
                },
            )?;
        output.map.runtime = request.runtime;
        return Ok(output);
    }

    let result = match request.codegen_source {
        CodegenSource::Ast
            if request.profile == CodegenProfile::Compat
                && !named
                && !uses_native_real
                && !uses_lexical_blocks
                && !uses_wide_integers =>
        {
            let materialized = materialize_constants(program, model);
            generate_profile_with_origin_and_semir_facts(
                &materialized,
                semir,
                request.origin,
                request.profile,
            )
        }
        CodegenSource::Ast => match request.origin {
            Some(origin) => generate_semir_profile_at_origin(semir, origin, request.profile),
            None => generate_semir_profile_with_origin(semir, CODE_ORIGIN, request.profile),
        },
        CodegenSource::SemIr => match request.origin {
            Some(origin) => generate_semir_profile_at_origin(semir, origin, request.profile),
            None => generate_semir_profile_with_origin(semir, CODE_ORIGIN, request.profile),
        },
    };
    let mut output = result.map_err(|diagnostics| {
        CompileError::from_source_diagnostics(
            CompilerPhase::Codegen,
            diagnostics,
            source,
            path,
            Some(source_map),
        )
    })?;
    output.map.runtime = request.runtime;
    Ok(output)
}

fn compile_mir6502(
    program: &crate::ast::Program,
    plan: &mut crate::linker::SemLinkPlan,
    semir: &ir::SemProgram,
    request: ResolvedCompileRequest,
    source: &str,
    path: &Path,
    source_map: &crate::includes::SourceMap,
) -> Result<CodegenOutput, CompileError> {
    let diagnostics = legacy_routine_retargeting_diagnostics(program);
    if !diagnostics.is_empty() {
        return Err(CompileError::from_source_diagnostics(
            CompilerPhase::Nir,
            diagnostics,
            source,
            path,
            Some(source_map),
        ));
    }

    let origin = request
        .origin
        .map(|origin| origin.program)
        .unwrap_or_else(|| program_default_origin_from_semir(semir, CODE_ORIGIN));
    let (_, nir) = linked::prepare(semir, plan, request.profile == CodegenProfile::Modern)
        .map_err(CompileError::from_nir_diagnostics)?;
    let config = mir6502_config(
        request.profile,
        (request.initial_error_handler_exits, request.default_error_vector),
        request.integer_card_output,
        request.optimization_goal,
    );
    mir6502::generate_output_with_config_and_runtime(&nir, origin, &config, request.runtime)
        .map_err(CompileError::from_mir6502_diagnostics)
}

pub(crate) fn program_default_origin_from_semir(program: &ir::SemProgram, fallback: u16) -> u16 {
    if let Some(origin) = program.origin {
        return origin.address;
    }

    let mut cursor = fallback;
    let mut origin = fallback;
    for module in &program.modules {
        for item in &module.items {
            let ir::SemItem::Set(set) = item else {
                continue;
            };
            let Some(address) = sem_const_u16(&set.address) else {
                continue;
            };
            let Some(value) = sem_const_u16(&set.value) else {
                continue;
            };
            match address {
                0x000E | 0x0491 => {
                    cursor = value;
                    if value >= 0x0100 {
                        origin = value;
                    }
                }
                0x000F | 0x0492 => {
                    cursor = (cursor & 0x00FF) | ((value & 0x00FF) << 8);
                    if cursor >= 0x0100 {
                        origin = cursor;
                    }
                }
                _ => {}
            }
        }
    }
    origin
}

fn sem_const_u16(expr: &ir::SemExpr) -> Option<u16> {
    match &expr.kind {
        ir::SemExprKind::Literal(ir::SemLiteral::Number(number)) => {
            number.value.and_then(|value| u16::try_from(value).ok())
        }
        ir::SemExprKind::Literal(ir::SemLiteral::Constant(value)) => u16::try_from(value.bits).ok(),
        _ => None,
    }
}

fn resolve_request(
    source: &str,
    root_source: &str,
    request: &CompileRequest,
) -> Result<ResolvedCompileRequest, CompileError> {
    let settings = settings::SourceSettings::parse(source);
    let target = if request.target_explicit {
        request.target
    } else {
        settings.target.unwrap_or(request.target)
    };
    if request.wait_for_key && target != TargetId::Atari6502 {
        return Err(CompileError::configuration(
            "--wait-for-key requires the atari-6502 target",
        ));
    }
    if !request.backend_explicit && settings.backend == Some(settings::BackendSetting::Mir68k) {
        return Err(CompileError::configuration(
            "MIR68K requires the native compiler API or --target motorola-68000 CLI path",
        ));
    }
    let (profile, backend) = settings.profile_backend(
        target,
        request.profile_explicit.then_some(request.profile),
        request.backend_explicit.then_some(request.backend),
    );

    if profile == CodegenProfile::Compat && backend == Backend::Mir6502 {
        return Err(CompileError::configuration(
            "--backend mir6502 requires --profile modern",
        ));
    }

    if request.initial_error_handler_exits == Some(true)
        && (target != TargetId::Atari6502 || backend != Backend::Mir6502)
    {
        return Err(CompileError::configuration("--initial-error-handler-exits requires Atari MIR6502"));
    }
    if request.integer_card_output && (target != TargetId::Atari6502 || backend != Backend::Mir6502) {
        return Err(CompileError::configuration("--integer-card-output requires Atari MIR6502"));
    }
    let (initial_error_handler_exits, default_error_vector) =
        settings::SourceSettings::parse(root_source).error_vector(request.initial_error_handler_exits);
    Ok(ResolvedCompileRequest {
        optimization_goal: resolve_goal(request.optimization_goal, profile, backend, target)
            .map_err(CompileError::configuration)?,
        integer_card_output: request.integer_card_output,
        wait_for_key: request.wait_for_key,
        default_error_vector,
        initial_error_handler_exits,
        profile,
        backend,
        runtime: request.runtime,
        codegen_source: request.codegen_source,
        origin: request.origin.map(CodeOrigin::from),
        target,
    })
}

#[cfg(test)]
mod relocation_tests {
    use std::path::PathBuf;

    use super::*;
    use crate::codegen::{CodegenOutput, CodegenRelocationKind};

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/listing/mads_reorigin_contract.act")
    }

    fn apply_origin(output: &CodegenOutput, origin: u16) -> Vec<u8> {
        let mut bytes = output.bytes.clone();
        for relocation in &output.relocations {
            let value_offset = usize::from(relocation.value_offset);
            let target = origin
                .wrapping_add(relocation.target_offset)
                .wrapping_add(relocation.addend as u16);
            match relocation.kind {
                CodegenRelocationKind::Word16 => {
                    bytes[value_offset..value_offset + 2].copy_from_slice(&target.to_le_bytes());
                }
                CodegenRelocationKind::Address8 | CodegenRelocationKind::Low8 => {
                    bytes[value_offset] = target as u8;
                }
                CodegenRelocationKind::High8 => {
                    bytes[value_offset] = (target >> 8) as u8;
                }
                CodegenRelocationKind::Relative8 => {
                    let next = relocation.value_offset.wrapping_add(1);
                    bytes[value_offset] = relocation.target_offset.wrapping_sub(next) as u8;
                }
            }
        }
        bytes
    }

    #[test]
    fn wait_for_key_relocates_the_entry_call_and_the_program_together() {
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ] {
            let options = CompileOptions::for_mode(mode).with_wait_for_key(true);
            let first = compile_file(fixture(), &options).unwrap().output;
            let moved = compile_file(fixture(), &options.with_origin(0x41c7))
                .unwrap()
                .output;
            assert_eq!(apply_origin(&first, moved.origin), moved.bytes, "{mode:?}");
            assert_eq!(first.map.origin, first.origin);
            assert_eq!(first.map.run_address, first.origin);
            assert_eq!(first.map.routine_addresses, first.routine_addresses);
            assert_eq!(first.map.routine_ranges[0].start, first.origin);
            assert_eq!(first.map.routine_ranges[0].end, first.origin + 17);
        }
    }

    #[test]
    fn final_relocations_explain_origin_changes_in_the_listing_contract_fixture() {
        for mode in [
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ] {
            for (baseline_origin, candidate_origin) in [(0x3000, 0x41c7), (0x2b40, 0x52d3)] {
                let baseline = compile_file(
                    fixture(),
                    &CompileOptions::for_mode(mode).with_origin(baseline_origin),
                )
                .unwrap_or_else(|error| {
                    panic!("compile baseline {mode:?} at ${baseline_origin:04X}: {error}")
                });
                let candidate = compile_file(
                    fixture(),
                    &CompileOptions::for_mode(mode).with_origin(candidate_origin),
                )
                .unwrap_or_else(|error| {
                    panic!("compile candidate {mode:?} at ${candidate_origin:04X}: {error}")
                });
                let relocated = apply_origin(&baseline.output, candidate.output.origin);
                let mismatches = relocated
                    .iter()
                    .zip(&candidate.output.bytes)
                    .enumerate()
                    .filter_map(|(offset, (actual, expected))| {
                        (actual != expected).then_some((offset, *actual, *expected))
                    })
                    .collect::<Vec<_>>();

                assert!(
                    mismatches.is_empty(),
                    "{mode:?} ${baseline_origin:04X}->${candidate_origin:04X} origin-dependent bytes lack relocation provenance: {mismatches:02X?}\nrelocations: {:#?}",
                    baseline.output.relocations
                );
            }
        }
    }

    #[test]
    fn semir_bridge_relocations_explain_origin_changes_in_the_listing_contract_fixture() {
        for (baseline_origin, candidate_origin) in [(0x3000, 0x41c7), (0x2b40, 0x52d3)] {
            let request = |origin| CompileRequest {
                profile: CodegenProfile::Modern,
                profile_explicit: true,
                backend: Backend::Classic,
                backend_explicit: true,
                runtime: Runtime::ActionCart,
                runtime_explicit: false,
                initial_error_handler_exits: None,
                integer_card_output: false,
                wait_for_key: false,
                optimization_goal: None,
                codegen_source: CodegenSource::SemIr,
                origin: Some(origin),
                project_root: None,
                module_paths: Vec::new(),
                target: TargetId::Atari6502,
                target_explicit: false,
            };
            let baseline = compile_file_with_request(&fixture(), &request(baseline_origin))
                .unwrap_or_else(|error| {
                    panic!("compile SemIR bridge baseline at ${baseline_origin:04X}: {error}")
                });
            let candidate = compile_file_with_request(&fixture(), &request(candidate_origin))
                .unwrap_or_else(|error| {
                    panic!("compile SemIR bridge candidate at ${candidate_origin:04X}: {error}")
                });
            let relocated = apply_origin(&baseline.output, candidate.output.origin);

            assert_eq!(
                relocated, candidate.output.bytes,
                "SemIR bridge ${baseline_origin:04X}->${candidate_origin:04X} origin-dependent bytes lack relocation provenance\nrelocations: {:#?}",
                baseline.output.relocations
            );
        }
    }
}
