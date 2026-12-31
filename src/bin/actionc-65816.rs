//! Initial freestanding native driver, separate from Atari/Amiga runtime policy.
#[path = "../cli_allocator.rs"]
mod cli_allocator;

use actionc::{
    compiler::native65816,
    includes::ModuleLoadOptions,
    mir65816::{self, Mir65816AbiHome},
};
use std::path::PathBuf;

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut layout = None;
    let mut format = "json".to_string();
    let mut o65_options = None;
    let mut o65_report = None;
    let mut output = None;
    let mut input = None;
    let mut optimize = true;
    let mut interfaces = false;
    let mut entry = None;
    let mut modules = ModuleLoadOptions::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!(
                    "usage: actionc-65816 --layout <layout.json> [-o <image.a816.json>] [--no-opt] [--entry <name>] [--module-path <dir>] <source.act>\n       actionc-65816 --format o65-experimental --o65-options <options.json> [-o <program.o65>] [--o65-report <host.json>] [--no-opt] [--entry <name>] <source.act>\n       actionc-65816 --emit-interfaces [--entry <name>] <source.act>\n\nEmits a freestanding action65816.native.v2 scalar image. The platform supplies\nABI entry state, stack/direct-page domains and a raw stack-overflow adapter.\nLayout specifies code_origin, data_origin, stack_overflow, nmi_extra_stack and imports."
                );
                return Ok(());
            }
            "--format" => {
                format = args
                    .next()
                    .ok_or("--format requires json or o65-experimental")?;
                if !["json", "o65-experimental"].contains(&format.as_str()) {
                    return Err("unsupported output format".into());
                }
            }
            "--o65-options" => {
                o65_options = Some(PathBuf::from(
                    args.next().ok_or("--o65-options requires a file")?,
                ))
            }
            "--o65-report" => {
                o65_report = Some(PathBuf::from(
                    args.next().ok_or("--o65-report requires a file")?,
                ))
            }
            "--layout" => {
                layout = Some(PathBuf::from(
                    args.next().ok_or("--layout requires a file")?,
                ))
            }
            "-o" => output = Some(PathBuf::from(args.next().ok_or("-o requires a file")?)),
            "--no-opt" => optimize = false,
            "--entry" => {
                if entry.is_some() {
                    return Err("--entry specified more than once".into());
                }
                entry = Some(args.next().ok_or("--entry requires a routine name")?);
            }
            "--emit-interfaces" => interfaces = true,
            "--module-path" => modules.module_paths.push(PathBuf::from(
                args.next().ok_or("--module-path requires a directory")?,
            )),
            _ if arg.starts_with('-') => return Err(format!("unknown option {arg}")),
            _ if input.is_none() => input = Some(PathBuf::from(arg)),
            _ => return Err("only one input source is accepted".into()),
        }
    }
    let input = input.ok_or("missing source; see actionc-65816 --help")?;
    let prepared =
        native65816::prepare_file_with_entry(&input, optimize, &modules, entry.as_deref())
            .map_err(|e| e.to_string())?;
    if interfaces {
        if layout.is_some()
            || output.is_some()
            || o65_options.is_some()
            || o65_report.is_some()
            || format != "json"
        {
            return Err("--emit-interfaces does not accept --layout or -o".into());
        }
        let declarations = prepared.mir.routines.iter().filter(|r| r.entry.external).map(|r| {
            let arguments = r.frame.parameters.iter().map(|p| {
                let Mir65816AbiHome::StackArgument { offset, size, alignment } = p.incoming else { unreachable!() };
                serde_json::json!({"offset": offset.get(), "size": size.get(), "alignment": alignment.get()})
            }).collect::<Vec<_>>();
            serde_json::json!({"name": r.name, "symbol": r.entry.external_symbol.map(|s| s.0), "signature": r.signature.0, "abi": mir65816::abi::generated::ABI_NAME, "arguments": arguments, "result": format!("{:?}", r.result_home), "outgoing_bytes": r.frame.incoming_extent.get()})
        }).collect::<Vec<_>>();
        println!(
            "{}",
            serde_json::to_string_pretty(&declarations).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if format == "o65-experimental" {
        if layout.is_some() {
            return Err("--layout is incompatible with o65-experimental".into());
        }
        let options_path = o65_options.ok_or("--o65-options is required for o65-experimental")?;
        let options =
            serde_json::from_slice(&std::fs::read(&options_path).map_err(|e| e.to_string())?)
                .map_err(|e| format!("invalid o65 options: {e}"))?;
        let program = prepared.compile_o65(&options).map_err(|e| e.to_string())?;
        let output = output.unwrap_or_else(|| input.with_extension("o65"));
        if let Some(report) = &o65_report {
            native65816::write_o65_report(&program, report, &[&input, &options_path, &output])?;
        }
        native65816::write_o65(&program, &output, &[&input, &options_path])?;
        println!("wrote {} (experimental o65)", output.display());
        return Ok(());
    }
    if o65_options.is_some() || o65_report.is_some() {
        return Err("--o65-options requires --format o65-experimental".into());
    }
    let layout_path = layout.ok_or("--layout is required: platform addresses must be explicit")?;
    let options = serde_json::from_slice(&std::fs::read(&layout_path).map_err(|e| e.to_string())?)
        .map_err(|e| format!("invalid layout: {e}"))?;
    let program = prepared.compile(&options).map_err(|e| e.to_string())?;
    let output = output.unwrap_or_else(|| input.with_extension("a816.json"));
    native65816::write(&program, &output, &[&input, &layout_path])?;
    println!(
        "wrote {} ({} routines)",
        output.display(),
        program.image.routines.len()
    );
    Ok(())
}
