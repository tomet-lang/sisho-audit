//! Command-line interface definition for `tomet-audit`.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

/// Top-level CLI arguments for `tomet-audit`.
#[derive(Debug, Parser)]
#[command(
    name = "tomet-audit",
    version,
    about = "Audit Tomet repositories and versioned artifacts"
)]
pub struct Cli {
    /// Subcommand to execute.
    #[command(subcommand)]
    pub command: Command,
}

/// Supported `tomet-audit` subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Audit a Tomet repository or directory against immutability, header, and SemVer rules.
    Check(CheckArgs),
}

/// Arguments for the `check` subcommand.
#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Target directory or repository path to audit.
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Git revision to compare against (resolves merge-base with HEAD).
    #[arg(long, value_name = "REV", conflicts_with_all = ["base_dir", "no_base"])]
    pub base: Option<String>,

    /// Base directory to compare against instead of a git revision.
    #[arg(long, value_name = "DIR", conflicts_with = "no_base")]
    pub base_dir: Option<PathBuf>,

    /// Skip base comparison and audit only the candidate tree.
    #[arg(long)]
    pub no_base: bool,

    /// Emit machine-readable JSON output.
    #[arg(long)]
    pub json: bool,
}
