//! CLI entrypoint for `tomet-audit`.

mod cli;
mod loader;
mod output;

use std::io;
use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;
use tomet_audit_core::audit_snapshots;

use cli::{Cli, Command};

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
    match cli.command {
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
