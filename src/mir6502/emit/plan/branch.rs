use super::*;

/// A taken page crossing is measured from the PC after the operand.
pub(super) fn displacement(pc: usize, target: usize) -> Option<i8> {
    i8::try_from(target as i64 - (pc as i64 + 2)).ok()
}

pub(super) fn branch_cycles(origin: u16, pc: usize, target: usize, taken: bool) -> u8 {
    if !taken {
        return 2;
    }
    let base = usize::from(origin);
    3 + u8::from((base + pc + 2) >> 8 != (base + target) >> 8)
}

fn transfer(r: &MirRoutine, edge: &MirEdge) -> Form {
    if edge_is_pure_return(r, edge) {
        Form::Return
    } else {
        Form::Jump(Label::Block(r.id, edge.target))
    }
}

pub(super) fn transfers(
    region: &Region<'_>,
    next: Option<MirBlockId>,
    pc: usize,
    positions: &MirEmissionMeasurements,
    plan: &MirBranchRelaxationPlan,
) -> Result<Vec<Form>, Unsupported> {
    let r = region.routine;
    let b = region.block;
    let bad = Unsupported::Terminator(Site {
        routine: r.id,
        block: b.id,
        op: None,
    });
    if region.tail {
        return Ok(vec![]);
    }
    let (cond, yes, no) = match &b.terminator {
        MirTerminator::Exit | MirTerminator::Return => return Ok(vec![Form::Return]),
        MirTerminator::Unreachable => return Ok(vec![]),
        MirTerminator::Jump(edge) => {
            return Ok(if Some(edge.target) == next {
                vec![]
            } else {
                vec![transfer(r, edge)]
            });
        }
        MirTerminator::Branch {
            cond,
            then_edge,
            else_edge,
        } => (cond, then_edge, else_edge),
    };
    let fits = |target, at| {
        Some(target) == next
            || plan.contains(r.id, b.id, target)
            || positions
                .block_positions
                .get(&(r.id, target))
                .is_some_and(|&dst| branch_offset_fits(at, dst))
    };
    let y = Label::Block(r.id, yes.target);
    let n = Label::Block(r.id, no.target);
    let skip = Label::Bridge(r.id, b.id);
    let yf = Some(yes.target) == next;
    let nf = Some(no.target) == next;
    let mut forms = Vec::new();
    if let MirCond::AnyFlagTest(tests) = cond {
        let a = branch_flag_opcode(tests[0].clone()).ok_or(bad)?;
        let b = branch_flag_opcode(tests[1].clone()).ok_or(bad)?;
        let inv = invert_branch_opcode(b).ok_or(bad)?;
        let short_yes = fits(yes.target, pc) && fits(yes.target, pc + 2);
        let short_no = fits(no.target, pc + 2);
        if nf && short_yes {
            forms.extend([Form::Branch(a, y), Form::Branch(b, y)]);
        } else if yf && short_no {
            forms.extend([Form::Branch(a, y), Form::Branch(inv, n)]);
        } else if short_yes {
            forms.extend([Form::Branch(a, y), Form::Branch(b, y), transfer(r, no)]);
        } else if short_no {
            forms.extend([
                Form::Branch(a, skip),
                Form::Branch(inv, n),
                Form::Bind(skip),
                transfer(r, yes),
            ]);
        } else {
            forms.extend([
                Form::Branch(a, skip),
                Form::Branch(b, skip),
                transfer(r, no),
                Form::Bind(skip),
                transfer(r, yes),
            ]);
        }
    } else {
        let op = branch_cond_opcode(cond).ok_or(bad)?;
        let inv = inverted_branch_opcode(cond).ok_or(bad)?;
        if fits(yes.target, pc) && (nf || !yf || !fits(no.target, pc)) {
            forms.push(Form::Branch(op, y));
            if !nf {
                forms.push(transfer(r, no));
            }
        } else if fits(no.target, pc) {
            forms.push(Form::Branch(inv, n));
            if !yf {
                forms.push(transfer(r, yes));
            }
        } else {
            forms.extend([
                Form::Branch(inv, skip),
                transfer(r, yes),
                Form::Bind(skip),
                transfer(r, no),
            ]);
        }
    }
    Ok(forms)
}
