//! Command-line interface definition for `sisho-audit`.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

/// Top-level CLI arguments for `sisho-audit`.
#[derive(Debug, Parser)]
#[command(
    name = "sisho-audit",
    version,
    about = "Audit Tomet repositories and versioned artifacts"
)]
pub struct Cli {
    /// Emit Sisho extension metadata as JSON and exit.
    #[arg(long = "sisho-extension-info", hide = true)]
    pub sisho_extension_info: bool,

    /// Emit Sisho Board pane data as JSON and exit.
    #[arg(
        long = "sisho-board-pane",
        value_name = "PATH",
        num_args = 0..=1,
        default_missing_value = ".",
        hide = true
    )]
    pub sisho_board_pane: Option<PathBuf>,

    /// Subcommand to execute.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Supported `sisho-audit` subcommands.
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
