use super::*;

// No hidden relocations, descriptors or embedded initializer execution
// intervals. Explicitly reject these until their positions are planned.
pub(super) fn check_storage(mir: &MirProgram) -> Result<(), Unsupported> {
    let runtime = crate::codegen::is_embedded_runtime_symbol;
    if mir.globals.iter().any(|g| {
        runtime(&g.name)
            || match &g.init {
                None | Some(MirGlobalInit::ZeroFill { .. }) => false,
                Some(MirGlobalInit::Bytes { image, .. }) => !image.relocations.is_empty(),
                _ => true,
            }
    }) || mir
        .statics
        .iter()
        .any(|s| runtime(&s.name) || !s.image.relocations.is_empty())
        || mir.routines.iter().any(|r| {
            r.blocks.is_empty()
                || r.frame.params.iter().chain(&r.frame.locals).any(|s| {
                    runtime(&r.name)
                        || match &s.init {
                            None | Some(MirStorageInit::ZeroFill { .. }) => false,
                            Some(MirStorageInit::Bytes { image, .. }) => {
                                !image.relocations.is_empty()
                            }
                            _ => true,
                        }
                })
        })
    {
        return Err(Unsupported::Storage);
    }
    Ok(())
}

impl Resolved<'_> {
    /// Only placement facts belong to the immutable owner. MeasuredInput
    /// resolves the consumer's witness list every time it builds a view.
    pub(super) fn measurement(self) -> SelectorMeasurement {
        let mut machine_ranges = MirPhysicalMemory::default();
        let mut execution_ranges = Vec::new();
        let address = |offset: usize| self.origin + offset as u16;
        for (i, region) in self.regions.iter().enumerate() {
            let r = region.routine.id;
            if !self.mir.machine_blocks.is_empty() {
                let mut cursor = self.positions.ranges[i].2.start;
                for item in &region.items {
                    let next = cursor + usize::from(item.form.size_and_cycles().0);
                    if let Form::Machine(id, _) = item.form {
                        let range = address(cursor)..address(next);
                        execution_ranges.push((range.start, range.end));
                        machine_ranges.record_machine_block(r, id, range);
                    }
                    cursor = next;
                }
            }
            if self
                .regions
                .get(i + 1)
                .is_none_or(|next| next.routine.id != r)
            {
                execution_ranges.push((
                    address(self.positions.labels[&Label::Routine(r)]),
                    address(self.positions.ranges[i].2.end),
                ));
            }
        }
        SelectorMeasurement {
            layout: self.layout,
            machine_ranges,
            execution_ranges,
            bytes: self.positions.payload,
            block_ranges: self.positions.ranges,
        }
    }
}
