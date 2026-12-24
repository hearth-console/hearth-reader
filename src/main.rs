//! hearth-reader: shows comics over the whole screen.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::{Context, anyhow};
use clap::Parser;
use cxx_qt_lib::QGuiApplication;
use hearth_controller::buttons::Button;
use hearth_design::text_entry::Arrangement;
use hearth_reader::bridge::window::{self, Window};
use hearth_reader::copies::Store;
use hearth_reader::drive::Drives;
use hearth_reader::state::{DRIVES, Preferences};
use hearth_reader::table::Table;
use hearth_reader::worker::Kept;
use hearth_reader::{bridge, files, hearth};
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

// `TRANSLATIONS`, every language of the interface, and `SOURCE`, that of its
// source text.
include!(concat!(env!("OUT_DIR"), "/translations.rs"));

static TYPEFACE: &[u8] = include_bytes!("../assets/manrope/Manrope.ttf");

#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// Shows the comics of these directories in place of those of the drives.
    #[arg(value_name = "DIRECTORY")]
    directories: Vec<PathBuf>,
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();
    match run(Cli::parse()) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(code) => {
            error!(code, "the event loop failed");
            ExitCode::FAILURE
        }
        Err(error) => {
            error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

/// The first of these languages that the interface speaks, and its translation.
fn interface(preferred: &[String]) -> (&'static str, &'static [u8]) {
    preferred
        .iter()
        .map(|tag| tag.split('-').next().unwrap_or(tag))
        .find_map(|language| TRANSLATIONS.iter().find(|(name, _)| *name == language))
        .copied()
        .unwrap_or(TRANSLATIONS[SOURCE])
}

fn run(cli: Cli) -> anyhow::Result<i32> {
    bridge::init();
    window::give_memory_back();
    let mut app = QGuiApplication::new();
    let (language, translation) = interface(&window::languages());
    window::install_translation(translation);
    window::install_typeface(TYPEFACE);
    let directory = files::state().ok_or_else(|| anyhow!("there is no home directory"))?;
    let books = files::data().ok_or_else(|| anyhow!("there is no home directory"))?;
    let store = Store::new(books.join("books"));
    let kept = Kept::new(directory);
    let places = kept
        .places()
        .context("cannot read where the books were left")?;
    let drives = Arc::new(Drives::new(DRIVES, places));
    let preferences = Preferences {
        pairs: true,
        arrangement: Arrangement::of_locale(language),
    };
    let table =
        Table::open(kept, store, drives, preferences).context("cannot read what was kept")?;
    let window = Window::open(table, cli.directories)?;
    info!("the window is open");
    let listener = window
        .listener()
        .ok_or_else(|| anyhow!("the window is gone"))?;
    hearth_controller::listen(&BUTTONS, !hearth::swaps_confirm(), listener)
        .context("cannot listen to the controllers")?;
    let app = app
        .as_mut()
        .ok_or_else(|| anyhow!("the Qt application could not be created"))?;
    Ok(app.exec())
}

const BUTTONS: [Button; 13] = [
    Button::Up,
    Button::Down,
    Button::Left,
    Button::Right,
    Button::Confirm,
    Button::Back,
    Button::Action,
    Button::Context,
    Button::Menu,
    Button::Previous,
    Button::Next,
    Button::LeftTrigger,
    Button::RightTrigger,
];
