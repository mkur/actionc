//! A block review asserts fallthrough, balanced stack, no calls or incoming
//! register inputs, and complete memory effects from operands and named pointees.
use crate::asm6502::{InlineAsmMode, InlineAsmRelocation, InlineAsmRelocationTarget};
use crate::ast::AnnotationRegisterSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Buffer {
    /// Offset of the operand referencing the pointer cell, in the assembled template.
    pub operand: u16,
    pub last: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatchRange {
    pub start: u16,
    pub end: u16,
}

impl PatchRange {
    pub fn bytes(self) -> Option<u16> {
        self.end.checked_sub(self.start)?.checked_add(1)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PatchedOperands {
    pub reads: Vec<PatchRange>,
    pub writes: Vec<PatchRange>,
    /// Also review the block as a self-contained, returning call component.
    pub call: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub fingerprint: u64,
    /// Status flags may change. The stack pointer is preserved.
    pub clobbers: AnnotationRegisterSet,
    pub reads_through: Option<Buffer>,
    pub writes_through: Option<Buffer>,
    /// Complete address ranges for accesses through patched absolute operands.
    /// These claims are used by layout checks and optionally by call residence.
    pub patched: Option<PatchedOperands>,
}

pub(crate) fn parse(
    source: &str,
    mode: InlineAsmMode,
    relocations: &[InlineAsmRelocation],
) -> Result<Option<Review>, &'static str> {
    let mut review = None;
    for line in source
        .lines()
        .map(str::trim)
        .take_while(|s| s.is_empty() || s.starts_with(';'))
    {
        let mut words = line.split_whitespace();
        if !words
            .next()
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(";@actionc"))
        {
            continue;
        }
        let directive = words.next().map(str::to_ascii_lowercase);
        match directive.as_deref() {
            Some("reviewed-block-6502") if review.is_none() && mode == InlineAsmMode::Opaque => {
                let hex = words.next().ok_or("expected block fingerprint")?;
                if hex.len() != 16 {
                    return Err("expected 16-digit block fingerprint");
                }
                let fingerprint =
                    u64::from_str_radix(hex, 16).map_err(|_| "invalid block fingerprint")?;
                if !words
                    .next()
                    .is_some_and(|word| word.eq_ignore_ascii_case("clobbers"))
                {
                    return Err("expected block register clobbers");
                }
                let mut clobbers = AnnotationRegisterSet::default();
                for reg in words {
                    match reg.to_ascii_uppercase().as_str() {
                        "A" if !clobbers.a => clobbers.a = true,
                        "X" if !clobbers.x => clobbers.x = true,
                        "Y" if !clobbers.y => clobbers.y = true,
                        _ => return Err("invalid block register clobber"),
                    }
                }
                review = Some(Review {
                    fingerprint,
                    clobbers,
                    reads_through: None,
                    writes_through: None,
                    patched: None,
                });
            }
            Some(dir @ ("patched-reads" | "patched-writes")) => {
                let review = review.as_mut().ok_or("patched operands require reviewed-block-6502")?;
                let patched = review.patched.get_or_insert_with(PatchedOperands::default);
                let dest = if dir == "patched-reads" { &mut patched.reads } else { &mut patched.writes };
                if !dest.is_empty() { return Err("duplicate patched operand ranges"); }
                for word in words {
                    let (start, end) = word.split_once('-').unwrap_or((word, word));
                    let range = PatchRange { start: hex_address(start)?, end: hex_address(end)? };
                    range.bytes().ok_or("invalid patched operand range")?;
                    dest.push(range);
                }
                if dest.is_empty() { return Err("expected at least one patched operand range"); }
            }
            Some("patched-call") => {
                let review = review.as_mut().ok_or("patched-call requires reviewed-block-6502")?;
                let patched = review.patched.get_or_insert_with(PatchedOperands::default);
                if patched.call || words.next().is_some() {
                    return Err("duplicate or invalid patched-call");
                }
                patched.call = true;
            }
            Some(dir @ ("reads-through" | "writes-through")) => {
                let review = review
                    .as_mut()
                    .ok_or("pointee requires reviewed-block-6502")?;
                let dest = if dir == "reads-through" {
                    &mut review.reads_through
                } else {
                    &mut review.writes_through
                };
                let range = words
                    .next()
                    .and_then(|w| w.strip_suffix(']'))
                    .and_then(|w| w.split_once("[0.."))
                    .ok_or("expected pointer[0..last]")?;
                let last = range
                    .1
                    .parse()
                    .map_err(|_| "block buffer offset must fit in a byte")?;
                let rel = relocations.iter().find(|r| r.addend == 0
                    && matches!(&r.target, InlineAsmRelocationTarget::Symbol(s) if s.eq_ignore_ascii_case(range.0)))
                    .ok_or("block pointer must be an operand of this block")?;
                if words.next().is_some()
                    || dest
                        .replace(Buffer {
                            operand: rel.offset,
                            last,
                        })
                        .is_some()
                {
                    return Err("duplicate or invalid block buffer");
                }
            }
            Some("reviewed-block-6502") => {
                return Err("block review requires one ASM OPAQUE block");
            }
            _ if review.is_some() => return Err("unknown inline assembly block annotation"),
            _ => continue,
        }
    }
    if review.as_ref().is_some_and(|r| r.patched.is_some()
        && (r.reads_through.is_some() || r.writes_through.is_some()))
    {
        return Err("patched operand reviews require direct addressing");
    }
    if review.as_ref().and_then(|r| r.patched.as_ref())
        .is_some_and(|p| p.reads.is_empty() && p.writes.is_empty())
    {
        return Err("patched-call requires patched operand ranges");
    }
    Ok(review)
}

fn hex_address(word: &str) -> Result<u16, &'static str> {
    word.strip_prefix('$').and_then(|w| u16::from_str_radix(w, 16).ok())
        .ok_or("expected hexadecimal patched operand address")
}
