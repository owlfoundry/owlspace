//! Deterministic OpenAPI 3.1 exporter for OwlSpace contract planes.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use owlspace_types::{
    browser_openapi_json, internal_openapi_json, machine_openapi_json, webhook_openapi_json,
};

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(plane) = args.next() else {
        eprintln!("Usage: export-openapi <browser|machine|internal|webhook> <output.json>");
        return ExitCode::FAILURE;
    };
    let Some(output) = args.next() else {
        eprintln!("Usage: export-openapi <browser|machine|internal|webhook> <output.json>");
        return ExitCode::FAILURE;
    };

    let document = match plane.as_str() {
        "browser" => browser_openapi_json(),
        "machine" => machine_openapi_json(),
        "internal" => internal_openapi_json(),
        "webhook" => webhook_openapi_json(),
        other => {
            eprintln!(
                "Unknown OpenAPI plane '{other}'. Expected 'browser', 'machine', 'internal', or 'webhook'."
            );
            return ExitCode::FAILURE;
        }
    };

    let output_path = PathBuf::from(output);
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(error) = fs::create_dir_all(parent)
    {
        eprintln!("Failed to create directory {}: {error}", parent.display());
        return ExitCode::FAILURE;
    }

    let rendered = match serde_json::to_string_pretty(&document) {
        Ok(json) => format!("{json}\n"),
        Err(error) => {
            eprintln!("Failed to format OpenAPI JSON: {error}");
            return ExitCode::FAILURE;
        }
    };

    if let Err(error) = fs::write(&output_path, rendered) {
        eprintln!("Failed to write {}: {error}", output_path.display());
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
