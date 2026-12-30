use std::fmt;

/// Selects where compiler/runtime support implementations come from.
///
/// Atari programs link standalone support by default, independently of
/// the code-generation backend. Select ActionCart to use the cartridge ABI.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Runtime {
    ActionCart,
    #[default]
    Standalone,
}

impl Runtime {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ActionCart => "cart",
            Self::Standalone => "standalone",
        }
    }
}

impl fmt::Display for Runtime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}
