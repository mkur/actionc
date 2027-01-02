//! A primary, relocatable program plus independently addressed XEX records.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoadRanges {
    pub segments: Vec<LoadSegment>,
    /// References with at least one fixed endpoint. Primary-to-primary
    /// references keep the existing CodegenOutput::relocations contract.
    pub relocations: Vec<LoadRelocation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadSegment {
    pub name: String,
    /// Unique identity of this fixed record, also its load address.
    pub origin: u16,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadLocation {
    Primary(u16),
    Fixed(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadRelocation {
    pub site: LoadLocation,
    pub target: LoadLocation,
    pub kind: CodegenRelocationKind,
    pub addend: i32,
}

impl LoadRanges {
    pub fn encoded_len(&self) -> usize {
        self.segments.iter().map(|s| 4 + s.bytes.len()).sum()
    }

    pub(super) fn prepend(&mut self, size: u16) -> Result<(), &'static str> {
        for r in &mut self.relocations {
            for location in [&mut r.site, &mut r.target] {
                if let LoadLocation::Primary(offset) = location {
                    *offset = offset
                        .checked_add(size)
                        .ok_or("launcher relocation overflow")?;
                }
            }
        }
        Ok(())
    }
}

impl CodegenOutput {
    pub fn load_file_len(&self) -> usize {
        load_file_len(self.bytes.len()) + self.additional.encoded_len()
    }

    /// Check the final addresses including the runtime, reserved storage,
    /// any launcher, and the OS vectors used while loading a binary file.
    pub fn validate_load_ranges(&self) -> Result<(), String> {
        if self.additional.segments.is_empty() {
            return Ok(());
        }
        let start = usize::from(self.origin);
        let end = start + self.bytes.len();
        if end > 65536 {
            return Err("primary XEX segment exceeds the address space".into());
        }
        let mut previous = 0;
        for segment in &self.additional.segments {
            let lo = usize::from(segment.origin);
            let hi = lo + segment.bytes.len();
            let overlaps = |base: usize, limit: usize| lo < limit && base < hi;
            let conflict = if hi > 65536 || hi == lo {
                "has an invalid extent"
            } else if segment.origin == u16::MAX {
                "starts at the XEX header marker $FFFF"
            } else if lo < previous {
                "overlaps another placed array or is out of order"
            } else if overlaps(start, end) {
                "overlaps the primary XEX segment"
            } else if overlaps(0x2e0, 0x2e4) {
                "overlaps Atari RUNAD or INITAD"
            } else if self.skipped_ranges.iter().any(|r| {
                let base = usize::from(r.start);
                overlaps(base, base + usize::from(r.len))
            }) {
                "overlaps reserved storage"
            } else {
                previous = hi;
                continue;
            };
            return Err(format!(
                "placed array {} at ${lo:04X} {conflict}",
                segment.name
            ));
        }
        Ok(())
    }
}

impl Emitter {
    /// A fixed record uses the primary emitter's label offsets and origin
    /// so the ordinary patch evaluator resolves references to movable data.
    pub(crate) fn attach_segment(
        &mut self,
        name: String,
        origin: u16,
        mut other: Self,
    ) -> Result<(), Vec<Diagnostic>> {
        let start = usize::from(origin);
        if other.bytes.is_empty() || start + other.bytes.len() > 65536 {
            return Err(vec![Diagnostic::new(
                Span::new(0, 0),
                "invalid placed image extent",
            )]);
        }
        for patch in &other.patches {
            if let Some(offset) = self.labels.get(&patch.label) {
                other.labels.insert(patch.label.clone(), *offset);
            }
        }
        let refs = other.checked_relocations()?;
        self.additional
            .relocations
            .extend(refs.into_iter().map(|r| LoadRelocation {
                site: LoadLocation::Fixed(origin + r.value_offset),
                target: LoadLocation::Primary(r.target_offset),
                kind: r.kind,
                addend: r.addend,
            }));
        for mut r in other.additional.relocations {
            let LoadLocation::Primary(offset) = r.site else {
                unreachable!()
            };
            r.site = LoadLocation::Fixed(origin + offset);
            self.additional.relocations.push(r);
        }
        self.additional.segments.push(LoadSegment {
            name,
            origin,
            bytes: other.bytes,
        });
        Ok(())
    }

    pub(crate) fn record_fixed_target(
        &mut self,
        address: u16,
        addend: i32,
        kind: CodegenRelocationKind,
    ) {
        self.additional.relocations.push(LoadRelocation {
            site: LoadLocation::Primary(self.position() as u16),
            target: LoadLocation::Fixed(address),
            addend,
            kind,
        });
    }

    pub(crate) fn take_ranges(&mut self) -> LoadRanges {
        let mut ranges = std::mem::take(&mut self.additional);
        ranges.segments.sort_by_key(|s| s.origin);
        // Ordinary hardware addresses in the primary program are not
        // cross-record relocations. Keep every reference from a fixed record.
        ranges.relocations.retain(|r| match (r.site, r.target) {
            (LoadLocation::Fixed(_), _) => true,
            (_, LoadLocation::Fixed(address)) => ranges
                .segments
                .iter()
                .any(|s| address >= s.origin && usize::from(address - s.origin) < s.bytes.len()),
            _ => false,
        });
        ranges
    }
}
