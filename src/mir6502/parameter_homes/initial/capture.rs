//! A planned wide frame is a condition on the compiled entry. Never use
//! these expectations as the implementation's actual effects at a call.
use super::*;
use mir::runtime_contracts::{CaptureSummary, sargs_capture};

#[derive(Debug)]
pub(super) struct Bound {
    first: crate::nir::ParamId,
    expected: CaptureSummary,
}

impl Bound {
    pub(super) fn bind(r: &MirRoutine, mut expected: CaptureSummary) -> Option<Self> {
        let MirMem::Param {
            id: first,
            offset: 0,
        } = *expected.definitions.first()?
        else {
            return None;
        };
        if !r.frame.sargs_layout_valid() {
            return None;
        }
        if r.frame.parameter_homes.is_some() {
            for cell in &mut expected.definitions {
                let MirParamLane::ZeroPage(slot) = r.frame.object_lane(cell, 0)? else {
                    return None;
                };
                *cell = MirMem::FixedZeroPage(slot);
            }
        }
        Some(Self { first, expected })
    }

    fn matches(&self, image: &MirProgram, r: &MirRoutine, generic: bool) -> bool {
        let Some(
            op @ MirOp::SArgsCapture {
                first_param,
                generated,
                ..
            },
        ) = r.blocks.first().and_then(|b| b.ops.first())
        else {
            return false;
        };
        if *first_param != self.first || (generic && generated.is_some()) {
            return false;
        }
        let Some(actual) = sargs_capture(image, r, op) else {
            return false;
        };
        if generated.is_none() {
            return actual == self.expected;
        }
        // The late selector validates its own recipe. It may remove scratch
        // writes, but it cannot add any or change a single parameter lane.
        actual.inputs == self.expected.inputs
            && actual.definitions == self.expected.definitions
            && actual
                .scratch
                .iter()
                .all(|cell| self.expected.scratch.contains(cell))
    }
}

/// Check the installed prologue against the original frame, including
/// unused destinations. Publication never assumes an entry will be inserted.
pub(in crate::mir6502::parameter_homes) fn matches_pending(
    p: &MirProgram, r: &MirRoutine, expected: &CaptureSummary,
) -> bool {
    let Some(bound) = Bound::bind(r, expected.clone()) else { return false };
    let Some(op @ MirOp::SArgsCapture { first_param, .. }) =
        r.blocks.first().and_then(|b| b.ops.first()) else { return false };
    let pending = mir::runtime_contracts::Pending { capture: true, ..Default::default() };
    *first_param == bound.first
        && r.blocks.iter().flat_map(|b| &b.ops)
            .filter(|op| matches!(op, MirOp::SArgsCapture { .. })).count() == 1
        && pending.capture(p, r, op).as_ref() == Some(&bound.expected)
}

impl ordered::Assignment {
    pub(super) fn check_captures(
        &self,
        image: &MirProgram,
        generic: bool,
    ) -> Result<(), Vec<MirDiagnostic>> {
        for (id, bound) in &self.captures {
            let Some(r) = image.routines.iter().find(|r| r.id == *id) else {
                return Err(vec![MirDiagnostic::routine(
                    "<zero-page>",
                    "missing planned capture routine",
                )]);
            };
            if !bound.matches(image, r, generic) {
                return Err(vec![MirDiagnostic::routine(
                    &r.name,
                    "SArgs entry disagrees with planned frame",
                )]);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_callee_first_check_resolved_capture() {
    let source = mir::selection::transaction_tests::source(
        "BYTE output=$680 PROC Wide(BYTE a CARD b BYTE c,d) output=a+c+d RETURN
         PROC Main() Wide(1,2,3,4) RETURN",
    );
    let input = mir::lower_program(&source).unwrap();
    let plan = mir::runtime_contracts::planned_sargs_capture(&input, &input.routines[0]).unwrap();
    let mut image = mir::materialize_program_with_origin_and_runtime(
        input,
        &Default::default(),
        0x3000,
        crate::runtime::Runtime::Standalone,
    )
    .unwrap();
    let entry = &mut image.routines[0];
    let mut next = 0xe0;
    let bindings = entry
        .frame
        .params
        .iter()
        .map(|slot| {
            let MirStorageBase::Param(param) = slot.base else {
                panic!()
            };
            let home = MirParamHome::ZeroPage(MirFixedZpSlot(next));
            next += slot.storage_size as u8;
            MirParamBinding { param, home }
        })
        .collect();
    install_bindings(entry, bindings);
    let mut bound = Bound::bind(entry, plan).unwrap();
    let valid = |b: &Bound, p: &MirProgram| b.matches(p, &p.routines[0], true);
    assert!(valid(&bound, &image));
    mir::verify_program(&image, MirPhase::PreEmission).unwrap();
    for change in 0..6 {
        let mut bad = image.clone();
        let entry = &mut bad.routines[0];
        let ops = &mut entry.blocks[0].ops;
        match change {
            0 => {
                if let MirOp::SArgsCapture { byte_count, .. } = &mut ops[0] {
                    *byte_count += 1;
                }
            }
            1 => {
                entry.frame.parameter_homes.as_mut().unwrap()[1].home =
                    MirParamHome::ZeroPage(MirFixedZpSlot(0xeb))
            }
            2 => {
                bad.runtime_helpers
                    .iter_mut()
                    .find(|h| h.helper == MirRuntimeHelper::SArgs)
                    .unwrap()
                    .binding = None
            }
            3 => {
                ops.remove(0);
            }
            4 => {
                ops.insert(0, ops[0].clone());
                assert!(mir::verify_program(&bad, MirPhase::PreEmission).is_err());
                continue;
            }
            _ => {
                if let MirOp::SArgsCapture { effects, .. } = &mut ops[0] {
                    effects.memory_writes = MirMemoryEffect::None;
                }
            }
        }
        assert!(!valid(&bound, &bad), "case {change}");
    }
    bound.expected.scratch.pop();
    assert!(!valid(&bound, &image));
}
