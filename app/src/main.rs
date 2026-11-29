//! CLI entrypoint for `sisho-audit`.

mod cli;
mod loader;
mod output;

use std::io;
use std::process::ExitCode;

use anyhow::Result;
use clap::{CommandFactory, Parser};
use sisho_audit_core::audit_snapshots;
use sisho_sdk::{Capabilities, ExtensionInfo};

use cli::{CheckArgs, Cli, Command};

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<ExitCode> {
    let cli = Cli::parse();
    if cli.sisho_extension_info {
        let mut capabilities = Capabilities::new();
        capabilities
            .extra
            .insert("board_pane".to_string(), serde_json::Value::Bool(true));
        let info = ExtensionInfo::new(
            "audit",
            env!("CARGO_PKG_VERSION"),
            "Audit Tomet repositories and versioned artifacts",
        )
        .with_capabilities(capabilities);
        info.print()?;
        return Ok(ExitCode::SUCCESS);
    }

    if let Some(path) = cli.sisho_board_pane {
        let args = CheckArgs {
            path,
            base: None,
            base_dir: None,
            no_base: false,
            json: false,
        };
        let (base, candidate) = loader::load_snapshots(&args)?;
        let report = audit_snapshots(base.as_ref(), &candidate);
        let pane = sisho_audit_board_pane::build_board_pane(&report);
        pane.print()?;
        return Ok(ExitCode::SUCCESS);
    }

    let Some(command) = cli.command else {
        Cli::command()
            .error(
                clap::error::ErrorKind::MissingSubcommand,
                "a subcommand is required",
            )
            .exit();
    };

    match command {
        Command::Check(args) => {
            let (base, candidate) = loader::load_snapshots(&args)?;
            let report = audit_snapshots(base.as_ref(), &candidate);
            let mut stdout = io::stdout().lock();
            output::write_report(&mut stdout, &report, args.json)?;
            if report.is_clean() {
                Ok(ExitCode::SUCCESS)
            } else {
                Ok(ExitCode::from(1))
            }
        }
    }
}
