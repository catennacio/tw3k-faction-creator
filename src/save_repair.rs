//! Keeps a campaign save in step with a re-exported faction pack.
//!
//! A save keeps each learned skill as its skill and the slot it sits in. When a
//! re-exported pack swaps the skill in a slot a character learned, the game no longer
//! finds that skill in the tree, drops it and keeps no refund. The repair moves every
//! learned slot to the skill the tree now holds there, at the same level, removes slots
//! the tree no longer has, and then gives back as unspent points whatever a character
//! lacks of their tree's free starting points plus every point their rank has awarded.

use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result, ensure};
use rpfm_lib::files::pack::Pack;

use crate::{
    caab::{Document, Edit, Node, integer},
    game::{self, Game, field},
    startpos::{compression_record, open_world},
    unlocks::Sources,
};

/// One character of an exported faction that the repair checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Character {
    /// The character's skill tree, such as `sects_..._officer_8_skills_romance`.
    pub tree: String,
    pub rank: u8,
    /// Skill levels learned, free starting ones included, once the slots are in step.
    pub learned: u32,
    pub unspent: u32,
    /// What the free starting points and the rank's awards add up to.
    pub expected: u32,
    /// Points the repair adds to `unspent`.
    pub restored: u32,
    /// Learned slots moved to the skill the tree now holds there.
    pub swapped: u32,
    /// Learned slots the tree no longer has, removed and refunded.
    pub removed: u32,
}

impl Character {
    pub fn changed(&self) -> bool {
        self.restored > 0 || self.swapped > 0 || self.removed > 0
    }
}

/// A slot of a tree: its tier and its indent's bits, as the save keeps them.
type Slot = (u32, u32);

#[derive(Clone)]
struct Tree {
    /// Free starting points.
    free: u32,
    /// Skill points a general has received by each rank, 1 to 10.
    awards: BTreeMap<u8, u8>,
    /// The skill in each slot and its highest level.
    slots: BTreeMap<Slot, (String, u32)>,
}

/// The skill trees of exported factions, as their packs now define them.
#[derive(Clone)]
pub struct Trees {
    trees: BTreeMap<String, Tree>,
}

impl Trees {
    /// The trees of the exported faction packs the game has turned on, or of `pack`.
    pub fn installed(game: &Game, pack: Option<&Path>) -> Result<Self> {
        let paths = match pack {
            Some(path) => vec![path.to_owned()],
            None => game::active_exports(),
        };
        ensure!(
            !paths.is_empty(),
            "No exported faction pack is turned on in the game's mod list. Choose one with --pack."
        );
        let mods: Vec<Pack> = game::active_mods()
            .iter()
            .rev()
            .filter_map(|path| game::open_pack(path).ok())
            .collect();
        let workshop = game::workshop_packs();
        let mut trees = BTreeMap::new();
        for path in paths {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let campaign = if name.ends_with("_190e.pack") {
                crate::expanded::packs(&workshop)?.to_vec()
            } else if name.ends_with("_trom.pack") {
                crate::trom::packs(&workshop)?.to_vec()
            } else {
                Vec::new()
            };
            let campaign = campaign
                .iter()
                .map(|path| game::open_pack(path))
                .collect::<Result<Vec<_>>>()?;
            let campaign: Vec<&Pack> = campaign.iter().collect();
            let awards = crate::game::skills::rank_points(&game.pack, &campaign, &mods)?;
            let levels = crate::game::skills::skill_levels(&Sources::new(
                &game.pack,
                campaign.iter().copied().chain(mods.iter()),
            ))?;
            let pack = game::open_pack(&path)?;
            for (key, (free, slots)) in exported_trees(&pack, &levels)? {
                trees.insert(
                    key,
                    Tree {
                        free,
                        awards: awards.clone(),
                        slots,
                    },
                );
            }
        }
        Ok(Self { trees })
    }
}

/// Each skill tree a faction pack exports: its free starting points and its slots.
#[allow(clippy::type_complexity)]
fn exported_trees(
    pack: &Pack,
    levels: &BTreeMap<String, i64>,
) -> Result<BTreeMap<String, (u32, BTreeMap<Slot, (String, u32)>)>> {
    let mut trees: BTreeMap<String, (u32, BTreeMap<Slot, (String, u32)>)> = BTreeMap::new();
    for path in pack.files().keys() {
        if !path.starts_with("db/character_skill_nodes_tables/") {
            continue;
        }
        for row in game::rows_at(pack, path)? {
            let tree = trees
                .entry(field(&row, "character_skill_node_set_key").to_owned())
                .or_default();
            let points = row["points_on_creation"].as_i64().unwrap_or_default();
            tree.0 += u32::try_from(points.max(0))?;
            let skill = field(&row, "character_skill_key");
            let tier = row["tier"].as_f64().unwrap_or_default() as u32;
            let indent = (row["indent"].as_f64().unwrap_or_default() as f32).to_bits();
            let most = levels.get(skill).copied().unwrap_or(1).max(1);
            tree.1
                .insert((tier, indent), (skill.to_owned(), u32::try_from(most)?));
        }
    }
    Ok(trees)
}

/// A save's outer document and its decompressed campaign world.
struct Save {
    outer: Document,
    world: Document,
}

impl Save {
    fn read(bytes: &[u8]) -> Result<Self> {
        let outer = Document::read(bytes).context("Read the save")?;
        let container = outer.one(&outer.root, "COMPRESSED_DATA")?;
        let world = open_world(
            &outer.data[..container.end()],
            container.fields().first().context("Empty save world")?.start,
        )
        .context("Decompress the save's campaign world")?;
        Ok(Self {
            outer,
            world: Document::read(&world).context("Read the save's campaign world")?,
        })
    }

    /// Writes `world` back into the save in place of its campaign world.
    fn write(&self, world: Vec<u8>) -> Result<Vec<u8>> {
        let outer = &self.outer;
        let container = outer.one(&outer.root, "COMPRESSED_DATA")?;
        let mut bytes = outer.data[container.start..container.fields()[0].start - 5].to_vec();
        bytes.extend(compression_record(&outer.data[..container.end()], &world)?);
        let mut edit = Edit::new(outer);
        edit.replace(container, bytes);
        edit.finish()
    }
}

/// One learned slot of a save: its skill, tier, indent and level.
struct Learned {
    skill: String,
    tier: u32,
    indent: f32,
    level: u32,
}

/// A character's skill record: its tree, unspent points, rank and learned slots.
fn skill_record<'a>(
    world: &'a Document,
    skills: &'a Node,
) -> Option<(&'a str, &'a Node, u8, Option<&'a Node>, Vec<Learned>)> {
    let fields = skills.fields();
    let tree = world.text(fields.get(1)?)?;
    let unspent = fields.get(4)?;
    world.number(unspent)?;
    let rank = u8::try_from(world.number(fields.get(5)?)?).ok()?;
    let block = world.find(skills, "CAMPAIGN_SKILLS_BLOCK").into_iter().next();
    let learned = block
        .map_or(Some(Vec::new()), |block| {
            block
                .groups
                .iter()
                .map(|group| {
                    Some(Learned {
                        skill: world.text(group.first()?)?.to_owned(),
                        tier: world.number(group.get(1)?)?,
                        indent: world.float(group.get(2)?)?,
                        level: world.number(group.get(3)?)?,
                    })
                })
                .collect::<Option<Vec<_>>>()
        })?;
    Some((tree, unspent, rank, block, learned))
}

/// The save with every exported character's learned slots in step with their tree and
/// their lost points restored, and what it found. The bytes are the save itself when
/// nothing needed to change.
pub fn repair(bytes: &[u8], trees: &Trees) -> Result<(Vec<u8>, Vec<Character>)> {
    let save = Save::read(bytes)?;
    let world = &save.world;
    let mut edit = Edit::new(world);
    let mut report = Vec::new();
    for skills in world.find(&world.root, "CAMPAIGN_SKILLS") {
        let Some((key, unspent_node, rank, block, learned)) = skill_record(world, skills) else {
            continue;
        };
        let Some(tree) = trees.trees.get(key) else {
            continue;
        };
        let (mut swapped, mut removed) = (0, 0);
        let mut kept = Vec::new();
        for mut slot in learned {
            match tree.slots.get(&(slot.tier, slot.indent.to_bits())) {
                Some((skill, _)) if *skill == slot.skill => kept.push(slot),
                Some((skill, most)) => {
                    slot.skill = skill.clone();
                    slot.level = slot.level.min(*most);
                    swapped += 1;
                    kept.push(slot);
                }
                None => removed += 1,
            }
        }
        if let Some(block) = block.filter(|_| swapped + removed > 0) {
            let rows: Vec<Vec<u8>> = kept
                .iter()
                .map(|slot| {
                    let mut row = edit.text_reference(&slot.skill);
                    row.extend(integer(slot.tier));
                    row.push(0x0a); // CAAB 32-bit float
                    row.extend(slot.indent.to_le_bytes());
                    row.extend(integer(slot.level));
                    row
                })
                .collect();
            let rows = edit.array_like(block, &rows)?;
            edit.replace(block, rows);
        }
        let learned: u32 = kept.iter().map(|slot| slot.level).sum();
        let awarded = tree
            .awards
            .get(&rank.clamp(1, 10))
            .copied()
            .with_context(|| format!("No skill points known for rank {rank}"))?;
        let unspent = world.number(unspent_node).unwrap_or_default();
        let expected = tree.free + u32::from(awarded);
        let restored = expected.saturating_sub(learned + unspent);
        if restored > 0 {
            edit.replace_int(unspent_node, unspent + restored);
        }
        report.push(Character {
            tree: key.into(),
            rank,
            learned,
            unspent,
            expected,
            restored,
            swapped,
            removed,
        });
    }
    ensure!(
        !report.is_empty(),
        "The save holds no character of an exported faction's skill trees"
    );
    let bytes = if report.iter().any(Character::changed) {
        save.write(edit.finish()?)?
    } else {
        bytes.to_vec()
    };
    Ok((bytes, report))
}

/// What bringing the newest save in step with a fresh export did.
pub enum LatestSave {
    /// The game does not turn the exported pack on, so saves are left as they are.
    PackNotActive,
    /// No recent save holds the exported faction.
    NotFound,
    /// The newest save of the faction already matches the pack.
    InStep(std::path::PathBuf),
    /// The save was updated in place; the original is in `backup`.
    Updated {
        save: std::path::PathBuf,
        backup: std::path::PathBuf,
        report: Vec<Character>,
    },
}

/// How many of the newest saves to look through for the exported faction.
const RECENT_SAVES: usize = 30;

/// After an export, brings the newest campaign save of the exported faction in step with
/// `pack`, so a skill swapped in a slot a character learned stays learned and no point is
/// lost. The original save is copied to the app's `save-backups` folder first. Only a
/// pack the game turns on is used: a save in step with a pack the game does not load
/// would lose those skills instead.
pub fn update_latest_save(game: &Game, pack: &Path) -> Result<LatestSave> {
    let same = |a: &Path| {
        std::fs::canonicalize(a).ok() == std::fs::canonicalize(pack).ok()
    };
    if !game::active_exports().iter().any(|path| same(path)) {
        return Ok(LatestSave::PackNotActive);
    }
    let trees = Trees::installed(game, Some(pack))?;
    for save in game::campaign_saves().into_iter().take(RECENT_SAVES) {
        let bytes = std::fs::read(&save).with_context(|| format!("Read {}", save.display()))?;
        let Ok((repaired, report)) = repair(&bytes, &trees) else {
            continue;
        };
        if !report.iter().any(Character::changed) {
            return Ok(LatestSave::InStep(save));
        }
        let backup = replace_save(
            &save,
            &bytes,
            &repaired,
            &crate::config::app_dir().join("save-backups"),
        )?;
        return Ok(LatestSave::Updated {
            save,
            backup,
            report,
        });
    }
    Ok(LatestSave::NotFound)
}

/// Copies `original`, the save's bytes, into `backups`, then puts `repaired` in its place.
/// Returns the backup's path.
fn replace_save(
    save: &Path,
    original: &[u8],
    repaired: &[u8],
    backups: &Path,
) -> Result<std::path::PathBuf> {
    std::fs::create_dir_all(backups)?;
    let name = save.file_name().context("Save has no name")?.to_string_lossy();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |age| age.as_secs());
    let backup = backups.join(format!("{stamp}-{name}"));
    std::fs::write(&backup, original).with_context(|| format!("Back up {}", save.display()))?;
    // Written beside the save and moved into place, so a failed write leaves it whole.
    let staged = save.with_extension("save.tw3kfc");
    std::fs::write(&staged, repaired)?;
    std::fs::rename(&staged, save)?;
    Ok(backup)
}

/// The new save's path beside `save`: its name before the campaign id gains a suffix,
/// so the game lists it next to the original.
pub fn output_path(save: &Path) -> std::path::PathBuf {
    let name = save
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (title, rest) = name.split_once('.').unwrap_or((&name, "save"));
    save.with_file_name(format!("{title} (skill points restored).{rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_repaired_save_sits_beside_the_original() {
        let save = Path::new("/saves/Ruan 197 Autumn.4372.16122026.130859.save");
        assert_eq!(
            output_path(save),
            Path::new("/saves/Ruan 197 Autumn (skill points restored).4372.16122026.130859.save")
        );
    }

    /// Repairs the save in `TW3KFC_SAVE` against the installed faction packs and checks
    /// the result; returns the trees and the original save.
    fn check_repair() -> Result<(Trees, Vec<u8>)> {
        let path = std::path::PathBuf::from(std::env::var("TW3KFC_SAVE")?);
        let game = Game::open(&game::discover_game().context("No game")?)?;
        let trees = Trees::installed(&game, None)?;
        let original = std::fs::read(&path)?;
        let (repaired, report) = repair(&original, &trees)?;
        let (before, after) = (Save::read(&original)?, Save::read(&repaired)?);
        // Outside the campaign world, every record holds the same values.
        let (a, b) = (&before.outer, &after.outer);
        fn same(a: &Document, x: &Node, b: &Document, y: &Node) -> usize {
            assert_eq!(a.name(x), b.name(y));
            if a.name(x) == "COMPRESSED_DATA" {
                return 0;
            }
            assert_eq!(x.groups.len(), y.groups.len(), "{}", a.name(x));
            if x.groups.is_empty() {
                assert_eq!(a.raw(x), b.raw(y), "{}", a.name(x));
                return 1;
            }
            x.groups
                .iter()
                .zip(&y.groups)
                .map(|(g, h)| {
                    assert_eq!(g.len(), h.len());
                    g.iter().zip(h).map(|(x, y)| same(a, x, b, y)).sum::<usize>()
                })
                .sum()
        }
        assert!(same(a, &a.root, b, &b.root) > 0);
        assert_eq!(a.strings, b.strings);
        // Inside it, only the checked characters' skill records changed, as reported.
        type Record = (String, u8, Vec<(String, u32, u32, u32)>, u32);
        let records = |save: &Save| -> Vec<Record> {
            let w = &save.world;
            w.find(&w.root, "CAMPAIGN_SKILLS")
                .into_iter()
                .filter_map(|s| skill_record(w, s))
                .map(|(t, u, r, _, l)| {
                    let slots = l
                        .into_iter()
                        .map(|s| (s.skill, s.tier, s.indent.to_bits(), s.level))
                        .collect();
                    (t.to_owned(), r, slots, w.number(u).unwrap())
                })
                .collect()
        };
        let (old, new) = (records(&before), records(&after));
        assert_eq!(old.len(), new.len());
        let checked: BTreeMap<_, _> = report.iter().map(|c| (c.tree.as_str(), c)).collect();
        for (o, n) in old.iter().zip(&new) {
            assert_eq!((&o.0, o.1), (&n.0, n.1));
            match checked.get(o.0.as_str()) {
                None => assert_eq!(o, n),
                Some(c) => {
                    let tree = &trees.trees[&o.0];
                    assert!(n.2.iter().all(|(skill, tier, indent, _)| {
                        tree.slots.get(&(*tier, *indent)).is_some_and(|(s, _)| s == skill)
                    }));
                    assert_eq!(n.2.iter().map(|s| s.3).sum::<u32>(), c.learned);
                    assert_eq!(n.3, o.3 + c.restored);
                }
            }
        }
        let (_, again) = repair(&repaired, &trees)?;
        assert!(again.iter().all(|c| !c.changed()));
        Ok((trees, original))
    }

    /// Repairs the save in `TW3KFC_SAVE` against the installed faction packs, and checks
    /// that only the checked characters' skill records changed.
    #[test]
    #[ignore = "needs an installed game and a campaign save"]
    fn repair_changes_only_skill_records() -> Result<()> {
        check_repair().map(|_| ())
    }

    /// The save is replaced in place and its original kept, byte for byte, as the backup.
    #[test]
    #[ignore = "needs an installed game and a campaign save"]
    fn an_updated_save_keeps_its_original_as_a_backup() -> Result<()> {
        let (trees, original) = check_repair()?;
        let folder = tempfile::tempdir()?;
        let save = folder.path().join("Quick-save.1.2.3.save");
        std::fs::write(&save, &original)?;
        let (repaired, _) = repair(&original, &trees)?;
        let backup = replace_save(&save, &original, &repaired, &folder.path().join("backups"))?;
        assert_eq!(std::fs::read(&backup)?, original);
        assert_eq!(std::fs::read(&save)?, repaired);
        assert!(!save.with_extension("save.tw3kfc").exists());
        let (_, again) = repair(&std::fs::read(&save)?, &trees)?;
        assert!(again.iter().all(|c| !c.changed()));
        Ok(())
    }

    /// A slot whose skill a re-export swapped keeps its learned level under the new skill.
    #[test]
    #[ignore = "needs an installed game and a campaign save"]
    fn a_swapped_slot_keeps_its_learned_level() -> Result<()> {
        let (mut trees, original) = check_repair()?;
        let (repaired, _) = repair(&original, &trees)?;
        let save = Save::read(&repaired)?;
        let w = &save.world;
        // Swap the first learned slot of the first checked character for a skill the
        // tree does not use, as a re-export would.
        let (key, slot, level) = w
            .find(&w.root, "CAMPAIGN_SKILLS")
            .into_iter()
            .filter_map(|s| skill_record(w, s))
            .find_map(|(t, _, _, _, l)| {
                let slot = l.into_iter().next()?;
                trees.trees.contains_key(t).then(|| {
                    (t.to_owned(), (slot.tier, slot.indent.to_bits()), slot.level.min(3))
                })
            })
            .context("No learned slot to swap")?;
        let tree = trees.trees.get_mut(&key).unwrap();
        tree.slots.insert(slot, ("zz_swapped_skill".into(), 3));
        let (swapped, report) = repair(&repaired, &trees)?;
        let character = report.iter().find(|c| c.tree == key).unwrap();
        assert_eq!((character.swapped, character.removed, character.restored), (1, 0, 0));
        let save = Save::read(&swapped)?;
        let w = &save.world;
        let (_, _, _, _, learned) = w
            .find(&w.root, "CAMPAIGN_SKILLS")
            .into_iter()
            .filter_map(|s| skill_record(w, s))
            .find(|(t, ..)| *t == key)
            .unwrap();
        let moved = learned
            .iter()
            .find(|s| (s.tier, s.indent.to_bits()) == slot)
            .unwrap();
        assert_eq!((moved.skill.as_str(), moved.level), ("zz_swapped_skill", level));
        // The slot then stays in step.
        let (_, again) = repair(&swapped, &trees)?;
        assert!(again.iter().all(|c| !c.changed()));
        Ok(())
    }
}
