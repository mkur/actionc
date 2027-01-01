use std::collections::{BTreeMap, BTreeSet};

use crate::runtime::Runtime;
use crate::callee6502::sys_cio::CioRoutine;
use crate::callee6502::sys_review::SysReview;
use crate::runtime_bindings::{BindingTarget, binding_key, parse_bindings};
use crate::runtime_source::{RuntimeImage, RuntimeUnit, resolve_runtime_unit};

use super::diagnostics::MirDiagnostic;
use super::ir::{
    MirCallTarget, MirDataImage, MirDataRelocationTarget, MirGlobalInit, MirInlineAsmTarget,
    MirMachineItem, MirOp, MirProgram, MirRoutine, MirRoutineAbi, MirStorageInit, MirValue,
    RoutineId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolvedTarget {
    Absolute(u16),
    Routine(RoutineId),
}

const RESIDENT_MODULE: &str = "ACTION.RUNTIME.RESIDENT";
const RESIDENT_LINK_MODULE: &str = "ACTION_RUNTIME_RESIDENT";

pub(super) fn resolve_interfaces(
    program: &mut MirProgram,
    runtime: Runtime,
    error_vector: super::ir::ErrorVectorContract,
    integer_card_output: bool,
) -> Result<(), Vec<MirDiagnostic>> {
    let external = program
        .routines
        .iter()
        .filter(|routine| routine.abi == MirRoutineAbi::ExternalInterface)
        .map(|routine| (routine.id, routine.name.clone()))
        .collect::<BTreeMap<_, _>>();
    if external.is_empty() {
        return Ok(());
    }

    let referenced = referenced_external_routines(program, &external);
    let bindings = parse_bindings(runtime).map_err(frontend_diagnostics)?;
    let mut resolved = BTreeMap::new();
    let mut sys_reviews = BTreeMap::new();
    let mut integer_cards = BTreeMap::new();

    let interface_signatures = sys_interface_signatures()?;
    let mut external_roots = BTreeMap::<RoutineId, (RuntimeUnit, String)>::new();
    for id in &referenced {
        let name = &external[id];
        let Some(binding) = bindings.get(&binding_key(name)) else {
            return Err(missing_binding(name, runtime));
        };
        if integer_card_output {
            match binding_key(name).as_str() {
                "SYS.PRINTC" => { integer_cards.insert(*id, false); continue; }
                "SYS.PRINTCE" => { integer_cards.insert(*id, true); continue; }
                _ => {}
            }
        }
        match binding {
            BindingTarget::Absolute(address) if runtime == Runtime::ActionCart => {
                resolved.insert(*id, ResolvedTarget::Absolute(*address));
                if let Some(review) = SysReview::for_interface(name).filter(|r| r.matches_cart(*address)) {
                    sys_reviews.insert(*id, review);
                }
            }
            BindingTarget::Absolute(_) => {
                return Err(diagnostic(format!(
                    "standalone binding for external `{name}` is an absolute address"
                )));
            }
            BindingTarget::RuntimeRoutine { unit, routine } => {
                let unit = resolve_runtime_unit(unit).map_err(frontend_diagnostics)?;
                external_roots.insert(*id, (unit, routine.clone()));
            }
        }
    }

    let mut output_dependencies = Vec::new();
    if !integer_cards.is_empty() {
        output_dependencies.push(CioRoutine::Print);
        if integer_cards.values().any(|&end_line| end_line) {
            output_dependencies.push(CioRoutine::PutE);
        }
    }
    let mut output_targets = Vec::new();
    let standalone_output = (runtime == Runtime::Standalone && !output_dependencies.is_empty())
        .then(|| resolve_runtime_unit("SYSIO"))
        .transpose()
        .map_err(frontend_diagnostics)?;
    if runtime == Runtime::ActionCart {
        for dependency in &output_dependencies {
            let address = dependency.address();
            if !dependency.matches_cart(address) {
                return Err(diagnostic(format!("integer CARD output requires reviewed SYS.{}", dependency.name())));
            }
            output_targets.push(MirInlineAsmTarget::Absolute(address));
        }
    }

    if !external_roots.is_empty() || standalone_output.is_some() {
        let mut roots_by_unit = external_roots.values().fold(
            BTreeMap::<RuntimeUnit, BTreeSet<String>>::new(),
            |mut roots, (unit, routine)| {
                roots
                    .entry(unit.clone())
                    .or_default()
                    .insert(routine.clone());
                roots
            },
        );
        if let Some(unit) = &standalone_output {
            roots_by_unit.entry(unit.clone()).or_default()
                .extend(output_dependencies.iter().map(|dep| dep.name().to_owned()));
        }
        let selected_runtime = crate::runtime_source::select_runtime_image(&roots_by_unit)
            .map_err(frontend_diagnostics)?;
        let mut runtime_program = super::standalone::lower_runtime_image(&selected_runtime.image)?;
        let mut implementation_roots = BTreeMap::new();
        for (external_id, (unit, routine)) in &external_roots {
            let interface_name = &external[&external_id];
            validate_semantic_abi(
                interface_name,
                &interface_signatures,
                &selected_runtime.image,
                unit,
                routine,
            )?;
            if let Some(review) = SysReview::for_interface(interface_name)
                .filter(|r| r.matches_linked(&selected_runtime.image, &unit.name, routine))
            {
                sys_reviews.insert(*external_id, review);
            }
            let implementation =
                find_runtime_routine(&runtime_program, RESIDENT_LINK_MODULE, routine)?;
            validate_abi(
                program
                    .routines
                    .iter()
                    .find(|candidate| candidate.id == *external_id)
                    .expect("external routine exists"),
                runtime_program
                    .routines
                    .iter()
                    .find(|candidate| candidate.id == implementation)
                    .expect("runtime routine exists"),
            )?;
            implementation_roots.insert(*external_id, implementation);
        }
        // The reviewed empty labels pass their incoming lanes straight through.
        // Mark both external roots and intermediate labels in the chain.
        let aliases: BTreeSet<_> = implementation_roots.keys()
            .filter_map(|id| sys_reviews.get(id))
            .flat_map(|review| review.linked_abi_only_aliases())
            .collect();
        for name in aliases {
            let id = find_runtime_routine(&runtime_program, RESIDENT_LINK_MODULE, name)?;
            let alias = runtime_program.routines.iter_mut()
                .find(|routine| routine.id == id).expect("runtime routine exists");
            for slot in &mut alias.frame.params {
                if let super::ir::MirStorageBase::Param(id) = slot.base {
                    slot.base = super::ir::MirStorageBase::ParamAbiOnly(id);
                }
            }
        }
        let selected = super::standalone::bind_runtime_selection(
            &runtime_program,
            &selected_runtime.selection,
            RESIDENT_LINK_MODULE,
        )?;
        let rebase = super::standalone::append_runtime_selection(
            program,
            &runtime_program,
            &selected,
            RESIDENT_MODULE,
            RESIDENT_LINK_MODULE,
            &crate::runtime_source::routine_declaration_names(&selected_runtime.image.semir),
        )?;
        super::standalone::append_runtime_helper_requirements(
            program,
            &runtime_program,
            &selected.routines,
        )?;
        for (external_id, implementation) in implementation_roots {
            resolved.insert(
                external_id,
                ResolvedTarget::Routine(rebase[&implementation]),
            );
        }
        if let Some(unit) = standalone_output {
            for dependency in output_dependencies {
                let name = dependency.name();
                if !dependency.matches_linked(&selected_runtime.image, &unit.name, name) {
                    return Err(diagnostic(format!("integer CARD output requires reviewed SYS.{name}")));
                }
                let id = find_runtime_routine(&runtime_program, RESIDENT_LINK_MODULE, name)?;
                output_targets.push(MirInlineAsmTarget::Routine(rebase[&id]));
            }
        }
    }

    if let Some((&sample, _)) = integer_cards.first_key_value() {
        let interface = program.routines.iter().find(|r| r.id == sample).unwrap().clone();
        let mut targets = output_targets.into_iter();
        let (print_card, print_card_eol) = super::card_output::append(
            program, &interface, targets.next().expect("reviewed SYS.Print"), targets.next(),
        );
        for (id, end_line) in integer_cards {
            let entry = if end_line { print_card_eol.expect("linked SYS.PutE") } else { print_card };
            resolved.insert(id, ResolvedTarget::Routine(entry));
            sys_reviews.insert(id, SysReview::IntegerCardOutput { end_line });
        }
    }

    // Preserve declaration identity before references become physical targets.
    // The shared-address Peek/PeekC entries must keep distinct public results.
    let certificates: BTreeMap<_, _> = resolved.iter().map(|(id, target)| {
        let interface = program.routines.iter().find(|r| r.id == *id).unwrap();
        let target = match target {
            ResolvedTarget::Absolute(a) => super::ir::MirRuntimeHelperTarget::KnownAbsolute(*a),
            ResolvedTarget::Routine(id) => super::ir::MirRuntimeHelperTarget::Routine(*id),
        };
        (*id, super::runtime_contracts::library::bind(program, interface, target, runtime, error_vector, sys_reviews.get(id).copied()))
    }).collect();
    for op in program.routines.iter_mut().flat_map(|r| &mut r.blocks).flat_map(|b| &mut b.ops) {
        if let MirOp::Call { target: MirCallTarget::Routine(id), abi, .. } = op
            && let Some(binding) = certificates.get(id) {
            abi.library = Some(binding.clone());
        }
    }
    rewrite_external_references(program, &resolved, &external)?;
    program
        .routines
        .retain(|routine| routine.abi != MirRoutineAbi::ExternalInterface);
    Ok(())
}

fn sys_interface_signatures()
-> Result<BTreeMap<String, crate::semantic::ir::SemRoutineSignature>, Vec<MirDiagnostic>> {
    let program =
        crate::runtime_source::compile_embedded_module("sys.act").map_err(frontend_diagnostics)?;
    Ok(program
        .modules
        .iter()
        .flat_map(|module| &module.items)
        .filter_map(|item| match item {
            crate::semantic::ir::SemItem::Routine(routine) if routine.is_external => Some((
                binding_key(&routine.symbol.qualified_name),
                routine.signature.clone(),
            )),
            _ => None,
        })
        .collect())
}

fn validate_semantic_abi(
    interface_name: &str,
    interfaces: &BTreeMap<String, crate::semantic::ir::SemRoutineSignature>,
    runtime: &RuntimeImage,
    unit: &RuntimeUnit,
    expected: &str,
) -> Result<(), Vec<MirDiagnostic>> {
    let Some(interface) = interfaces.get(&binding_key(interface_name)) else {
        return Err(diagnostic(format!(
            "authoritative SYS interface has no external `{interface_name}`"
        )));
    };
    let implementation_unit = runtime.routine_units.get(&expected.to_ascii_uppercase());
    if implementation_unit != Some(unit) {
        return Err(diagnostic(format!(
            "embedded {} has no implementation routine `{expected}`",
            unit.name
        )));
    }
    let implementation = runtime
        .semir
        .modules
        .iter()
        .flat_map(|module| &module.items)
        .find_map(|item| match item {
            crate::semantic::ir::SemItem::Routine(routine)
                if routine
                    .symbol
                    .qualified_name
                    .rsplit('.')
                    .next()
                    .is_some_and(|name| name.eq_ignore_ascii_case(expected)) =>
            {
                Some(routine)
            }
            _ => None,
        });
    let Some(implementation) = implementation else {
        return Err(diagnostic(format!(
            "embedded {} has no implementation routine `{expected}`",
            unit.name
        )));
    };
    if interface != &implementation.signature {
        return Err(diagnostic(format!(
            "ABI mismatch between external `{interface_name}` and runtime implementation `{}.{expected}`",
            unit.name
        )));
    }
    Ok(())
}

fn find_runtime_routine(
    runtime: &MirProgram,
    link_module: &str,
    expected: &str,
) -> Result<RoutineId, Vec<MirDiagnostic>> {
    let matches = runtime
        .routines
        .iter()
        .filter(|routine| {
            super::standalone::runtime_routine_name(&routine.name, link_module)
                .eq_ignore_ascii_case(expected)
        })
        .map(|routine| routine.id)
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [id] => Ok(*id),
        [] => Err(diagnostic(format!(
            "embedded runtime has no implementation routine `{expected}`"
        ))),
        _ => Err(diagnostic(format!(
            "embedded runtime has multiple implementation routines named `{expected}`"
        ))),
    }
}

fn validate_abi(
    interface: &MirRoutine,
    implementation: &MirRoutine,
) -> Result<(), Vec<MirDiagnostic>> {
    let interface_params = interface
        .frame
        .params
        .iter()
        .map(|param| (param.storage, param.storage_size, param.scalar_width))
        .collect::<Vec<_>>();
    let implementation_params = implementation
        .frame
        .params
        .iter()
        .map(|param| (param.storage, param.storage_size, param.scalar_width))
        .collect::<Vec<_>>();
    if interface_params != implementation_params {
        return Err(diagnostic(format!(
            "ABI mismatch between external `{}` and runtime implementation `{}`",
            interface.name, implementation.name
        )));
    }
    Ok(())
}

fn referenced_external_routines(
    program: &MirProgram,
    external: &BTreeMap<RoutineId, String>,
) -> BTreeSet<RoutineId> {
    let mut referenced = BTreeSet::new();
    let mut record = |id| {
        if external.contains_key(&id) {
            referenced.insert(id);
        }
    };
    for static_data in &program.statics {
        record_image_references(&static_data.image, &mut record);
    }
    for global in &program.globals {
        if let Some(init) = &global.init {
            record_global_init_references(init, &mut record);
        }
    }
    for routine in &program.routines {
        for slot in routine.frame.params.iter().chain(&routine.frame.locals) {
            if let Some(init) = &slot.init {
                record_storage_init_references(init, &mut record);
            }
        }
        for block in &routine.blocks {
            for op in &block.ops {
                match op {
                    MirOp::Call { target, args, .. } => {
                        match target {
                            MirCallTarget::Routine(id) => record(*id),
                            MirCallTarget::Indirect { target, .. } => record_value_references(target, &mut record),
                            _ => {}
                        }
                        for arg in args { record_value_references(&arg.value, &mut record); }
                    }
                    MirOp::Move { src, .. } | MirOp::Store { src, .. }
                    | MirOp::StoreIndirect { src, .. } | MirOp::Unary { src, .. }
                    | MirOp::Extend { src, .. } | MirOp::Truncate { src, .. }
                    | MirOp::MaterializeAddress { value: src, .. } => record_value_references(src, &mut record),
                    MirOp::Binary { left, right, .. } | MirOp::Compare { left, right, .. } => {
                        record_value_references(left, &mut record);
                        record_value_references(right, &mut record);
                    }
                    _ => {}
                }
            }
        }
    }
    for machine in &program.machine_blocks {
        for item in &machine.items {
            if let MirMachineItem::Relocation {
                target: MirInlineAsmTarget::Routine(id),
                ..
            } = item
            {
                record(*id);
            }
        }
    }
    referenced
}

fn record_value_references(value: &MirValue, record: &mut impl FnMut(RoutineId)) {
    match value {
        MirValue::RoutineAddr(id) | MirValue::RoutineAddrByte { id, .. } => record(*id),
        MirValue::Word { lo, hi } => {
            record_value_references(lo, record);
            record_value_references(hi, record);
        }
        _ => {}
    }
}

fn record_global_init_references(init: &MirGlobalInit, record: &mut impl FnMut(RoutineId)) {
    match init {
        MirGlobalInit::Placed { image, .. } | MirGlobalInit::Bytes { image, .. } => record_image_references(image, record),
        MirGlobalInit::Descriptor { backing, .. } => {
            record_image_references(&backing.image, record)
        }
        MirGlobalInit::RoutineAddress { routine, .. } => record(*routine),
        MirGlobalInit::ZeroFill { .. } | MirGlobalInit::ProgramEndWord { .. } => {}
    }
}

fn record_storage_init_references(init: &MirStorageInit, record: &mut impl FnMut(RoutineId)) {
    match init {
        MirStorageInit::Bytes { image, .. } => record_image_references(image, record),
        MirStorageInit::Descriptor { backing, .. } => {
            record_image_references(&backing.image, record)
        }
        MirStorageInit::RoutineAddress { routine, .. } => record(*routine),
        MirStorageInit::ZeroFill { .. } => {}
    }
}

fn record_image_references(image: &MirDataImage, record: &mut impl FnMut(RoutineId)) {
    for relocation in &image.relocations {
        if let MirDataRelocationTarget::Routine(id) = relocation.target {
            record(id);
        }
    }
}

fn rewrite_external_references(
    program: &mut MirProgram,
    resolved: &BTreeMap<RoutineId, ResolvedTarget>,
    external_names: &BTreeMap<RoutineId, String>,
) -> Result<(), Vec<MirDiagnostic>> {
    for static_data in &mut program.statics {
        rewrite_image(&mut static_data.image, resolved)?;
    }
    for global in &mut program.globals {
        if let Some(init) = &mut global.init {
            rewrite_global_init(init, resolved)?;
        }
    }
    for routine in &mut program.routines {
        for slot in routine
            .frame
            .params
            .iter_mut()
            .chain(&mut routine.frame.locals)
        {
            if let Some(init) = &mut slot.init {
                rewrite_storage_init(init, resolved)?;
            }
        }
        for block in &mut routine.blocks {
            for op in &mut block.ops {
                match op {
                    MirOp::Call { target, args, .. } => {
                        for arg in args { rewrite_value(&mut arg.value, resolved); }
                        if let MirCallTarget::Indirect { target, .. } = target {
                            rewrite_value(target, resolved);
                        }
                        let MirCallTarget::Routine(id) = target else {
                            continue;
                        };
                        if let Some(binding) = resolved.get(id) {
                            *target = match binding {
                                ResolvedTarget::Absolute(address) => MirCallTarget::Runtime {
                                    name: external_names
                                        .get(id)
                                        .map(|name| external_display_name(name))
                                        .unwrap_or_else(|| "SYS external".to_string()),
                                    address: Some(*address),
                                },
                                ResolvedTarget::Routine(id) => MirCallTarget::Routine(*id),
                            };
                        }
                    }
                    MirOp::Move { src, .. } | MirOp::Store { src, .. }
                    | MirOp::StoreIndirect { src, .. } | MirOp::Unary { src, .. }
                    | MirOp::Extend { src, .. } | MirOp::Truncate { src, .. }
                    | MirOp::MaterializeAddress { value: src, .. } => rewrite_value(src, resolved),
                    MirOp::Binary { left, right, .. } | MirOp::Compare { left, right, .. } => {
                        rewrite_value(left, resolved);
                        rewrite_value(right, resolved);
                    }
                    _ => {}
                }
            }
        }
    }
    for machine in &mut program.machine_blocks {
        for item in &mut machine.items {
            if let MirMachineItem::Relocation { target, .. } = item
                && let MirInlineAsmTarget::Routine(id) = target
                && let Some(binding) = resolved.get(id)
            {
                *target = match binding {
                    ResolvedTarget::Absolute(address) => MirInlineAsmTarget::Absolute(*address),
                    ResolvedTarget::Routine(id) => MirInlineAsmTarget::Routine(*id),
                };
            }
        }
    }
    Ok(())
}

fn rewrite_value(value: &mut MirValue, resolved: &BTreeMap<RoutineId, ResolvedTarget>) {
    match value {
        MirValue::RoutineAddr(id) => {
            if let Some(binding) = resolved.get(id) {
                *value = match binding {
                    ResolvedTarget::Absolute(address) => MirValue::ConstU16(*address),
                    ResolvedTarget::Routine(id) => MirValue::RoutineAddr(*id),
                };
            }
        }
        MirValue::RoutineAddrByte { id, byte } => {
            if let Some(binding) = resolved.get(id) {
                *value = match binding {
                    ResolvedTarget::Absolute(address) => MirValue::ConstU8(
                        (address >> (8 * u32::from(*byte))) as u8),
                    ResolvedTarget::Routine(id) => MirValue::RoutineAddrByte { id: *id, byte: *byte },
                };
            }
        }
        MirValue::Word { lo, hi } => {
            rewrite_value(lo, resolved);
            rewrite_value(hi, resolved);
        }
        _ => {}
    }
}

fn external_display_name(name: &str) -> String {
    name.rsplit(['.', ':'])
        .find(|component| !component.is_empty())
        .unwrap_or(name)
        .to_string()
}

fn rewrite_global_init(
    init: &mut MirGlobalInit,
    resolved: &BTreeMap<RoutineId, ResolvedTarget>,
) -> Result<(), Vec<MirDiagnostic>> {
    match init {
        MirGlobalInit::Placed { image, .. } | MirGlobalInit::Bytes { image, .. } => rewrite_image(image, resolved),
        MirGlobalInit::Descriptor { backing, .. } => rewrite_image(&mut backing.image, resolved),
        MirGlobalInit::RoutineAddress {
            routine,
            descriptor_size,
            size_word,
            mutable,
            section,
        } => match resolved.get(routine) {
            Some(ResolvedTarget::Routine(id)) => {
                *routine = *id;
                Ok(())
            }
            Some(ResolvedTarget::Absolute(address)) => {
                *init = MirGlobalInit::Bytes {
                    image: absolute_routine_descriptor(*address, *descriptor_size, *size_word),
                    zero_fill: 0,
                    mutable: *mutable,
                    section: section.clone(),
                    array: None,
                };
                Ok(())
            }
            None => Ok(()),
        },
        MirGlobalInit::ZeroFill { .. } | MirGlobalInit::ProgramEndWord { .. } => Ok(()),
    }
}

fn rewrite_storage_init(
    init: &mut MirStorageInit,
    resolved: &BTreeMap<RoutineId, ResolvedTarget>,
) -> Result<(), Vec<MirDiagnostic>> {
    match init {
        MirStorageInit::Bytes { image, .. } => rewrite_image(image, resolved),
        MirStorageInit::Descriptor { backing, .. } => rewrite_image(&mut backing.image, resolved),
        MirStorageInit::RoutineAddress {
            routine,
            descriptor_size,
            size_word,
            mutable,
            section,
        } => match resolved.get(routine) {
            Some(ResolvedTarget::Routine(id)) => {
                *routine = *id;
                Ok(())
            }
            Some(ResolvedTarget::Absolute(address)) => {
                *init = MirStorageInit::Bytes {
                    image: absolute_routine_descriptor(*address, *descriptor_size, *size_word),
                    zero_fill: 0,
                    mutable: *mutable,
                    section: section.clone(),
                };
                Ok(())
            }
            None => Ok(()),
        },
        MirStorageInit::ZeroFill { .. } => Ok(()),
    }
}

fn absolute_routine_descriptor(
    address: u16,
    descriptor_size: u16,
    size_word: Option<u16>,
) -> MirDataImage {
    let mut bytes = address.to_le_bytes().to_vec();
    if descriptor_size >= 4 {
        bytes.extend_from_slice(&size_word.unwrap_or(address).to_le_bytes());
    }
    bytes.resize(usize::from(descriptor_size), 0);
    MirDataImage {
        bytes,
        relocations: Vec::new(),
    }
}

fn rewrite_image(
    image: &mut MirDataImage,
    resolved: &BTreeMap<RoutineId, ResolvedTarget>,
) -> Result<(), Vec<MirDiagnostic>> {
    for relocation in &mut image.relocations {
        let MirDataRelocationTarget::Routine(id) = relocation.target else {
            continue;
        };
        if let Some(binding) = resolved.get(&id) {
            relocation.target = match binding {
                ResolvedTarget::Absolute(address) => MirDataRelocationTarget::Absolute(*address),
                ResolvedTarget::Routine(id) => MirDataRelocationTarget::Routine(*id),
            };
        }
    }
    Ok(())
}

fn missing_binding(name: &str, runtime: Runtime) -> Vec<MirDiagnostic> {
    diagnostic(format!(
        "E-BINDING-MISSING-FOR-RUNTIME: external `{name}` has no `{runtime}` binding"
    ))
}

fn frontend_diagnostics(diagnostics: Vec<crate::diagnostic::Diagnostic>) -> Vec<MirDiagnostic> {
    diagnostics
        .into_iter()
        .map(|diagnostic| MirDiagnostic {
            routine: None,
            block: None,
            message: format!("embedded runtime binding frontend: {}", diagnostic.message),
        })
        .collect()
}

fn diagnostic(message: impl Into<String>) -> Vec<MirDiagnostic> {
    vec![MirDiagnostic {
        routine: None,
        block: None,
        message: message.into(),
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_public_sys_binding_has_a_mir6502_contract() {
        use super::super::runtime_contracts::library::library_routine;

        let signatures = sys_interface_signatures().unwrap();
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let bindings = parse_bindings(runtime).unwrap();
            assert_eq!(signatures.keys().collect::<Vec<_>>(), bindings.keys().collect::<Vec<_>>());
            let mut roots = BTreeMap::<RuntimeUnit, BTreeSet<String>>::new();
            for binding in bindings.values() {
                if let BindingTarget::RuntimeRoutine { unit, routine } = binding {
                    roots.entry(resolve_runtime_unit(unit).unwrap()).or_default().insert(routine.clone());
                }
            }
            let selected = crate::runtime_source::select_runtime_image(&roots).unwrap();
            for (name, target) in &bindings {
                let unit = match target {
                    BindingTarget::Absolute(_) => None,
                    BindingTarget::RuntimeRoutine { unit, routine } => {
                        let unit = resolve_runtime_unit(unit).unwrap();
                        validate_semantic_abi(name, &signatures, &selected.image, &unit, routine)
                            .unwrap_or_else(|error| panic!("{runtime:?} {name}: {error:?}"));
                        Some(unit)
                    }
                };
                let Some(review) = SysReview::for_interface(name) else {
                    assert!(library_routine(name).is_some(), "missing contract for {runtime:?} {name}");
                    continue;
                };
                assert!(review.matches_signature(&signatures[name]), "{runtime:?} {name} ABI");
                let matched = match (target, unit) {
                    (BindingTarget::Absolute(address), None) => review.matches_cart(*address),
                    (BindingTarget::RuntimeRoutine { routine, .. }, Some(unit)) =>
                        review.matches_linked(&selected.image, &unit.name, routine),
                    _ => unreachable!(),
                };
                assert!(matched, "{runtime:?} {name} implementation");
            }
        }
    }

    #[test]
    fn embedded_sys_bindings_are_unique_and_runtime_specific() {
        let cart = parse_bindings(Runtime::ActionCart).expect("cart bindings");
        let standalone = parse_bindings(Runtime::Standalone).expect("standalone bindings");
        assert_eq!(cart.len(), 97);
        assert_eq!(standalone.len(), 97);
        assert_eq!(
            cart["SYS.PANIC"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSLONGC".to_string(),
                routine: "CartLongError".to_string(),
            }
        );
        assert_eq!(
            standalone["SYS.PANIC"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSLONG".to_string(),
                routine: "SysLongError".to_string(),
            }
        );
        assert_eq!(cart["SYS.ZERO"], BindingTarget::Absolute(0xA78A));
        assert_eq!(
            standalone["SYS.ZERO"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSBLK".to_string(),
                routine: "Zero".to_string(),
            }
        );
        assert_eq!(cart["SYS.SCOMPARE"], BindingTarget::Absolute(0xA864));
        assert_eq!(
            cart["SYS.STRR"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSREAL".to_string(),
                routine: "SysStrR".to_string(),
            }
        );
        assert_eq!(
            standalone["SYS.SCOMPARE"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSSTR".to_string(),
                routine: "SCompare".to_string(),
            }
        );
        assert_eq!(cart["SYS.PRINTF"], BindingTarget::Absolute(0xA3CC));
        assert_eq!(
            standalone["SYS.PRINTF"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSIO".to_string(),
                routine: "PrintF".to_string(),
            }
        );
        assert_eq!(cart["SYS.PRINTH"], BindingTarget::Absolute(0xB8C2));
        assert_eq!(
            standalone["SYS.PRINTH"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSIO".to_string(),
                routine: "PrintH".to_string(),
            }
        );
        assert_eq!(cart["SYS.ERROR"], BindingTarget::Absolute(0x04CB));
        assert_eq!(
            standalone["SYS.ERROR"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSLIB".to_string(),
                routine: "Error".to_string(),
            }
        );
        assert_eq!(cart["SYS.RAND"], BindingTarget::Absolute(0xA6F1));
        assert_eq!(
            standalone["SYS.RAND"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSMISC".to_string(),
                routine: "Rand".to_string(),
            }
        );
        assert_eq!(cart["SYS.GRAPHICS"], BindingTarget::Absolute(0xA654));
        assert_eq!(
            standalone["SYS.GRAPHICS"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSGR".to_string(),
                routine: "Graphics".to_string(),
            }
        );
        assert_eq!(cart["SYS.OPEN"], BindingTarget::Absolute(0xA444));
        assert_eq!(
            standalone["SYS.OPEN"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSIO".to_string(),
                routine: "Open".to_string(),
            }
        );
        assert_eq!(cart["SYS.INPUTD"], BindingTarget::Absolute(0xA4A7));
        assert_eq!(
            standalone["SYS.INPUTD"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSIO".to_string(),
                routine: "InputD".to_string(),
            }
        );
        assert_eq!(cart["SYS.PRINTBDE"], BindingTarget::Absolute(0xA508));
        assert_eq!(
            standalone["SYS.PRINTBDE"],
            BindingTarget::RuntimeRoutine {
                unit: "SYSIO".to_string(),
                routine: "PrintBDE".to_string(),
            }
        );
    }

    #[test]
    fn embedded_binding_unit_compiles_without_unit_specific_resolver_code() {
        let unit = resolve_runtime_unit("SYSBLK").expect("SYSBLK unit");
        let selected = crate::runtime_source::select_runtime_image(&BTreeMap::from([(
            unit,
            BTreeSet::from(["Zero".to_string()]),
        )]))
        .expect("select SYSBLK Zero");
        assert_eq!(
            selected.selection.routines,
            BTreeSet::from(["SETBLOCK".to_string(), "ZERO".to_string()])
        );
    }

    #[test]
    fn a_second_embedded_binding_unit_uses_the_same_resolver_path() {
        let unit = resolve_runtime_unit("SYSSTR").expect("SYSSTR unit");
        let scompare = crate::runtime_source::select_runtime_image(&BTreeMap::from([(
            unit.clone(),
            BTreeSet::from(["SCompare".to_string()]),
        )]))
        .expect("select SCompare");
        assert_eq!(
            scompare.selection.routines,
            BTreeSet::from(["SCOMPARE".to_string()])
        );

        let scopys = crate::runtime_source::select_runtime_image(&BTreeMap::from([(
            unit,
            BTreeSet::from(["SCopyS".to_string()]),
        )]))
        .expect("select SCopyS");
        assert_eq!(
            scopys.selection.routines,
            BTreeSet::from(["SCOPY".to_string(), "SCOPYS".to_string()])
        );
    }
}
