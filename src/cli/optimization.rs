use crate::compiler::OptimizationGoal;
use std::ffi::OsStr;

pub(crate) const HELP: &str = "Modern Atari MIR6502 accepts --optimize-for size (-Os), balanced (-O2, default) or speed (-O3).";

/// Consume a goal without converting paths or unrelated arguments in actionc-run.
pub(crate) fn consume<T: AsRef<OsStr>>(
    goal: &mut Option<OptimizationGoal>,
    arg: &OsStr,
    args: &mut impl Iterator<Item = T>,
) -> Result<bool, &'static str> {
    use OptimizationGoal::*;
    const EXPECTED: &str = "--optimize-for requires size, balanced or speed";
    let Some(arg) = arg.to_str() else {
        return Ok(false);
    };
    let value = |text| match text {
        "size" => Ok(Size),
        "balanced" => Ok(Balanced),
        "speed" => Ok(Speed),
        _ => Err(EXPECTED),
    };
    let selected = match arg {
        "-Os" => Size,
        "-O2" => Balanced,
        "-O3" => Speed,
        "--optimize-for" => {
            let next = args.next().ok_or(EXPECTED)?;
            value(next.as_ref().to_str().ok_or(EXPECTED)?)?
        }
        _ if arg.starts_with("-O") => {
            return Err("unsupported optimization option, use -Os, -O2 or -O3");
        }
        _ => match arg.strip_prefix("--optimize-for=") {
            Some(name) => value(name)?,
            None => return Ok(false),
        },
    };
    if goal.is_some_and(|old| old != selected) {
        return Err("conflicting optimization goals");
    }
    *goal = Some(selected);
    Ok(true)
}
