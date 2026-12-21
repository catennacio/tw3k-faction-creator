use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
};

use anyhow::{Context, Result, anyhow};
use rpfm_lib::{
    files::{
        Container, Decodeable, DecodeableExtraData, EncodeableExtraData, FileType, RFile,
        RFileDecoded, db::DB, loc::Loc, pack::Pack, table::DecodedData,
    },
    games::{
        GameInfo,
        pfh_file_type::PFHFileType,
        pfh_version::PFHVersion,
        supported_games::{KEY_THREE_KINGDOMS, SupportedGames},
    },
    schema::Schema,
};
use serde_json::{Map, Value};
use uuid::Uuid;

pub(crate) mod attribute_effects;
pub(crate) mod attributes;
pub(crate) mod career_search;
mod careers;
mod ceo;
pub use ceo::EffectLine;
pub(crate) mod historical_builds;
pub(crate) mod historical_officers;
pub(crate) mod skills;
pub use careers::Career;
mod equipment;
mod weapon_type;
pub use weapon_type::WeaponType;
mod traits;
pub(crate) mod units;
pub(crate) mod voice_lines;
pub(crate) mod voices;
pub(crate) use equipment::name_owners;
pub use equipment::{
    BattleEffect, Equipment, EquipmentCatalog, EquipmentMode, EquipmentSet, EquipmentStats,
    SetBonus,
};
pub use traits::{Trait, TraitCategory};

pub const MAP_IMAGE: &str = "campaign_maps/3k_dlc07_main_map/3k_main_minimap.png";
const CEO_LOC: &str = "text/db/ceo_nodes__.loc";
const STEAM_APP: u32 = 779340;

static SUPPORTED: LazyLock<SupportedGames> = LazyLock::new(SupportedGames::default);
static SCHEMA: LazyLock<Result<Schema, String>> = LazyLock::new(|| {
    ron::from_str(include_str!("data/schema_3k.ron")).map_err(|error| error.to_string())
});

pub type Row = Map<String, Value>;
pub type Localization = BTreeMap<String, String>;

fn info() -> &'static GameInfo {
    SUPPORTED.game(KEY_THREE_KINGDOMS).unwrap()
}

fn schema() -> Result<&'static Schema> {
    SCHEMA
        .as_ref()
        .map_err(|error| anyhow!("Bundled Three Kingdoms schema: {error}"))
}

pub fn discover_game() -> Option<PathBuf> {
    let native = steamlocate::SteamDir::locate()
        .ok()
        .and_then(|steam| steam.find_app(STEAM_APP).ok().flatten())
        .map(|(app, library)| library.resolve_app_dir(&app))
        .filter(|path| path.join("data").join("database.pack").is_file());
    native.or_else(|| {
        wine_steam_roots().into_iter().find_map(|steam| {
            let game = steam
                .join("steamapps")
                .join("common")
                .join("Total War THREE KINGDOMS");
            game.join("data")
                .join("database.pack")
                .is_file()
                .then_some(game)
        })
    })
}

/// Wine prefixes (CrossOver bottles, Whisky, plain Wine), where the Windows build of
/// Three Kingdoms runs on macOS and Linux.
fn wine_prefixes() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let mut prefixes: Vec<PathBuf> = Vec::new();
    for bottles in [
        home.join("Library/Application Support/CrossOver/Bottles"),
        home.join("Library/Containers/com.isaacmarovitz.Whisky/Bottles"),
    ] {
        prefixes.extend(read_dir(&bottles).filter(|path| path.is_dir()));
    }
    prefixes.push(home.join(".wine"));
    prefixes.retain(|prefix| prefix.join("drive_c").is_dir());
    prefixes
}

/// Steam installs inside Wine prefixes.
fn wine_steam_roots() -> Vec<PathBuf> {
    wine_prefixes()
        .into_iter()
        .flat_map(|prefix| {
            ["Program Files (x86)", "Program Files"]
                .map(|programs| prefix.join("drive_c").join(programs).join("Steam"))
        })
        .filter(|steam| steam.join("steamapps").is_dir())
        .collect()
}

/// Every Steam library on this machine, native and inside Wine prefixes.
fn steam_roots() -> Vec<PathBuf> {
    let mut roots = wine_steam_roots();
    if let Ok(steam) = steamlocate::SteamDir::locate()
        && let Ok(libraries) = steam.libraries()
    {
        roots.extend(libraries.flatten().map(|library| library.path().to_owned()));
    }
    roots
}

/// Maps a pack path saved on another system to the same file on this one. Projects saved
/// by the Windows build store paths such as `C:\Program Files (x86)\Steam\...`, which
/// on macOS live inside a CrossOver or Wine prefix, or in another Steam library.
pub fn resolve_pack_path(path: &Path) -> PathBuf {
    if path.is_file() {
        return real_path(path);
    }
    let text = path.to_string_lossy().replace('\\', "/");
    let bytes = text.as_bytes();
    if bytes.len() > 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/' {
        let drive = bytes[0].to_ascii_lowercase() as char;
        let rest = &text[3..];
        for prefix in wine_prefixes() {
            for root in [
                prefix.join("dosdevices").join(format!("{drive}:")),
                prefix.join(format!("drive_{drive}")),
            ] {
                let candidate = root.join(rest);
                if candidate.is_file() {
                    return real_path(&candidate);
                }
            }
        }
    }
    // The same Workshop item or game file in any Steam library on this machine.
    if let Some(at) = text.to_ascii_lowercase().rfind("/steamapps/") {
        let relative = &text[at + "/steamapps/".len()..];
        for root in steam_roots() {
            let candidate = root.join("steamapps").join(relative);
            if candidate.is_file() {
                return real_path(&candidate);
            }
        }
    }
    path.to_owned()
}

/// One spelling for each file on disk. A Wine prefix reaches its C: drive through both
/// `dosdevices/c:` and `drive_c`, and two spellings of one pack would be read twice.
/// Windows keeps the path as given: canonical paths there carry a `\\?\` prefix.
pub fn real_path(path: &Path) -> PathBuf {
    #[cfg(not(windows))]
    if let Ok(real) = fs::canonicalize(path) {
        return real;
    }
    path.to_owned()
}

/// The game's user folders (`AppData/Roaming/The Creative Assembly`), in Wine prefixes and,
/// on Windows, the user's own.
fn creative_assembly_folders() -> Vec<PathBuf> {
    let mut roaming: Vec<PathBuf> = wine_prefixes()
        .into_iter()
        .flat_map(|prefix| read_dir(&prefix.join("drive_c").join("users")).collect::<Vec<_>>())
        .map(|user| user.join("AppData").join("Roaming"))
        .collect();
    roaming.extend(std::env::var_os("APPDATA").map(PathBuf::from));
    roaming
        .into_iter()
        .map(|folder| folder.join("The Creative Assembly"))
        .filter(|folder| folder.is_dir())
        .collect()
}

/// The player's Three Kingdoms campaign saves, newest first.
pub fn campaign_saves() -> Vec<PathBuf> {
    let mut saves: Vec<(Option<std::time::SystemTime>, PathBuf)> = creative_assembly_folders()
        .into_iter()
        .flat_map(|folder| read_dir(&folder.join("ThreeKingdoms").join("save_games")).collect::<Vec<_>>())
        .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("save")))
        .map(|path| (modified(&path), path))
        .collect();
    saves.sort_by(|a, b| b.0.cmp(&a.0));
    saves.into_iter().map(|(_, path)| path).collect()
}

/// The battle unit size the player has set in the game's options: 0 small, 1 medium,
/// 2 large, 3 ultra, 4 extreme. The most recently saved preferences win.
pub fn unit_size() -> Option<u8> {
    let mut files: Vec<PathBuf> = creative_assembly_folders()
        .into_iter()
        .map(|folder| {
            folder
                .join("ThreeKingdoms")
                .join("scripts")
                .join("preferences.script.txt")
        })
        .filter(|path| path.is_file())
        .collect();
    files.sort_by_key(|path| fs::metadata(path).and_then(|m| m.modified()).ok());
    let text = fs::read_to_string(files.last()?).ok()?;
    text.lines().find_map(|line| {
        line.trim()
            .strip_prefix("gfx_unit_size ")?
            .split(';')
            .next()?
            .trim()
            .parse()
            .ok()
    })
}

/// The mod packs the game runs with, highest priority first: the list the game was last
/// launched with, from the official launcher or from TK Mod Manager, whichever was saved
/// most recently. Faction packs this app exports are left out, as the app reads the
/// campaign without them. Empty when no mod list is found.
pub fn active_mods() -> Vec<PathBuf> {
    active_packs()
        .into_iter()
        .filter(|path| !is_own_export(path))
        .collect()
}

/// The faction packs this app exported that the game has turned on.
pub fn active_exports() -> Vec<PathBuf> {
    active_packs()
        .into_iter()
        .filter(|path| is_own_export(path))
        .collect()
}

/// Every pack the player's newest mod list turns on, in its order.
fn active_packs() -> Vec<PathBuf> {
    let mut lists: Vec<_> = [launcher_mods(), mod_manager_mods()]
        .into_iter()
        .flatten()
        .collect();
    lists.sort_by_key(|(saved, _)| *saved);
    lists.pop().map(|(_, mods)| mods).unwrap_or_default()
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Whether `path` is a faction pack this app exported, such as
/// `!!!tw3k_fc_jade_crane_society_190e.pack`.
fn is_own_export(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase());
    name.is_some_and(|name| {
        let name = name.trim_start_matches('!');
        name.starts_with("tw3k_fc_")
            && ["_190e.pack", "_trom.pack", "_vanilla.pack"]
                .iter()
                .any(|end| name.ends_with(end))
    })
}

/// The mods the official launcher has turned on, with when its list was saved.
fn launcher_mods() -> Option<(Option<std::time::SystemTime>, Vec<PathBuf>)> {
    let mut lists: Vec<PathBuf> = Vec::new();
    for folder in creative_assembly_folders() {
        let launcher = folder.join("Launcher");
        lists.extend(read_dir(&launcher).filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with("moddata.dat"))
        }));
    }
    // The most recently saved list is the one the launcher uses now.
    lists.sort_by_key(|path| fs::metadata(path).and_then(|m| m.modified()).ok());
    let list = lists.last()?;
    let entries = fs::read_to_string(list)
        .map_err(anyhow::Error::from)
        .and_then(|text| Ok(serde_json::from_str::<Vec<serde_json::Value>>(&text)?))
        .ok()?;
    let mut mods: Vec<(i64, PathBuf)> = entries
        .iter()
        .filter(|entry| entry["game"].as_str() == Some("threekingdoms"))
        .filter(|entry| entry["active"].as_bool() == Some(true))
        .filter_map(|entry| {
            let path = resolve_pack_path(Path::new(entry["packfile"].as_str()?));
            path.is_file()
                .then(|| (entry["order"].as_i64().unwrap_or(i64::MAX), path))
        })
        .collect();
    mods.sort_by_key(|(order, _)| *order);
    Some((
        modified(list),
        mods.into_iter().map(|(_, path)| path).collect(),
    ))
}

/// TK Mod Manager's mod list: it writes `tkmm_mods.txt` beside the game and launches the
/// game with it, as `add_working_directory "<folder>";` lines naming where packs live and
/// `mod "<pack>";` lines, highest priority first. Packs are looked up in those folders,
/// then in the game's `data` folder. Returns the newest list, with when it was saved.
fn mod_manager_mods() -> Option<(Option<std::time::SystemTime>, Vec<PathBuf>)> {
    let mut lists: Vec<PathBuf> = steam_roots()
        .into_iter()
        .map(|root| {
            root.join("steamapps")
                .join("common")
                .join("Total War THREE KINGDOMS")
                .join("tkmm_mods.txt")
        })
        .filter(|path| path.is_file())
        .collect();
    lists.sort_by_key(|path| modified(path));
    let list = lists.pop()?;
    let text = fs::read_to_string(&list).ok()?;
    let data = list.parent()?.join("data");
    let quoted = |line: &str, command: &str| {
        let rest = line.trim().strip_prefix(command)?.trim();
        let rest = rest.trim_end_matches(';').trim();
        Some(rest.strip_prefix('"')?.strip_suffix('"')?.to_owned())
    };
    let folders: Vec<String> = text
        .lines()
        .filter_map(|line| quoted(line, "add_working_directory"))
        .map(|folder| folder.replace('\\', "/").trim_end_matches('/').to_owned())
        .collect();
    let mods = text
        .lines()
        .filter_map(|line| quoted(line, "mod"))
        .filter_map(|name| {
            folders
                .iter()
                .map(|folder| resolve_pack_path(Path::new(&format!("{folder}/{name}"))))
                .chain(std::iter::once(data.join(&name)))
                .find(|path| path.is_file())
        })
        .collect();
    Some((modified(&list), mods))
}

pub fn workshop_packs() -> Vec<PathBuf> {
    let mut files = BTreeSet::new();
    for root in steam_roots() {
        let content = root
            .join("steamapps")
            .join("workshop")
            .join("content")
            .join(STEAM_APP.to_string());
        for folder in read_dir(&content).filter(|path| path.is_dir()) {
            files.extend(
                read_dir(&folder)
                    .filter(|path| {
                        path.is_file()
                            && path
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("pack"))
                    })
                    .map(|path| real_path(&path)),
            );
        }
    }
    let mut files: Vec<_> = files.into_iter().collect();
    files.sort_by_cached_key(|path| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    });
    files
}

fn read_dir(path: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
}

pub struct Game {
    pub pack: Arc<Pack>,
    pub loc: Localization,
    local_en: PathBuf,
}

impl Game {
    pub(crate) fn relationship_labels<'a>(
        &self,
        packs: impl IntoIterator<Item = &'a Pack>,
    ) -> Result<Localization> {
        let english = open_pack(&self.local_en)?;
        let mut loc = localization(&english, "text/db/names__.loc")?;
        loc.extend(localization(&english, "text/db/factions__.loc")?);
        for pack in packs {
            let mut paths = pack
                .files()
                .keys()
                .filter(|p| p.ends_with(".loc"))
                .collect::<Vec<_>>();
            paths.sort();
            for path in paths {
                loc.extend(localization(pack, path)?.into_iter().filter(|(k, _)| {
                    k.starts_with("names_name_") || k.starts_with("factions_screen_name_")
                }));
            }
        }
        Ok(loc)
    }
    /// Commandery, region, building and faction names for the settlement map's hover cards: the base game's
    /// English text, then any overlay `packs`' own, which win.
    pub(crate) fn settlement_labels<'a>(
        &self,
        packs: impl IntoIterator<Item = &'a Pack>,
    ) -> Result<Localization> {
        let wanted = |k: &str| {
            [
                "provinces_onscreen_",
                "regions_onscreen_",
                "building_culture_variants_name_",
                "factions_screen_name_",
            ]
            .iter()
            .any(|prefix| k.starts_with(prefix))
        };
        let english = open_pack(&self.local_en)?;
        let mut loc = localization(&english, "text/db/provinces__.loc")?;
        loc.extend(localization(&english, "text/db/regions__.loc")?);
        loc.extend(localization(&english, "text/db/factions__.loc")?);
        loc.extend(localization(
            &english,
            "text/db/building_culture_variants__.loc",
        )?);
        loc.retain(|k, _| wanted(k));
        for pack in packs {
            let mut paths = pack
                .files()
                .keys()
                .filter(|p| p.ends_with(".loc"))
                .collect::<Vec<_>>();
            paths.sort();
            for path in paths {
                loc.extend(
                    localization(pack, path)?
                        .into_iter()
                        .filter(|(k, _)| wanted(k)),
                );
            }
        }
        Ok(loc)
    }
    /// Opens the installed base game. Campaign overlays are selected by each project.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with(path, &|_| {})
    }

    /// Like [`Game::open`], reporting each step as it starts.
    pub fn open_with(path: &Path, report: &dyn Fn(String)) -> Result<Self> {
        report("Reading the game files".into());
        let pack = read_ca_packs(path)
            .with_context(|| format!("Read the Three Kingdoms game files in {}", path.display()))?;
        let local_en = path.join("data/local_en.pack");
        report("Reading the game's text".into());
        let loc = match localization(&pack, CEO_LOC) {
            Ok(loc) => loc,
            Err(_) => localization(&open_pack(&local_en)?, CEO_LOC)
                .context("Read the game's character and ancillary names")?,
        };
        Ok(Self {
            pack: Arc::new(pack),
            loc,
            local_en,
        })
    }
}

impl Game {
    /// The game's description of each class, keyed by subtype, as its character
    /// tooltip shows under the class title.
    pub fn class_descriptions(&self) -> BTreeMap<String, String> {
        const PATH: &str = "text/db/ui_unit_groupings__.loc";
        let text = localization(&self.pack, PATH)
            .or_else(|_| localization(&open_pack(&self.local_en)?, PATH))
            .unwrap_or_default();
        crate::config::CLASSES
            .iter()
            .filter_map(|(subtype, ..)| {
                let element = subtype.trim_start_matches("3k_general_");
                // The game names the strategist's grouping by role as well as element.
                let value = [
                    format!("ui_unit_groupings_tooltip_3k_main_hero_{element}"),
                    format!("ui_unit_groupings_tooltip_3k_main_hero_strategist_{element}"),
                ]
                .iter()
                .find_map(|key| text.get(key))?;
                // Some lines have doubled spaces between sentences.
                let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
                (!value.is_empty()).then(|| ((*subtype).to_owned(), value))
            })
            .collect()
    }
}

/// The game's own packs merged into one, as `Pack::read_and_merge_ca_packs` reads them.
/// rpfm's merge copies every file entry and keeps the source packs until it finishes,
/// briefly doubling the ~300,000-entry index. This moves the entries instead.
fn read_ca_packs(game_path: &Path) -> Result<Pack> {
    let game = info();
    let paths = game.ca_packs_paths(game_path)?;
    anyhow::ensure!(!paths.is_empty(), "No game packs found");
    let read = |path: &PathBuf| -> Result<Pack> {
        let file = fs::File::open(path).with_context(|| format!("Open {}", path.display()))?;
        let timestamp = rpfm_lib::utils::last_modified_time_from_file(&file)?;
        let disk_path = path.to_string_lossy().replace('\\', "/");
        let mut extra = DecodeableExtraData::default();
        extra.set_lazy_load(true);
        extra.set_game_info(Some(game));
        extra.set_disk_file_path(Some(&disk_path));
        extra.set_timestamp(timestamp);
        // Only the merged pack needs a path cache.
        extra.set_skip_path_cache_generation(true);
        Ok(Pack::decode(
            &mut std::io::BufReader::new(file),
            &Some(extra),
        )?)
    };
    let mut packs = std::thread::scope(|scope| {
        let readers: Vec<_> = paths
            .iter()
            .map(|path| scope.spawn(move || read(path)))
            .collect();
        readers
            .into_iter()
            .map(|reader| {
                reader
                    .join()
                    .map_err(|_| anyhow!("A pack reader panicked"))?
            })
            .collect::<Result<Vec<_>>>()
    })?;
    // Same precedence as rpfm: a later pack type wins, and within a type the earlier path.
    packs.sort_by(|a, b| {
        a.pfh_file_type()
            .cmp(&b.pfh_file_type())
            .then_with(|| b.disk_file_path().cmp(a.disk_file_path()))
    });
    packs.retain(|pack| pack.pfh_file_type() != PFHFileType::Mod);
    let names: Vec<String> = packs.iter().map(|pack| pack.disk_file_name()).collect();
    let mut dependencies = Vec::new();
    for pack in &packs {
        for dependency in pack.dependencies() {
            if !names.contains(&dependency.1) && !dependencies.contains(dependency) {
                dependencies.push(dependency.clone());
            }
        }
    }
    let mut merged = Pack::default();
    for mut pack in packs {
        let files = std::mem::take(pack.files_mut());
        drop(pack);
        merged.files_mut().extend(files);
    }
    merged.set_dependencies(dependencies);
    merged.set_pfh_file_type(PFHFileType::Release);
    merged.set_pfh_version(game.pfh_version_by_file_type(PFHFileType::Release));
    merged.paths_cache_generate();
    Ok(merged)
}

pub fn open_pack(path: &Path) -> Result<Pack> {
    Pack::read_and_merge(&[path.to_owned()], info(), true, false, true)
        .with_context(|| format!("Open pack {}", path.display()))
}

pub fn template() -> Result<Pack> {
    // The PFH5 reader resolves file offsets through a backing file even in eager mode.
    let mut template = tempfile::Builder::new()
        .prefix("tw3kfc-template-")
        .suffix(".pack")
        .tempfile()?;
    template.write_all(include_bytes!("data/hepu-template.pack"))?;
    template.flush()?;
    Pack::read_and_merge(&[template.path().to_owned()], info(), false, false, true)
        .context("Read the bundled Hepu campaign template")
}

pub fn new_pack(name: &str) -> Pack {
    let mut pack = Pack::new_with_name_and_version(name, PFHVersion::PFH5);
    pack.set_pfh_file_type(PFHFileType::Mod);
    pack
}

pub fn save(pack: &mut Pack, path: &Path) -> Result<()> {
    let mut extra = EncodeableExtraData::new_from_game_info(info());
    extra.set_regenerate_table_guid(false);
    pack.save(Some(path), info(), &Some(extra))
        .context("Save mod pack")
}

pub fn raw(pack: &Pack, path: &str) -> Result<Vec<u8>> {
    pack.file(path, true)
        .cloned()
        .with_context(|| format!("Pack is missing {path}"))?
        .encode(&None, false, false, true)?
        .with_context(|| format!("Read {path} from pack"))
}

pub fn add(pack: &mut Pack, path: &str, bytes: &[u8]) -> Result<()> {
    pack.insert(RFile::new_from_vec(bytes, FileType::Unknown, 0, path))?;
    Ok(())
}

pub fn db_path(table: &str, suffix: &str) -> String {
    format!("db/{table}_tables/{suffix}")
}

pub(crate) fn record_id(key: &str) -> i32 {
    let hash = Uuid::new_v5(&Uuid::NAMESPACE_URL, key.as_bytes());
    i32::from_le_bytes(hash.as_bytes()[..4].try_into().unwrap()) & i32::MAX
}

fn decoded(pack: &Pack, path: &str) -> Result<RFileDecoded> {
    let mut extra = DecodeableExtraData::default();
    extra.set_schema(Some(schema()?));
    extra.set_game_info(Some(info()));
    pack.file(path, true)
        .cloned()
        .with_context(|| format!("Pack is missing {path}"))?
        .decode(&Some(extra), false, true)
        .with_context(|| format!("Decode {path}"))?
        .with_context(|| format!("No decoded contents for {path}"))
}

pub fn localization(pack: &Pack, path: &str) -> Result<Localization> {
    let RFileDecoded::Loc(loc) = decoded(pack, path)? else {
        anyhow::bail!("{path} is not localization");
    };
    Ok(loc
        .data()
        .iter()
        .map(|row| {
            (
                row[0].data_to_string().into_owned(),
                row[1].data_to_string().into_owned(),
            )
        })
        .collect())
}

pub fn add_loc(pack: &mut Pack, path: &str, rows: Localization) -> Result<()> {
    let mut loc = Loc::new();
    let data = rows
        .into_iter()
        .map(|(key, value)| {
            vec![
                DecodedData::StringU16(key),
                DecodedData::StringU16(value),
                DecodedData::Boolean(false),
            ]
        })
        .collect::<Vec<_>>();
    loc.set_data(&data)?;
    pack.insert(RFile::new_from_decoded(&RFileDecoded::Loc(loc), 0, path))?;
    Ok(())
}

fn value(cell: &DecodedData) -> Value {
    use DecodedData::*;
    match cell {
        Boolean(value) => Value::from(*value),
        F32(value) => Value::from(*value),
        F64(value) => Value::from(*value),
        I16(value) | OptionalI16(value) => Value::from(*value),
        I32(value) | OptionalI32(value) => Value::from(*value),
        I64(value) | OptionalI64(value) => Value::from(*value),
        SequenceU16(value) | SequenceU32(value) => Value::from(value.clone()),
        _ => Value::from(cell.data_to_string().into_owned()),
    }
}

pub fn rows(pack: &Pack, table: &str) -> Result<Vec<Row>> {
    rows_at(pack, &db_path(table, "data__"))
}

pub fn rows_at(pack: &Pack, path: &str) -> Result<Vec<Row>> {
    let RFileDecoded::DB(table) = decoded(pack, path)? else {
        anyhow::bail!("{path} is not a database table");
    };
    let fields = table.definition().fields_processed();
    Ok(table
        .data()
        .iter()
        .map(|row| {
            fields
                .iter()
                .zip(row)
                .map(|(field, cell)| (field.name().to_owned(), value(cell)))
                .collect()
        })
        .collect())
}

pub fn add_rows(pack: &mut Pack, table: &str, suffix: &str, rows: Vec<Row>) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let name = format!("{table}_tables");
    let schema = schema()?;
    // The shared schema also includes Assembly Kit and later, unused definitions.
    let campaign_version = match table {
        "faction_uniform_colours"
        | "pooled_resource_factors"
        | "campaign_group_pooled_resources"
        | "cdir_events_dilemma_option_junctions"
        | "cdir_events_dilemma_payloads" => Some(0),
        "dilemmas" => Some(1),
        "political_parties" => Some(6),
        _ => None,
    };
    let definition = schema
        .definitions_by_table_name(&name)
        .and_then(|versions| {
            versions
                .iter()
                .filter(|def| campaign_version.is_none_or(|version| *def.version() == version))
                .max_by_key(|def| def.version())
        })
        .with_context(|| format!("No database schema for {table}"))?;
    write_db_rows(pack, table, suffix, rows, DB::new(definition, None, &name))
}

pub(crate) fn add_rows_like(
    pack: &mut Pack,
    table: &str,
    suffix: &str,
    rows: Vec<Row>,
    source: &Pack,
    path: &str,
) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let RFileDecoded::DB(source) = decoded(source, path)? else {
        anyhow::bail!("{path} is not a database table");
    };
    let db = DB::new(source.definition(), None, &format!("{table}_tables"));
    write_db_rows(pack, table, suffix, rows, db)
}

pub(crate) fn row_keys(source: &Pack, path: &str) -> Result<Vec<String>> {
    let RFileDecoded::DB(db) = decoded(source, path)? else {
        anyhow::bail!("{path} is not a database table");
    };
    Ok(db
        .definition()
        .fields_processed()
        .into_iter()
        .filter(|field| field.is_key(None))
        .map(|field| field.name().to_owned())
        .collect())
}

pub(crate) fn table_is_empty(source: &Pack, path: &str) -> Result<bool> {
    let bytes = raw(source, path)?;
    Ok(DB::read_header(&mut std::io::Cursor::new(bytes))?.3 == 0)
}

fn write_db_rows(
    pack: &mut Pack,
    table: &str,
    suffix: &str,
    rows: Vec<Row>,
    mut db: DB,
) -> Result<()> {
    let definition = db.definition();
    let columns: BTreeMap<_, _> = definition
        .fields_processed()
        .iter()
        .enumerate()
        .map(|(i, field)| (field.name(), (i, field.field_type())))
        .collect();
    let mut records = Vec::with_capacity(rows.len());
    for row in rows {
        let mut record = db.new_row();
        for (field, value) in row {
            let Some((index, kind)) = columns.get(field.as_str()) else {
                continue;
            };
            let source = match value {
                Value::Bool(flag) => DecodedData::Boolean(flag),
                Value::Number(ref number) => {
                    if let Some(integer) = number.as_i64() {
                        DecodedData::I64(integer)
                    } else {
                        DecodedData::F64(number.as_f64().unwrap_or_default())
                    }
                }
                Value::String(text) => DecodedData::StringU8(text),
                Value::Array(bytes) => {
                    let bytes = bytes
                        .iter()
                        .map(|value| value.as_u64().unwrap_or_default() as u8)
                        .collect();
                    record[*index] = match record[*index] {
                        DecodedData::SequenceU16(_) => DecodedData::SequenceU16(bytes),
                        DecodedData::SequenceU32(_) => DecodedData::SequenceU32(bytes),
                        _ => anyhow::bail!("Unexpected nested record in {table}.{field}"),
                    };
                    continue;
                }
                _ => continue,
            };
            record[*index] = source
                .convert_between_types(kind)
                .with_context(|| format!("Encode {table}.{field}"))?;
        }
        records.push(record);
    }
    db.set_data(&records)?;
    pack.insert(RFile::new_from_decoded(
        &RFileDecoded::DB(db),
        0,
        &db_path(table, suffix),
    ))?;
    Ok(())
}

pub fn field<'a>(row: &'a Row, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub fn set(row: &mut Row, key: &str, value: impl Into<Value>) {
    row.insert(key.into(), value.into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_packs_merge_like_rpfm() -> Result<()> {
        let Some(path) = discover_game() else {
            eprintln!("Three Kingdoms is not installed; skipping");
            return Ok(());
        };
        let ours = read_ca_packs(&path)?;
        let theirs = Pack::read_and_merge_ca_packs(info(), &path)?;
        assert_eq!(ours.files().len(), theirs.files().len());
        for (key, file) in theirs.files() {
            assert!(ours.files().get(key) == Some(file), "{key} differs");
        }
        assert_eq!(ours.paths(), theirs.paths());
        assert_eq!(ours.dependencies(), theirs.dependencies());
        assert_eq!(ours.pfh_version(), theirs.pfh_version());
        Ok(())
    }

    #[test]
    fn exported_faction_packs_are_not_read_as_mods() {
        for (name, own) in [
            ("!!!tw3k_fc_way_of_the_heaven_190e.pack", true),
            ("!tw3k_fc_jade_crane_society_trom.pack", true),
            ("tw3k_fc_white_lotus_vanilla.pack", true),
            ("!!190_expanded_with_characters.pack", false),
            ("[mod]Lady_bian_FLC.pack", false),
        ] {
            assert_eq!(is_own_export(Path::new(name)), own, "{name}");
        }
    }

    #[test]
    fn campaign_tables_use_retail_db_versions() -> Result<()> {
        let mut pack = new_pack("versions.pack");
        let extra = Some(EncodeableExtraData::new_from_game_info(info()));
        for (table, version) in [
            ("faction_uniform_colours", 0),
            ("political_parties", 6),
            ("pooled_resource_factors", 0),
            ("campaign_group_pooled_resources", 0),
            ("dilemmas", 1),
            ("cdir_events_dilemma_choice_details", 2),
            ("cdir_events_dilemma_option_junctions", 0),
            ("cdir_events_dilemma_payloads", 0),
            ("campaign_payload_ui_details", 2),
            ("building_chains", 6),
            ("building_chain_availability_set_ids", 0),
            ("building_superchains", 2),
            ("building_ui_groups_to_superchains", 0),
            ("building_effects_junction", 5),
            ("effect_bonus_value_pooled_resource_factor_junctions", 1),
            ("slot_template_to_building_superchain_junctions", 0),
        ] {
            add_rows(&mut pack, table, "fixture", vec![Row::new()])?;
            let mut file = pack
                .file(&db_path(table, "fixture"), false)
                .unwrap()
                .clone();
            let bytes = file.encode(&extra, false, false, true)?.unwrap();
            let (written, _, _, _) = DB::read_header(&mut std::io::Cursor::new(bytes))?;
            assert_eq!(written, version, "{table}");
        }
        Ok(())
    }
}
