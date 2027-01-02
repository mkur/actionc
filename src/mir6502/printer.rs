use std::fmt::Write as _;

use super::ir::{
    MirAddr, MirAddressConsumer, MirArgHome, MirBinaryOp, MirByteIndexedSource, MirCallTarget,
    MirCarryIn, MirCarryOut, MirCompareOp, MirCond, MirCondDest, MirDataImage,
    MirDataRelocationKind, MirDataRelocationTarget, MirDef, MirEdge, MirFlagTest, MirGlobalBacking,
    MirGlobalInit, MirMem, MirMemoryEffect, MirOp, MirPointerPair, MirProgram, MirReg,
    MirResultHome, MirRuntimeHelper, MirStorageInit, MirTerminator, MirUnaryOp, MirValue, MirWidth,
};

pub(super) fn format_program(program: &MirProgram) -> String {
    format_program_filtered(program, |_| true)
}

pub(super) fn format_program_filtered(
    program: &MirProgram,
    selected: impl Fn(super::ir::RoutineId) -> bool,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "mir6502 program");
    for global in &program.globals {
        let _ = write!(
            out,
            "global g{} {}: {} {}{}",
            global.id.0,
            global.name,
            global
                .width
                .map(width_name)
                .unwrap_or_else(|| global.kind.as_str()),
            global_backing_summary(&global.backing),
            global_size_suffix(global.width, global.storage_size),
        );
        if let Some(init) = &global.init {
            let _ = write!(out, "{}", global_init_summary(init));
        }
        let _ = writeln!(out);
    }
    for static_data in &program.statics {
        let bytes = static_data
            .image
            .bytes
            .iter()
            .map(|byte| format!("${byte:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        let _ = writeln!(
            out,
            "static s{} {}: {} bytes [{}]{} section={} align={} mutable={} display={:?}",
            static_data.id.0,
            static_data.name,
            static_data.ty,
            bytes,
            relocations_summary(&static_data.image),
            static_data.section,
            static_data.alignment,
            static_data.mutable,
            static_data.display
        );
    }
    for machine in &program.machine_blocks {
        let _ = writeln!(
            out,
            "machine m{} items=[{}]",
            machine.id.0,
            machine
                .items
                .iter()
                .map(machine_item_summary)
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    for routine in program.routines.iter().filter(|r| selected(r.id)) {
        for (id, review) in &routine.frame.block_reviews {
            let current = program.machine_blocks.iter().find(|m| m.id == *id)
                .and_then(|m| if review.patched.is_some() {
                    super::analysis::known_callees::patched_block_fingerprint(program, routine, m)
                } else {
                    super::analysis::known_callees::block_fingerprint(routine, m)
                });
            let current = current.map_or_else(|| "unsupported".into(), |h| format!("{h:016x}"));
            let _ = writeln!(out, "reviewed-block-6502 m{} expected={:016x} current={current}", id.0, review.fingerprint);
        }
        write_routine(&mut out, routine);
    }
    out
}

pub(super) fn format_routine(routine: &super::ir::MirRoutine) -> String {
    let mut out = String::new();
    write_routine(&mut out, routine);
    out
}

fn write_routine(out: &mut String, routine: &super::ir::MirRoutine) {
    let _ = writeln!(out);
    let _ = writeln!(out, "routine r{} {}", routine.id.0, routine.name);
    let result = match routine.direct_result_abi {
        None => "unknown",
        Some(super::ir::MirDirectResultAbi::Void) => "void",
        Some(super::ir::MirDirectResultAbi::Scalar(crate::mir6502::ir::MirAbiIntegerWidth::Byte)) => "byte",
        Some(super::ir::MirDirectResultAbi::Scalar(crate::mir6502::ir::MirAbiIntegerWidth::Word)) => "word",
        Some(super::ir::MirDirectResultAbi::Scalar(crate::mir6502::ir::MirAbiIntegerWidth::Long)) => "long",
        Some(super::ir::MirDirectResultAbi::Pointer) => "pointer",
    };
    let _ = write!(out, "  result-abi {result}");
    if let Some(contract) = routine.direct_result_abi {
        let slots = super::abi::direct_result_slots(contract);
        if !slots.is_empty() {
            let homes = slots.iter().map(|s| format!("${s:02X}")).collect::<Vec<_>>().join("/");
            let _ = write!(out, " @ {homes}");
        }
    }
    let _ = writeln!(out);
    if routine.inline.requested() {
        let _ = writeln!(out, "  inline prefer");
    }
    for local in &routine.frame.locals {
        if let Some(init) = &local.init {
            let _ = writeln!(out, "  local l{}{}", local.id.0, storage_init_summary(init));
        }
    }
    if let Some(bindings) = &routine.frame.parameter_homes {
        for binding in bindings {
            let name = routine.frame.params.iter().find(|s| s.base == super::ir::MirStorageBase::Param(binding.param))
                .and_then(|s| s.name.as_deref()).unwrap_or("<unnamed>");
            let _ = writeln!(out, "  param p{} {} -> {:?}", binding.param.0, name, binding.home);
        }
    }
    for binding in routine.frame.local_homes.iter().flatten() {
        let name = routine.frame.locals.iter().find(|s| s.base == super::ir::MirStorageBase::Local(binding.local))
            .and_then(|s| s.name.as_deref()).unwrap_or("<unnamed>");
        let _ = writeln!(out, "  local l{} {} -> {:?}", binding.local.0, name, binding.home);
    }
    for allocation in &routine.frame.zero_page_allocations {
        let _ = writeln!(
            out,
            "  zp{} -> ${:02X} size={}",
            allocation.slot.0, allocation.start.0, allocation.size
        );
    }
    for block in &routine.blocks {
        let params = block
            .params
            .iter()
            .map(|param| format!("v{}:{}", param.dest.0, width_name(param.width)))
            .collect::<Vec<_>>()
            .join(", ");
        if params.is_empty() {
            let _ = writeln!(out, "b{} {}:", block.id.0, block.label);
        } else {
            let _ = writeln!(out, "b{} {}({params}):", block.id.0, block.label);
        }
        for op in &block.ops {
            let _ = writeln!(out, "  {}", op_summary(op));
        }
        let _ = writeln!(out, "  {}", terminator_summary(&block.terminator));
    }
}

fn global_init_summary(init: &MirGlobalInit) -> String {
    match init {
        MirGlobalInit::Placed { address, image, descriptor } => format!(
            " placed ${address:04X} bytes=[{}]{} descriptor={descriptor}", bytes_summary(&image.bytes), relocations_summary(image)
        ),
        MirGlobalInit::Bytes {
            image,
            zero_fill,
            mutable,
            section,
            ..
        } => format!(
            " init bytes=[{}]{} zero_fill={} section={} mutable={}",
            bytes_summary(&image.bytes),
            relocations_summary(image),
            zero_fill,
            section,
            mutable
        ),
        MirGlobalInit::Descriptor {
            backing,
            descriptor_size,
            size_word,
            mutable,
            section,
        } => format!(
            " init descriptor size={} backing=g{} bytes=[{}]{} zero_fill={} backing_section={} size_word={} section={} mutable={}",
            descriptor_size,
            backing.owner.0,
            bytes_summary(&backing.image.bytes),
            relocations_summary(&backing.image),
            backing.zero_fill,
            backing.section,
            size_word
                .map(|value| format!("${value:04X}"))
                .unwrap_or_else(|| "-".to_string()),
            section,
            mutable
        ),
        MirGlobalInit::ZeroFill {
            bytes,
            mutable,
            section,
            ..
        } => format!(
            " init zero_fill={} section={} mutable={}",
            bytes, section, mutable
        ),
        MirGlobalInit::ProgramEndWord { mutable, section } => format!(
            " init program_end_word section={} mutable={}",
            section, mutable
        ),
        MirGlobalInit::RoutineAddress {
            routine,
            descriptor_size,
            size_word,
            mutable,
            section,
        } => format!(
            " init routine_address r{} size={} size_word={} section={} mutable={}",
            routine.0,
            descriptor_size,
            size_word
                .map(|value| format!("${value:04X}"))
                .unwrap_or_else(|| "-".to_string()),
            section,
            mutable
        ),
    }
}

fn bytes_summary(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("${byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn relocations_summary(image: &MirDataImage) -> String {
    if image.relocations.is_empty() {
        return String::new();
    }
    let relocations = image
        .relocations
        .iter()
        .map(|relocation| {
            let kind = match relocation.kind {
                MirDataRelocationKind::Low8 => "lo",
                MirDataRelocationKind::High8 => "hi",
                MirDataRelocationKind::Word16 => "word",
            };
            let target = match relocation.target {
                MirDataRelocationTarget::Static(id) => format!("s{}", id.0),
                MirDataRelocationTarget::Global(id) => format!("g{}", id.0),
                MirDataRelocationTarget::Local { routine, id } => {
                    format!("r{}:l{}", routine.0, id.0)
                }
                MirDataRelocationTarget::Param { routine, id } => {
                    format!("r{}:p{}", routine.0, id.0)
                }
                MirDataRelocationTarget::Routine(id) => format!("r{}", id.0),
                MirDataRelocationTarget::Absolute(address) => format!("${address:04X}"),
            };
            let addend = match relocation.addend {
                0 => String::new(),
                value if value > 0 => format!("+{value}"),
                value => value.to_string(),
            };
            format!("{}:{kind}({target}{addend})", relocation.offset)
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!(" relocs=[{relocations}]")
}

fn storage_init_summary(init: &MirStorageInit) -> String {
    match init {
        MirStorageInit::Bytes {
            image,
            zero_fill,
            mutable,
            section,
        } => format!(
            " init bytes=[{}]{} zero_fill={} section={} mutable={}",
            bytes_summary(&image.bytes),
            relocations_summary(image),
            zero_fill,
            section,
            mutable
        ),
        MirStorageInit::Descriptor {
            backing,
            descriptor_size,
            size_word,
            mutable,
            section,
        } => format!(
            " init descriptor size={} backing=local bytes=[{}]{} zero_fill={} backing_section={} size_word={} section={} mutable={}",
            descriptor_size,
            bytes_summary(&backing.image.bytes),
            relocations_summary(&backing.image),
            backing.zero_fill,
            backing.section,
            size_word
                .map(|value| format!("${value:04X}"))
                .unwrap_or_else(|| "-".to_string()),
            section,
            mutable
        ),
        MirStorageInit::RoutineAddress {
            routine,
            descriptor_size,
            size_word,
            mutable,
            section,
        } => format!(
            " init routine_address r{} size={} size_word={} section={} mutable={}",
            routine.0,
            descriptor_size,
            size_word
                .map(|value| format!("${value:04X}"))
                .unwrap_or_else(|| "-".to_string()),
            section,
            mutable
        ),
        MirStorageInit::ZeroFill {
            bytes,
            mutable,
            section,
        } => format!(
            " init zero_fill={} section={} mutable={}",
            bytes, section, mutable
        ),
    }
}

fn machine_item_summary(item: &super::ir::MirMachineItem) -> String {
    match item {
        super::ir::MirMachineItem::Byte(value) => format!("${value:02X}"),
        super::ir::MirMachineItem::Word(value) => format!("${value:04X}"),
        super::ir::MirMachineItem::StringLiteral(value) => format!("\"{value}\""),
        super::ir::MirMachineItem::CharLiteral(value) => format!("'{value}'"),
        super::ir::MirMachineItem::Name(name) => name.clone(),
        super::ir::MirMachineItem::AddressExpr { text, .. } => text.clone(),
        super::ir::MirMachineItem::AddressByte { high, name } => {
            let selector = if *high { ">" } else { "<" };
            format!("{selector}{name}")
        }
        super::ir::MirMachineItem::Relocation {
            kind,
            target,
            addend,
            ..
        } => format!("{kind:?}({target:?}{addend:+})"),
    }
}

fn global_backing_summary(backing: &MirGlobalBacking) -> String {
    match backing {
        MirGlobalBacking::Ordinary { offset } => format!("storage global+{offset}"),
        MirGlobalBacking::Absolute(address) => format!("absolute ${address:04X}"),
        MirGlobalBacking::Alias { target, offset } => {
            if *offset == 0 {
                format!("alias g{}", target.0)
            } else {
                format!("alias g{}+{offset}", target.0)
            }
        }
    }
}

fn global_size_suffix(width: Option<MirWidth>, storage_size: u16) -> String {
    if width.map(width_bytes).unwrap_or(0) == storage_size {
        String::new()
    } else {
        format!(" size={storage_size}")
    }
}

fn width_name(width: MirWidth) -> &'static str {
    match width {
        MirWidth::Byte => "byte",
        MirWidth::Word => "word",
    }
}

fn width_bytes(width: MirWidth) -> u16 {
    match width {
        MirWidth::Byte => 1,
        MirWidth::Word => 2,
    }
}

fn op_summary(op: &MirOp) -> String {
    match op {
        MirOp::LoadImm { dst, value, width } => {
            format!("{} ={} #{value}", def_summary(dst), width_suffix(*width))
        }
        MirOp::ReadVolatileByte { source } => format!("a =.b volatile-load {}", mem_summary(source)),
        MirOp::WriteVolatileByte { destination, source } => {
            format!("volatile-store.b {}, {}", mem_summary(destination), reg_summary(*source))
        }
        MirOp::Load { dst, src, width } => {
            format!(
                "{} ={} load {}",
                def_summary(dst),
                width_suffix(*width),
                addr_summary(src)
            )
        }
        MirOp::Store { dst, src, width } => {
            format!(
                "store{} {}, {}",
                width_suffix(*width),
                addr_summary(dst),
                value_summary(src)
            )
        }
        MirOp::CopyBytes {
            destination,
            source,
            size,
            destination_volatile,
            source_volatile,
        } => format!(
            "copy_bytes {} = {} size={}{}{}",
            addr_summary(destination),
            addr_summary(source),
            size,
            if *destination_volatile {
                " destination_volatile"
            } else {
                ""
            },
            if *source_volatile {
                " source_volatile"
            } else {
                ""
            }
        ),
        MirOp::MaterializeAddress { consumer, value } => {
            format!(
                "materialize {} <- {}",
                address_consumer_summary(consumer),
                value_summary(value)
            )
        }
        MirOp::MaterializeIndexedAddress {
            consumer,
            base,
            index,
            scale,
        } => format!(
            "materialize_indexed {} <- {} + {}*{}",
            address_consumer_summary(consumer),
            value_summary(base),
            value_summary(index),
            scale
        ),
        MirOp::AdvanceAddress {
            consumer,
            index,
            scale,
        } => format!(
            "advance {} += {}*{}",
            address_consumer_summary(consumer),
            value_summary(index),
            scale
        ),
        MirOp::LoadIndirect {
            consumer,
            dst,
            offset,
        } => format!(
            "{} =.b load_indirect {}+{}",
            def_summary(dst),
            address_consumer_summary(consumer),
            offset
        ),
        MirOp::StoreIndirect {
            consumer,
            src,
            offset,
        } => format!(
            "store_indirect {}+{} {}",
            address_consumer_summary(consumer),
            offset,
            value_summary(src)
        ),
        MirOp::IndirectByteCompound {
            op,
            target,
            source,
            offset,
        } => format!(
            "indirect_byte_compound {} {} {}+{}",
            address_consumer_summary(target),
            binary_summary(*op),
            address_consumer_summary(source),
            offset
        ),
        MirOp::IndirectWordCompound {
            op,
            target,
            source,
            offset,
        } => format!(
            "indirect_word_compound.w {} {} {}+{}",
            address_consumer_summary(target),
            binary_summary(*op),
            address_consumer_summary(source),
            offset
        ),
        MirOp::Move { dst, src, width } => {
            format!(
                "{} ={} {}",
                def_summary(dst),
                width_suffix(*width),
                value_summary(src)
            )
        }
        MirOp::ComputeAddress { dst, base, index, elem_size, offset } => format!(
            "{} =.w address {}[{};{}]+{}",def_summary(dst),value_summary(base),
            index.as_ref().map(value_summary).unwrap_or_else(|| "-".into()),elem_size,offset),
        MirOp::LeaAddr { dst, target, width } => {
            format!(
                "{} ={} lea {}",
                def_summary(dst),
                width_suffix(*width),
                mem_summary(target)
            )
        }
        MirOp::Extend {
            dst,
            src,
            from_width,
            to_width,
            signed,
        } => format!(
            "{} ={} extend{} {} from{}",
            def_summary(dst),
            width_suffix(*to_width),
            if *signed { ".signed" } else { "" },
            value_summary(src),
            width_suffix(*from_width)
        ),
        MirOp::Truncate {
            dst,
            src,
            from_width,
            to_width,
        } => format!(
            "{} ={} truncate {} from{}",
            def_summary(dst),
            width_suffix(*to_width),
            value_summary(src),
            width_suffix(*from_width)
        ),
        MirOp::Unary {
            op,
            dst,
            src,
            width,
        } => format!(
            "{} ={} {} {}",
            def_summary(dst),
            width_suffix(*width),
            unary_summary(*op),
            value_summary(src)
        ),
        MirOp::Binary {
            op,
            dst,
            left,
            right,
            width,
            carry_in,
            carry_out,
        } => format!(
            "{} ={} {} {} {} carry_in={} carry_out={}",
            def_summary(dst),
            width_suffix(*width),
            value_summary(left),
            binary_summary(*op),
            value_summary(right),
            carry_in_summary(*carry_in),
            carry_out_summary(*carry_out)
        ),
        MirOp::BinaryDirectIndexedByte {
            op,
            source,
            carry_in,
            carry_out,
        } => format!(
            "a =.b a {} {} carry_in={} carry_out={}",
            binary_summary(*op),
            byte_indexed_source_summary(source),
            carry_in_summary(*carry_in),
            carry_out_summary(*carry_out),
        ),
        MirOp::UpdateMem { op, mem, width } => {
            format!(
                "{}{} {}",
                update_summary(*op),
                width_suffix(*width),
                mem_summary(mem)
            )
        }
        MirOp::UpdateReg { op, reg } => {
            format!("{} {}", update_summary(*op), reg_summary(*reg))
        }
        MirOp::UpdateIndexedMem { op, base } => {
            format!("{}.b {},x", update_summary(*op), mem_summary(base))
        }
        MirOp::AddByteToWordMem { mem, value, low } => {
            format!(
                "add_byte_to_word{} {} {}",
                if *low == super::MirWordLowInput::Y { "_from_y" } else { "" },
                mem_summary(mem),
                value_summary(value)
            )
        }
        MirOp::SubByteFromWordMem { mem, value } => {
            format!(
                "sub_byte_from_word {} {}",
                mem_summary(mem),
                value_summary(value)
            )
        }
        MirOp::OffsetPointerByIndirectByte {
            op,
            dst,
            source,
            offset,
        } => format!(
            "offset_pointer_by_indirect_byte.w {} {} {} +{}",
            mem_summary(dst),
            binary_summary(*op),
            address_consumer_summary(source),
            offset
        ),
        MirOp::OffsetPointerByIndirectBytePlusOne { dst, source, offset } => format!(
            "offset_pointer_by_indirect_byte_plus_one.w {} {} +{}",
            mem_summary(dst), address_consumer_summary(source), offset
        ),
        MirOp::CopyIndirectWord {
            source,
            destination,
            source_offset,
            destination_offset,
        } => format!(
            "copy_indirect_word {}+{} <- {}+{}",
            address_consumer_summary(destination),
            destination_offset,
            address_consumer_summary(source),
            source_offset
        ),
        MirOp::CopyDirectWordToIndirect {
            source,
            destination,
            destination_offset,
        } => format!(
            "copy_direct_word_to_indirect {}+{} <- {}",
            address_consumer_summary(destination),
            destination_offset,
            mem_summary(source)
        ),
        MirOp::CopyIndirectBytesToFixedZp {
            source,
            source_offset,
            destinations,
        } => format!(
            "copy_indirect_bytes_to_fixed_zp [{}] <- {}+{}",
            destinations
                .iter()
                .map(|slot| format!("${:02X}", slot.0))
                .collect::<Vec<_>>()
                .join(","),
            address_consumer_summary(source),
            source_offset
        ),
        MirOp::AbsoluteWordSubToIndirect {
            source,
            rhs,
            destination,
            destination_offset,
        } => format!(
            "absolute_word_sub_to_indirect {}+{} <- {} - {}",
            address_consumer_summary(destination),
            destination_offset,
            mem_summary(source),
            mem_summary(rhs)
        ),
        MirOp::Compare {
            dst,
            op,
            left,
            right,
            width,
            signed,
        } => format!(
            "{} = cmp{}{} {} {} {}",
            cond_dest_summary(dst),
            width_suffix(*width),
            if *signed { ".signed" } else { "" },
            value_summary(left),
            compare_summary(*op),
            value_summary(right)
        ),
        MirOp::CompareIndirectBytes {
            dst,
            op,
            left,
            right,
            offset,
            signed,
        } => format!(
            "{} = cmp_indirect.b{} {}+{} {} {}+{}",
            cond_dest_summary(dst),
            if *signed { ".signed" } else { "" },
            address_consumer_summary(left),
            offset,
            compare_summary(*op),
            address_consumer_summary(right),
            offset
        ),
        MirOp::CompareDirectIndexedBytes {
            dst,
            op,
            left,
            right,
            index,
            signed,
        } => format!(
            "{} = cmp_direct_indexed.b{} {}[{}] {} {}[{}]",
            cond_dest_summary(dst),
            if *signed { ".signed" } else { "" },
            mem_summary(left),
            reg_summary(*index),
            compare_summary(*op),
            mem_summary(right),
            reg_summary(*index),
        ),
        MirOp::CompareIndirectWords {
            dst,
            op,
            left,
            right,
            offset,
            signed,
        } => format!(
            "{} = cmp_indirect.w{} {}+{} {} {}+{}",
            cond_dest_summary(dst),
            if *signed { ".signed" } else { "" },
            address_consumer_summary(left),
            offset,
            compare_summary(*op),
            address_consumer_summary(right),
            offset
        ),
        MirOp::PackedRealCompare { op } => {
            format!("packed_real_cmp.flags FR0 {} FR1", compare_summary(*op))
        }
        MirOp::PackedRealCopy {
            source,
            destination,
            source_offset,
            destination_offset,
            negate,
        } => format!(
            "packed_real_{} {}+{}, {}+{}",
            if *negate { "neg" } else { "copy" },
            addr_summary(destination),
            destination_offset,
            addr_summary(source),
            source_offset,
        ),
        MirOp::Call {
            additional_results,
            target,
            abi,
            args,
            result,
            effects,
        } => format!(
            "call {} args=[{}] result={}{} clobbers={} preserves={} effects={}",
            call_target_summary(target),
            args.iter()
                .map(call_arg_summary)
                .collect::<Vec<_>>()
                .join(", "),
            result
                .as_ref()
                .map(call_result_summary)
                .unwrap_or_else(|| "-".to_string()),
            if abi.additional_results.is_empty() && additional_results.is_empty() {
                String::new()
            } else {
                format!(" additional=[{}] additional-abi=[{}]",
                    additional_results.iter().map(call_result_summary).collect::<Vec<_>>().join(", "),
                    abi.additional_results.iter().map(|r|
                        format!("{}:{}", result_home_summary(&r.home), width_suffix(r.width)))
                        .collect::<Vec<_>>().join(", "))
            },
            register_set_summary(&abi.clobbers),
            register_set_summary(&abi.preserves),
            effects_summary(effects)
        ),
        MirOp::SArgsCapture { first_param, byte_count, generated, effects } => format!(
            "sargs-capture param p{} bytes={}{} effects={}", first_param.0, byte_count,
            generated.as_ref().map_or_else(String::new, |g| format!(" {:?}", g)), effects_summary(effects)),
        MirOp::RuntimeHelper {
            factor,
            helper,
            args,
            result,
            additional_results,
            effects,
        } => format!(
            "helper {}{} args=[{}] result={}{} effects={}",
            helper_summary(helper),
            factor.map_or_else(String::new, |f| format!(" factor={} count={}", f.literal, f.count)),
            args.iter()
                .map(arg_home_summary)
                .collect::<Vec<_>>()
                .join(", "),
            result
                .as_ref()
                .map(result_home_summary)
                .unwrap_or_else(|| "-".to_string()),
            if additional_results.is_empty() { String::new() } else {
                format!(" additional=[{}]", additional_results.iter()
                    .map(|result| format!("{}:{:?}", result_home_summary(&result.home), result.width))
                    .collect::<Vec<_>>().join(", "))
            },
            effects_summary(effects)
        ),
        MirOp::Barrier { effects } => format!("barrier effects={}", effects_summary(effects)),
        MirOp::MachineBlock { id, effects } => {
            format!("machine m{} effects={}", id.0, effects_summary(effects))
        }
    }
}

fn def_summary(def: &MirDef) -> String {
    match def {
        MirDef::VTemp(id) => format!("v{}", id.0),
        MirDef::VTempByte { id, byte } => format!("v{}.b{}", id.0, byte),
        MirDef::Reg(reg) => reg_summary(*reg).to_string(),
    }
}

fn value_summary(value: &MirValue) -> String {
    match value {
        MirValue::ConstU8(value) => format!("#${value:02X}"),
        MirValue::ConstU16(value) => format!("#${value:04X}"),
        MirValue::Def(def) => def_summary(def),
        MirValue::Word { lo, hi } => format!("word({}, {})", value_summary(lo), value_summary(hi)),
        MirValue::StaticAddr(id) => format!("static_addr s{}", id.0),
        MirValue::GlobalAddr(id) => format!("global_addr g{}", id.0),
        MirValue::RoutineAddr(id) => format!("routine_addr r{}", id.0),
        MirValue::RoutineAddrByte { id, byte } => {
            let suffix = if *byte == 0 { "lo" } else { "hi" };
            format!("routine_addr_{suffix} r{}", id.0)
        }
        MirValue::StorageAddrByte { mem, byte } => {
            let suffix = if *byte == 0 { "lo" } else { "hi" };
            format!("storage_addr_{suffix} {}", mem_summary(mem))
        }
        MirValue::PointerCell(mem) => format!("*{}", mem_summary(mem)),
    }
}

fn address_consumer_summary(consumer: &MirAddressConsumer) -> String {
    let pointer = match consumer.pointer_pair() {
        MirPointerPair::Fixed { lo } => format!("zp${:02X}", lo.0),
        MirPointerPair::Virtual(slot) => format!("vzp{}", slot.0),
    };
    if consumer.uses_live_y() {
        format!("({pointer}),live_y")
    } else if consumer.uses_paged_y() {
        format!("({pointer}),paged_y")
    } else if consumer.uses_scaled_y() {
        format!("({pointer}),scaled_y")
    } else {
        format!("({pointer}),y")
    }
}

fn addr_summary(addr: &MirAddr) -> String {
    match addr {
        MirAddr::Direct(mem) => mem_summary(mem),
        MirAddr::Label(label) => format!("label {}", label.0),
        MirAddr::ZeroPageIndexedX { base } => format!("zp{}[x]", base.0),
        MirAddr::AbsoluteIndexedX { base } => format!("{}[x]", mem_summary(base)),
        MirAddr::AbsoluteIndexedY { base } => format!("{}[y]", mem_summary(base)),
        MirAddr::IndirectIndexedY { zp } => format!("(zp{}),y", zp.0),
        MirAddr::FixedIndirectIndexedY { zp } => format!("(fixed_zp ${:02X}),y", zp.0),
        MirAddr::ComputedIndex {
            base,
            index,
            elem_size,
            offset,
        } => format!(
            "computed {}[{};{}]+{}",
            value_summary(base),
            value_summary(index),
            elem_size,
            offset
        ),
        MirAddr::PointerCell { ptr, offset } => format!("*{}+{}", mem_summary(ptr), offset),
        MirAddr::PointerIndex {
            ptr,
            index,
            elem_size,
            offset,
        } => format!(
            "*{}[{};{}]+{}",
            mem_summary(ptr),
            value_summary(index),
            elem_size,
            offset
        ),
        MirAddr::Deref { ptr, offset } => format!("*{}+{}", value_summary(ptr), offset),
    }
}

fn mem_summary(mem: &MirMem) -> String {
    match mem {
        MirMem::Absolute(address) => format!("${address:04X}"),
        MirMem::Static { id, offset } => format!("static s{}+{}", id.0, offset),
        MirMem::Global { id, offset } => format!("global g{}+{}", id.0, offset),
        MirMem::Local { id, offset } => format!("local l{}+{}", id.0, offset),
        MirMem::Param { id, offset } => format!("param p{}+{}", id.0, offset),
        MirMem::Spill { id, offset } => format!("spill sp{}+{}", id.0, offset),
        MirMem::ZeroPage(slot) => format!("zp{}", slot.0),
        MirMem::FixedZeroPage(slot) => format!("fixed_zp ${:02X}", slot.0),
    }
}

fn byte_indexed_source_summary(source: &MirByteIndexedSource) -> String {
    match source {
        MirByteIndexedSource::Absolute { base, index } => {
            format!("{}[{}]", mem_summary(base), reg_summary(*index))
        }
        MirByteIndexedSource::FixedIndirectY { zp } => {
            format!("(fixed_zp ${:02X}),y", zp.0)
        }
    }
}

fn width_suffix(width: MirWidth) -> &'static str {
    match width {
        MirWidth::Byte => ".b",
        MirWidth::Word => ".w",
    }
}

fn reg_summary(reg: MirReg) -> &'static str {
    match reg {
        MirReg::A => "a",
        MirReg::X => "x",
        MirReg::Y => "y",
    }
}

fn unary_summary(op: MirUnaryOp) -> &'static str {
    match op {
        MirUnaryOp::Neg => "neg",
        MirUnaryOp::BitNot => "bitnot",
        MirUnaryOp::SignMask => "signmask",
    }
}

fn update_summary(op: super::ir::MirUpdateOp) -> &'static str {
    match op {
        super::ir::MirUpdateOp::Inc => "inc",
        super::ir::MirUpdateOp::Dec => "dec",
        super::ir::MirUpdateOp::Asl => "asl",
        super::ir::MirUpdateOp::Lsr => "lsr",
        super::ir::MirUpdateOp::Ror => "ror",
    }
}

fn binary_summary(op: MirBinaryOp) -> &'static str {
    match op {
        MirBinaryOp::Add => "add",
        MirBinaryOp::Sub => "sub",
        MirBinaryOp::Mul => "mul",
        MirBinaryOp::Div => "div",
        MirBinaryOp::Mod => "mod",
        MirBinaryOp::UDiv => "udiv",
        MirBinaryOp::UMod => "umod",
        MirBinaryOp::Lsh => "lsh",
        MirBinaryOp::Rsh => "rsh",
        MirBinaryOp::And => "and",
        MirBinaryOp::Or => "or",
        MirBinaryOp::Xor => "xor",
    }
}

fn compare_summary(op: MirCompareOp) -> &'static str {
    match op {
        MirCompareOp::Eq => "eq",
        MirCompareOp::Ne => "ne",
        MirCompareOp::Lt => "lt",
        MirCompareOp::Le => "le",
        MirCompareOp::Gt => "gt",
        MirCompareOp::Ge => "ge",
    }
}

fn cond_dest_summary(dst: &MirCondDest) -> String {
    match dst {
        MirCondDest::Temp(id) => format!("v{}", id.0),
        MirCondDest::Flags => "flags".to_string(),
    }
}

fn carry_in_summary(carry: Option<MirCarryIn>) -> &'static str {
    match carry {
        Some(MirCarryIn::Clear) => "clear",
        Some(MirCarryIn::Set) => "set",
        Some(MirCarryIn::FromPrevious) => "previous",
        None => "-",
    }
}

fn carry_out_summary(carry: MirCarryOut) -> &'static str {
    match carry {
        MirCarryOut::Ignore => "ignore",
        MirCarryOut::Produce => "produce",
    }
}

fn call_target_summary(target: &MirCallTarget) -> String {
    match target {
        MirCallTarget::Routine(id) => format!("r{}", id.0),
        MirCallTarget::Indirect { target, width } => {
            format!("indirect {}{}", value_summary(target), width_suffix(*width))
        }
        MirCallTarget::Builtin { name, address } => address
            .map(|address| format!("{name}@${address:04X}"))
            .unwrap_or_else(|| name.clone()),
        MirCallTarget::Runtime { name, address } => address
            .map(|address| format!("{name}@${address:04X}"))
            .unwrap_or_else(|| name.clone()),
        MirCallTarget::AtariFpp(service) => {
            format!("atari-fpp.{}@${:04X}", service.name(), service.address())
        }
    }
}

fn call_arg_summary(arg: &super::ir::MirCallArg) -> String {
    format!(
        "{}{} -> {}",
        value_summary(&arg.value),
        width_suffix(arg.width),
        arg_home_summary(&arg.home)
    )
}

fn call_result_summary(result: &super::ir::MirCallResult) -> String {
    format!(
        "{}{} <- {}",
        def_summary(&result.dst),
        width_suffix(result.width),
        result_home_summary(&result.home)
    )
}

fn arg_home_summary(home: &MirArgHome) -> String {
    match home {
        MirArgHome::Reg(reg) => reg_summary(*reg).to_string(),
        MirArgHome::RegisterPair { lo, hi } => {
            format!("{}:{}", reg_summary(*lo), reg_summary(*hi))
        }
        MirArgHome::BytePair { lo, hi } => {
            format!("{}:{}", arg_home_summary(lo), arg_home_summary(hi))
        }
        MirArgHome::ZeroPage(slot) => format!("zp{}", slot.0),
        MirArgHome::FixedZeroPage(slot) => format!("fixed_zp ${:02X}", slot.0),
        MirArgHome::Absolute(address) => format!("${address:04X}"),
        MirArgHome::StackFrame { base, offset } => format!("stack ${base:04X}+{offset}"),
    }
}

fn result_home_summary(home: &MirResultHome) -> String {
    match home {
        MirResultHome::Reg(reg) => reg_summary(*reg).to_string(),
        MirResultHome::RegisterPair { lo, hi } => {
            format!("{}:{}", reg_summary(*lo), reg_summary(*hi))
        }
        MirResultHome::ZeroPage(slot) => format!("zp{}", slot.0),
        MirResultHome::FixedZeroPage(slot) => format!("fixed_zp ${:02X}", slot.0),
        MirResultHome::Absolute(address) => format!("${address:04X}"),
        MirResultHome::ReturnSlot { offset } => format!("return+{offset}"),
    }
}

fn helper_summary(helper: &MirRuntimeHelper) -> &'static str {
    match helper {
        MirRuntimeHelper::Mul32 => "mul32",
        MirRuntimeHelper::Div32 => "div-i32",
        MirRuntimeHelper::Mod32 => "mod-i32",
        MirRuntimeHelper::UDiv32 => "div-u32",
        MirRuntimeHelper::UMod32 => "mod-u32",
        MirRuntimeHelper::Lsh32 => "lsh32",
        MirRuntimeHelper::Rsh32 => "rsh32",
        MirRuntimeHelper::MulByte => "mulb",
        MirRuntimeHelper::MulByteShiftAdd { .. } => super::runtime::helper_name(*helper),
        MirRuntimeHelper::Mul => "mul",
        MirRuntimeHelper::Div => "div",
        MirRuntimeHelper::Mod => "mod",
        MirRuntimeHelper::UDiv => "udiv",
        MirRuntimeHelper::UMod => "umod",
        MirRuntimeHelper::DivU8 => "div-u8",
        MirRuntimeHelper::ModU8 => "mod-u8",
        MirRuntimeHelper::DivU16U8 => "div-u16-u8",
        MirRuntimeHelper::ModU16U8 => "mod-u16-u8",
        MirRuntimeHelper::DivMod => "divmod-i16",
        MirRuntimeHelper::UDivMod => "divmod-u16",
        MirRuntimeHelper::Lsh => "lsh",
        MirRuntimeHelper::Rsh => "rsh",
        MirRuntimeHelper::SArgs => "sargs",
        MirRuntimeHelper::Fault(kind) => kind.name(),
    }
}

fn effects_summary(effects: &super::ir::MirEffects) -> String {
    let mut parts = Vec::new();
    if effects.opaque {
        parts.push("opaque".to_string());
    }
    if effects.may_call_os {
        parts.push("os".to_string());
    }
    if effects.stack_depth_delta.is_none() {
        parts.push("stack=?".to_string());
    } else if let Some(delta) = effects.stack_depth_delta {
        parts.push(format!("stack={delta}"));
    }
    parts.push(format!(
        "reads={}",
        memory_effect_summary(&effects.memory_reads)
    ));
    parts.push(format!(
        "writes={}",
        memory_effect_summary(&effects.memory_writes)
    ));
    let clobbers = register_set_summary(&effects.clobbers);
    if clobbers != "-" {
        parts.push(format!("clobbers={clobbers}"));
    }
    let preserves = register_set_summary(&effects.preserves);
    if preserves != "-" {
        parts.push(format!("preserves={preserves}"));
    }
    parts.join(",")
}

fn memory_effect_summary(effect: &MirMemoryEffect) -> String {
    match effect {
        MirMemoryEffect::None => "none".to_string(),
        MirMemoryEffect::Regions(regions) => regions
            .iter()
            .map(|region| {
                let kind = match region.kind {
                    super::ir::MirMemoryRegionKind::Local(id) => format!("local{}", id.0),
                    super::ir::MirMemoryRegionKind::Param(id) => format!("param{}", id.0),
                    super::ir::MirMemoryRegionKind::Global(id) => format!("global{}", id.0),
                    super::ir::MirMemoryRegionKind::Static(id) => format!("static{}", id.0),
                    super::ir::MirMemoryRegionKind::AbsoluteRange => "absolute".to_string(),
                    super::ir::MirMemoryRegionKind::ZeroPage => "zeropage".to_string(),
                    super::ir::MirMemoryRegionKind::Stack => "stack".to_string(),
                };
                format!("{kind}+{}:{}", region.offset, region.size)
            })
            .collect::<Vec<_>>()
            .join("|"),
        MirMemoryEffect::Unknown => "unknown".to_string(),
        MirMemoryEffect::All => "all".to_string(),
    }
}

fn register_set_summary(registers: &super::ir::MirRegisterSet) -> String {
    let mut names = Vec::new();
    if registers.a {
        names.push("a");
    }
    if registers.x {
        names.push("x");
    }
    if registers.y {
        names.push("y");
    }
    if registers.flags {
        names.push("flags");
    }
    if registers.sp {
        names.push("sp");
    }
    if names.is_empty() {
        "-".to_string()
    } else {
        names.join("|")
    }
}

fn terminator_summary(terminator: &MirTerminator) -> String {
    match terminator {
        MirTerminator::Jump(edge) => format!("jump {}", edge_summary(edge)),
        MirTerminator::Branch {
            cond,
            then_edge,
            else_edge,
        } => format!(
            "branch {} ? {} : {}",
            cond_summary(cond),
            edge_summary(then_edge),
            edge_summary(else_edge)
        ),
        MirTerminator::Return => "return".to_string(),
        MirTerminator::Exit => "exit".to_string(),
        MirTerminator::Unreachable => "unreachable".to_string(),
    }
}

fn edge_summary(edge: &MirEdge) -> String {
    if edge.args.is_empty() {
        return format!("b{}", edge.target.0);
    }
    format!(
        "b{}({})",
        edge.target.0,
        edge.args
            .iter()
            .map(|arg| format!("{}:{}", value_summary(&arg.value), width_name(arg.width)))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn cond_summary(cond: &MirCond) -> String {
    match cond {
        MirCond::Deferred => "<deferred>".to_string(),
        MirCond::BoolValue(value) => format!("bool {}", value_summary(value)),
        MirCond::FlagTest(test) => format!("flag {}", flag_test_summary(test)),
        MirCond::AnyFlagTest(tests) => format!(
            "flag {}|{}",
            flag_test_summary(&tests[0]),
            flag_test_summary(&tests[1])
        ),
        MirCond::FusedCompare {
            producer,
            flag_test,
        } => format!(
            "fused b{}:{} {}",
            producer.block.0,
            producer.op_index,
            flag_test_summary(flag_test)
        ),
    }
}

fn flag_test_summary(test: &MirFlagTest) -> &'static str {
    match test {
        MirFlagTest::ZSet => "z_set",
        MirFlagTest::ZClear => "z_clear",
        MirFlagTest::CSet => "c_set",
        MirFlagTest::CClear => "c_clear",
        MirFlagTest::NSet => "n_set",
        MirFlagTest::NClear => "n_clear",
        MirFlagTest::VSet => "v_set",
        MirFlagTest::VClear => "v_clear",
    }
}
