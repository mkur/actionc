//! Private comparison settings. Copy them into the output transaction
//! once. A normal build never reads the environment at run time.
use super::Trace;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::mir6502) enum Strategy {
    Off,
    Shadow,
    Reuse,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::mir6502) struct Reuse {
    pub lower: Strategy,
    pub blocks: Strategy,
    pub facts: Strategy,
    pub homes: Strategy,
}

impl Reuse {
    pub const OFF: Self = Self {
        lower: Strategy::Off,
        blocks: Strategy::Off,
        facts: Strategy::Off,
        homes: Strategy::Off,
    };
    pub fn all(mode: Strategy) -> Self {
        Self {
            lower: mode,
            blocks: mode,
            facts: mode,
            homes: mode,
        }
    }
}

impl Default for Reuse {
    fn default() -> Self {
        let study;
        let setting = match option_env!("ACTIONC_MIR6502_PERSISTENCE") {
            Some("study") => {
                study = std::env::var("ACTIONC_PERSISTENCE_RUN").unwrap_or_default();
                study.as_str()
            }
            Some(mode) => mode,
            None => "off",
        };
        match setting {
            "shadow" => Self::all(Strategy::Shadow),
            "all" => Self::all(Strategy::Reuse),
            settings => {
                let mut options = Self::OFF;
                for setting in settings.split('+') {
                    match setting {
                        "facts" => options.facts = Strategy::Reuse,
                        "homes" => options.homes = Strategy::Reuse,
                        "lower" => options.lower = Strategy::Reuse,
                        "blocks" => options.blocks = Strategy::Reuse,
                        _ => return Self::OFF,
                    }
                }
                options
            }
        }
    }
}

impl Trace {
    pub(in crate::mir6502) fn persistence(&self) -> Reuse {
        self.transaction
            .as_ref()
            .filter(|_| self.policy.procedures())
            .map_or(Reuse::OFF, |tx| tx.persistence)
    }
}
