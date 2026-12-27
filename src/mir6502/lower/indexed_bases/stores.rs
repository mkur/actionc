//! Permission belongs to the access, independent of how its RHS is computed.
use super::{rows::memory, *};
use crate::mir6502::ir::{MirBlockId, MirIndirectByteStore};

mod globals;

pub(super) fn collect(
    p: &NirProgram,
    mir: &MirProgram,
    aliases: &std::cell::LazyCell<
        Option<BTreeSet<(RoutineId, LocalId)>>,
        impl FnOnce() -> Option<BTreeSet<(RoutineId, LocalId)>>,
    >,
) -> Vec<(usize, MirIndirectByteStore)> {
    let mut facts = Vec::new();
    for (ri, r) in p.routines.iter().enumerate() {
        for (bi, b) in r.blocks.iter().enumerate() {
            // The late pass reconnects by block identity and both direct
            // producers. Never guess which of two indexed writes survived.
            let mut writes = b.ops.iter().enumerate().filter(|(_, op)| {
                matches!(op,
                NirOp::Store{place,..}|NirOp::VolatileStore{place,..}
                if matches!(place.kind,NirPlaceKind::Index{..}))
            });
            let Some((original_op, NirOp::Store { place, ty, .. })) = writes.next() else {
                continue;
            };
            if writes.next().is_some() || ty.width != Some(ByteSize::ONE) {
                continue;
            }
            let NirPlaceKind::Index {
                base_addr: NirValue::Temp { id: base_def, .. },
                index: NirValue::Temp { id: index_def, ty },
                ..
            } = &place.kind
            else {
                continue;
            };
            if !matches!(
                ty.kind,
                NirTypeKind::Integer(NirIntegerType {
                    bits: 8,
                    signed: false,
                    ..
                })
            ) {
                continue;
            }
            let Some(base) = indexed_cell(r, place) else {
                continue;
            };
            let Some(NirOp::Load { place, .. }) = definition(r, *index_def) else {
                continue;
            };
            let Some(index) = direct_storage_id(place) else {
                continue;
            };
            let Some(aliases) = aliases.as_ref() else {
                continue;
            };
            let pages = match base {
                NirStorageId::Global(id) => globals::reaching(p, mir, r, id, *base_def),
                _ => origins(p, r, base, aliases)
                    .and_then(|(pages, exposed)| (!exposed).then_some(pages)),
            };
            let Some(pages) = pages else { continue };
            facts.push((
                ri,
                MirIndirectByteStore {
                    owner: crate::mir6502::RoutineId(r.id.0),
                    block: MirBlockId(bi as u32),
                    original_op,
                    base_def: *base_def,
                    index_def: *index_def,
                    base: memory(base),
                    index: memory(index),
                    pages,
                },
            ));
        }
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;
    fn facts(source: &str) -> Vec<MirIndirectByteStore> {
        let tokens = crate::lexer::tokenize(source).unwrap();
        let ast = crate::parser::parse(&tokens).unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        let raw = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
        let p = crate::mir6502::lower_program(&raw).unwrap();
        p.routines
            .into_iter()
            .flat_map(|r| r.frame.indirect_byte_stores)
            .collect()
    }
    #[test]
    fn indirect_stores_require_unsigned_unique_destinations() {
        for (ty, body, n) in [
            ("BYTE", "p(i)=v", 1),
            ("CARD", "p(i)=v", 0),
            ("BYTE", "p(i)=v p(i)=i", 0),
        ] {
            let stores = facts(&format!(
                "PROC Write(BYTE ARRAY p {ty} i BYTE v)\n{body}\nRETURN\nPROC Main()\nBYTE ARRAY buf(32)\nWrite(buf,1,2)\nRETURN"
            ));
            assert_eq!(stores.len(), n);
            if n == 1 {
                assert!(stores[0].pages.is_empty());
            }
        }
    }
    #[test]
    fn indirect_stores_keep_restrictions_from_every_caller() {
        let stores = facts(
            "BYTE i,v\nPROC Write(BYTE ARRAY p)\np(i)=v\nRETURN\nPROC Main()\nWrite($6000)\nWrite($D000)\nRETURN",
        );
        assert_eq!(stores[0].pages, [0x6000, 0xd000]);
    }

    #[test]
    fn indirect_stores_follow_only_reaching_global_definitions() {
        for (setup, step, pages) in [
            ("p=$D000 p=$6010", "", vec![0x6000]),
            ("p=$6010", "IF n=4 THEN p=$D000 FI", vec![0x6000, 0xd000]),
            ("p=$6010", "p==+5", vec![]),
            ("p=$6010", "high=$D0", vec![]),
            ("IF n THEN p=$6010 FI", "", vec![]),
        ] {
            let stores = facts(&format!(
                "BYTE i,n,v,high=$E1 BYTE POINTER p=$E0\nPROC Main()\n{setup}\nWHILE n DO p(i)=v {step} n==-1 OD RETURN"
            ));
            if pages.is_empty() {
                assert!(stores.is_empty(), "{setup} {step}: {stores:?}");
            } else {
                assert_eq!(stores[0].pages, pages);
            }
        }
    }

    #[test]
    fn indirect_stores_require_closed_tables_and_guarded_indices() {
        let src = "BYTE n,i,k
            BYTE ARRAY data(256), p
            CARD ARRAY choices
            PROC Choose()
              BYTE ARRAY a(32), b(32)
              CARD ARRAY left(2)=[@a(0) @a(16)], right(2)=[@b(0) @b(16)]
              IF n THEN choices=left ELSE choices=right FI
            RETURN
            PROC Main()
              Choose()
              IF k<2 THEN
                p=choices(k)
                WHILE n DO
                  p(i)=data(i)
                  n==-1
                OD
              FI
            RETURN";
        assert_eq!(facts(src).len(), 1);
        let guarded = src
            .replace(
                "PROC Main()",
                "PROC Init() BYTE once=[0] IF once=0 THEN Choose() once=1 FI RETURN PROC Main()",
            )
            .replace("              Choose()", "              Init()");
        assert_eq!(facts(&guarded).len(), 1);
        assert!(facts(&guarded.replace("once=[0]", "once=[1]")).is_empty());
        assert!(facts(&guarded.replace("Choose() once=1", "once=1 Choose()")).is_empty());
        let with_observer=src.replace("PROC Main()", "CARD saved PROC Take(BYTE x) n=x RETURN PROC Observe(CARD val) Take(val RSH 8) Take(val) RETURN PROC Main()")
            .replace("IF k<2","Observe(choices) IF k<2");
        assert_eq!(facts(&with_observer).len(), 1);
        assert!(facts(&with_observer.replace("Take(val)", "saved=val")).is_empty());
        for (old, new) in [
            ("@b(16)", "$D000"),
            (
                "              Choose()",
                "              IF n THEN Choose() FI",
            ),
            ("k<2", "k<3"),
            ("k<2", "n"),
            ("ELSE choices=right", ""),
            ("choices=right", "choices=$6000"),
            ("choices=right", "choices=right right(0)=$D000"),
            (
                "CARD ARRAY choices",
                "CARD ARRAY choices BYTE alias=choices",
            ),
            ("p=choices(k)", "choices(k)=$D000 p=choices(k)"),
            ("p=choices(k)", "k==+1 p=choices(k)"),
            ("p=choices(k)", "p=choices(k) p==+1"),
        ] {
            assert!(facts(&src.replace(old, new)).is_empty(), "{old} -> {new}");
        }
    }
}
