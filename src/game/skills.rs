use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use rpfm_lib::files::{Container, pack::Pack};

use super::{Game, Localization, Row, field, localization, open_pack, raw, rows};
use crate::{
    config::{CAMPAIGN, CLASSES, SkillTree},
    portraits::words,
    startpos::Mode,
    unlocks::Sources,
};

pub(crate) const SETS: &str = "character_skill_node_sets";
pub(crate) const NODES: &str = "character_skill_nodes";
pub(crate) const LINKS: &str = "character_skill_node_links";
const SKILLS: &str = "character_skills";
const LEVELS: &str = "character_skill_level_details";
const MODES: &str = "character_generation_template_game_mode_details";
pub(crate) const MAX_RANK: u8 = 10;

pub(crate) struct Skill {
    pub title: String,
    pub description: String,
    pub icon: Option<(usize, String)>,
    pub rank: i64,
    levels: i64,
    /// The historical officer this skill belongs to, when only that officer's skill trees
    /// have it.
    pub unique_to: Option<String>,
}

/// One line of a skill's effects, as the game's skill tooltip lists them.
pub(crate) struct SkillEffect {
    pub label: String,
    /// The condition the effect applies under, in the game's words: "(own retinue)".
    pub scope: Option<String>,
    /// Pack index and path of the effect's icon.
    pub icon: Option<(usize, String)>,
    /// The battle ability this effect grants, if any.
    pub ability: Option<String>,
    /// The game's scope key, such as "character_to_character_own".
    pub scope_key: String,
    priority: i64,
}

/// A battle ability as the game's ability card describes it.
pub(crate) struct Ability {
    pub title: String,
    /// The ability type, such as "Melee Attack".
    pub kind: String,
    pub icon: Option<(usize, String)>,
    /// When the ability can be used, such as "In melee".
    pub conditions: Vec<String>,
    /// What keeps a passive ability switched on, such as "Health below 50%". The game
    /// switches it off on its own once any of these stops holding.
    pub active_while: Vec<String>,
    /// Whom it can be used on or works on: `Some(true)` for generals only, `Some(false)`
    /// for units that are not generals, `None` for both.
    pub generals: Option<bool>,
    /// Other states its targets must be in, such as "Health below 20%".
    pub target_conditions: Vec<String>,
    /// Stat changes while active: the value as shown, and the stat's name.
    pub stats: Vec<(String, String)>,
    pub duration: Option<f64>,
    /// The cooldown, after the enabled mods but before the character's own bonuses.
    pub cooldown: Option<f64>,
    /// Uses per battle, when limited.
    pub uses: Option<i64>,
    /// Always on, rather than activated in battle.
    pub passive: bool,
    /// What the ability does, in the game's words.
    pub description: Option<String>,
    /// Radius of the ability's effect, in metres.
    pub effect_range: Option<f64>,
    /// How far away a target can be chosen, in metres.
    pub cast_range: Option<f64>,
    /// Who or what the ability is aimed at: "Self", "Allies", "Enemies", "Ground".
    pub targets: Vec<&'static str>,
    /// Most units it affects at once: allied, then enemy. Negative means every unit in range.
    pub affected: (Option<i64>, Option<i64>),
    /// Who feels its effects: "Self", "Allies", "Enemies".
    pub affects: Vec<&'static str>,
    /// Effects beyond stat changes, such as "Unbreakable" or "Heals 50 HP every 2s".
    pub behaviours: Vec<String>,
    /// How the ability's effects change over time, when it runs through several phases:
    /// each phase in turn, replacing the one before. Empty for a single-phase ability,
    /// whose effects are in `stats` and `behaviours`.
    pub stages: Vec<Stage>,
    /// The unit size its damage figures are scaled for, as the game scales ability damage
    /// by the player's unit size setting; `None` when no figure was scaled.
    pub damage_scaled_for: Option<&'static str>,
    /// The damage it deals to the character using it, such as "133 damage every 1s", when
    /// it lands on its own user. Some mods give passive auras like this, which wear the
    /// character down for the whole battle.
    pub hurts_self: Option<String>,
}

impl Ability {
    /// Whom the ability works on, when the game limits it to generals or to the units
    /// that are not generals.
    pub fn target_rule(&self) -> Option<&'static str> {
        self.generals.map(|generals| {
            if generals {
                "Generals only"
            } else {
                "Units only, not generals"
            }
        })
    }
}

/// One phase of an ability that changes over time.
pub(crate) struct Stage {
    /// Seconds after activation the phase begins.
    pub start: f64,
    /// How long it lasts; `None` when it lasts until the ability ends.
    pub duration: Option<f64>,
    /// Stat changes while it lasts: the value as shown, and the stat's name.
    pub stats: Vec<(String, String)>,
    /// Its effects beyond stat changes.
    pub behaviours: Vec<String>,
}

pub(crate) struct Node {
    pub row: Row,
}

impl Node {
    pub fn key(&self) -> &str {
        field(&self.row, "key")
    }

    pub fn skill(&self) -> &str {
        field(&self.row, "character_skill_key")
    }

    pub fn points(&self) -> i64 {
        self.row["points_on_creation"].as_i64().unwrap_or_default()
    }

    pub fn starting_points(&self, project: Option<&SkillTree>) -> i64 {
        project
            .and_then(|tree| tree.starting_points.get(self.key()))
            .map_or_else(|| self.points(), |points| i64::from(*points))
    }

    pub fn visible(&self) -> bool {
        self.row["visible_in_ui"].as_bool() == Some(true)
    }

    pub fn position(&self) -> (f64, f64) {
        (
            self.row["tier"].as_f64().unwrap_or_default(),
            self.row["indent"].as_f64().unwrap_or_default(),
        )
    }

    pub fn chosen<'a>(&'a self, project: Option<&'a SkillTree>) -> &'a str {
        project
            .and_then(|tree| tree.replacements.get(self.key()))
            .map_or_else(|| self.skill(), String::as_str)
    }
}

pub(crate) struct Preset {
    pub row: Row,
    pub title: String,
    pub class: &'static str,
    nodes: Vec<Node>,
    links: Vec<Row>,
}

impl Preset {
    pub fn key(&self) -> &str {
        field(&self.row, "key")
    }

    pub fn nodes(&self, mode: Mode) -> impl Iterator<Item = &Node> {
        self.nodes
            .iter()
            .filter(move |node| available(&node.row, mode))
    }

    pub fn links(&self, mode: Mode) -> impl Iterator<Item = &Row> {
        let keys: BTreeSet<_> = self.nodes(mode).map(Node::key).collect();
        self.links.iter().filter(move |link| {
            keys.contains(field(link, "parent_key")) && keys.contains(field(link, "child_key"))
        })
    }

    pub fn prerequisites(&self, mode: Mode) -> BTreeMap<&str, Prerequisites<'_>> {
        let nodes: BTreeMap<_, _> = self.nodes(mode).map(|node| (node.key(), node)).collect();
        let mut rules = BTreeMap::<_, Prerequisites>::new();
        for link in self.links(mode) {
            let parent = field(link, "parent_key");
            let child = field(link, "child_key");
            let rule = rules.entry(child).or_default();
            if field(link, "link_type") == "SUBSET_REQUIRED" {
                rule.alternatives.insert(parent);
                rule.minimum = nodes[child].row["required_num_parents"]
                    .as_u64()
                    .unwrap_or_default() as usize;
                if nodes[parent].row["can_meet_parent_requirment_with_children"].as_bool()
                    == Some(true)
                {
                    let rule = rules.entry(parent).or_default();
                    rule.alternatives.insert(child);
                    rule.minimum = nodes[parent].row["required_num_parents"]
                        .as_u64()
                        .unwrap_or_default() as usize;
                }
            } else {
                rule.required.insert(parent);
            }
        }
        rules
    }

    pub fn starting<'a>(
        &'a self,
        mode: Mode,
        project: &'a SkillTree,
    ) -> impl Iterator<Item = (&'a Node, &'a str)> {
        self.nodes(mode)
            .filter(|node| node.starting_points(Some(project)) > 0)
            .map(move |node| (node, node.chosen(Some(project))))
    }
}

#[derive(Default)]
pub(crate) struct Prerequisites<'a> {
    pub required: BTreeSet<&'a str>,
    pub alternatives: BTreeSet<&'a str>,
    pub minimum: usize,
}

impl Prerequisites<'_> {
    pub(crate) fn met(&self, learned: &BTreeSet<&str>) -> bool {
        self.required.is_subset(learned)
            && self.alternatives.intersection(learned).count() >= self.minimum
    }
}

pub(crate) struct SkillCatalog {
    presets: Vec<Preset>,
    pub skills: BTreeMap<String, Skill>,
    /// Effects of each skill at each level.
    pub effects: BTreeMap<(String, i64), Vec<SkillEffect>>,
    /// Battle abilities granted through skill effects.
    pub abilities: BTreeMap<String, Ability>,
    available_skills: [BTreeSet<String>; 2],
    defaults: BTreeMap<(String, &'static str), String>,
    /// Skill points a general has received by each rank, 1 to 10.
    pub rank_points: BTreeMap<u8, u8>,
    /// The abilities each class's generic hero and general unit can field. The game only
    /// lets a character use an ability their own battle unit lists.
    unit_abilities: BTreeMap<String, BTreeSet<String>>,
    /// For abilities that open with a wind-up the game animates only for some weapons,
    /// such as Binding Fury's strike: the animation tables that can play it.
    ability_animations: BTreeMap<String, BTreeSet<String>>,
    /// Each class unit's own animation table, kept when the weapon sets none.
    unit_animations: BTreeMap<String, String>,
}

fn available(row: &Row, mode: Mode) -> bool {
    matches!(field(row, "campaign_key"), "" | CAMPAIGN)
        && field(row, "faction_key").is_empty()
        && matches!(field(row, "subculture"), "" | "3k_main_chinese")
        && (field(row, "game_mode").is_empty() || field(row, "game_mode") == mode.key())
}

/// Skill names and descriptions. The player's enabled mods only fill in text the campaign
/// packs leave blank, as some add the text for skills those packs only stub out.
fn skill_labels(game: &Game, overlays: &[&Pack], mods: &[Pack]) -> Result<Localization> {
    let path = format!("text/db/{SKILLS}__.loc");
    let mut loc = localization(&game.pack, &path)
        .or_else(|_| localization(&open_pack(&game.local_en)?, &path))
        .unwrap_or_default();
    for pack in overlays {
        let mut files: Vec<_> = pack
            .files()
            .keys()
            .filter(|p| p.ends_with(".loc"))
            .collect();
        files.sort_unstable();
        for path in files {
            loc.extend(
                localization(pack, path)?
                    .into_iter()
                    .filter(|(key, _)| key.starts_with("character_skills_")),
            );
        }
    }
    for pack in mods {
        let mut files: Vec<_> = pack
            .files()
            .keys()
            .filter(|p| p.ends_with(".loc"))
            .collect();
        files.sort_unstable();
        for path in files {
            let Ok(text) = localization(pack, path) else {
                continue;
            };
            for (key, value) in text {
                if key.starts_with("character_skills_")
                    && placeholder(&value).is_some()
                    && loc.get(&key).is_none_or(|old| placeholder(old).is_none())
                {
                    loc.insert(key, value);
                }
            }
        }
    }
    Ok(loc)
}

/// A readable name for a skill with no text anywhere: its key without the
/// `3k_main_skill_special_ability_fire_` style prefix.
fn fallback_title(key: &str) -> String {
    let mut rest = key
        .strip_prefix("3k_")
        .map_or(key, |r| r.split_once('_').map_or(r, |(_, r)| r));
    for prefix in ["skill_", "special_ability_", "ability_"] {
        rest = rest.strip_prefix(prefix).unwrap_or(rest);
    }
    for element in ["earth_", "fire_", "metal_", "water_", "wood_"] {
        rest = rest.strip_prefix(element).unwrap_or(rest);
    }
    words(if rest.is_empty() { key } else { rest })
}

/// Text that says something, rather than a blank or "." stand-in.
fn placeholder(text: &str) -> Option<&str> {
    let text = text.trim();
    (text.chars().any(char::is_alphanumeric)).then_some(text)
}

impl Game {
    pub(crate) fn skill_trees(&self, overlays: &[&Pack]) -> Result<SkillCatalog> {
        let source = Sources::new(&self.pack, overlays.iter().copied());
        let names = self.relationship_labels(overlays.iter().copied())?;
        let recruits = super::historical_officers::catalog(&source, &names)?;
        // The player's own enabled mods, highest priority first.
        let mods: Vec<Pack> = super::active_mods()
            .iter()
            .rev()
            .filter_map(|path| open_pack(path).ok())
            .collect();
        let labels = skill_labels(self, overlays, &mods)?;
        let rank_points = rank_points(&self.pack, overlays, &mods)?;
        let mut historical = BTreeMap::new();
        for row in source.effective(MODES, &["character_generation_template", "game_mode"])? {
            if let Some(officer) = recruits.get(field(&row, "character_generation_template")) {
                historical.insert(field(&row, "skill_set_override").to_owned(), officer);
            }
        }
        let mut defaults: BTreeMap<(String, &'static str), String> = BTreeMap::new();
        let retail = rows(&self.pack, MODES)?;
        for (subtype, _, ..) in CLASSES {
            let element = subtype.trim_start_matches("3k_general_");
            let generic = format!("3k_main_template_generic_{element}_minister_normal_m_hero");
            for mode in Mode::ALL {
                if let Some(row) = retail.iter().find(|row| {
                    field(row, "character_generation_template") == generic
                        && field(row, "game_mode") == mode.key()
                }) {
                    defaults.insert(
                        (subtype.into(), mode.key()),
                        field(row, "skill_set_override").into(),
                    );
                }
            }
        }
        let levels = skill_levels(&source)?;
        let mut skills: BTreeMap<_, _> = source
            .effective(SKILLS, &["key"])?
            .into_iter()
            .map(|r| {
                let key = field(&r, "key");
                let label = |column: &str| {
                    labels
                        .get(&format!("character_skills_{column}_{key}"))
                        .and_then(|value| placeholder(value))
                        .or_else(|| placeholder(field(&r, column)))
                        .unwrap_or_default()
                        .to_owned()
                };
                let title = one_line(&label("localised_name"));
                let image = field(&r, "image_path");
                let icon = format!("ui/campaign ui/skills/{image}.png");
                let icon = std::iter::once(self.pack.as_ref())
                    .chain(overlays.iter().copied())
                    .enumerate()
                    .filter(|(_, pack)| pack.file(&icon, false).is_some())
                    .last()
                    .map(|(index, _)| (index, icon));
                (
                    key.to_owned(),
                    Skill {
                        title: if title.is_empty() {
                            fallback_title(key)
                        } else {
                            title
                        },
                        description: label("localised_description"),
                        icon,
                        rank: r["unlocked_at_rank"].as_i64().unwrap_or_default(),
                        levels: levels.get(key).copied().unwrap_or(1).max(1),
                        unique_to: None,
                    },
                )
            })
            .collect();
        let mut nodes = BTreeMap::<String, Vec<Node>>::new();
        let mut node_sets = BTreeMap::new();
        for row in source.effective(NODES, &["key"])? {
            let preset = field(&row, "character_skill_node_set_key").to_owned();
            node_sets.insert(field(&row, "key").to_owned(), preset.clone());
            nodes.entry(preset).or_default().push(Node { row });
        }
        let mut links = BTreeMap::<_, Vec<_>>::new();
        for row in source.effective(LINKS, &["parent_key", "child_key"])? {
            if let Some(preset) = node_sets.get(field(&row, "child_key"))
                && node_sets.get(field(&row, "parent_key")) == Some(preset)
            {
                links.entry(preset.clone()).or_default().push(row);
            }
        }
        let mut presets = Vec::new();
        // Whose skill trees each skill appears in: an officer's name, or `None` for a tree
        // that isn't a historical officer's own.
        let mut owners = BTreeMap::<String, BTreeSet<Option<String>>>::new();
        for row in source.effective(SETS, &["key"])? {
            let key = field(&row, "key");
            let donor = historical.get(key).copied();
            let generic = defaults.iter().find(|(_, default)| *default == key);
            let subtype = generic
                .map(|((subtype, _), _)| subtype.as_str())
                .or_else(|| donor.map(|officer| officer.subtype.as_str()))
                .unwrap_or_else(|| field(&row, "agent_subtype_key"));
            let Some(class) = CLASSES.iter().find(|c| c.0 == subtype).map(|c| c.1) else {
                continue;
            };
            let title = if generic.is_some() {
                format!("Generic {class}")
            } else if let Some(officer) = donor {
                officer.name.clone()
            } else {
                words(key.trim_start_matches("3k_main_skillset_"))
            };
            let Some(mut nodes) = nodes.remove(key) else {
                continue;
            };
            nodes.sort_by(|a, b| {
                let (at, ai) = a.position();
                let (bt, bi) = b.position();
                at.total_cmp(&bt)
                    .then_with(|| ai.total_cmp(&bi))
                    .then_with(|| a.key().cmp(b.key()))
            });
            for node in &nodes {
                owners
                    .entry(node.skill().to_owned())
                    .or_default()
                    .insert(donor.map(|officer| officer.name.clone()));
            }
            let links = links.remove(key).unwrap_or_default();
            presets.push(Preset {
                row,
                title,
                class,
                nodes,
                links,
            });
        }
        presets.sort_by_cached_key(|preset| (preset.title.to_lowercase(), preset.key().to_owned()));
        for (skill, owners) in owners {
            if let [Some(officer)] = owners.into_iter().collect::<Vec<_>>().as_slice()
                && let Some(skill) = skills.get_mut(&skill)
            {
                skill.unique_to = Some(officer.clone());
            }
        }
        let mut available_skills = std::array::from_fn(|_| BTreeSet::new());
        for mode in Mode::ALL {
            for preset in presets.iter().filter(|p| usable(p, mode)) {
                available_skills[mode.index()].extend(
                    preset
                        .nodes(mode)
                        .filter(|n| n.visible())
                        .map(|n| n.skill().to_owned()),
                );
            }
        }
        // Battle abilities as the player's game runs them: the player's own enabled mods,
        // such as hero rebalances, change their numbers on top of the campaign packs.
        let ability_packs: Vec<&Pack> = overlays.iter().copied().chain(&mods).collect();
        let ability_source =
            Sources::new(&self.pack, ability_packs.iter().copied()).as_the_game_loads();
        let abilities = self.abilities(&ability_source, &ability_packs)?;
        let class_units: BTreeSet<String> = CLASSES
            .iter()
            .flat_map(|class| Mode::ALL.map(|mode| class_unit(class.0, mode)))
            .collect();
        let mut unit_abilities = BTreeMap::<String, BTreeSet<String>>::new();
        for row in ability_source.effective(
            "land_units_to_unit_abilites_junctions",
            &["land_unit", "ability"],
        )? {
            let unit = field(&row, "land_unit");
            if class_units.contains(unit) {
                unit_abilities
                    .entry(unit.to_owned())
                    .or_default()
                    .insert(field(&row, "ability").to_owned());
            }
        }
        let packs: Vec<&Pack> = std::iter::once(self.pack.as_ref())
            .chain(ability_packs.iter().copied())
            .collect();
        // A campaign whose animation data can't be read keeps every weapon eligible.
        let ability_animations =
            ability_animations(&ability_source, &packs).unwrap_or_else(|error| {
                eprintln!("Read which weapons can play each ability: {error:#}");
                BTreeMap::new()
            });
        let unit_animations = ability_source
            .effective("mens", &["key"])?
            .into_iter()
            .filter(|row| class_units.contains(&hero_unit(field(row, "key"))))
            .map(|row| {
                (
                    field(&row, "key").to_owned(),
                    field(&row, "animation").to_owned(),
                )
            })
            .collect();
        let mut effects = self.skill_effects(&source, overlays, &abilities)?;
        // Skills the campaign packs leave without effects, but an enabled mod fills in.
        let stubs: BTreeSet<&str> = skills
            .keys()
            .filter(|key| !effects.keys().any(|(skill, _)| skill == *key))
            .map(String::as_str)
            .collect();
        if !stubs.is_empty() && !mods.is_empty() {
            let modded = self.skill_effects(&ability_source, &ability_packs, &abilities)?;
            effects.extend(
                modded
                    .into_iter()
                    .filter(|((skill, _), _)| stubs.contains(skill.as_str())),
            );
        }
        Ok(SkillCatalog {
            presets,
            skills,
            effects,
            abilities,
            available_skills,
            defaults,
            rank_points,
            unit_abilities,
            ability_animations,
            unit_animations,
        })
    }
}

/// The battle unit every character of class `subtype` the faction starts with leads in
/// `mode`: the class's generic hero, or its generic general in Records. Officers made from a
/// historical character keep their class's unit, not the historical one.
pub(crate) fn class_unit(subtype: &str, mode: Mode) -> String {
    let element = subtype.strip_prefix("3k_general_").unwrap_or(subtype);
    let role = match mode {
        Mode::Romance => "hero",
        Mode::Historical => "general",
    };
    format!("3k_main_{role}_{element}_generic")
}

/// The generic hero unit of `unit`'s class, whose soldier entity a class's Records general
/// also fields: "3k_main_general_metal_generic" becomes "3k_main_hero_metal_generic".
fn hero_unit(unit: &str) -> String {
    unit.replacen("3k_main_general_", "3k_main_hero_", 1)
}

const ABILITY_ANIMATIONS: &str = "db/special_ability_animations_tables/";
const TARGET_FLAGS: &str = "db/special_ability_to_invalid_target_flags_tables/";
const TRIGGERS: &str = "animations/database/trigger/animation_trigger_database.txt";

/// The animation tables that can play each ability's wind-up. An ability names its wind-up
/// stance; the game plays the stance through animation entries, each limited to the
/// animation tables, and so the weapons, it lists. Abilities without a wind-up, or whose
/// stance the game animates for everyone, are left out.
fn ability_animations(
    source: &Sources,
    packs: &[&Pack],
) -> Result<BTreeMap<String, BTreeSet<String>>> {
    // Animation entries by stance, later packs replacing earlier ones' entries.
    let mut entries = BTreeMap::<String, String>::new();
    for pack in packs {
        let mut paths: Vec<_> = pack
            .files()
            .keys()
            .filter(|path| path.starts_with(ABILITY_ANIMATIONS))
            .cloned()
            .collect();
        paths.sort_unstable();
        for path in paths {
            entries.extend(
                stance_entries(&raw(pack, &path)?).with_context(|| format!("Read {path}"))?,
            );
        }
    }
    let triggers = packs
        .iter()
        .rev()
        .find(|pack| pack.file(TRIGGERS, false).is_some())
        .context("Missing the animation trigger database")?;
    let text = String::from_utf8_lossy(&raw(triggers, TRIGGERS)?).into_owned();
    // Keys carry their kind, as in "Ability_bindingfury_inf [[entry]]".
    let text = regex::Regex::new(r" \[\[[a-z_]+\]\]")?.replace_all(&text, "");
    let database: serde_json::Value =
        serde_json::from_str(&text).context("Read the animation trigger database")?;
    let mut tables_by_entry = BTreeMap::<String, BTreeSet<String>>::new();
    for (key, entry) in database["Data"]
        .as_object()
        .context("The animation trigger database has no entries")?
    {
        let tables = tables_by_entry.entry(key.to_lowercase()).or_default();
        let bundles = entry.as_object().into_iter().flatten();
        for (_, bundle) in bundles {
            for (_, animation) in bundle.as_object().into_iter().flatten() {
                for (_, filter) in animation["Filters"].as_object().into_iter().flatten() {
                    if filter["Type"] == "animation_table" && filter["Equals"] == true {
                        if let Some(table) = filter["Value"].as_str() {
                            tables.insert(table.to_owned());
                        }
                    }
                }
            }
        }
    }
    // A stance with an entry the database lacks, or plays for every table, is unrestricted.
    let mut stance_tables = BTreeMap::<&str, BTreeSet<String>>::new();
    let mut unrestricted = BTreeSet::<&str>::new();
    for (entry, stance) in &entries {
        match tables_by_entry
            .get(entry)
            .filter(|tables| !tables.is_empty())
        {
            Some(tables) => stance_tables
                .entry(stance)
                .or_default()
                .extend(tables.iter().cloned()),
            None => {
                unrestricted.insert(stance);
            }
        }
    }
    Ok(source
        .effective("unit_special_abilities", &["key"])?
        .into_iter()
        .filter_map(|row| {
            let stance = field(&row, "wind_up_stance");
            if unrestricted.contains(stance) {
                return None;
            }
            let tables = stance_tables.get(stance)?;
            Some((field(&row, "key").to_owned(), tables.clone()))
        })
        .collect())
}

/// A name as one line: some of the game's and mods' names carry stray line breaks,
/// written as an escaped "\n" (as in "Discombobulate\n"), which a title never shows.
fn one_line(text: &str) -> String {
    text.replace("\\\\n", " ")
        .replace("\\n", " ")
        .replace("\\r", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Reads a version-0 table file whose layout the bundled schema lacks.
struct Reader<'a>(&'a [u8], usize);

impl<'a> Reader<'a> {
    /// A reader past the table's header, with its row count.
    fn table(bytes: &'a [u8], table: &str) -> Result<(Self, u32)> {
        let mut reader = Reader(bytes, 0);
        if bytes.starts_with(&[0xfd, 0xfe, 0xfc, 0xff]) {
            reader.take(4)?;
            let len = reader.u16()? as usize;
            reader.take(len * 2)?;
        }
        ensure!(
            !reader.0[reader.1..].starts_with(&[0xfc, 0xfd, 0xfe, 0xff]),
            "Unknown {table} table version"
        );
        reader.u8()?;
        let count = reader.u32()?;
        Ok((reader, count))
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.1 + n;
        ensure!(end <= self.0.len(), "The table ends early");
        let bytes = &self.0[self.1..end];
        self.1 = end;
        Ok(bytes)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn string(&mut self) -> Result<String> {
        let len = self.u16()? as usize;
        Ok(String::from_utf8(self.take(len)?.to_vec())?)
    }
}

/// The (flag, ability) rows of a `special_ability_to_invalid_target_flags` table file,
/// which the bundled schema lacks: each names a state that rules a unit out as the
/// ability's target.
fn target_flags(bytes: &[u8]) -> Result<Vec<(String, String)>> {
    let table = "special_ability_to_invalid_target_flags";
    let (mut reader, count) = Reader::table(bytes, table)?;
    let mut rows = Vec::new();
    for _ in 0..count {
        let flag = reader.string()?;
        rows.push((flag, reader.string()?));
    }
    ensure!(reader.1 == bytes.len(), "Unexpected {table} layout");
    Ok(rows)
}

/// The (animation entry, stance) rows of a `special_ability_animations` table file. The
/// bundled schema lacks the table, so its records are read by hand: a flag, an optional
/// reaction entry, three more flags, then the entry and the stance it plays.
fn stance_entries(bytes: &[u8]) -> Result<Vec<(String, String)>> {
    let (mut reader, count) = Reader::table(bytes, "special_ability_animations")?;
    let mut rows = Vec::new();
    for _ in 0..count {
        reader.u8()?;
        if reader.u8()? != 0 {
            reader.string()?;
        }
        reader.take(3)?;
        let entry = reader.string()?.to_lowercase();
        let stance = reader.string()?;
        rows.push((entry, stance));
    }
    ensure!(
        reader.1 == bytes.len(),
        "Unexpected special_ability_animations layout"
    );
    Ok(rows)
}

/// The highest level of each skill in the base campaign.
pub(crate) fn skill_levels(source: &Sources<'_>) -> Result<BTreeMap<String, i64>> {
    let mut levels = BTreeMap::new();
    for row in source.effective(
        LEVELS,
        &[
            "skill_key",
            "level",
            "campaign_key",
            "faction_key",
            "subculture_key",
        ],
    )? {
        if !matches!(field(&row, "campaign_key"), "" | CAMPAIGN)
            || !field(&row, "faction_key").is_empty()
            || !matches!(field(&row, "subculture_key"), "" | "3k_main_chinese")
        {
            continue;
        }
        let level = row["level"].as_i64().unwrap_or_default();
        levels
            .entry(field(&row, "skill_key").to_owned())
            .and_modify(|max: &mut i64| *max = (*max).max(level))
            .or_insert(level);
    }
    Ok(levels)
}

/// The skill points a general has received by each rank, 1 to 10, in the campaign of
/// `overlays` with the player's `mods`, highest priority first: the game applies the
/// highest-priority mod's rows.
pub(crate) fn rank_points(game: &Pack, overlays: &[&Pack], mods: &[Pack]) -> Result<BTreeMap<u8, u8>> {
    budgets(&tier_rows(&Sources::new(
        game,
        overlays.iter().copied().chain(mods.iter()),
    ))?)
}

/// The rows that award a general's skill points, one per rank: a campaign-specific or
/// general-specific row wins over a generic one.
fn tier_rows(source: &Sources<'_>) -> Result<Vec<Row>> {
    let rows = source.effective(
        "character_experience_skill_tiers",
        &[
            "agent_key",
            "skill_rank",
            "optional_campaign_key",
            "for_army",
            "for_navy",
        ],
    )?;
    let mut tiers = BTreeMap::new();
    for row in rows {
        let agent = field(&row, "agent_key");
        let campaign = field(&row, "optional_campaign_key");
        if !matches!(agent, "" | "general")
            || !matches!(campaign, "" | CAMPAIGN)
            || row["for_army"].as_bool() != Some(false)
            || row["for_navy"].as_bool() != Some(false)
        {
            continue;
        }
        let rank = row["skill_rank"].as_i64().unwrap_or(-1);
        let specificity = (!campaign.is_empty(), !agent.is_empty());
        if tiers
            .get(&rank)
            .is_none_or(|(current, _): &((bool, bool), Row)| specificity > *current)
        {
            tiers.insert(rank, (specificity, row));
        }
    }
    Ok(tiers.into_values().map(|(_, row)| row).collect())
}

/// The skill points a general has received on reaching each rank, 1 to 10.
fn budgets(rows: &[Row]) -> Result<BTreeMap<u8, u8>> {
    let mut tiers = BTreeMap::new();
    for row in rows {
        let rank: u8 = row["skill_rank"].as_i64().unwrap_or(-1).try_into()?;
        let points: u8 = row["skill_points"].as_i64().unwrap_or(-1).try_into()?;
        tiers.insert(rank, points);
    }
    let first = tiers
        .keys()
        .next()
        .copied()
        .context("Missing general skill ranks")?;
    let mut budgets = BTreeMap::new();
    let mut total = 0u8;
    for rank in 1..=10 {
        let Some(points) = tiers.get(&(first + rank - 1)) else {
            break;
        };
        total = total
            .checked_add(*points)
            .context("Invalid general skill point award")?;
        budgets.insert(rank, total);
    }
    Ok(budgets)
}

impl Game {
    /// Readable effect lines, with icons, for every skill level.
    fn skill_effects(
        &self,
        source: &Sources,
        overlays: &[&Pack],
        abilities: &BTreeMap<String, Ability>,
    ) -> Result<BTreeMap<(String, i64), Vec<SkillEffect>>> {
        // Effects that enable a battle ability, so the line can show that ability's card.
        let enables: BTreeMap<String, String> = source
            .effective(
                "effect_bonus_value_unit_ability_junctions",
                &["effect", "bonus_value_id", "unit_ability"],
            )?
            .into_iter()
            .filter(|row| field(row, "bonus_value_id") == "enable")
            .filter(|row| abilities.contains_key(field(row, "unit_ability")))
            .map(|row| {
                (
                    field(&row, "effect").to_owned(),
                    field(&row, "unit_ability").to_owned(),
                )
            })
            .collect();
        let mut labels = self.effect_labels();
        for path in [super::ceo::SCOPE_LOC, super::ceo::REPLACEMENT_LOC] {
            labels.extend(
                localization(&self.pack, path)
                    .or_else(|_| localization(&open_pack(&self.local_en)?, path))
                    .unwrap_or_default(),
            );
        }
        for pack in overlays {
            let mut files: Vec<_> = pack
                .files()
                .keys()
                .filter(|p| p.ends_with(".loc"))
                .collect();
            files.sort_unstable();
            for path in files {
                labels.extend(localization(pack, path)?.into_iter().filter(|(key, _)| {
                    key.starts_with("effects_description_")
                        || key.starts_with("campaign_effect_scopes_")
                        || key.starts_with("ui_text_replacements_")
                }));
            }
        }
        let packs: Vec<&Pack> = std::iter::once(self.pack.as_ref())
            .chain(overlays.iter().copied())
            .collect();
        let icons: BTreeMap<String, (Option<(usize, String)>, i64)> = source
            .effective("effects", &["effect"])?
            .into_iter()
            .map(|row| {
                let path = format!("ui/campaign ui/effect_bundles/{}", field(&row, "icon"));
                let icon = locate(&packs, path);
                let priority = row["priority"].as_i64().unwrap_or_default();
                (field(&row, "effect").to_owned(), (icon, priority))
            })
            .collect();
        let mut effects = BTreeMap::<(String, i64), Vec<SkillEffect>>::new();
        for row in source.effective(
            "character_skill_level_to_effects_junctions",
            &["character_skill_key", "level", "effect_key"],
        )? {
            let effect = field(&row, "effect_key");
            let Some(template) = labels.get(&format!("effects_description_{effect}")) else {
                continue;
            };
            let value = row["value"].as_f64().unwrap_or_default() as f32;
            let Some(line) = super::ceo::effect_line(
                template,
                value,
                field(&row, "effect_scope"),
                &labels,
                None,
            ) else {
                continue;
            };
            let (label, scope) = (line.label, line.scope);
            let level = row["level"].as_i64().unwrap_or(1);
            let lines = effects
                .entry((field(&row, "character_skill_key").to_owned(), level))
                .or_default();
            // Two abilities can share a name, as Anguished Payback's do; each keeps its line.
            let ability = enables.get(effect).cloned();
            if !lines
                .iter()
                .any(|line| line.label == label && line.scope == scope && line.ability == ability)
            {
                let (icon, priority) = icons.get(effect).cloned().unwrap_or((None, 0));
                // As in the game, an ability line shows the ability's own icon.
                let icon = ability
                    .as_ref()
                    .and_then(|key| abilities.get(key))
                    .and_then(|ability| ability.icon.clone())
                    .or(icon);
                lines.push(SkillEffect {
                    label,
                    scope,
                    icon,
                    ability,
                    scope_key: field(&row, "effect_scope").to_owned(),
                    priority,
                });
            }
        }
        // The game lists a skill's effects by their priority.
        for lines in effects.values_mut() {
            lines.sort_by_key(|line| line.priority);
        }
        Ok(effects)
    }

    /// Battle abilities with the details the game's ability card shows.
    fn abilities(&self, source: &Sources, overlays: &[&Pack]) -> Result<BTreeMap<String, Ability>> {
        let mut labels = Localization::new();
        for table in [
            "unit_abilities",
            "unit_ability_types",
            "special_ability_invalid_usage_flags",
            "unit_stat_localisations",
        ] {
            let path = format!("text/db/{table}__.loc");
            labels.extend(
                localization(&self.pack, &path)
                    .or_else(|_| localization(&open_pack(&self.local_en)?, &path))
                    .unwrap_or_default(),
            );
        }
        for pack in overlays {
            let mut files: Vec<_> = pack
                .files()
                .keys()
                .filter(|p| p.ends_with(".loc"))
                .collect();
            files.sort_unstable();
            for path in files {
                labels.extend(localization(pack, path)?.into_iter().filter(|(key, _)| {
                    key.starts_with("unit_abilit")
                        || key.starts_with("special_ability_invalid_usage_flags_")
                        || key.starts_with("unit_stat_localisations_")
                }));
            }
        }
        let text = |key: String| labels.get(&key).filter(|v| !v.trim().is_empty()).cloned();
        let packs: Vec<&Pack> = std::iter::once(self.pack.as_ref())
            .chain(overlays.iter().copied())
            .collect();
        let types: BTreeMap<String, Row> = source
            .effective("unit_ability_types", &["key"])?
            .into_iter()
            .map(|row| (field(&row, "key").to_owned(), row))
            .collect();
        let specials: BTreeMap<String, Row> = source
            .effective("unit_special_abilities", &["key"])?
            .into_iter()
            .map(|row| (field(&row, "key").to_owned(), row))
            .collect();
        let mut phases = BTreeMap::<String, Vec<(i64, String)>>::new();
        for row in source.effective(
            "special_ability_to_special_ability_phase_junctions",
            &["special_ability", "phase"],
        )? {
            phases
                .entry(field(&row, "special_ability").to_owned())
                .or_default()
                .push((
                    row["order"].as_i64().unwrap_or_default(),
                    field(&row, "phase").to_owned(),
                ));
        }
        let phase_rows: BTreeMap<String, Row> = source
            .effective("special_ability_phases", &["id"])?
            .into_iter()
            .map(|row| (field(&row, "id").to_owned(), row))
            .collect();
        let mut stats = BTreeMap::<String, Vec<Row>>::new();
        for row in source.effective("special_ability_phase_stat_effects", &["phase", "stat"])? {
            stats
                .entry(field(&row, "phase").to_owned())
                .or_default()
                .push(row);
        }
        let flag_text = |flag: &str| {
            text(format!(
                "special_ability_invalid_usage_flags_alt_description_{flag}"
            ))
            .map(|label| label.split_whitespace().collect::<Vec<_>>().join(" "))
        };
        let mut flags = BTreeMap::<String, Vec<String>>::new();
        for row in source.effective(
            "special_ability_to_invalid_usage_flags",
            &["special_ability", "invalid_usage_flag"],
        )? {
            let flag = field(&row, "invalid_usage_flag");
            if let Some(label) = flag_text(flag) {
                flags
                    .entry(field(&row, "special_ability").to_owned())
                    .or_default()
                    .push(label);
            }
        }
        // States that rule a unit out as a target. Commander-class units are generals.
        let mut generals = BTreeMap::<String, bool>::new();
        let mut target_conditions = BTreeMap::<String, Vec<String>>::new();
        let mut seen = BTreeSet::new();
        for pack in std::iter::once(self.pack.as_ref()).chain(overlays.iter().copied()) {
            let mut paths: Vec<_> = pack
                .files()
                .keys()
                .filter(|path| path.starts_with(TARGET_FLAGS))
                .cloned()
                .collect();
            paths.sort_unstable();
            for path in paths {
                let rows = raw(pack, &path).and_then(|bytes| target_flags(&bytes));
                let rows = rows.unwrap_or_else(|error| {
                    eprintln!("Skipped {path}: {error:#}");
                    Vec::new()
                });
                for (flag, ability) in rows {
                    if !seen.insert((flag.clone(), ability.clone())) {
                        continue;
                    }
                    match flag.as_str() {
                        "unit_is_not_commander_class" => {
                            generals.insert(ability, true);
                        }
                        "unit_is_commander_class" => {
                            generals.insert(ability, false);
                        }
                        _ => {
                            if let Some(label) = flag_text(&flag) {
                                target_conditions.entry(ability).or_default().push(label);
                            }
                        }
                    }
                }
            }
        }
        // A flag's alternate text names the state the ability needs, so the flags that
        // switch an ability off read as what keeps it on.
        let mut active_while = BTreeMap::<String, Vec<String>>::new();
        for row in source.effective(
            "special_ability_to_auto_deactivate_flags",
            &["special_ability", "deactivate_flag"],
        )? {
            if let Some(label) = flag_text(field(&row, "deactivate_flag")) {
                active_while
                    .entry(field(&row, "special_ability").to_owned())
                    .or_default()
                    .push(label);
            }
        }
        let projectiles: BTreeMap<String, Row> = source
            .effective("projectiles", &["key"])?
            .into_iter()
            .map(|row| (field(&row, "key").to_owned(), row))
            .collect();
        let explosions: BTreeMap<String, Row> = source
            .effective("projectiles_explosions", &["key"])?
            .into_iter()
            .map(|row| (field(&row, "key").to_owned(), row))
            .collect();
        let vortexes: BTreeMap<String, Row> = source
            .effective("battle_vortexs", &["vortex_key"])?
            .into_iter()
            .map(|row| (field(&row, "vortex_key").to_owned(), row))
            .collect();
        let bombardments: BTreeMap<String, Row> = source
            .effective("projectile_bombardments", &["bombardment_key"])?
            .into_iter()
            .map(|row| (field(&row, "bombardment_key").to_owned(), row))
            .collect();
        let mut attributes = BTreeMap::<String, Vec<String>>::new();
        for row in source.effective(
            "special_ability_phase_attribute_effects",
            &["phase", "attribute"],
        )? {
            attributes
                .entry(field(&row, "phase").to_owned())
                .or_default()
                .push(attribute_label(field(&row, "attribute")));
        }
        // The game scales ability damage by the unit size the player battles at.
        let scaling: BTreeMap<String, f64> = source
            .effective("_kv_unit_ability_scaling_rules", &["key"])
            .unwrap_or_default()
            .into_iter()
            .filter_map(|row| Some((field(&row, "key").to_owned(), row["value"].as_f64()?)))
            .collect();
        let (scale, scaled_for) = super::unit_size()
            .and_then(|size| {
                let (key, name) = [
                    ("direct_damage_small", "Small"),
                    ("direct_damage_medium", "Medium"),
                    ("direct_damage_large", "Large"),
                    ("direct_damage_ultra", "Ultra"),
                    ("direct_damage_extreme", "Extreme"),
                ]
                .get(usize::from(size))?;
                Some((*scaling.get(*key)?, *name))
            })
            .map_or((1., None), |(scale, name)| (scale, Some(name)));
        // The game drops the fraction: 150 at Large (×0.75) shows as 112.
        let scaled = |damage: f64| (damage * scale).floor();
        // An area effect's damage shows the unit-size factor applied twice: Peak Breaker's
        // 200 shows as 112 at Large (×0.75 ×0.75).
        let area_scaled = |damage: f64| (damage * scale * scale).floor();
        // A damage figure's label, naming its armour-piercing part when it has one.
        let damage_label = |name: &str, piercing: f64| {
            if piercing > 0. {
                format!("{name} ({piercing} armour-piercing)")
            } else {
                name.to_owned()
            }
        };
        fn add(lines: &mut Vec<String>, line: String) {
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
        // A phase's stat changes, and what else it does, with `suffix` after each stat.
        let own_effects = |phase: &str,
                           suffix: &str,
                           lines: &mut Vec<(String, String)>,
                           behaviours: &mut Vec<String>| {
            for stat in stats.get(phase).into_iter().flatten() {
                let name = field(stat, "stat");
                let value = stat["value"].as_f64().unwrap_or_default();
                let shown = if field(stat, "how") == "mult" {
                    format!("{:+}%", ((value - 1.) * 100.).round())
                } else if matches!(
                    name,
                    "stat_melee_defence" | "stat_melee_defence_base" | "stat_shield_defence"
                ) {
                    // Melee evasion is a chance, which the game shows in percent.
                    format!("{value:+}%")
                } else {
                    format!("{value:+}")
                };
                let label = text(format!("unit_stat_localisations_onscreen_name_{name}"))
                    .unwrap_or_else(|| {
                        words(
                            name.trim_start_matches("scalar_")
                                .trim_start_matches("stat_"),
                        )
                    });
                lines.push((shown, format!("{}{suffix}", label.trim_end())));
            }
            for label in attributes.get(phase).into_iter().flatten() {
                add(behaviours, format!("{label}{suffix}"));
            }
            let Some(phase) = phase_rows.get(phase) else {
                return;
            };
            let every = phase["hp_change_frequency"]
                .as_f64()
                .filter(|t| *t > 0.)
                .map(|t| format!(" every {t}s"))
                .unwrap_or_default();
            for (column, line) in [
                ("unbreakable", "Unbreakable"),
                ("freeze_fatigue", "Does not tire"),
                ("cant_move", "Cannot move"),
                ("resurrect", "Revives fallen soldiers"),
            ] {
                if phase[column].as_bool() == Some(true) {
                    add(behaviours, format!("{line}{suffix}"));
                }
            }
            if let Some(heal) = phase["heal_amount"].as_i64().filter(|n| *n > 0) {
                add(behaviours, format!("Heals {heal} HP{every}{suffix}"));
            }
            if let Some(damage) = phase["damage_amount"].as_i64().filter(|n| *n > 0) {
                add(behaviours, format!("Deals {damage} damage{every}{suffix}"));
            }
            if let Some(change) = phase["ability_recharge_change"]
                .as_f64()
                .filter(|n| *n != 0.)
            {
                add(behaviours, format!("Ability cooldowns {change:+}s{suffix}"));
            }
            if let Some(ratio) = phase["fatigue_change_ratio"].as_f64().filter(|n| *n != 0.) {
                let line = if ratio < 0. {
                    "Recovers from fatigue"
                } else {
                    "Tires faster"
                };
                add(behaviours, format!("{line}{suffix}"));
            }
            if phase["imbue_ignition"].as_i64().is_some_and(|n| n > 0) {
                add(behaviours, "Attacks set targets on fire".to_owned());
            }
        };
        // A phase's own effects, then those its attacks put on whoever they hit.
        let phase_effects = |phase: &str,
                             suffix: &str,
                             lines: &mut Vec<(String, String)>,
                             behaviours: &mut Vec<String>| {
            own_effects(phase, suffix, lines, behaviours);
            let contact = phase_rows
                .get(phase)
                .map_or("", |phase| field(phase, "imbue_contact"));
            if contact.is_empty() {
                return;
            }
            let before = lines.len() + behaviours.len();
            own_effects(contact, " on hit", lines, behaviours);
            // A contact effect with nothing to show is at least named.
            if lines.len() + behaviours.len() == before {
                add(behaviours, format!("Attacks inflict {}", words(contact)));
            } else if let Some(duration) = phase_rows
                .get(contact)
                .and_then(|phase| phase["duration"].as_f64())
                .filter(|t| *t > 0.)
            {
                add(behaviours, format!("On-hit effects last {duration}s"));
            }
        };
        // What a fired projectile does: its damage, explosion, and effects on hit. `volleys`
        // counts projectiles fired together, as a bombardment drops many at once.
        let projectile_effects = |projectile: &Row,
                                  volleys: i64,
                                  lines: &mut Vec<(String, String)>,
                                  behaviours: &mut Vec<String>| {
            let damage = projectile["damage"].as_i64().unwrap_or_default();
            let piercing = projectile["ap_damage"].as_i64().unwrap_or_default();
            if damage + piercing > 0 {
                let count = volleys
                    * projectile["projectile_number"].as_i64().unwrap_or(1).max(1)
                    * projectile["shots_per_volley"].as_i64().unwrap_or(1).max(1);
                let times = if count > 1 {
                    format!(" × {count}")
                } else {
                    String::new()
                };
                lines.push((
                    format!("{}{times}", damage + piercing),
                    format!("Projectile damage ({piercing} armour-piercing)"),
                ));
            }
            let explosion = explosions.get(field(projectile, "explosion_type"));
            if let Some(explosion) = explosion {
                let damage = scaled(explosion["detonation_damage"].as_f64().unwrap_or_default());
                let piercing = scaled(
                    explosion["detonation_damage_ap"]
                        .as_f64()
                        .unwrap_or_default(),
                );
                if damage + piercing > 0. {
                    let radius = explosion["detonation_radius"].as_f64().unwrap_or_default();
                    let label = damage_label("Explosion Damage", piercing);
                    let label = if radius > 0. {
                        format!("{label}, {radius}m radius")
                    } else {
                        label
                    };
                    lines.push((format!("{}", damage + piercing), label));
                }
                let contact = field(explosion, "contact_phase_effect");
                if !contact.is_empty() {
                    phase_effects(contact, " on hit", lines, behaviours);
                }
            }
            let ignites = projectile["ignition_amount"].as_f64().unwrap_or_default() > 0.
                || explosion
                    .is_some_and(|e| e["ignition_amount"].as_f64().unwrap_or_default() > 0.);
            if ignites {
                add(behaviours, "Sets targets on fire".to_owned());
            }
            let contact = field(projectile, "contact_stat_effect");
            if !contact.is_empty() {
                phase_effects(contact, " on hit", lines, behaviours);
            }
            let deployable = field(projectile, "spawn_deployable_on_impact");
            if !deployable.is_empty() {
                let name = deployable
                    .rsplit_once("deployable_")
                    .map_or(deployable, |(_, name)| name);
                add(
                    behaviours,
                    format!("Leaves {} where it lands", words(name).to_lowercase()),
                );
            }
        };
        // An area effect such as a shockwave: its damage, under `name`, and what it does to
        // those caught in it. Gives the area's radius when it deals damage.
        let vortex_effects = |vortex: &Row,
                              name: &str,
                              lines: &mut Vec<(String, String)>,
                              behaviours: &mut Vec<String>|
         -> Option<f64> {
            let damage = area_scaled(vortex["damage"].as_f64().unwrap_or_default());
            let piercing = area_scaled(vortex["damage_ap"].as_f64().unwrap_or_default());
            let radius = vortex["goal_radius"].as_f64().unwrap_or_default();
            let count = vortex["num_vortexes"].as_i64().unwrap_or(1).max(1);
            if damage + piercing > 0. {
                let times = if count > 1 {
                    format!(" × {count}")
                } else {
                    String::new()
                };
                lines.push((
                    format!("{}{times}", damage + piercing),
                    damage_label(name, piercing),
                ));
            } else if radius > 0. && !field(vortex, "contact_effect").is_empty() {
                let duration = vortex["duration"].as_f64().unwrap_or_default();
                let lasting = if duration > 1. {
                    format!(" for {duration}s")
                } else {
                    String::new()
                };
                add(behaviours, format!("Creates a {radius}m area{lasting}"));
            }
            let contact = field(vortex, "contact_effect");
            if !contact.is_empty() {
                phase_effects(contact, " in the area", lines, behaviours);
            }
            (damage + piercing > 0. && radius > 0.).then_some(radius)
        };
        let mut abilities = BTreeMap::new();
        for row in source.effective("unit_abilities", &["key"])? {
            let key = field(&row, "key");
            let kind_key = field(&row, "type");
            let kind = types.get(kind_key);
            let icon = kind
                .map(|kind| field(kind, "icon_path").to_owned())
                .filter(|path| !path.is_empty())
                .and_then(|path| locate(&packs, path));
            let special = specials.get(key);
            let mut order = phases.remove(key).unwrap_or_default();
            order.sort();
            let mut lines = Vec::new();
            let mut behaviours = Vec::new();
            let mut affects_allies = false;
            let mut affects_enemies = false;
            let mut stages = Vec::new();
            let mut start = 0.;
            for (_, phase) in &order {
                let row = phase_rows.get(phase);
                if let Some(row) = row {
                    affects_allies |= row["affects_allies"].as_bool() == Some(true);
                    affects_enemies |= row["affects_enemies"].as_bool() == Some(true);
                }
                if order.len() == 1 {
                    phase_effects(phase, "", &mut lines, &mut behaviours);
                    continue;
                }
                // Phases run one after another, each replacing the last.
                let mut stage = Stage {
                    start,
                    duration: row
                        .and_then(|row| row["duration"].as_f64())
                        .filter(|t| *t > 0.),
                    stats: Vec::new(),
                    behaviours: Vec::new(),
                };
                phase_effects(phase, "", &mut stage.stats, &mut stage.behaviours);
                start += stage.duration.unwrap_or_default();
                stages.push(stage);
            }
            // A last phase with no length of its own runs until the ability ends.
            if let Some(last) = stages.last_mut()
                && last.duration.is_none()
                && let Some(total) = special
                    .and_then(|s| s["active_time"].as_f64())
                    .filter(|t| *t > last.start)
            {
                last.duration = Some(total - last.start);
            }
            if let Some(special) = special {
                if let Some(cost) = special["hp_cost"].as_i64().filter(|n| *n > 0) {
                    let cost = if special["hp_cost_is_percentage"].as_bool() == Some(true) {
                        format!("{cost}% of own health")
                    } else {
                        format!("{cost} of own health")
                    };
                    add(&mut behaviours, format!("Costs {cost}"));
                }
                if let Some(chance) = special["miscast_chance"].as_f64().filter(|n| *n > 0.) {
                    add(&mut behaviours, format!("{chance}% chance to miscast"));
                }
            }
            // Attack abilities do their work through a projectile, a barrage of them, or an
            // area effect.
            let mut area_radius = None;
            if let Some(special) = special {
                if let Some(projectile) = projectiles.get(field(special, "activated_projectile")) {
                    projectile_effects(projectile, 1, &mut lines, &mut behaviours);
                }
                if let Some(bombardment) = bombardments.get(field(special, "bombardment"))
                    && let Some(projectile) = projectiles.get(field(bombardment, "projectile_type"))
                {
                    let count = bombardment["num_projectiles"].as_i64().unwrap_or(1).max(1);
                    projectile_effects(projectile, count, &mut lines, &mut behaviours);
                }
                if let Some(vortex) = vortexes.get(field(special, "vortex")) {
                    // A splash attack's area is the blow landing around the hero, which the
                    // game's card calls its splash damage.
                    let splash = kind_key.contains("splash")
                        || text(format!("unit_ability_types_onscreen_name_{kind_key}"))
                            .is_some_and(|kind| kind.to_lowercase().contains("splash"));
                    let name = if splash {
                        "Splash Damage"
                    } else {
                        "Area Damage"
                    };
                    area_radius = vortex_effects(vortex, name, &mut lines, &mut behaviours);
                }
                // Hero attacks such as Rage of Lü Bu hit everyone around them. The game's
                // card shows the area's damage when there is one; the splash attack's own
                // figure is the force of the blow, shown only when nothing else says how
                // hard it hits.
                if let Some(power) = special["splash_attack_damage"].as_f64().filter(|n| *n > 0.)
                    && !lines.iter().any(|(_, label)| label.contains("Damage"))
                {
                    lines.push((scaled(power).to_string(), "Splash attack power".to_owned()));
                }
            }
            let damage_scaled_for = scaled_for.filter(|_| {
                scale != 1.
                    && lines.iter().any(|(_, label)| {
                        label == "Splash attack power"
                            || label.starts_with("Splash Damage")
                            || label.starts_with("Area Damage")
                            || label.starts_with("Explosion Damage")
                    })
            });
            let mut affects = Vec::new();
            if special.is_some_and(|s| s["affect_self"].as_bool() == Some(true)) {
                affects.push("Self");
            }
            if affects_allies {
                affects.push("Allies");
            }
            if affects_enemies {
                affects.push("Enemies");
            }
            let hurts_self = order
                .iter()
                .filter_map(|(_, phase)| phase_rows.get(phase))
                .find_map(|phase| self_damage(special, phase));
            if let Some(damage) = &hurts_self {
                add(&mut behaviours, format!("Hurts its own user: {damage}"));
            }
            let duration = special
                .and_then(|s| s["active_time"].as_f64())
                .filter(|t| *t > 0.)
                .or_else(|| {
                    // A single phase's length, or all the phases' together when each has one.
                    let lengths: Option<Vec<f64>> = order
                        .iter()
                        .map(|(_, phase)| {
                            phase_rows
                                .get(phase)
                                .and_then(|p| p["duration"].as_f64())
                                .filter(|t| *t > 0.)
                        })
                        .collect();
                    lengths
                        .map(|lengths| lengths.iter().sum())
                        .filter(|t| *t > 0.)
                });
            abilities.insert(
                key.to_owned(),
                Ability {
                    title: text(format!("unit_abilities_onscreen_name_{key}"))
                        .map(|title| one_line(&title))
                        .filter(|title| !title.is_empty())
                        .unwrap_or_else(|| words(key)),
                    kind: text(format!("unit_ability_types_onscreen_name_{kind_key}"))
                        .unwrap_or_default(),
                    icon,
                    conditions: flags.remove(key).unwrap_or_default(),
                    active_while: active_while.remove(key).unwrap_or_default(),
                    generals: generals.get(key).copied(),
                    target_conditions: target_conditions.remove(key).unwrap_or_default(),
                    stats: lines,
                    duration,
                    cooldown: special
                        .and_then(|s| s["recharge_time"].as_f64())
                        .filter(|t| *t > 0.),
                    uses: special
                        .and_then(|s| s["num_uses"].as_i64())
                        .filter(|uses| *uses > 0),
                    passive: special
                        .and_then(|s| s["passive"].as_bool())
                        .unwrap_or(false),
                    description: text(format!("unit_abilities_tooltip_text_{key}")),
                    effect_range: special
                        .and_then(|s| s["effect_range"].as_f64())
                        .filter(|r| *r > 0.)
                        .or(area_radius),
                    cast_range: special
                        .and_then(|s| s["target_intercept_range"].as_f64())
                        .filter(|r| *r > 0.),
                    targets: special
                        .map(|s| {
                            [
                                ("target_self", "Self"),
                                ("target_friends", "Allies"),
                                ("target_enemies", "Enemies"),
                                ("target_ground", "Ground"),
                            ]
                            .into_iter()
                            .filter(|(column, _)| s[*column].as_bool() == Some(true))
                            .map(|(_, label)| label)
                            .collect()
                        })
                        .unwrap_or_default(),
                    // A negative count means every unit in range, which only says something
                    // when the ability reaches that side over an area.
                    affected: (
                        special
                            .and_then(|s| s["num_effected_friendly_units"].as_i64())
                            .filter(|n| *n > 0 || (*n < 0 && affects_allies)),
                        special
                            .and_then(|s| s["num_effected_enemy_units"].as_i64())
                            .filter(|n| *n > 0 || (*n < 0 && affects_enemies)),
                    ),
                    affects,
                    behaviours,
                    stages,
                    damage_scaled_for,
                    hurts_self,
                },
            );
        }
        Ok(abilities)
    }
}

/// The damage an ability phase deals to the ability's own user, when it reaches them: an
/// ability that affects its user, and whose damage lands either on allies around them or,
/// with no area and nothing else to aim at, on the user alone.
fn self_damage(special: Option<&Row>, phase: &Row) -> Option<String> {
    let special = special?;
    let flag = |row: &Row, column: &str| {
        row.get(column).and_then(serde_json::Value::as_bool) == Some(true)
    };
    let number = |row: &Row, column: &str| row.get(column).and_then(serde_json::Value::as_f64);
    if !flag(special, "affect_self") {
        return None;
    }
    let damage = phase
        .get("damage_amount")
        .and_then(serde_json::Value::as_i64)
        .filter(|n| *n > 0)?;
    let only_self = number(special, "effect_range").is_none_or(|r| r <= 0.)
        && ["target_friends", "target_enemies", "target_ground"]
            .iter()
            .all(|column| !flag(special, column));
    // An area that reaches no friendly unit, such as Wang Yi's, leaves its user out too.
    let friendly = special
        .get("num_effected_friendly_units")
        .and_then(serde_json::Value::as_i64);
    if !(only_self || (flag(phase, "affects_allies") && friendly != Some(0))) {
        return None;
    }
    let every = number(phase, "hp_change_frequency")
        .filter(|t| *t > 0.)
        .map(|t| format!(" every {t}s"))
        .unwrap_or_default();
    Some(format!("{damage} damage{every}"))
}

/// A battle attribute an ability grants, in plain words.
fn attribute_label(attribute: &str) -> String {
    match attribute {
        "berserk_forced" => "Goes berserk",
        "cant_run" => "Cannot run",
        "causes_fear" => "Causes fear",
        "causes_terror" => "Causes terror",
        "charge_negation_vs_large" => "Stops cavalry charges",
        "charge_reflector" => "Braced against charges",
        "charge_reflector_vs_large" => "Braced against cavalry charges",
        "disciplined" => "Disciplined",
        "fatigue_immune" => "Immune to fatigue",
        "hidden_by_ability" => "Hidden from the enemy",
        "ignore_forest_penalties" => "No forest penalties",
        "ignore_ground_move_mod" => "Ignores terrain slowdown",
        "immune_to_psychology" => "Immune to morale effects",
        "invincible" => "Invincible",
        "mighty_knockback" => "Knocks enemies back",
        "snipe" => "Stays hidden while shooting",
        "stalk" => "Moves while hidden",
        "unbreakable" => "Unbreakable",
        "unruly" => "Unruly",
        "unspottable" => "Cannot be spotted",
        other => return words(other),
    }
    .to_owned()
}

/// The last pack (overlays win) that holds `path`, with its index.
fn locate(packs: &[&Pack], path: String) -> Option<(usize, String)> {
    packs
        .iter()
        .enumerate()
        .filter(|(_, pack)| pack.file(&path, false).is_some())
        .last()
        .map(|(index, _)| (index, path))
}

fn usable(tree: &Preset, mode: Mode) -> bool {
    available(&tree.row, mode) && tree.nodes(mode).any(Node::visible)
}

impl SkillCatalog {
    /// Whether a character of class `subtype` can use the battle abilities `skill` gives
    /// them in `mode`. Skills that only change numbers, or give their abilities to the
    /// character's retinue or army, suit every class. When the campaign lists no abilities
    /// for the class's unit, every skill counts as usable.
    ///
    /// `weapon` is the animation table the equipped weapon gives, if it sets one; the
    /// class unit's own applies otherwise. Abilities with a wind-up, such as melee attacks,
    /// need a weapon whose animations include it, mounted or on foot.
    pub fn usable_by(&self, skill: &str, subtype: &str, mode: Mode, weapon: Option<&str>) -> bool {
        let unit = class_unit(subtype, mode);
        let allowed = self.unit_abilities.get(&unit);
        let table = weapon.or_else(|| {
            self.unit_animations
                .get(&hero_unit(&unit))
                .map(String::as_str)
        });
        self.effects
            .range((skill.to_owned(), i64::MIN)..=(skill.to_owned(), i64::MAX))
            .flat_map(|(_, lines)| lines)
            .filter(|line| line.scope_key == "character_to_character_own")
            .filter_map(|line| line.ability.as_deref())
            .all(|ability| {
                allowed.is_none_or(|allowed| allowed.contains(ability))
                    && self.weapon_plays(ability, table)
            })
    }

    /// The damage the battle abilities `skill` gives its character deal to that character,
    /// such as "133 damage every 1s", at any level.
    pub fn hurts_self(&self, skill: &str) -> Option<&str> {
        self.effects
            .range((skill.to_owned(), i64::MIN)..=(skill.to_owned(), i64::MAX))
            .flat_map(|(_, lines)| lines)
            .filter(|line| line.scope_key == "character_to_character_own")
            .filter_map(|line| self.abilities.get(line.ability.as_deref()?))
            .find_map(|ability| ability.hurts_self.as_deref())
    }

    /// Whether a character animated by `table` can play `ability`'s wind-up, mounted or on
    /// foot. Weapons name their mounted table; the game swaps in the matching infantry one.
    fn weapon_plays(&self, ability: &str, table: Option<&str>) -> bool {
        let (Some(tables), Some(table)) = (self.ability_animations.get(ability), table) else {
            return true;
        };
        let on_foot = table.replacen("cavalry_", "infantry_", 1);
        tables.contains(table) || tables.contains(&on_foot)
    }

    pub fn presets(&self, mode: Mode) -> impl Iterator<Item = &Preset> {
        self.presets.iter().filter(move |p| usable(p, mode))
    }

    pub fn default_preset(&self, subtype: &str, mode: Mode) -> Option<&Preset> {
        self.presets(mode).find(|p| {
            self.defaults
                .get(&(subtype.into(), mode.key()))
                .is_some_and(|key| key == p.key())
        })
    }

    /// A skill's effects at a level, falling back to its first level.
    pub fn effects_at(&self, skill: &str, level: i64) -> &[SkillEffect] {
        self.effects
            .get(&(skill.to_owned(), level.max(1)))
            .or_else(|| self.effects.get(&(skill.to_owned(), 1)))
            .map_or(&[], Vec::as_slice)
    }

    pub fn preset(&self, key: &str, mode: Mode) -> Option<&Preset> {
        self.presets(mode).find(|p| p.key() == key)
    }

    pub fn choices<'a>(
        &'a self,
        preset: &'a Preset,
        node: &'a Node,
        project: Option<&'a SkillTree>,
        mode: Mode,
        starting_rank: u8,
    ) -> impl Iterator<Item = (&'a str, &'a Skill)> {
        let used: BTreeSet<&str> = preset
            .nodes(mode)
            .filter(|other| other.key() != node.key())
            .map(|other| other.chosen(project))
            .collect();
        let reachable = self.reachable(preset, project, mode, Some(node.key()));
        self.available_skills[mode.index()]
            .iter()
            .filter_map(move |key| {
                let skill = self.skills.get(key)?;
                (!used.contains(key.as_str())
                    && Self::swap_issue(node, project, skill, starting_rank, &reachable).is_none())
                .then_some((key.as_str(), skill))
            })
    }

    // At maximum rank, start with the skills the campaign grants and follow every
    // available path. A node under consideration may use any otherwise valid skill.
    fn reachable<'a>(
        &self,
        preset: &'a Preset,
        project: Option<&SkillTree>,
        mode: Mode,
        edited_node: Option<&str>,
    ) -> BTreeSet<&'a str> {
        self.reachable_in_order(preset, project, mode, edited_node)
            .into_iter()
            .collect()
    }

    /// [`Self::reachable`], the starting nodes first and then each node in the order the
    /// tree opens up, the nodes nearest the start first.
    fn reachable_in_order<'a>(
        &self,
        preset: &'a Preset,
        project: Option<&SkillTree>,
        mode: Mode,
        edited_node: Option<&str>,
    ) -> Vec<&'a str> {
        let rules = preset.prerequisites(mode);
        let mut order: Vec<_> = preset
            .nodes(mode)
            .filter(|node| node.starting_points(project) > 0)
            .map(Node::key)
            .collect();
        let mut learned: BTreeSet<_> = order.iter().copied().collect();
        loop {
            let next: Vec<_> = preset
                .nodes(mode)
                .filter(|node| {
                    !learned.contains(node.key())
                        && (edited_node == Some(node.key())
                            || self
                                .skills
                                .get(node.chosen(project))
                                .is_some_and(|skill| skill.rank < i64::from(MAX_RANK)))
                        && rules.get(node.key()).is_none_or(|rule| rule.met(&learned))
                })
                .map(Node::key)
                .collect();
            if next.is_empty() {
                return order;
            }
            learned.extend(next.iter().copied());
            order.extend(next);
        }
    }

    fn swap_issue(
        node: &Node,
        project: Option<&SkillTree>,
        skill: &Skill,
        starting_rank: u8,
        reachable: &BTreeSet<&str>,
    ) -> Option<&'static str> {
        let points = node.starting_points(project);
        if skill.levels < points {
            Some("the skill has fewer levels than the slot's starting points")
        } else if skill.rank >= i64::from(MAX_RANK) {
            Some("the skill's rank requirement exceeds the campaign maximum")
        } else if points > 0 && skill.rank >= i64::from(starting_rank) {
            Some("the character's starting rank is below the skill's requirement")
        } else if !reachable.contains(node.key()) {
            Some("the slot cannot be unlocked through this tree's linked prerequisites")
        } else {
            None
        }
    }

    /// Raises `initial`, the free points each node is created with, until those points and
    /// every point the ranks award pay for the whole tree by the campaign's maximum rank.
    /// The game awards too few points for a full tree, and no effect grants more, so the
    /// shortfall becomes free starting levels. They go to the nodes nearest the start
    /// whose links are already met and whose rank requirement the character starts above,
    /// skipping `bought`, the nodes bought back at campaign start. Returns how many
    /// levels it added, then how many the tree still lacks when too few nodes qualify.
    pub fn complete_by_max_rank<'a>(
        &self,
        preset: &'a Preset,
        project: Option<&SkillTree>,
        mode: Mode,
        starting_rank: u8,
        initial: &mut BTreeMap<&'a str, i64>,
        bought: &BTreeSet<&str>,
    ) -> (i64, i64) {
        let nodes: BTreeMap<_, _> = preset.nodes(mode).map(|node| (node.key(), node)).collect();
        let order = self.reachable_in_order(preset, project, mode, None);
        let levels = |node: &Node| {
            self.skills
                .get(node.chosen(project))
                .map_or(0, |skill| skill.levels)
        };
        let held = |initial: &BTreeMap<&str, i64>, key: &str| initial.get(key).copied().unwrap_or(0);
        let total: i64 = order
            .iter()
            .map(|key| nodes[key])
            .filter(|node| node.visible() || held(initial, node.key()) > 0)
            .map(|node| levels(node).max(held(initial, node.key())))
            .sum();
        let awarded = i64::from(self.rank_points.get(&MAX_RANK).copied().unwrap_or_default());
        let mut shortfall = total - initial.values().sum::<i64>() - awarded;
        let rules = preset.prerequisites(mode);
        let mut learned: BTreeSet<&str> = initial
            .iter()
            .filter_map(|(&key, &points)| (points > 0).then_some(key))
            .collect();
        let mut added = 0;
        for key in order {
            if shortfall <= 0 {
                break;
            }
            let node = nodes[key];
            let room = levels(node) - held(initial, key);
            if !node.visible()
                || room <= 0
                || bought.contains(key)
                || self
                    .skills
                    .get(node.chosen(project))
                    .is_none_or(|skill| skill.rank >= i64::from(starting_rank))
                || rules.get(key).is_some_and(|rule| !rule.met(&learned))
            {
                continue;
            }
            let extra = room.min(shortfall);
            *initial.entry(key).or_default() += extra;
            shortfall -= extra;
            added += extra;
            learned.insert(key);
        }
        (added, shortfall.max(0))
    }

    /// The free points each node of a character created at `starting_rank` starts with:
    /// its starting points, plus the levels [`Self::complete_by_max_rank`] adds.
    pub fn starting_levels<'a>(
        &self,
        preset: &'a Preset,
        project: Option<&SkillTree>,
        mode: Mode,
        starting_rank: u8,
    ) -> BTreeMap<&'a str, i64> {
        let mut initial = preset
            .nodes(mode)
            .map(|node| (node.key(), node.starting_points(project)))
            .collect();
        self.complete_by_max_rank(
            preset,
            project,
            mode,
            starting_rank,
            &mut initial,
            &BTreeSet::new(),
        );
        initial
    }

    /// The skills a character holds at the campaign's maximum rank: the starting nodes,
    /// then the nodes the tree's links reach, nearest the start first, each at its
    /// highest level, for as long as the preset's free points, the levels
    /// [`Self::complete_by_max_rank`] adds and every point the ranks award last. A tree
    /// with more levels than that stops where the points run out.
    pub fn fully_learned<'a>(
        &'a self,
        preset: &'a Preset,
        project: Option<&'a SkillTree>,
        mode: Mode,
        starting_rank: u8,
    ) -> Vec<(&'a Node, &'a str, i64)> {
        let nodes: BTreeMap<_, _> = preset.nodes(mode).map(|node| (node.key(), node)).collect();
        let mut innate: BTreeMap<_, _> = nodes.iter().map(|(&key, node)| (key, node.points())).collect();
        let free: i64 = innate.values().sum();
        let (bonus, _) = self.complete_by_max_rank(
            preset,
            project,
            mode,
            starting_rank,
            &mut innate,
            &BTreeSet::new(),
        );
        let awarded = self.rank_points.get(&MAX_RANK).copied().unwrap_or_default();
        let mut points = free.max(0) + bonus + i64::from(awarded);
        let mut learned = Vec::new();
        for key in self.reachable_in_order(preset, project, mode, None) {
            let node = nodes[key];
            if !node.visible() && node.starting_points(project) == 0 {
                continue;
            }
            let skill = node.chosen(project);
            let levels = self.skills.get(skill).map_or(0, |s| s.levels);
            let starting = node.starting_points(project);
            // Starting points are granted whatever the budget; the rest are bought.
            let level = levels.max(starting).min(starting.max(points));
            points -= level;
            if level > 0 {
                learned.push((node, skill, level));
            }
        }
        learned
    }

    pub fn resolve(&self, project: &SkillTree, mode: Mode, starting_rank: u8) -> Result<&Preset> {
        let preset = self.preset(&project.preset, mode).with_context(|| {
            format!(
                "Skill tree {} is unavailable in {}. Choose a preset from the selected campaign.",
                project.preset,
                mode.label()
            )
        })?;
        for key in project.starting_points.keys() {
            let node = preset
                .nodes(mode)
                .find(|node| node.key() == key)
                .with_context(|| {
                    format!(
                        "Starting skill slot {key} is unavailable in {}.",
                        mode.label()
                    )
                })?;
            let skill = self
                .skills
                .get(node.chosen(Some(project)))
                .context("Unknown starting skill")?;
            ensure!(
                node.starting_points(Some(project)) <= skill.levels,
                "The starting skill {} has too many points.",
                skill.title
            );
        }
        if project.replacements.is_empty() {
            return Ok(preset);
        }
        let reachable = self.reachable(preset, Some(project), mode, None);
        for (key, skill) in &project.replacements {
            let node = preset
                .nodes(mode)
                .find(|n| n.visible() && n.key() == key)
                .with_context(|| {
                    format!(
                        "Skill slot {key} is unavailable in {}. Reset or choose the tree again.",
                        mode.label()
                    )
                })?;
            if node.skill() == skill {
                continue;
            }
            let chosen = self
                .skills
                .get(skill)
                .filter(|_| self.available_skills[mode.index()].contains(skill))
                .with_context(|| format!("Skill {skill} is unavailable in {}.", mode.label()))?;
            ensure!(
                !preset
                    .nodes(mode)
                    .any(|other| other.key() != key && other.chosen(Some(project)) == skill),
                "{} is already used elsewhere in this {} tree.",
                chosen.title,
                mode.label(),
            );
            if let Some(reason) =
                Self::swap_issue(node, Some(project), chosen, starting_rank, &reachable)
            {
                anyhow::bail!(
                    "Cannot place {} in {} slot {key}: {reason}.",
                    chosen.title,
                    mode.label()
                );
            }
        }
        Ok(preset)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    fn row(value: serde_json::Value) -> Row {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn names_drop_stray_line_breaks() {
        assert_eq!(one_line("Discombobulate\\\\n"), "Discombobulate");
        assert_eq!(one_line("Discombobulate\\n"), "Discombobulate");
        assert_eq!(one_line(" Heavenly\\nGrace \n"), "Heavenly Grace");
        assert_eq!(one_line("Mending"), "Mending");
    }

    #[test]
    fn target_flags_read_flag_and_ability_rows() -> Result<()> {
        let string = |s: &str| [&(s.len() as u16).to_le_bytes()[..], s.as_bytes()].concat();
        let mut bytes = vec![0xfd, 0xfe, 0xfc, 0xff, 1, 0, b'x', 0, 1, 2, 0, 0, 0];
        bytes.extend(string("unit_is_not_commander_class"));
        bytes.extend(string("3k_dlc05_ability_mending"));
        bytes.extend(string("health_above_20%"));
        bytes.extend(string("ep_dyn_ability_executioner"));
        assert_eq!(
            target_flags(&bytes)?,
            [
                (
                    "unit_is_not_commander_class".into(),
                    "3k_dlc05_ability_mending".into()
                ),
                (
                    "health_above_20%".into(),
                    "ep_dyn_ability_executioner".into()
                ),
            ]
        );
        assert!(target_flags(&bytes[..bytes.len() - 1]).is_err());
        Ok(())
    }

    #[test]
    fn stance_entries_read_rows_with_and_without_a_reaction() -> Result<()> {
        let string = |s: &str| [&(s.len() as u16).to_le_bytes()[..], s.as_bytes()].concat();
        let mut bytes = vec![0xfd, 0xfe, 0xfc, 0xff, 1, 0, b'x', 0, 1, 2, 0, 0, 0];
        bytes.extend([1, 0, 1, 0, 0]);
        bytes.extend(string("Ability_BindingFury_inf"));
        bytes.extend(string("ability_bindingfury"));
        bytes.extend([0, 1]);
        bytes.extend(string("ability_godofwar_reaction"));
        bytes.extend([1, 0, 0]);
        bytes.extend(string("ability_godofwar_cav"));
        bytes.extend(string("ability_godofwar"));
        assert_eq!(
            stance_entries(&bytes)?,
            [
                (
                    "ability_bindingfury_inf".into(),
                    "ability_bindingfury".into()
                ),
                ("ability_godofwar_cav".into(), "ability_godofwar".into()),
            ]
        );
        assert!(stance_entries(&bytes[..bytes.len() - 1]).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires installed Three Kingdoms"]
    fn abilities_spell_out_what_their_attacks_inflict() -> Result<()> {
        let game = Game::open(&super::super::discover_game().context("Three Kingdoms")?)?;
        let catalog = game.skill_trees(&[])?;
        let strike = &catalog.abilities["3k_dlc04_ability_hidden_strike"];
        // Enabled mods may change the figures, but not what the strike does.
        let has = |test: &dyn Fn(&str) -> bool| strike.behaviours.iter().any(|b| test(b));
        assert!(strike.stats.iter().any(|(_, label)| label == "Speed on hit"));
        assert!(has(&|b| b == "Hidden from the enemy"));
        assert!(has(&|b| b.starts_with("Deals ") && b.ends_with(" on hit")));
        assert!(has(&|b| b.starts_with("On-hit effects last ")));
        assert!(!has(&|b| b.starts_with("Attacks inflict")));
        Ok(())
    }

    pub(crate) fn fixture() -> SkillCatalog {
        let nodes = [
            ("starter", 1, "", 1, false),
            ("branch", 0, "", 2, false),
            ("extra", 0, "romance", 0, false),
            ("isolated", 0, "", 1, true),
            ("isolated_child", 0, "", 1, false),
            ("backtrack", 0, "", 1, true),
        ]
        .map(|(key, starting, mode, minimum, can_use_children)| Node {
            row: row(json!({
                "key": key,
                "character_skill_key": key,
                "points_on_creation": starting,
                "game_mode": mode,
                "visible_in_ui": true,
                "required_num_parents": minimum,
                "can_meet_parent_requirment_with_children": can_use_children,
            })),
        });
        let links = [
            ("extra", "branch"),
            ("starter", "branch"),
            ("isolated", "isolated_child"),
            ("backtrack", "starter"),
        ]
        .map(|(parent, child)| {
            row(json!({
                "parent_key": parent,
                "child_key": child,
                "link_type": "SUBSET_REQUIRED",
            }))
        });
        let skills: BTreeMap<_, _> = nodes
            .iter()
            .map(|node| (node.skill(), 0))
            .chain([("replace_at_rank_two", 1), ("beyond_max_rank", 10)])
            .map(|(key, rank)| {
                (
                    key.into(),
                    Skill {
                        title: key.into(),
                        description: String::new(),
                        icon: None,
                        rank,
                        levels: 1,
                        unique_to: None,
                    },
                )
            })
            .collect();
        SkillCatalog {
            presets: vec![Preset {
                row: row(json!({"key": "preset"})),
                title: "Test preset".into(),
                class: "Champion",
                nodes: nodes.into(),
                links: links.into(),
            }],
            available_skills: std::array::from_fn(|_| skills.keys().cloned().collect()),
            skills,
            effects: BTreeMap::new(),
            abilities: BTreeMap::new(),
            unit_abilities: BTreeMap::new(),
            ability_animations: BTreeMap::new(),
            unit_animations: BTreeMap::new(),
            defaults: BTreeMap::new(),
            rank_points: (1..=10).map(|rank| (rank, rank - 1)).collect(),
        }
    }

    /// A free root, then a chain of two nodes that each need the one before, listed
    /// parent first.
    pub(crate) fn chain_fixture() -> SkillCatalog {
        let nodes = [("root", 1), ("parent", 0), ("child", 0)].map(|(key, starting)| Node {
            row: row(json!({
                "key": key,
                "character_skill_key": key,
                "points_on_creation": starting,
                "game_mode": "",
                "visible_in_ui": true,
                "required_num_parents": 1,
                "can_meet_parent_requirment_with_children": false,
            })),
        });
        let links = [("root", "parent"), ("parent", "child")].map(|(parent, child)| {
            row(json!({
                "parent_key": parent,
                "child_key": child,
                "link_type": "SUBSET_REQUIRED",
            }))
        });
        let skills: BTreeMap<_, _> = nodes
            .iter()
            .map(|node| {
                (
                    node.skill().to_owned(),
                    Skill {
                        title: node.skill().into(),
                        description: String::new(),
                        icon: None,
                        rank: 0,
                        levels: 1,
                        unique_to: None,
                    },
                )
            })
            .collect();
        SkillCatalog {
            presets: vec![Preset {
                row: row(json!({"key": "preset"})),
                title: "Chain preset".into(),
                class: "Champion",
                nodes: nodes.into(),
                links: links.into(),
            }],
            available_skills: std::array::from_fn(|_| skills.keys().cloned().collect()),
            skills,
            effects: BTreeMap::new(),
            abilities: BTreeMap::new(),
            unit_abilities: BTreeMap::new(),
            ability_animations: BTreeMap::new(),
            unit_animations: BTreeMap::new(),
            defaults: BTreeMap::new(),
            rank_points: (1..=10).map(|rank| (rank, rank - 1)).collect(),
        }
    }

    #[test]
    fn lv10_view_learns_the_whole_tree() {
        let mut catalog = fixture();
        let learned = |catalog: &SkillCatalog| -> Vec<String> {
            let preset = catalog.preset("preset", Mode::Historical).unwrap();
            catalog
                .fully_learned(preset, None, Mode::Historical, 1)
                .into_iter()
                .map(|(node, ..)| node.key().to_owned())
                .collect()
        };
        assert_eq!(learned(&catalog), ["starter", "backtrack"]);
        // When the ranks award too few points, the shortfall starts free.
        catalog.rank_points.insert(MAX_RANK, 0);
        assert_eq!(learned(&catalog), ["starter", "backtrack"]);
    }

    #[test]
    fn a_short_tree_starts_with_its_shortfall_free() {
        let mut catalog = fixture();
        catalog.rank_points.insert(MAX_RANK, 0);
        let preset = catalog.preset("preset", Mode::Historical).unwrap();
        let levels = catalog.starting_levels(preset, None, Mode::Historical, 1);
        assert_eq!((levels["starter"], levels["backtrack"]), (1, 1));
        // A node bought back at campaign start keeps its exported points.
        let mut initial = levels.clone();
        initial.insert("backtrack", 0);
        let bought = BTreeSet::from(["backtrack"]);
        let (added, _) = catalog.complete_by_max_rank(
            preset,
            None,
            Mode::Historical,
            1,
            &mut initial,
            &bought,
        );
        assert_eq!((added, initial["backtrack"]), (0, 0));
    }

    #[test]
    fn picker_and_export_use_the_same_rank_and_link_checks() {
        let catalog = fixture();
        let preset = &catalog.presets[0];
        for (slot, mode, rank, check) in [
            ("starter", Mode::Romance, 1, Some("starting rank")),
            ("starter", Mode::Romance, 2, None),
            ("branch", Mode::Romance, 1, None),
            ("branch", Mode::Historical, 1, Some("linked prerequisites")),
            ("backtrack", Mode::Historical, 1, None),
            ("isolated", Mode::Romance, 1, Some("linked prerequisites")),
        ] {
            let node = preset.nodes(mode).find(|node| node.key() == slot).unwrap();
            let replacement = "replace_at_rank_two";
            let options = catalog
                .choices(preset, node, None, mode, rank)
                .map(|(key, _)| key)
                .collect::<BTreeSet<_>>();
            assert!(!options.contains("beyond_max_rank"));
            assert_eq!(
                options.contains(replacement),
                check.is_none(),
                "{slot} {mode:?}"
            );
            let project = SkillTree {
                preset: "preset".into(),
                replacements: BTreeMap::from([(slot.into(), replacement.into())]),
                starting_points: BTreeMap::new(),
            };
            let result = catalog.resolve(&project, mode, rank);
            if let Some(message) = check {
                assert!(result.err().unwrap().to_string().contains(message));
            } else {
                assert!(result.is_ok(), "{slot} {mode:?}");
            }
        }
    }

    #[test]
    fn self_damage_needs_damage_landing_on_the_user() {
        // A mod's Sima Shi aura: passive, on its user alone, 133 damage every second.
        let sima_shi = row(json!({
            "affect_self": true, "effect_range": 0.0,
            "target_self": false, "target_friends": false, "target_enemies": false,
        }));
        let drain = row(json!({
            "damage_amount": 133, "hp_change_frequency": 1.0,
            "affects_allies": false, "affects_enemies": true,
        }));
        assert_eq!(
            self_damage(Some(&sima_shi), &drain).as_deref(),
            Some("133 damage every 1s")
        );
        // An area attack aimed at enemies leaves its user alone.
        let strike = row(json!({
            "affect_self": true, "effect_range": 20.0, "target_enemies": true,
        }));
        assert_eq!(self_damage(Some(&strike), &drain), None);
        // An aura over allies in range hits its user too.
        let aura = row(json!({"affect_self": true, "effect_range": 50.0}));
        let burn = row(json!({"damage_amount": 20, "affects_allies": true}));
        assert_eq!(
            self_damage(Some(&aura), &burn).as_deref(),
            Some("20 damage")
        );
        // An aura that reaches no friendly unit hurts enemies only.
        let enemies_only = row(json!({
            "affect_self": true, "effect_range": 20.0, "num_effected_friendly_units": 0,
        }));
        assert_eq!(self_damage(Some(&enemies_only), &burn), None);
        // With no area, the user is hit whatever the friendly count, as in Wang Lang's
        // Anguished Payback.
        let payback = row(json!({
            "affect_self": true, "effect_range": 0.0, "num_effected_friendly_units": 0,
        }));
        assert!(self_damage(Some(&payback), &drain).is_some());
        // Without affect_self the user is never among the targets.
        let other = row(json!({"affect_self": false, "effect_range": 0.0}));
        assert_eq!(self_damage(Some(&other), &drain), None);
        assert_eq!(self_damage(None, &drain), None);
    }

    #[test]
    fn self_damaging_skills_stay_usable() {
        let mut catalog = fixture();
        let ability = |hurts_self: Option<&str>| Ability {
            title: String::new(),
            kind: String::new(),
            icon: None,
            conditions: Vec::new(),
            active_while: Vec::new(),
            generals: None,
            target_conditions: Vec::new(),
            stats: Vec::new(),
            duration: None,
            cooldown: None,
            uses: None,
            passive: true,
            description: None,
            effect_range: None,
            cast_range: None,
            targets: Vec::new(),
            affected: (None, None),
            affects: Vec::new(),
            behaviours: Vec::new(),
            stages: Vec::new(),
            damage_scaled_for: None,
            hurts_self: hurts_self.map(str::to_owned),
        };
        catalog
            .abilities
            .insert("drain".into(), ability(Some("133 damage every 1s")));
        catalog.abilities.insert("rally".into(), ability(None));
        for (skill, granted) in [("starter", "drain"), ("branch", "rally")] {
            catalog.effects.insert(
                (skill.into(), 1),
                vec![SkillEffect {
                    label: String::new(),
                    scope: None,
                    icon: None,
                    ability: Some(granted.into()),
                    scope_key: "character_to_character_own".into(),
                    priority: 0,
                }],
            );
        }
        assert_eq!(catalog.hurts_self("starter"), Some("133 damage every 1s"));
        assert_eq!(catalog.hurts_self("branch"), None);
        let subtype = "3k_general_earth";
        assert!(catalog.usable_by("starter", subtype, Mode::Romance, None));
        assert!(catalog.usable_by("branch", subtype, Mode::Romance, None));
    }
}
