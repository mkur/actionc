//! Reconstruct exactly the priced edits, without using the trial's PCs for prediction.
use super::*;
use crate::codegen::{CodegenOutput, CodegenRelocationKind as Kind, format_load_file};

impl Cuts {
    fn address(&self, out: &CodegenOutput, addr: u16) -> Option<u16> {
        let pc = usize::from(addr.checked_sub(out.origin)?);
        out.origin
            .checked_add(u16::try_from(self.project(pc)?).ok()?)
    }

    fn deleted(&self, pc: usize) -> bool {
        let n = self.removed.partition_point(|&at| at <= pc);
        (n != 0 && pc - self.removed[n - 1] < 3) || self.shortened.binary_search(&pc).is_ok()
    }

    fn matching_code(&self, plan: &Plan, a: &CodegenOutput, b: &CodegenOutput) -> Option<()> {
        let mut bytes = a.bytes.clone();
        let mut targets = BTreeMap::new();
        for binding in plan.bindings.values() {
            let s = binding.source;
            if s.form != Form::Second {
                bytes[s.pc] = emit::invert_branch_opcode(s.opcode)?;
            }
            targets.insert(s.pc + 1, binding.kept.pc);
        }
        let mut shortened = BTreeMap::new();
        for site in plan.carries.values() {
            let jump = site.jump;
            let opcode = bytes.get_mut(jump.pc)?;
            if *opcode != 0x4c || shortened.insert(jump.pc + 1, jump.dest).is_some() {
                return None;
            }
            *opcode = site.opcode;
        }
        let mut pc = 0;
        bytes.retain(|_| {
            let keep = !self.deleted(pc);
            pc += 1;
            keep
        });
        let mut actual = b.relocations.iter();
        for mut f in a.relocations.iter().copied() {
            let pos = usize::from(f.value_offset);
            if self.deleted(pos) {
                if f.kind != Kind::Word16
                    || self.removed.binary_search(&pos.checked_sub(1)?).is_err()
                {
                    return None;
                }
                continue;
            }
            if let Some(dest) = shortened.remove(&pos) {
                if f.kind != Kind::Word16 || f.addend != 0 || dest != usize::from(f.target_offset) {
                    return None;
                }
                f.kind = Kind::Relative8;
            }
            let target = targets.remove(&pos).unwrap_or(usize::from(f.target_offset));
            if self.deleted(target) {
                return None;
            }
            let at = self.project(pos)?;
            f.value_offset = u16::try_from(at).ok()?;
            f.target_offset = u16::try_from(self.project(target)?).ok()?;
            if actual.next() != Some(&f) {
                return None;
            }
            let value = i32::from(a.origin.checked_add(f.target_offset)?).checked_add(f.addend)?;
            let abs = u16::try_from(value).ok()?;
            let dst = bytes.get_mut(at..at + usize::from(f.kind.width()))?;
            match f.kind {
                Kind::Relative8 => {
                    dst[0] =
                        i8::try_from(value - i32::from(a.origin) - i32::from(f.value_offset) - 1)
                            .ok()? as u8
                }
                Kind::Word16 => dst.copy_from_slice(&abs.to_le_bytes()),
                Kind::Low8 | Kind::Address8 => dst[0] = abs as u8,
                Kind::High8 => dst[0] = (abs >> 8) as u8,
            }
        }
        (targets.is_empty() && shortened.is_empty() && actual.next().is_none() && bytes == b.bytes)
            .then_some(())
    }

    fn matching_map(
        &self,
        program: &MirProgram,
        a: &CodegenOutput,
        b: &CodegenOutput,
    ) -> Option<()> {
        let mut map = a.map.clone();
        let slide = |v: &mut u16| {
            *v = self.address(a, *v)?;
            Some(())
        };
        slide(&mut map.run_address)?;
        for r in &mut map.routine_addresses {
            slide(&mut r.address)?
        }
        for r in &mut map.routine_ranges {
            slide(&mut r.start)?;
            slide(&mut r.end)?
        }
        for r in &mut map.source_ranges {
            slide(&mut r.start)?;
            slide(&mut r.end)?
        }
        for m in &mut map.machine_blocks {
            slide(&mut m.address)?
        }
        for r in &mut map.skipped_ranges {
            slide(&mut r.start)?
        }
        // Fixed addresses may coincide numerically with the deferred region.
        // Storage identity is independently checked by matches_after_code_resize.
        for (old, new) in map.storage_symbols.iter_mut().zip(&b.map.storage_symbols) {
            if old.address != new.address {
                slide(&mut old.address)?
            }
        }
        map.runtime_bindings =
            crate::mir6502::runtime_bindings(program, &map.routine_addresses, map.runtime);
        (b.origin == a.origin
            && map.run_address == b.run_address
            && map.routine_addresses == b.routine_addresses
            && map.skipped_ranges == b.skipped_ranges
            && map == b.map)
            .then_some(())
    }
}

impl Plan {
    pub fn check_image(&self, image: &Executable) -> Result<(), &'static str> {
        if !self.carries.is_empty() {
            // Recover the evidence in the new layout, including the actual
            // polarity, sole entry, and both destinations. PCs may have moved.
            let linked = Inventory::inspect(image, None, Scan::Shortened).ok_or("carry-layout")?;
            for (&owner, site) in &self.carries {
                let Some(actual) = linked.carries.iter().find(|c| {
                    c.jump.edge.owner == owner
                        && c.jump.edge == site.jump.edge
                        && c.guard == site.guard
                        && c.exit == site.exit
                        && c.opcode == site.opcode
                }) else {
                    return Err("carry-binding");
                };
                if self.same_page_only
                    && branch_crosses_page(image.output.origin, actual.jump.pc, actual.jump.dest)
                {
                    return Err("carry-page");
                }
            }
        }
        if self.bindings.is_empty() {
            return Ok(());
        }
        let layout = image.layout.as_ref().ok_or("missing-layout")?;
        let index = TransferIndex::new(image).ok_or("overlapping-fixups")?;
        let blocks: BTreeMap<_, _> = layout
            .blocks
            .iter()
            .zip(&layout.terminators)
            .map(|((r, b, span), term)| ((*r, *b), (span, *term)))
            .collect();
        for (&owner, binding) in &self.bindings {
            let &(span, Some(pc)) = blocks.get(&owner).ok_or("missing-source")? else {
                return Err("missing-branch");
            };
            let s = binding.source;
            let single = s.form == Form::Single;
            let dest = blocks
                .get(&(owner.0, s.jump.edge.to))
                .ok_or("missing-destination")?
                .0
                .start;
            let opcode = if s.form == Form::Second {
                s.opcode
            } else {
                emit::invert_branch_opcode(s.opcode).ok_or("branch-polarity")?
            };
            let &(kept, Some(term)) = blocks.get(&binding.kept.edge.owner).ok_or("missing-jump")?
            else {
                return Err("missing-jump");
            };
            let offset = if binding.kept.unconditional {
                0
            } else if kept.end == term + 8 && index.word(term + 5, 0x4c, dest) {
                5
            } else {
                2
            };
            let target = term + offset;
            if target + 3 > kept.end
                || !index.word(target, 0x4c, dest)
                || span.end != pc + if single { 2 } else { 5 }
                || !index.relative(pc, opcode, target)
                || i8::try_from(dest as isize - pc as isize - 2).is_ok()
            {
                return Err("branch-destination");
            }
            let routine = image
                .program
                .routines
                .iter()
                .find(|r| r.id == owner.0)
                .ok_or("missing-routine")?;
            let block = routine
                .blocks
                .iter()
                .find(|b| b.id == owner.1)
                .ok_or("missing-source")?;
            let MirTerminator::Branch {
                cond,
                then_edge,
                else_edge,
            } = &block.terminator
            else {
                return Err("missing-condition");
            };
            let yes = emit::branch_cond_opcode(cond).ok_or("invalid-condition")? == opcode;
            let (edge, other) = if yes {
                (then_edge, else_edge)
            } else {
                (else_edge, then_edge)
            };
            let other_pc = blocks
                .get(&(owner.0, other.target))
                .ok_or("missing-successor")?
                .0
                .start;
            if edge.target != s.jump.edge.to
                || if single {
                    span.end != other_pc
                } else {
                    !index.word(pc + 2, 0x4c, other_pc)
                }
            {
                return Err("wrong-successor");
            }
        }
        Ok(())
    }

    pub(super) fn realized(
        &self,
        before: &Executable,
        after: &Executable,
    ) -> Result<(), &'static str> {
        let a = &before.output;
        let b = &after.output;
        let old = before.layout.as_ref().ok_or("missing-control")?;
        let new = after.layout.as_ref().ok_or("missing-layout")?;
        if format_load_file(b).len() >= format_load_file(a).len() {
            return Err("load-file-size");
        }
        if !matches!((old.occupied_end,new.occupied_end),(Some(x),Some(y)) if y<=x) {
            return Err("occupied-end");
        }
        if before.program != after.program
            || !old.storage.matches_after_code_resize(
                &new.storage,
                a.origin,
                a.bytes.len(),
                b.bytes.len(),
            )
        {
            return Err("changed-storage");
        }
        let mut cuts = Cuts {
            removed: self.bindings.values().map(|b| b.source.jump.pc).collect(),
            shortened: self.carries.values().map(|s| s.jump.pc + 2).collect(),
        };
        cuts.removed.sort_unstable();
        cuts.shortened.sort_unstable();
        cuts.matching_code(self, a, b).ok_or("bytes-or-fixups")?;
        cuts.matching_map(&before.program, a, b).ok_or("map")?;
        self.check_image(after)
    }
}
