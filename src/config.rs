use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::LazyLock,
};

use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

pub const BASE_KEY: &str = "sects_white_lotus";
pub const BASE_ART: &str = "3k_main_art_set_generic_male_48_general_wood";
pub const MIN_FOUNDER_AGE: u8 = 18;
pub const MAX_FOUNDER_AGE: u8 = 80;
pub const MAX_FOUNDER_TITLE: usize = 64;
pub const MAX_OFFICERS: usize = 99;
pub(crate) const DEFAULT_OFFICER_AGE: u8 = 25;
pub const MIN_ATTRIBUTE: u16 = 5;
pub const MAX_ATTRIBUTE: u16 = 200;
pub const HEPU: &str = "3k_main_hepu_capital";
pub const HAN: &str = "3k_main_faction_han_empire";
pub const CAMPAIGN: &str = "3k_main_campaign_map";
pub const SLOTS: [(&str, &str); 5] = [
    ("weapon", "Weapons"),
    ("armour", "Armour"),
    ("mount", "Mounts"),
    ("accessory", "Accessories"),
    ("follower", "Followers"),
];
pub const CLASSES: [(&str, &str, &str, u32); 5] = [
    ("3k_general_wood", "Champion", "green", 0x85aa78),
    ("3k_general_fire", "Vanguard", "red", 0xd58173),
    ("3k_general_earth", "Commander", "yellow", 0xd6ad65),
    ("3k_general_metal", "Sentinel", "purple", 0xb19dc8),
    ("3k_general_water", "Strategist", "blue", 0x7aaac4),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Attribute {
    Authority,
    Expertise,
    Resolve,
    Instinct,
    Cunning,
}

impl Attribute {
    pub const ALL: [Self; 5] = [
        Self::Authority,
        Self::Expertise,
        Self::Resolve,
        Self::Instinct,
        Self::Cunning,
    ];

    pub fn db_key(self, mode: &str) -> &'static str {
        match self {
            Self::Authority => "authority",
            Self::Expertise => "expertise",
            Self::Resolve if mode == "historical" => "resolve_records",
            Self::Resolve => "resolve",
            Self::Instinct => "instinct",
            Self::Cunning => "cunning",
        }
    }

    pub(crate) fn starting_value(
        self,
        element: &str,
        legendary: bool,
        value: Option<u16>,
        base: i64,
        max: i64,
    ) -> i64 {
        match value {
            Some(value) => i64::from(value),
            None if legendary && self == Self::primary(element) => (base + 80).min(max),
            None => base,
        }
    }

    pub fn primary(element: &str) -> Self {
        match element {
            "earth" => Self::Authority,
            "metal" => Self::Expertise,
            "wood" => Self::Resolve,
            "fire" => Self::Instinct,
            _ => Self::Cunning,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterBuild {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub historical_source: Option<HistoricalSource>,
    #[serde(default)]
    pub art_set: String,
    #[serde(default)]
    pub portrait_pack: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portrait_model: Option<PortraitModel>,
    #[serde(default = "default_subtype")]
    pub subtype: String,
    #[serde(default)]
    pub starting_traits: Vec<String>,
    #[serde(default)]
    pub starting_ancillaries: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting_career: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skill_trees: BTreeMap<crate::startpos::Mode, SkillTree>,
    /// Units, by `main_units` key, the character brings when appointed to lead an army.
    /// Empty keeps the class's default retinue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retinue: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoricalSource {
    pub template: String,
    pub loadout_mode: crate::startpos::Mode,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillTree {
    pub preset: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub replacements: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub starting_points: BTreeMap<String, u8>,
}

impl CharacterBuild {
    pub fn resolve_pack_paths(&mut self) {
        if let Some(pack) = &mut self.portrait_pack {
            *pack = crate::game::resolve_pack_path(pack);
        }
    }
}

impl Default for CharacterBuild {
    fn default() -> Self {
        Self {
            library_id: None,
            historical_source: None,
            art_set: String::new(),
            portrait_pack: None,
            portrait_model: None,
            subtype: default_subtype(),
            starting_traits: Vec::new(),
            starting_career: None,
            starting_ancillaries: BTreeMap::new(),
            skill_trees: BTreeMap::new(),
            retinue: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PortraitModel {
    Male,
    Female,
}

impl PortraitModel {
    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "Male" => Some(Self::Male),
            "Female" => Some(Self::Female),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Male => "Male",
            Self::Female => "Female",
        }
    }
}

/// The voice a character gets when none is chosen: the generic voice of their element
/// and gender. Vanilla gives female Wood and Fire characters these heroines' voices.
pub(crate) fn default_voice(female: bool, element: &str) -> String {
    if !female {
        format!("vo_actor_group_generic_any_male_{element}_general")
    } else {
        match element {
            "wood" => "vo_actor_group_hero_Zheng_Jiang".into(),
            "fire" => "vo_actor_group_hero_Lady_Sun".into(),
            _ => format!("vo_actor_group_generic_female_{element}_general"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Officer {
    pub forename: String,
    pub surname: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(flatten)]
    pub character: CharacterBuild,
    #[serde(default)]
    pub legendary: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attributes: BTreeMap<Attribute, u16>,
    #[serde(default)]
    pub female: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting_rank: Option<u8>,
    /// The in-game voice's actor group; none keeps the voice the element and gender pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
}

impl std::ops::Deref for Officer {
    type Target = CharacterBuild;
    fn deref(&self) -> &Self::Target {
        &self.character
    }
}

impl std::ops::DerefMut for Officer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.character
    }
}

impl Officer {
    pub(crate) fn key(faction: &str, index: usize) -> String {
        format!("{faction}_officer_{}", index + 1)
    }

    pub(crate) fn name(&self) -> String {
        format!("{} {}", self.surname, self.forename)
    }

    pub(crate) fn validate(&mut self) -> Result<()> {
        ensure!(
            self.starting_rank
                .is_none_or(|rank| (1..=10).contains(&rank)),
            "Officer starting rank must be between 1 and 10."
        );
        ensure!(
            self.voice.as_deref().is_none_or(|voice| {
                (1..=128).contains(&voice.len())
                    && voice.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            }),
            "Officer voices must be a game voice key."
        );
        ensure!(
            self.age
                .is_none_or(|age| (MIN_FOUNDER_AGE..=MAX_FOUNDER_AGE).contains(&age)),
            "Officer ages must be between {MIN_FOUNDER_AGE} and {MAX_FOUNDER_AGE}."
        );
        self.character.validate()?;
        ensure!(
            self.attributes
                .values()
                .all(|v| (MIN_ATTRIBUTE..=MAX_ATTRIBUTE).contains(v)),
            "Officer base attributes must be between {MIN_ATTRIBUTE} and {MAX_ATTRIBUTE}."
        );
        for name in [&mut self.forename, &mut self.surname] {
            *name = name.trim().to_owned();
            ensure!(
                (1..=64).contains(&name.chars().count()) && !name.chars().any(char::is_control),
                "An officer needs a given and family name of 1 to 64 printable characters."
            );
        }
        validate_title(&mut self.title)?;
        ensure!(
            CLASSES.iter().any(|class| class.0 == self.subtype),
            "Choose a class for this officer."
        );
        Ok(())
    }

    #[cfg(any(feature = "desktop", test))]
    pub(crate) fn with_founder_defaults(mut self) -> Self {
        if self.art_set.is_empty() {
            self.art_set = self.default_portrait().into();
        }
        self.age.get_or_insert(DEFAULT_OFFICER_AGE);
        self
    }

    pub(crate) fn default_portrait(&self) -> &'static str {
        match (self.female, self.element()) {
            (true, "wood") => "3k_main_art_set_historical_zheng_jiang_general",
            (true, "fire") => "3k_main_art_set_historical_lady_sun_general",
            (true, "earth") => "3k_main_art_set_generic_female_01_general_earth",
            (true, "metal") => "3k_main_art_set_generic_female_01_general_metal",
            (true, _) => "3k_main_art_set_generic_female_01_general_water_strategist",
            (false, "fire") => "3k_main_art_set_generic_male_01_general_fire",
            (false, "earth") => "3k_main_art_set_generic_male_01_general_earth",
            (false, "metal") => "3k_main_art_set_generic_male_01_general_metal",
            (false, "water") => "3k_main_art_set_generic_male_01_general_water_strategist",
            (false, _) => BASE_ART,
        }
    }
}

/// Where an officer sits in a project: the founder's seat or a court seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seat {
    Founder,
    Court(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Variant {
    #[default]
    Sect,
    #[serde(alias = "cult")]
    Bandit,
    Warlord,
}

impl Variant {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sect => "Sect",
            Self::Bandit => "Bandit",
            Self::Warlord => "Warlord",
        }
    }

    pub fn objective(self) -> &'static str {
        match self {
            Self::Sect => "Win when your chosen patron claims an imperial throne.",
            Self::Bandit => "Sack and withdraw from 30 different commandery cities.",
            Self::Warlord => "Follow the selected faction’s campaign progression.",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", from = "ConfigFile")]
pub struct Config {
    pub sect_name: String,
    /// The faction leader: an officer like the rest, in the founder's seat. "Make founder"
    /// swaps another officer into it.
    pub founder: Officer,
    /// True for a new faction whose founder hasn't been picked yet: `founder` is then only
    /// a stand-in, kept out of the court, the library and export.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub founder_pending: bool,
    /// The court: every officer other than the founder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub officers: Vec<Officer>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub historical_officers: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adult_historical_recruits: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relationships: Vec<crate::relationships::Relationship>,
    pub primary_colour: String,
    pub secondary_colour: String,
    #[serde(default)]
    pub faction_key: Option<String>,
    #[serde(default = "default_region", alias = "cityRegion")]
    pub start_region: String,
    #[serde(default = "enabled")]
    pub sect_mode: bool,
    #[serde(default)]
    pub trom_compat: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub expanded_compat: bool,
    #[serde(default)]
    pub variant: Variant,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warlord: Option<String>,
    /// The faction's treasury on the first turn; `None` keeps the game's own amount.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting_gold: Option<u32>,
}

/// A project file, current or from before the founder was stored as an officer, when
/// the founder's name, age, title and build sat at the top level.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigFile {
    sect_name: String,
    #[serde(default)]
    founder: Option<Officer>,
    #[serde(default)]
    founder_pending: bool,
    #[serde(default)]
    forename: String,
    #[serde(default)]
    surname: String,
    #[serde(default = "default_founder_age")]
    founder_age: u8,
    #[serde(default)]
    founder_title: String,
    #[serde(default)]
    legendary_founder: bool,
    #[serde(default)]
    founder_attributes: BTreeMap<Attribute, u16>,
    #[serde(flatten)]
    character: CharacterBuild,
    #[serde(default)]
    officers: Vec<Officer>,
    #[serde(default)]
    historical_officers: BTreeSet<String>,
    #[serde(default)]
    adult_historical_recruits: bool,
    #[serde(default)]
    relationships: Vec<crate::relationships::Relationship>,
    primary_colour: String,
    secondary_colour: String,
    #[serde(default)]
    faction_key: Option<String>,
    #[serde(default = "default_region", alias = "cityRegion")]
    start_region: String,
    #[serde(default = "enabled")]
    sect_mode: bool,
    #[serde(default)]
    trom_compat: bool,
    #[serde(default)]
    expanded_compat: bool,
    #[serde(default)]
    variant: Variant,
    #[serde(default)]
    warlord: Option<String>,
    #[serde(default)]
    starting_gold: Option<u32>,
}

impl From<ConfigFile> for Config {
    fn from(file: ConfigFile) -> Self {
        let founder = file.founder.unwrap_or_else(|| {
            // Older projects kept no gender for the founder; it came from the portrait.
            let female = file.character.portrait_model == Some(PortraitModel::Female);
            Officer {
                forename: file.forename,
                surname: file.surname,
                title: file.founder_title,
                character: file.character,
                legendary: file.legendary_founder,
                attributes: file.founder_attributes,
                female,
                age: Some(file.founder_age),
                starting_rank: None,
                voice: None,
            }
        });
        Self {
            sect_name: file.sect_name,
            founder,
            founder_pending: file.founder_pending,
            officers: file.officers,
            historical_officers: file.historical_officers,
            adult_historical_recruits: file.adult_historical_recruits,
            relationships: file.relationships,
            primary_colour: file.primary_colour,
            secondary_colour: file.secondary_colour,
            faction_key: file.faction_key,
            start_region: file.start_region,
            sect_mode: file.sect_mode,
            trom_compat: file.trom_compat,
            expanded_compat: file.expanded_compat,
            variant: file.variant,
            warlord: file.warlord,
            starting_gold: file.starting_gold,
        }
    }
}

fn default_founder_age() -> u8 {
    MIN_FOUNDER_AGE
}

fn default_subtype() -> String {
    CLASSES[0].0.into()
}
fn default_region() -> String {
    HEPU.into()
}
fn enabled() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            sect_name: "White Lotus".into(),
            founder: Officer {
                forename: "Lian".into(),
                surname: "Shen".into(),
                title: String::new(),
                character: CharacterBuild {
                    art_set: BASE_ART.into(),
                    ..Default::default()
                },
                legendary: false,
                attributes: BTreeMap::new(),
                female: false,
                age: Some(default_founder_age()),
                starting_rank: None,
                voice: None,
            },
            founder_pending: false,
            officers: Vec::new(),
            historical_officers: BTreeSet::new(),
            adult_historical_recruits: false,
            relationships: Vec::new(),
            primary_colour: "A34434".into(),
            secondary_colour: "D3AD6C".into(),
            faction_key: None,
            start_region: default_region(),
            sect_mode: true,
            trom_compat: false,
            expanded_compat: false,
            variant: Variant::Sect,
            warlord: None,
            starting_gold: None,
        }
    }
}

static SLUG: LazyLock<Regex> = LazyLock::new(|| Regex::new("[^a-z0-9]+").unwrap());
static FACTION_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\Asects_[a-z0-9][a-z0-9_]{0,47}\z").unwrap());
static ART_SET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9_]{1,160}\z").unwrap());
static TRAIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9_-]{1,160}\z").unwrap());

impl CharacterBuild {
    pub fn element(&self) -> &str {
        self.subtype
            .strip_prefix("3k_general_")
            .unwrap_or(&self.subtype)
    }

    fn validate(&mut self) -> Result<()> {
        ensure!(
            self.historical_source
                .as_ref()
                .is_none_or(|source| TRAIT.is_match(&source.template)),
            "Invalid historical character template."
        );
        ensure!(
            self.art_set.is_empty() || ART_SET.is_match(&self.art_set),
            "Invalid portrait art set."
        );
        ensure!(
            self.portrait_pack.is_none() || !self.art_set.is_empty(),
            "Select a portrait from the chosen pack."
        );
        ensure!(
            self.starting_career
                .as_deref()
                .is_none_or(|key| ART_SET.is_match(key)),
            "Invalid starting career key."
        );
        ensure!(
            self.skill_trees.values().all(|tree| {
                TRAIT.is_match(&tree.preset)
                    && tree
                        .replacements
                        .iter()
                        .all(|(node, skill)| TRAIT.is_match(node) && TRAIT.is_match(skill))
                    && tree.starting_points.keys().all(|node| TRAIT.is_match(node))
            }),
            "Invalid skill tree, node, or skill key."
        );
        ensure!(
            self.starting_traits.len() <= 3,
            "Choose up to three traits."
        );
        let mut unique = std::collections::HashSet::new();
        ensure!(
            self.starting_traits
                .iter()
                .all(|key| TRAIT.is_match(key) && unique.insert(key)),
            "Choose each eligible trait once."
        );
        if let Some(key) = self.starting_ancillaries.remove("extra") {
            let item = LEGACY_EQUIPMENT
                .get(&key)
                .context("Unknown legacy accessory or follower.")?;
            ensure!(
                matches!(item.slot, "accessory" | "follower"),
                "Invalid legacy extra slot."
            );
            self.starting_ancillaries
                .entry(item.slot.into())
                .or_insert(key);
        }
        for (slot, key) in &self.starting_ancillaries {
            ensure!(
                SLOTS.iter().any(|(known, _)| known == slot)
                    && !key.is_empty()
                    && key
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'),
                "Invalid starting equipment entry for {slot}."
            );
        }
        Ok(())
    }
}

impl Config {
    pub fn key(&self) -> String {
        if let Some(key) = &self.faction_key
            && !key.is_empty()
        {
            return key.clone();
        }
        let ascii = self
            .sect_name
            .trim()
            .nfkd()
            .filter(char::is_ascii)
            .collect::<String>()
            .to_ascii_lowercase();
        let normalized = SLUG.replace_all(&ascii, "_");
        let slug = normalized.trim_matches('_');
        if slug.is_empty() {
            return format!(
                "sects_{}",
                &hex::encode(Sha256::digest(self.sect_name.trim().as_bytes()))[..12]
            );
        }
        format!("sects_{}", slug[..slug.len().min(42)].trim_end_matches('_'))
    }

    pub fn filename(&self) -> String {
        // The leading `!`s sort the pack ahead of the TROM (`@…`) and 190 Expanded (`!!…`)
        // packs it overrides.
        let key = self.key();
        let name = key.strip_prefix("sects_").unwrap_or(&key);
        if self.expanded_compat {
            format!("!!!tw3k_fc_{name}_190e.pack")
        } else if self.trom_compat {
            format!("!tw3k_fc_{name}_trom.pack")
        } else {
            format!("tw3k_fc_{name}_vanilla.pack")
        }
    }

    /// The project file's default name: the pack's name without its load-order `!`s.
    pub fn project_filename(&self) -> String {
        let pack = self.filename();
        let stem = pack.trim_start_matches('!').trim_end_matches(".pack");
        format!("{stem}.json")
    }

    pub fn settlement(&self) -> Option<&'static Settlement> {
        SETTLEMENTS
            .iter()
            .find(|site| site.key == self.start_region)
    }

    pub fn warlord(&self) -> Option<&'static Warlord> {
        if self.variant != Variant::Warlord {
            return None;
        }
        WARLORDS
            .iter()
            .find(|entry| Some(&entry.faction) == self.warlord.as_ref())
    }

    pub(crate) fn character_family(&self) -> WarlordFamily {
        self.warlord()
            .map(|entry| entry.family.culture())
            .unwrap_or(if self.variant == Variant::Bandit {
                WarlordFamily::Bandit
            } else {
                WarlordFamily::Han
            })
    }

    pub(crate) fn officer_count(&self) -> usize {
        self.officers.len() + self.historical_officers.len()
    }

    /// Editing can start with an empty seat. Export requires a confirmed founder.
    pub(crate) fn require_founder(&self) -> Result<()> {
        ensure!(!self.founder_pending, "Choose a founder for this faction.");
        Ok(())
    }

    /// The founder's starting age.
    pub(crate) fn founder_age(&self) -> u8 {
        self.founder.age.unwrap_or(DEFAULT_OFFICER_AGE)
    }

    /// The officer in a seat.
    pub(crate) fn member(&self, seat: Seat) -> &Officer {
        match seat {
            Seat::Founder => &self.founder,
            Seat::Court(index) => &self.officers[index],
        }
    }

    pub(crate) fn member_mut(&mut self, seat: Seat) -> &mut Officer {
        match seat {
            Seat::Founder => &mut self.founder,
            Seat::Court(index) => &mut self.officers[index],
        }
    }

    /// Makes `officer` the founder. With `index`, they come from that court seat, which the
    /// former founder takes; without, they are new to the project and the former founder
    /// joins the court. Relationships follow the people.
    #[cfg(any(feature = "desktop", test))]
    pub(crate) fn make_founder(&mut self, officer: Officer, index: Option<usize>) -> Result<()> {
        use crate::relationships::Person;

        let mut officer = officer;
        officer.validate()?;
        let mut officer = officer.with_founder_defaults();
        officer.starting_rank = None;
        if self.founder_pending {
            // No founder yet: the officer takes the empty seat and nobody joins the court.
            self.relationships
                .retain(|r| r.first != Person::Founder && r.second != Person::Founder);
            if let Some(index) = index {
                ensure!(
                    index < self.officers.len(),
                    "The selected officer is missing."
                );
                self.officers.remove(index);
                for link in &mut self.relationships {
                    for person in [&mut link.first, &mut link.second] {
                        match person {
                            Person::Officer(i) if *i == index => *person = Person::Founder,
                            Person::Officer(i) if *i > index => *i -= 1,
                            _ => {}
                        }
                    }
                }
            }
            self.founder = officer;
            self.founder_pending = false;
            return Ok(());
        }
        let mut former_founder = self.founder.clone();
        former_founder.validate()?;
        let former_slot = if let Some(index) = index {
            *self
                .officers
                .get_mut(index)
                .context("The selected officer is missing.")? = former_founder;
            index
        } else {
            ensure!(
                self.officer_count() < MAX_OFFICERS,
                "Free a court slot for the current founder or promote an officer from the court."
            );
            let index = self.officers.len();
            self.officers.push(former_founder);
            index
        };
        for link in &mut self.relationships {
            for person in [&mut link.first, &mut link.second] {
                match person {
                    Person::Founder => *person = Person::Officer(former_slot),
                    Person::Officer(i) if Some(*i) == index => *person = Person::Founder,
                    _ => {}
                }
            }
        }
        self.founder = officer;
        Ok(())
    }

    /// Points portrait packs saved on another system (such as Windows `C:\\` paths) at the
    /// matching files on this machine.
    pub fn resolve_pack_paths(&mut self) {
        self.founder.character.resolve_pack_paths();
        for officer in &mut self.officers {
            officer.character.resolve_pack_paths();
        }
    }

    pub fn validated(mut self) -> Result<Self> {
        self.sect_name = self.sect_name.trim().to_owned();
        ensure!(
            (1..=64).contains(&self.sect_name.chars().count())
                && !self.sect_name.chars().any(char::is_control),
            "Faction name must contain 1 to 64 printable characters."
        );
        // The founder is an officer; only their age is required and their rank unused.
        self.founder.age.get_or_insert(DEFAULT_OFFICER_AGE);
        self.founder.starting_rank = None;
        if self.founder.art_set.is_empty() {
            self.founder.art_set = BASE_ART.into();
        }
        self.founder
            .validate()
            .with_context(|| format!("{}: invalid founder details", self.founder.name()))?;
        ensure!(
            self.officer_count() <= MAX_OFFICERS,
            "Choose up to {MAX_OFFICERS} roster officers."
        );
        ensure!(
            self.historical_officers
                .iter()
                .all(|key| ART_SET.is_match(key) && !key.starts_with("sects_")),
            "Invalid historical officer template."
        );
        for officer in &mut self.officers {
            officer
                .validate()
                .with_context(|| format!("{}: invalid officer details", officer.name()))?;
        }
        for link in &self.relationships {
            use crate::relationships::Person;
            ensure!(
                link.first != link.second,
                "Choose two different characters."
            );
            for person in [&link.first, &link.second] {
                match person {
                    Person::Founder => {}
                    Person::Officer(i) => {
                        ensure!(*i < self.officers.len(), "A selected officer is missing.")
                    }
                    Person::Historical(key) => ensure!(
                        ART_SET.is_match(key) && !key.starts_with("sects_"),
                        "Invalid historical character template."
                    ),
                }
            }
        }
        for value in [&mut self.primary_colour, &mut self.secondary_colour] {
            *value = value.trim().trim_start_matches('#').to_ascii_uppercase();
            ensure!(
                value.len() == 6 && value.bytes().all(|b| b.is_ascii_hexdigit()),
                "Both faction colours must use six hexadecimal digits."
            );
        }
        let key = self.key();
        ensure!(
            FACTION_KEY.is_match(&key) && !key.ends_with("_separatists"),
            "Invalid faction key {key}."
        );
        self.faction_key = Some(key);
        ensure!(
            self.variant != Variant::Warlord || self.warlord().is_some(),
            "Choose a warlord playstyle."
        );
        ensure!(
            ART_SET.is_match(&self.founder.art_set),
            "Invalid portrait art set."
        );
        ensure!(
            !self.trom_compat || !self.expanded_compat,
            "Choose either TROM or 190 Expanded as the campaign base."
        );
        ensure!(
            self.expanded_compat || self.settlement().is_some(),
            "Choose an eligible starting settlement."
        );
        Ok(self)
    }
}

fn validate_title(title: &mut String) -> Result<()> {
    *title = title.trim().to_owned();
    ensure!(
        title.chars().count() <= MAX_FOUNDER_TITLE && !title.chars().any(char::is_control),
        "Character title must contain at most {MAX_FOUNDER_TITLE} printable characters."
    );
    Ok(())
}

#[derive(Clone, Debug, Deserialize)]
pub struct Settlement {
    pub key: String,
    pub name: String,
    pub x: u16,
    pub y: u16,
    pub county: bool,
    pub han: bool,
    pub buildings: Option<(String, String, [usize; 2])>,
    #[serde(default)]
    pub owner: Option<String>,
}

impl Settlement {
    pub fn owner_label(&self) -> &'static str {
        if self.owner.as_deref() == Some("3k_dlc04_faction_rebels") {
            "Rebel-held"
        } else if self.key == HEPU {
            "Hepu scenario"
        } else if self.han {
            "Han Empire"
        } else {
            "Unoccupied"
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Warlord {
    pub name: String,
    pub x: u16,
    pub y: u16,
    pub primary: String,
    pub secondary: String,
    pub portrait: String,
    pub faction: String,
    pub family: WarlordFamily,
    pub focus: String,
    pub description: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarlordFamily {
    Han,
    Bandit,
    YellowTurban,
    Nanman,
    /// Leaders playable only in the 194 CE campaign, such as Lü Bu, brought to 190 CE.
    #[serde(rename = "194")]
    Start194,
}

/// The 194 CE campaign, where the [`WarlordFamily::Start194`] leaders have their entries.
pub const CAMPAIGN_194: &str = "3k_dlc05_start_pos";

impl WarlordFamily {
    pub fn label(self) -> &'static str {
        match self {
            Self::Han => "Han",
            Self::Bandit => "Bandit",
            Self::YellowTurban => "Yellow Turban",
            Self::Nanman => "Nanman",
            Self::Start194 => "194",
        }
    }

    /// The family whose culture rules the faction's characters follow. The 194 CE
    /// leaders are Han Chinese, so their characters follow Han rules.
    pub fn culture(self) -> Self {
        match self {
            Self::Start194 => Self::Han,
            family => family,
        }
    }

    /// The campaign whose start data describes this family's leaders.
    pub fn source_campaign(self) -> &'static str {
        match self {
            Self::Start194 => CAMPAIGN_194,
            _ => CAMPAIGN,
        }
    }
}

pub static SETTLEMENTS: LazyLock<Vec<Settlement>> = LazyLock::new(|| {
    let mut sites: Vec<Settlement> =
        serde_json::from_str(include_str!("data/settlements.json")).unwrap();
    sites.sort_by(|a, b| a.name.cmp(&b.name));
    sites
});
pub static WARLORDS: LazyLock<Vec<Warlord>> =
    LazyLock::new(|| serde_json::from_str(include_str!("data/warlords.json")).unwrap());

pub(crate) struct LegacyEquipment {
    pub slot: &'static str,
    pub classes: String,
}

impl LegacyEquipment {
    pub fn fits(&self, element: &str) -> bool {
        self.classes.is_empty() || self.classes.split_ascii_whitespace().any(|c| c == element)
    }
}

pub(crate) static LEGACY_EQUIPMENT: LazyLock<BTreeMap<String, LegacyEquipment>> =
    LazyLock::new(|| {
        let groups: BTreeMap<String, Vec<Vec<serde_json::Value>>> =
            serde_json::from_str(include_str!("starting_ancillaries.json")).unwrap();
        let mut items = BTreeMap::new();
        for (slot, _) in SLOTS {
            for row in &groups[slot] {
                let field = |i: usize| row[i].as_str().unwrap().to_owned();
                items.insert(
                    field(0),
                    LegacyEquipment {
                        slot,
                        classes: field(4),
                    },
                );
            }
        }
        items
    });

const APP_FOLDER: &str = "TW3KFactionCreator";
/// The data folder used before the app was renamed from Sect Forge.
const LEGACY_APP_FOLDER: &str = "SectForge";

/// The app's data folder. The first call moves a data folder left under the
/// former name into place, so the library, preferences and exports carry over.
pub(crate) fn app_dir() -> PathBuf {
    static DIR: LazyLock<PathBuf> = LazyLock::new(|| {
        let base = data_base();
        let dir = base.join(APP_FOLDER);
        adopt_legacy_dir(&base.join(LEGACY_APP_FOLDER), &dir);
        dir
    });
    DIR.clone()
}

/// The data folder under the app's former name, if it is still in place.
pub(crate) fn legacy_app_dir() -> PathBuf {
    data_base().join(LEGACY_APP_FOLDER)
}

fn data_base() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Application Support"));
    #[cfg(not(target_os = "macos"))]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    base.unwrap_or_else(std::env::temp_dir)
}

fn adopt_legacy_dir(legacy: &Path, dir: &Path) {
    if dir.exists() || !legacy.is_dir() {
        return;
    }
    if let Err(error) = std::fs::rename(legacy, dir) {
        eprintln!("Move {} to {}: {error}", legacy.display(), dir.display());
    }
}

pub fn output_dir() -> PathBuf {
    app_dir().join("mods")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relationships::{Person, Relationship, Tie};

    #[test]
    fn legacy_data_folder_moves_once_and_never_overwrites() -> Result<()> {
        let base = tempfile::tempdir()?;
        let legacy = base.path().join(LEGACY_APP_FOLDER);
        let dir = base.path().join(APP_FOLDER);
        std::fs::create_dir_all(legacy.join("officers"))?;
        std::fs::write(legacy.join("text-size.json"), b"1")?;
        adopt_legacy_dir(&legacy, &dir);
        assert!(!legacy.exists());
        assert_eq!(std::fs::read(dir.join("text-size.json"))?, b"1");
        assert!(dir.join("officers").is_dir());

        std::fs::create_dir_all(&legacy)?;
        std::fs::write(legacy.join("text-size.json"), b"2")?;
        adopt_legacy_dir(&legacy, &dir);
        assert_eq!(std::fs::read(dir.join("text-size.json"))?, b"1");
        assert!(legacy.exists());
        Ok(())
    }

    #[test]
    fn export_and_project_filenames_name_the_faction_and_campaign_base() {
        let mut config = Config {
            sect_name: "Jade Crane Society".into(),
            ..Config::default()
        };
        assert_eq!(config.filename(), "tw3k_fc_jade_crane_society_vanilla.pack");
        config.trom_compat = true;
        assert_eq!(config.filename(), "!tw3k_fc_jade_crane_society_trom.pack");
        config.trom_compat = false;
        config.expanded_compat = true;
        assert_eq!(config.filename(), "!!!tw3k_fc_jade_crane_society_190e.pack");
        assert_eq!(
            config.project_filename(),
            "tw3k_fc_jade_crane_society_190e.json"
        );
    }

    #[test]
    fn promotion_swaps_officers_and_keeps_directed_relationships() -> Result<()> {
        let mut config = Config::default();
        config.founder.title = "Keeper of the Seal".into();
        config.founder.age = Some(72);
        let former_founder = config.founder.clone();
        let mut officer = former_founder.clone();
        officer.forename = "Yan".into();
        officer.title = "Jade Strategist".into();
        officer.female = true;
        officer.age = Some(42);
        officer.legendary = true;
        officer.attributes.insert(Attribute::Cunning, 102);
        officer.subtype = "3k_general_water".into();
        officer.art_set = "workshop_portrait_key".into();
        officer.portrait_pack = Some("Workshop.pack".into());
        officer.starting_career = Some("career".into());
        officer.starting_traits = vec!["trait".into()];
        officer
            .starting_ancillaries
            .insert("mount".into(), "mount".into());
        config.officers.push(officer.clone());
        let historical = Person::Historical("historical_general".into());
        config.relationships = vec![
            Relationship {
                first: Person::Founder,
                tie: Tie::Parent,
                second: Person::Officer(0),
            },
            Relationship {
                first: historical.clone(),
                tie: Tie::Oathsworn,
                second: Person::Officer(0),
            },
        ];
        let original_links = config.relationships.clone();
        config.make_founder(officer.clone(), Some(0))?;
        assert_eq!(config.founder, officer);
        assert_eq!(config.officers, vec![former_founder.clone()]);
        assert_eq!(config.relationships[0].first, Person::Officer(0));
        assert_eq!(config.relationships[0].second, Person::Founder);
        assert_eq!(config.relationships[1].first, historical);
        assert_eq!(config.relationships[1].second, Person::Founder);

        config.make_founder(former_founder.clone(), Some(0))?;
        assert_eq!(config.founder, former_founder);
        assert_eq!(config.officers, vec![officer]);
        assert_eq!(config.relationships, original_links);
        config.validated()?;
        Ok(())
    }

    #[test]
    fn a_new_faction_takes_its_first_founder_without_a_stand_in_joining_the_court() -> Result<()> {
        let mut config = Config {
            founder_pending: true,
            ..Config::default()
        };
        assert!(config.require_founder().is_err());
        let mut first = config.founder.clone();
        first.forename = "Yue".into();
        let mut second = first.clone();
        second.forename = "Bai".into();
        config.officers = vec![first.clone(), second.clone()];
        config.relationships.push(Relationship {
            first: Person::Officer(1),
            tie: Tie::Rival,
            second: Person::Officer(0),
        });
        config.make_founder(second.clone(), Some(1))?;
        assert!(!config.founder_pending);
        assert_eq!(config.founder.forename, "Bai");
        assert_eq!(config.officers, vec![first]);
        assert_eq!(config.relationships[0].first, Person::Founder);
        assert_eq!(config.relationships[0].second, Person::Officer(0));
        config.validated()?.require_founder()?;
        Ok(())
    }

    #[test]
    fn imported_founder_gets_defaults_and_keeps_old_founders_ties() -> Result<()> {
        let mut config = Config::default();
        let old = config.founder.clone();
        let officer = Officer {
            starting_rank: None,
            voice: None,
            forename: "Yue".into(),
            female: true,
            age: None,
            character: CharacterBuild::default(),
            ..old.clone()
        };
        let other = Person::Historical("historical_general".into());
        config.relationships.push(Relationship {
            first: other.clone(),
            tie: Tie::Rival,
            second: Person::Founder,
        });
        config.historical_officers = (0..MAX_OFFICERS).map(|i| format!("recruit_{i}")).collect();
        assert!(config.make_founder(officer.clone(), None).is_err());
        assert_eq!(config.founder, old);
        assert!(config.officers.is_empty());

        config.historical_officers.pop_last();
        config.make_founder(officer, None)?;
        assert_eq!(config.officer_count(), MAX_OFFICERS);
        assert_eq!(config.founder_age(), DEFAULT_OFFICER_AGE);
        assert_eq!(
            config.founder.art_set,
            "3k_main_art_set_historical_zheng_jiang_general"
        );
        assert_eq!(config.officers, vec![old]);
        assert_eq!(config.relationships[0].first, other);
        assert_eq!(config.relationships[0].second, Person::Officer(0));
        Ok(())
    }

    #[test]
    fn older_projects_load_their_founder_as_an_officer() -> Result<()> {
        let config: Config = serde_json::from_str(
            r#"{
                "sectName": "Jade Crane",
                "forename": "Rui",
                "surname": "Lin",
                "founderAge": 33,
                "founderTitle": "Crane Master",
                "legendaryFounder": true,
                "founderAttributes": {"cunning": 90},
                "artSet": "3k_main_art_set_generic_female_01_general_water_strategist",
                "portraitModel": "female",
                "subtype": "3k_general_water",
                "startingTraits": ["trait"],
                "officers": [{"forename": "Bo", "surname": "Wu", "subtype": "3k_general_fire"}],
                "primaryColour": "A34434",
                "secondaryColour": "D3AD6C"
            }"#,
        )?;
        let founder = &config.founder;
        assert_eq!(
            (founder.forename.as_str(), founder.surname.as_str()),
            ("Rui", "Lin")
        );
        assert_eq!(founder.title, "Crane Master");
        assert_eq!(founder.age, Some(33));
        assert!(founder.legendary && founder.female);
        assert_eq!(founder.attributes[&Attribute::Cunning], 90);
        assert_eq!(founder.subtype, "3k_general_water");
        assert_eq!(founder.starting_traits, ["trait"]);
        assert_eq!(config.officers.len(), 1);

        // Saved again, the founder is written as an officer and reads back the same.
        let saved = serde_json::to_value(&config)?;
        assert!(saved.get("forename").is_none());
        assert_eq!(saved["founder"]["forename"], "Rui");
        let reloaded: Config = serde_json::from_value(saved)?;
        assert_eq!(reloaded.founder, config.founder);
        assert_eq!(reloaded.officers, config.officers);
        Ok(())
    }
}
