use std::{fs, path::PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tw3k_faction_creator::{config, export, game, portraits};

#[derive(Parser)]
#[command(
    version,
    about = "Create a custom 190 CE faction for Total War: Three Kingdoms"
)]
struct Arguments {
    /// Three Kingdoms installation directory. Steam is detected automatically.
    #[arg(long, global = true)]
    game: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Export an existing faction configuration.
    Build {
        config: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Bring every character of an exported faction in step with its pack, into a new save
    /// beside the original: skills swapped in learned slots stay learned, and lost points
    /// come back as unspent ones.
    UpdateLatestSave {
        /// The exported faction pack, as the game's mod list turns it on.
        pack: PathBuf,
    },
    /// Restore the skill points a campaign save lost, into a new save beside it.
    ///
    /// Each character of an exported faction gets back, as unspent points, whatever they
    /// lack of their tree's free starting points and their rank's awards: points a
    /// re-exported pack took when it swapped a skill they had learned.
    RepairSkillPoints {
        save: PathBuf,
        /// The exported faction pack the save uses. Defaults to those the game turns on.
        #[arg(long)]
        pack: Option<PathBuf>,
        /// Where to write the repaired save. Defaults to beside the original.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Write the repaired save; without it, only report what would change.
        #[arg(long)]
        write: bool,
    },
    /// List the exported faction packs the game's mod list turns on.
    ActiveExports,
    /// List traits and their in-game artwork.
    Traits,
    /// List available vanilla or Workshop portraits.
    Portraits {
        #[arg(long)]
        pack: Option<PathBuf>,
    },
}

fn run() -> Result<()> {
    let args = Arguments::parse();
    let path = args
        .game
        .or_else(game::discover_game)
        .context("Choose the Three Kingdoms installation with --game.")?;
    let game = game::Game::open(&path)?;
    match args.command {
        Command::Build { config, output } => {
            let bytes = fs::read(&config).with_context(|| format!("Read {}", config.display()))?;
            let mut config: config::Config =
                serde_json::from_slice(&bytes).context("Read the faction configuration")?;
            config.resolve_pack_paths();
            let path = export::build(
                &game,
                config,
                &output.unwrap_or_else(config::output_dir),
                |message| eprintln!("{message}"),
            )?;
            println!("{}", path.display());
        }
        Command::RepairSkillPoints {
            save,
            pack,
            output,
            write,
        } => {
            use tw3k_faction_creator::save_repair;
            let trees = save_repair::Trees::installed(&game, pack.as_deref())?;
            let bytes = fs::read(&save).with_context(|| format!("Read {}", save.display()))?;
            let (repaired, report) = save_repair::repair(&bytes, &trees)?;
            for c in &report {
                println!(
                    "{}\trank {}\tlearned {}\tunspent {}\texpected {}\t+{}\tswapped {}\tremoved {}",
                    c.tree, c.rank, c.learned, c.unspent, c.expected, c.restored, c.swapped, c.removed
                );
            }
            let restored: u32 = report.iter().map(|c| c.restored).sum();
            if !report.iter().any(save_repair::Character::changed) {
                println!("The save already matches the pack: no skill points are missing.");
            } else if write {
                let path = output.unwrap_or_else(|| save_repair::output_path(&save));
                anyhow::ensure!(!path.exists(), "{} already exists", path.display());
                fs::write(&path, repaired).with_context(|| format!("Write {}", path.display()))?;
                println!("Repaired into {} ({restored} skill points restored)", path.display());
            } else {
                println!("{restored} skill points would be restored. Pass --write to save them.");
            }
        }
        Command::UpdateLatestSave { pack } => {
            use tw3k_faction_creator::save_repair::{LatestSave, update_latest_save};
            match update_latest_save(&game, &pack)? {
                LatestSave::PackNotActive => println!("The game's mod list does not turn this pack on."),
                LatestSave::NotFound => println!("No recent save holds this faction."),
                LatestSave::InStep(save) => println!("Already in step: {}", save.display()),
                LatestSave::Updated { save, backup, report } => {
                    for c in report.iter().filter(|c| c.changed()) {
                        println!("{}\t+{}\tswapped {}\tremoved {}", c.tree, c.restored, c.swapped, c.removed);
                    }
                    println!("Updated {} (original in {})", save.display(), backup.display());
                }
            }
        }
        Command::ActiveExports => {
            for path in game::active_exports() {
                println!("{}", path.display());
            }
        }
        Command::Traits => {
            for item in game.traits()? {
                println!(
                    "{}\t{}\t{}",
                    item.title,
                    item.key,
                    item.icon.as_deref().unwrap_or("")
                );
            }
        }
        Command::Portraits { pack } => {
            let pack = pack.as_deref().map(game::open_pack).transpose()?;
            for item in portraits::catalog(&game.pack, pack.as_ref())? {
                println!(
                    "{}\t{}\t{}\t{}",
                    item.label,
                    item.gender,
                    item.key,
                    if item.can_export {
                        "Playable"
                    } else if item.needs_model() {
                        "Choose model"
                    } else {
                        "Preview"
                    }
                );
            }
        }
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}
