//! Developer tasks, run as `cargo xtask <command>`.

use std::path::Path;

use clap::{Parser, Subcommand};

const PROGRAM: &str = "hearth-reader";

#[derive(Parser)]
#[command(about = "Hearth Reader developer tasks")]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Extract the strings of the interface, and check its translations.
    #[command(subcommand)]
    Translations(Translations),
}

#[derive(Subcommand)]
enum Translations {
    /// Add the new strings to the translation files, to translate by hand,
    /// and drop those the interface no longer has.
    Update,
    /// Check that the files hold the strings of the interface, all translated.
    Check,
}

fn main() -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    match Cli::parse().command {
        Task::Translations(Translations::Update) => hearth_linguist::update(&root, PROGRAM),
        Task::Translations(Translations::Check) => hearth_linguist::check(&root, PROGRAM),
    }
}
