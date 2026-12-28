//! Small CLI over the `rut-wasmcheck` validator used by the runtime
//! artifact lane and local checks.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("wasmcheck: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let Some(mode) = args.first().map(String::as_str) else {
        return Err(
            "usage: wasmcheck --runtime <file> | --runtime-audit <file> | --features <file>".into(),
        );
    };
    let path = args.get(1).ok_or_else(|| "missing wasm path".to_string())?;
    let bytes = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    match mode {
        "--runtime" => {
            let report = rut_wasmcheck::validate_runtime(&bytes).map_err(|e| e.to_string())?;
            println!(
                "wasmcheck: runtime ok ({} imports, {} exports, {} functions)",
                report.imports.len(),
                report.exports.len(),
                report.function_count
            );
            Ok(())
        }
        "--runtime-audit" => {
            rut_wasmcheck::validate_runtime(&bytes).map_err(|e| e.to_string())?;
            let summary = rut_wasmcheck::audit_module(&bytes).map_err(|e| e.to_string())?;
            print!("{summary}");
            Ok(())
        }
        "--features" => {
            let report =
                rut_wasmcheck::validate_features_only(&bytes).map_err(|e| e.to_string())?;
            println!("wasmcheck: features ok ({} imports)", report.imports.len());
            Ok(())
        }
        "--guest" => {
            let rest = &args[2..];
            let static_end = rest
                .first()
                .ok_or_else(|| "missing static_end".to_string())?
                .parse::<u32>()
                .map_err(|e| e.to_string())?;
            let table_size = rest
                .get(1)
                .ok_or_else(|| "missing table_size".to_string())?
                .parse::<u32>()
                .map_err(|e| e.to_string())?;
            let report = rut_wasmcheck::validate_guest(
                &bytes,
                rut_wasmcheck::GuestExpectations::new(static_end, table_size),
            )
            .map_err(|e| e.to_string())?;
            println!("wasmcheck: guest ok ({} exports)", report.exports.len());
            Ok(())
        }
        "--provider" => {
            let caps: Vec<rut_abi::capabilities::Capability> = args[2..]
                .iter()
                .map(|s| {
                    rut_abi::capabilities::Capability::from_name(s)
                        .ok_or_else(|| format!("unknown capability {s}"))
                })
                .collect::<Result<_, _>>()?;
            let report = rut_wasmcheck::validate_provider_wasm(
                &bytes,
                &rut_wasmcheck::ProviderExpectations::new(&caps),
            )
            .map_err(|e| e.to_string())?;
            println!("wasmcheck: provider ok ({} exports)", report.exports.len());
            Ok(())
        }
        other => Err(format!("unknown mode {other}")),
    }
}
