//! Thin stdio transport. Only the local operator can select a startup mode.
mod demo;
use std::process::ExitCode;

const USAGE: &str = "rdgen-mcp --workspace PATH
rdgen-mcp --cli COMMAND [OPTIONS]
rdgen-mcp --init --workspace PATH [--json]
rdgen-mcp --demo NEW_PROJECT_FOLDER
Откройте ту же рабочую папку в rdgen-desktop.";

fn main() -> ExitCode {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [mode] if mode == "--version" || mode == "-V" => {
            println!(
                "rdgen-mcp {}",
                option_env!("RDGEN_PILOT_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
            );
        }
        [mode] if mode == "--help" || mode == "-h" => println!("{USAGE}"),
        [mode, folder] if mode == "--demo" => {
            if let Err(e) = demo::prepare(std::path::Path::new(folder)) {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
        [flag, path] if flag == "--workspace" && !path.is_empty() => {
            return rdgen::mcp(path.as_ref());
        }
        [mode, ..] if mode == "--cli" => {
            return rdgen::cli(args.split_off(1));
        }
        [mode, flag, _, rest @ ..]
            if mode == "--init"
                && flag == "--workspace"
                && (rest.is_empty() || (rest.len() == 1 && rest[0] == "--json")) =>
        {
            args[0] = "init".into();
            return rdgen::cli(args);
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
