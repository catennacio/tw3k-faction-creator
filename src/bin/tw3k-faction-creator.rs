#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;

use clap::Parser;

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Parser)]
#[command(version, about = "TW3K Faction Creator desktop editor")]
struct Arguments {
    #[arg(long)]
    game: Option<PathBuf>,
}

fn main() -> anyhow::Result<()> {
    tw3k_faction_creator::desktop::run(Arguments::parse().game)
}
