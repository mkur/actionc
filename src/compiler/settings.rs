//! Root-source defaults shared by compiler and CLI routing. Explicit caller
//! settings take precedence; these annotations never change language semantics.
use super::{Backend, CompileMode, mode_profile_backend};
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
    /// Fill missing settings after applying explicit options and source annotations.
    /// The legacy profile implies classic only when no backend was selected.
    pub(crate) fn profile_backend(
        &self,
        target: TargetId,
        profile: Option<CodegenProfile>,
        backend: Option<Backend>,
    ) -> (CodegenProfile, Backend) {
        let mode = if target == TargetId::Atari6502 {
            CompileMode::default()
        } else {
            // Shared frontend inspection on other targets keeps its old defaults.
            CompileMode::Compatibility
        };
        let (default_profile, default_backend) = mode_profile_backend(mode);
        let profile = profile.or(self.profile).unwrap_or(default_profile);
        let backend = backend.unwrap_or(match self.backend {
            Some(BackendSetting::Atari(selected)) => selected,
            _ if profile == CodegenProfile::Compat => Backend::Classic,
            _ => default_backend,
        });
        (profile, backend)
    }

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
