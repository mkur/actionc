// Only compiled into the disposable measurement checkout. Compare inputs
// by Rust equality in an untimed run. Never modify a compiler decision.
use super::analysis::{
    cfg::MirCfg, known_callees::MirKnownCalleeSummaries, machine_values::MirMachineMemoryMap,
};
use super::ir::{MirProgram, MirRoutine, RoutineId};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::panic::Location;

#[derive(Default)]
struct Inputs {
    programs: Vec<MirProgram>,
    routines: BTreeMap<RoutineId, Vec<MirRoutine>>,
    graphs: Vec<MirCfg>,
    summaries: Vec<MirKnownCalleeSummaries>,
    maps: Vec<MirMachineMemoryMap>,
}

thread_local! {
    static OUTPUT: RefCell<Option<(File, Inputs)>> = RefCell::new(
        std::env::var_os("ACTIONC_AUDIT_INPUTS")
            .map(|path| (File::create(path).unwrap(), Inputs::default()))
    );
}

fn index<T: Clone + Eq>(pool: &mut Vec<T>, input: &T) -> usize {
    if let Some(i) = pool.iter().rposition(|old| old == input) {
        i
    } else {
        pool.push(input.clone());
        pool.len() - 1
    }
}

impl Inputs {
    fn version(&mut self, r: &MirRoutine) -> String {
        let v = index(self.routines.entry(r.id).or_default(), r);
        format!("{}.{}", r.id.0, v)
    }
}

#[track_caller]
pub(super) fn program(event: usize, program: &MirProgram, mode: std::fmt::Arguments<'_>) {
    let caller = Location::caller();
    OUTPUT.with_borrow_mut(|out| {
        if let Some((file, inputs)) = out {
            let id = index(&mut inputs.programs, program);
            write!(
                file,
                "{event},{mode},{}:{},{id},",
                caller.file(),
                caller.line()
            )
            .unwrap();
            for r in &program.routines {
                write!(file, "{} ", inputs.version(r)).unwrap();
            }
            writeln!(file).unwrap();
        }
    });
}

#[track_caller]
pub(super) fn routine(
    event: usize,
    r: &MirRoutine,
    graph: &MirCfg,
    machine: Option<(&MirKnownCalleeSummaries, &MirMachineMemoryMap)>,
) {
    let caller = Location::caller();
    OUTPUT.with_borrow_mut(|out| {
        if let Some((file, inputs)) = out {
            let body = inputs.version(r);
            let graph = index(&mut inputs.graphs, graph);
            let mut key = format!("{body}/{graph}");
            if let Some((summaries, map)) = machine {
                let facts = index(&mut inputs.summaries, summaries);
                let layout = index(&mut inputs.maps, map);
                key.push_str(&format!("/{facts}/{layout}"));
            }
            writeln!(
                file,
                "{event},local,{}:{},{key},{body}",
                caller.file(),
                caller.line()
            )
            .unwrap();
        }
    });
}
