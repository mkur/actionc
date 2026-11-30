//! Root-source defaults shared by compiler and CLI routing. Explicit caller
//! settings take precedence; these annotations never change language semantics.
use super::Backend;
use crate::{codegen::CodegenProfile, target::TargetId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackendSetting {
    Atari(Backend),
    Mir68k,
}

#[derive(Debug, Default)]
pub(crate) struct SourceSettings {
    /// Root program guarantees the stock exiting vector throughout execution.
    pub default_error_vector: bool,
    pub profile: Option<CodegenProfile>,
    pub backend: Option<BackendSetting>,
    pub target: Option<TargetId>,
}
impl SourceSettings {
    /// Stock Atari launches start with an exiting handler. A custom loader
    /// can override that assumption, including a root-source declaration.
    pub(crate) fn error_vector(&self, initial_exits: Option<bool>) -> (bool, bool) {
        let initial_exits = initial_exits.unwrap_or(true);
        (initial_exits, initial_exits && self.default_error_vector)
    }

    pub fn parse(source: &str) -> Self {
        let mut settings = Self::default();
        let mut in_header = true;
        for line in source.lines() {
            let line = line.trim_start();
            in_header &= line.is_empty() || line.starts_with(';');
            let Some(annotation) = line.strip_prefix(";@actionc") else {
                continue;
            };
            let words: Vec<_> = annotation
                .split_whitespace()
                .map(str::to_ascii_lowercase)
                .collect();
            let [key, value] = words.as_slice() else {
                continue;
            };
            match (key.as_str(), value.as_str()) {
                ("error-vector", "default") if in_header => settings.default_error_vector = true,
                ("profile", "modern") => settings.profile = Some(CodegenProfile::Modern),
                ("backend", "classic") => {
                    settings.backend = Some(BackendSetting::Atari(Backend::Classic))
                }
                ("backend", "mir6502") => {
                    settings.backend = Some(BackendSetting::Atari(Backend::Mir6502))
                }
                ("backend", "mir68k") => settings.backend = Some(BackendSetting::Mir68k),
                ("target", value) => {
                    if let Ok(target) = value.parse() {
                        settings.target = Some(target)
                    }
                }
                _ => {}
            }
        }
        settings
    }
}
