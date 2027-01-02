//! Exact reuse at one boundary. No helper inventory, checkpoint, validation
//! result or trace capability belongs to a retained routine.
use super::{MaterializeLayout, MirPeepholeStats, lower_prefix};
use crate::mir6502::{
    Mir6502Config, MirDiagnostic, MirOp, MirRoutine, RoutineId,
    analysis::boolean_returns::PrivateInputs, trace::Trace,
};
use crate::runtime::Runtime;
use std::{collections::BTreeMap, rc::Rc};

pub(in crate::mir6502) type Seed = Option<Rc<Batch>>;

struct Entry {
    input: MirRoutine,
    output: MirRoutine,
    stats: MirPeepholeStats,
}

pub(in crate::mir6502) struct Batch {
    runtime: Runtime,
    config: Mir6502Config,
    layout: MaterializeLayout,
    private: Option<PrivateInputs>,
    routines: BTreeMap<RoutineId, Rc<Entry>>,
}

impl std::fmt::Debug for Batch {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Batch")
            .field("count", &self.routines.len())
            .finish()
    }
}

impl Batch {
    fn mismatch(
        &self,
        runtime: Runtime,
        config: &Mir6502Config,
        layout: &MaterializeLayout,
        private: Option<&PrivateInputs>,
    ) -> Option<&'static str> {
        if self.runtime != runtime {
            Some("prefix_miss_runtime")
        } else if self.config.optimization_goal != config.optimization_goal {
            Some("prefix_miss_goal")
        } else if self.config != *config {
            Some("prefix_miss_settings")
        } else if self.layout != *layout {
            Some("prefix_miss_layout")
        } else if self.private.as_ref() != private {
            Some("prefix_miss_private")
        } else {
            None
        }
    }
}

/// One fresh destination per evaluation. Failed evaluations never publish it.
/// Continuations can read the winning seed without retaining a second history.
#[derive(Default)]
pub(in crate::mir6502) struct Trial {
    source: Seed,
    runtime: Option<Runtime>,
    retain: bool,
    result: Option<Batch>,
    miss: Option<&'static str>,
    #[cfg(test)]
    pub check_hits: bool,
}

impl Trial {
    pub(in crate::mir6502) fn new(runtime: Runtime, source: Seed, retain: bool) -> Self {
        Self {
            source,
            runtime: Some(runtime),
            retain,
            ..Self::default()
        }
    }

    pub(in crate::mir6502) fn finish(self) -> Seed {
        self.result.map(Rc::new)
    }

    pub(super) fn begin(
        &mut self,
        config: &Mir6502Config,
        layout: &MaterializeLayout,
        private: Option<&PrivateInputs>,
        trace: &Trace,
    ) {
        let Some(runtime) = self.runtime else { return };
        let start = timer(trace);
        self.miss = match &self.source {
            None => Some("prefix_miss_cold"),
            Some(batch) => batch.mismatch(runtime, config, layout, private),
        };
        if self.retain {
            self.result = Some(Batch {
                runtime,
                config: config.clone(),
                layout: layout.detached(),
                private: private.cloned(),
                routines: BTreeMap::new(),
            });
        }
        elapsed(trace, "prefix_context_ns", start);
    }

    pub(super) fn has_seed(&self) -> bool {
        self.source.is_some()
    }

    pub(super) fn lower(
        &mut self,
        routine: &mut MirRoutine,
        layout: &MaterializeLayout,
        config: &Mir6502Config,
        private: Option<&PrivateInputs>,
        stats: &mut MirPeepholeStats,
    ) -> Result<(), Vec<MirDiagnostic>> {
        let trace = &stats.trace;
        trace.count("prefix_requests", 1);
        let mut local = MirPeepholeStats::with_trace(trace);
        let active = self.source.is_some() || self.result.is_some();
        let eligible = active
            && !routine.frame.contains_source_asm
            && routine.frame.block_reviews.is_empty()
            && !routine
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(op, MirOp::MachineBlock { .. }));
        if !eligible {
            trace.count(
                if active {
                    "prefix_bypass_machine"
                } else {
                    "prefix_bypass_disabled"
                },
                1,
            );
        } else {
            let start = timer(trace);
            let found = self
                .source
                .as_ref()
                .and_then(|b| b.routines.get(&routine.id));
            let miss = self.miss.or_else(|| match found {
                None => Some("prefix_miss_id"),
                Some(entry) if entry.input != *routine => Some("prefix_miss_routine"),
                _ => None,
            });
            elapsed(trace, "prefix_compare_ns", start);
            if let Some(reason) = miss {
                trace.count(reason, 1);
            } else if let Some(entry) = found {
                trace.work("prefix_hits");
                #[cfg(test)]
                if self.check_hits {
                    let mut check = routine.clone();
                    let mut expected = MirPeepholeStats::default();
                    lower_prefix(
                        &mut check,
                        &layout.detached(),
                        config,
                        private,
                        &mut expected,
                    )?;
                    assert_eq!(check, entry.output);
                    assert!(expected.same_records(&entry.stats));
                }
                let start = timer(trace);
                *routine = entry.output.clone();
                local = entry.stats.clone();
                if let Some(dest) = &mut self.result {
                    dest.routines.insert(routine.id, entry.clone());
                }
                elapsed(trace, "prefix_copy_ns", start);
                stats.merge(local);
                return Ok(());
            }
        }
        let start = timer(trace);
        let input = (eligible && self.result.is_some()).then(|| routine.clone());
        elapsed(trace, "prefix_copy_ns", start);
        trace.work("prefix_executions");
        let start = timer(trace);
        lower_prefix(routine, layout, config, private, &mut local)?;
        elapsed(trace, "prefix_execution_ns", start);
        if let (Some(input), Some(dest)) = (input, &mut self.result) {
            let start = timer(trace);
            local.trace = Trace::disabled();
            if trace.counting() {
                trace.count("prefix_retained_bytes_min", bytes(&input) + bytes(routine));
            }
            dest.routines.insert(
                routine.id,
                Rc::new(Entry {
                    input,
                    output: routine.clone(),
                    stats: local.clone(),
                }),
            );
            elapsed(trace, "prefix_copy_ns", start);
        }
        stats.merge(local);
        Ok(())
    }
}

// Lower bound for newly retained storage. Excludes nested operands, reports,
// map nodes and allocation overhead. Peak RSS is measured independently.
fn bytes(r: &MirRoutine) -> usize {
    use std::mem::size_of_val;
    size_of_val(r)
        + size_of_val(r.blocks.as_slice())
        + size_of_val(r.temps.as_slice())
        + r.blocks
            .iter()
            .map(|b| size_of_val(b.ops.as_slice()))
            .sum::<usize>()
}

// Private qualification builds only. Ordinary traces must be deterministic.
const PROFILE: bool = false;
fn timer(trace: &Trace) -> Option<std::time::Instant> {
    (PROFILE && trace.counting()).then(std::time::Instant::now)
}
fn elapsed(trace: &Trace, counter: &'static str, start: Option<std::time::Instant>) {
    if let Some(start) = start {
        trace.count(counter, start.elapsed().as_nanos() as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{lexer, mir6502, nir, parser, semantic};
    use std::cell::RefCell;

    fn program() -> mir6502::MirProgram {
        let source =
            "BYTE i,o BYTE FUNC Flag(BYTE x) RETURN(x=3 OR x=9) PROC Main() o=Flag(i) RETURN";
        let ast = parser::parse(&lexer::tokenize(source).unwrap()).unwrap();
        let sem =
            semantic::analyze_with_options(&ast, semantic::SemanticOptions::modern()).unwrap();
        let nir = nir::lower_program(&semantic::ir::lower_program(&ast, &sem));
        mir6502::lower_program(&nir::optimize_program(&nir).unwrap()).unwrap()
    }

    #[test]
    fn exact_siblings_have_private_outputs_and_recomputed_records() {
        let p = program();
        let layout = MaterializeLayout::new(&p, 0x3000);
        let config = Mir6502Config::optimized();
        let counts = Rc::new(RefCell::new(BTreeMap::new()));
        let trace = Trace::with_counts(counts.clone());
        let run = |seed: Seed, mut input: mir6502::MirProgram| {
            let mut t = Trial::new(Runtime::Standalone, seed, true);
            t.check_hits = true;
            t.begin(&config, &layout, None, &trace);
            let mut stats = MirPeepholeStats::with_trace(&trace);
            for r in &mut input.routines {
                t.lower(r, &layout, &config, None, &mut stats).unwrap();
            }
            (t.finish(), input, stats)
        };
        let (original, output, stats) = run(None, p.clone());
        let mut edited = p.clone();
        edited.routines[0].frame.contains_source_asm = true;
        let (_, mut rejected, _) = run(original.clone(), edited);
        rejected.routines.clear();
        let (_, kept, reports) = run(original.clone(), p.clone());
        assert_eq!(kept, output);
        assert!(stats.same_records(&reports));
        let n = p.routines.len();
        assert!(n >= 2);
        assert_eq!(counts.borrow()["prefix_hits"], 2 * n - 1);
        assert_eq!(counts.borrow()["prefix_bypass_machine"], 1);
        let mut changed = p.clone();
        changed.routines[0].frame.abi_inputs_only_review = Some(1);
        run(original.clone(), changed);
        assert_eq!(counts.borrow()["prefix_miss_routine"], 1);
        let mut edited = p.clone();
        let owner = edited
            .routines
            .iter()
            .position(|r| !r.frame.params.is_empty())
            .unwrap();
        let frame = &mut edited.routines[owner].frame;
        let mir6502::MirStorageBase::Param(id) = frame.params[0].base else {
            panic!()
        };
        frame.parameter_homes = Some(vec![mir6502::MirParamBinding {
            param: id,
            home: mir6502::MirParamHome::ZeroPage(mir6502::MirFixedZpSlot(0x84)),
        }]);
        let moved = MaterializeLayout::new(&edited, 0x3000);
        let mut descriptor = p.clone();
        descriptor.routines[owner].frame.params[0].init =
            Some(mir6502::ir::MirStorageInit::Descriptor {
                backing: mir6502::ir::MirStorageBacking {
                    image: Default::default(),
                    zero_fill: 1,
                    section: String::new(),
                },
                descriptor_size: 2,
                size_word: None,
                mutable: true,
                section: String::new(),
            });
        let descriptor = MaterializeLayout::new(&descriptor, 0x3000);
        let batch = original.unwrap();
        for changed in [&moved, &descriptor] {
            assert_eq!(
                batch.mismatch(Runtime::Standalone, &config, changed, None),
                Some("prefix_miss_layout")
            );
        }
        let mut edited = p.clone();
        edited.routines[owner].blocks[0].ops.clear();
        assert_ne!(
            batch.routines[&edited.routines[owner].id].input,
            edited.routines[owner]
        );
        let mut unretained = Trial::new(Runtime::Standalone, Some(batch.clone()), false);
        unretained.begin(&config, &layout, None, &trace);
        let mut stats = MirPeepholeStats::with_trace(&trace);
        let mut unrelated = p.routines[owner].clone();
        unretained
            .lower(&mut unrelated, &layout, &config, None, &mut stats)
            .unwrap();
        assert_eq!(unrelated, output.routines[owner]);
        assert!(unretained.finish().is_none());
        assert!(
            batch
                .mismatch(Runtime::Standalone, &config, &layout, None)
                .is_none()
        );
        assert_eq!(
            batch.mismatch(Runtime::ActionCart, &config, &layout, None),
            Some("prefix_miss_runtime")
        );
        assert_eq!(
            batch.mismatch(
                Runtime::Standalone,
                &config,
                &MaterializeLayout::new(&p, 0x3100),
                None
            ),
            Some("prefix_miss_layout")
        );
        let mut settings = config.clone();
        settings.enable_boolean_returns = !config.enable_boolean_returns;
        assert_eq!(
            batch.mismatch(Runtime::Standalone, &settings, &layout, None),
            Some("prefix_miss_settings")
        );
        settings.optimization_goal = crate::compiler::OptimizationGoal::Size;
        assert_eq!(
            batch.mismatch(Runtime::Standalone, &settings, &layout, None),
            Some("prefix_miss_goal")
        );
        let private = crate::mir6502::analysis::boolean_returns::private_inputs(&p);
        assert_eq!(
            batch.mismatch(Runtime::Standalone, &config, &layout, Some(&private)),
            Some("prefix_miss_private")
        );
    }

    #[atari_test::case]
    fn unchanged_routine_cannot_reuse_changed_boolean_input_facts() {
        use mir6502::{
            analysis::boolean_returns::{private_inputs, tests::bindings},
            ir::*,
        };
        let p = bindings();
        let config = Mir6502Config::optimized();
        let run = |seed: Seed, p: &MirProgram| {
            let layout = MaterializeLayout::new(p, 0x3000);
            let inputs = private_inputs(p);
            let mut t = Trial::new(Runtime::Standalone, seed, true);
            t.begin(&config, &layout, Some(&inputs), &Trace::disabled());
            let mut r = p.routines[0].clone();
            let mut stats = MirPeepholeStats::default();
            t.lower(&mut r, &layout, &config, Some(&inputs), &mut stats)
                .unwrap();
            (t.finish(), r, stats)
        };
        let (original, _, _) = run(None, &p);
        let mut exposed = p.clone();
        let owner = &p.routines[0];
        let MirStorageBase::Local(id) = owner.frame.locals[0].base else {
            panic!()
        };
        exposed.statics.push(MirStatic {
            id: nir::SymbolId(900),
            name: "address".into(),
            ty: String::new(),
            display: String::new(),
            alignment: 1,
            mutable: false,
            section: String::new(),
            image: MirDataImage {
                bytes: vec![0, 0],
                relocations: vec![MirDataRelocation {
                    offset: 0,
                    kind: MirDataRelocationKind::Word16,
                    addend: 0,
                    target: MirDataRelocationTarget::Local {
                        routine: owner.id,
                        id,
                    },
                    span: crate::source::Span { start: 0, end: 0 },
                }],
            },
        });
        let mut absolute = p.clone();
        absolute.globals[0].backing = MirGlobalBacking::Absolute(0x700);
        for edited in [exposed, absolute] {
            let batch = original.as_ref().unwrap();
            assert_eq!(
                batch.mismatch(
                    Runtime::Standalone,
                    &config,
                    &batch.layout,
                    Some(&private_inputs(&edited))
                ),
                Some("prefix_miss_private")
            );
            let (_, actual, stats) = run(original.clone(), &edited);
            let (_, fresh, expected) = run(None, &edited);
            assert_eq!(actual, fresh);
            assert!(stats.same_records(&expected));
        }
    }
}
