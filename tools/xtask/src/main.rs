//! Release engineering CLI for Rikka (`cargo xtask <subcommand>`).
//!
//! Replaces the legacy Python release scripts with a zero-runtime-dependency,
//! strongly typed Rust CLI sharing the workspace's lockfile and lint gates.
mod bump;
mod channels;
mod msi_ui;
mod notes;
mod package_updates;
mod prepare;
mod publish;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn repo_root() -> Result<PathBuf> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .ancestors()
        .nth(2)
        .map(Path::to_path_buf)
        .ok_or_else(|| "cannot locate repository root".into())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn usage() -> &'static str {
    "Usage: cargo xtask <command> [args]\n\
     Commands:\n\
       bump --check | --version <X.Y.Z[-beta.N]>\n\
       package-updates <version> <dir1> [dir2...]\n\
       msi-ui <msi> [--stable]\n\
       verify-notes <dir> [--require-all]\n\
       prepare <build_dir> <key_file> <notes_md>\n\
       publish <build_dir> <notes_md>\n\
       channels [--print-tags]"
}

fn run(args: &[String]) -> Result<()> {
    let Some((cmd, rest)) = args.split_first() else {
        return Err(usage().into());
    };
    match cmd.as_str() {
        "bump" => bump::cli(rest),
        "package-updates" => package_updates::cli(rest),
        "msi-ui" => msi_ui::cli(rest),
        "verify-notes" => notes::cli(rest),
        "prepare" => prepare::cli(rest),
        "publish" => publish::cli(rest),
        "channels" => channels::cli(rest),
        "-h" | "--help" | "help" => {
            println!("{}", usage());
            Ok(())
        }
        other => Err(format!("unknown subcommand `{other}`\n{}", usage()).into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("xtask error: {err}");
            ExitCode::FAILURE
        }
    }
}
