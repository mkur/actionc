// Audit only. Append to late_cleanup/direct_parameters/tests.rs in a disposable tree.
#[test]
#[ignore = "four linked SORT images"]
fn audit_caller_captures() {
    use crate::mir6502::{analysis::known_callees::MirAcyclicEntryAnalysis, sargs};
    for (demo, path) in [
        ("DM1", "samples/toolkit/modern/SORT.DM1"),
        ("DM2", "samples/toolkit/modern/SORT.DM2"),
    ] {
        for rt in [Runtime::ActionCart, Runtime::Standalone] {
            let x = super::super::tests::linked_image(path, rt, &Mir6502Config::optimized());
            let p = &x.program;
            let name = |id| {
                p.routines
                    .iter()
                    .find(|r| r.id == id)
                    .unwrap()
                    .name
                    .as_str()
            };
            let addresses = ObjectAddressControl::new(p);
            let alt = alternate_entries(p);
            let numeric = [
                "BAscend", "BDescend", "CAscend", "CDescend", "IAscend", "IDescend",
            ];
            let tag = format!("{demo} {rt:?}");
            let mut edges = 0;
            for r in &p.routines {
                let cfg = MirCfg::from_routine(r).unwrap();
                for b in &r.blocks {
                    for (i, op) in b.ops.iter().enumerate() {
                        let MirOp::Call {
                            target: MirCallTarget::Routine(id),
                            args,
                            ..
                        } = op
                        else {
                            continue;
                        };
                        let callee = p.routines.iter().find(|t| t.id == *id).unwrap();
                        if !numeric.contains(&name(*id)) {
                            continue;
                        }
                        assert_eq!(r.name, "Compare");
                        assert!(!alt.contains(id) && !alt.contains(&r.id));
                        assert!(emit::is_tail_call(r, b) && i + 1 == b.ops.len());
                        abi::canonical_call_lanes(callee, args).unwrap();
                        let (_, captures) = entry::prologue(r, &addresses).unwrap();
                        let facts = RegisterFacts::new(r, &cfg, &x.memory);
                        let mut saved = Vec::new();
                        for c in &captures {
                            if facts.available(
                                c,
                                MirSite::Op {
                                    block: b.id,
                                    op_index: i,
                                },
                            ) {
                                saved.push(format!("{:?}=${:02X}", c.reg, c.slot.0));
                            }
                        }
                        println!("edge {tag} {} {}", name(*id), saved.join(" "));
                        edges += 1;
                    }
                }
            }
            assert_eq!(edges, 6);
            for trial in ["base", "y4", "x6", "both", "y6"] {
                let mut candidate = p.clone();
                let mut edits = entry::Edits::new();
                for r in &p.routines {
                    let Some(k) = numeric.iter().position(|&n| n == r.name) else {
                        continue;
                    };
                    let b = &r.blocks[0];
                    for (i, op) in b.ops.iter().enumerate() {
                        let MirOp::Store {
                            dst: MirAddr::Direct(m @ MirMem::Param { .. }),
                            src: MirValue::Def(MirDef::Reg(reg)),
                            width: MirWidth::Byte,
                        } = op
                        else {
                            continue;
                        };
                        let remove = match (reg, x.memory.address(r.id, m)) {
                            (MirReg::X, Some(0xa1)) => matches!(trial, "x6" | "both"),
                            (MirReg::Y, Some(0xa2)) => {
                                trial == "y6" || (k < 4 && matches!(trial, "y4" | "both"))
                            }
                            _ => false,
                        };
                        if remove {
                            edits.entry((r.id, b.id)).or_default().insert(i);
                        }
                    }
                }
                let count = edits.values().map(BTreeSet::len).sum::<usize>();
                assert_eq!(
                    count,
                    match trial {
                        "base" => 0,
                        "y4" => 4,
                        "both" => 10,
                        _ => 6,
                    }
                );
                entry::erase(&mut candidate, &edits);
                let mut entries = MirAcyclicEntryAnalysis::at_origin(&candidate, 0x3000);
                if trial == "both" {
                    use crate::mir6502::analysis::{
                        effects::MirHomeByte, home_liveness::MirHomeLiveness,
                    };
                    let mut sites = vec![];
                    let mut inputs = BTreeMap::new();
                    for r in &candidate.routines {
                        for b in &r.blocks {
                            for (i, op) in b.ops.iter().enumerate() {
                                let MirOp::Call {
                                    target: MirCallTarget::Routine(id),
                                    ..
                                } = op
                                else {
                                    continue;
                                };
                                if name(*id) == "Compare" {
                                    assert_eq!(r.name, "Partition");
                                    sites.push(MirSite::Op {
                                        block: b.id,
                                        op_index: i,
                                    });
                                }
                                if r.name == "Partition" {
                                    assert!(matches!(name(*id), "Compare" | "Swap"));
                                    inputs.insert(
                                        (b.id, i),
                                        entries
                                            .analyze(*id)
                                            .unwrap()
                                            .observed_zp()
                                            .map(|a| MirHomeByte::FixedZeroPage(MirFixedZpSlot(a)))
                                            .collect(),
                                    );
                                }
                            }
                        }
                    }
                    assert_eq!((sites.len(), inputs.len()), (5, 10));
                    let r = candidate
                        .routines
                        .iter()
                        .find(|r| r.name == "Partition")
                        .unwrap();
                    let cfg = MirCfg::from_routine(r).unwrap();
                    let live = MirHomeLiveness::with_entry_reads(r, &cfg, &inputs);
                    for site in sites {
                        println!(
                            "after {tag} {site:?} live={:?}",
                            [0xa0, 0xa1, 0xa2].map(|a| live
                                .live_after(MirHomeByte::FixedZeroPage(MirFixedZpSlot(a)), site)
                                .unwrap())
                        );
                    }
                }
                let reads = scratch_read_aliases(&candidate, &x.memory, &Trace::disabled());
                let rows = row_reads::RowReads::new(&candidate, &x.memory, &reads);
                println!(
                    "candidate {tag} {trial} private={:?} verified={:?}",
                    [0xa1, 0xa2].map(|a| sargs::private_capture(&rows, a)),
                    PreEmission::new(&candidate, 0x3000)
                        .verify()
                        .err()
                        .map(|e| format!("{e:?}"))
                );
                for r in &candidate.routines {
                    if !(numeric.contains(&r.name.as_str())
                        || [
                            "SAscend",
                            "SDescend",
                            "Compare",
                            "Swap",
                            "Partition",
                            "QuickSort",
                            "BSwap",
                            "CSwap",
                            "ISwap",
                        ]
                        .contains(&r.name.as_str()))
                    {
                        continue;
                    }
                    if let Some(f) = entries.analyze(r.id) {
                        let observed: BTreeSet<_> = f.observed_zp().collect();
                        println!(
                            "entry {tag} {trial} {} fixed={:?} observed={:?} results={:?}",
                            r.name,
                            [0xa1, 0xa2].map(|a| f.inputs.fixed.contains(&a)),
                            [0xa1, 0xa2].map(|a| observed.contains(&a)),
                            f.defined_results
                        );
                    } else {
                        println!(
                            "entry {tag} {trial} {} unavailable {:?}",
                            r.name,
                            entries.failure(r.id)
                        );
                    }
                }
            }
        }
    }
}
