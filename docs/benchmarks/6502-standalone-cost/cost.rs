//! Private standalone benchmark controls compiled only in a temporary worktree.
use crate::compiler::CompileError;
use crate::mir6502::Mir6502Config;
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Frontend,
    Basic,
    Local,
    Estimated,
}

static STAGE: LazyLock<Stage> = LazyLock::new(|| match std::env::var("ACTIONC_COST").as_deref() {
    Ok("frontend") => Stage::Frontend,
    Ok("basic") => Stage::Basic,
    Ok("local") => Stage::Local,
    Ok("estimated") => Stage::Estimated,
    _ => panic!("missing standalone study setting"),
});

pub const DONE: &str = "standalone cost probe finished linked NIR";

pub fn basic() -> bool {
    *STAGE == Stage::Basic
}

pub fn single() -> bool {
    matches!(*STAGE, Stage::Basic | Stage::Local)
}

pub fn nir(nir: &crate::nir::NirProgram) -> bool {
    if let Some(path) = std::env::var_os("ACTIONC_COST_NIR") {
        std::fs::write(path, crate::nir::format_program(nir)).unwrap();
    }
    if *STAGE == Stage::Frontend {
        std::hint::black_box(nir);
        return true;
    }
    false
}

pub fn completed(err: &CompileError) -> bool {
    if *STAGE == Stage::Frontend && matches!(err.diagnostics(), [d] if d.message == DONE) {
        eprintln!("{DONE}");
        return true;
    }
    false
}

pub fn settings(mut cfg: Mir6502Config) -> Mir6502Config {
    if basic() {
        return Mir6502Config {
            initial_error_handler_exits: cfg.initial_error_handler_exits,
            default_error_vector: cfg.default_error_vector,
            integer_card_output: cfg.integer_card_output,
            optimization_goal: cfg.optimization_goal,
            enable_peepholes: false,
            enable_tiny_constant_fills: false,
            enable_copy_value_forwarding: false,
            enable_constructor_store_elision: false,
            enable_constructor_home_elision: false,
            enable_constructor_payload_forwarding: false,
            enable_argument_capture_forwarding: false,
            enable_pattern_binding_forwarding: false,
            enable_scalar_capture_call_elision: false,
            enable_scalar_capture_pointer_elision: false,
            enable_word_inc_update: false,
            ..Default::default()
        };
    }
    if *STAGE == Stage::Local {
        // Skip censuses for decisions that have no consumer in the fixed run.
        cfg.enable_small_leaf_inlining = false;
        cfg.enable_argument_staging_reduction = false;
        cfg.enable_pointer_loop_retention = false;
        cfg.enable_parameter_home_selection = false;
        cfg.enable_widened_byte_products = false;
    }
    cfg
}
