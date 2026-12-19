use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use rpfm_lib::files::{Container, pack::Pack};

use crate::{
    config::{CharacterBuild, LEGACY_EQUIPMENT, SLOTS},
    portraits::words,
    unlocks::Sources,
};

use super::{
    Game, Row, WeaponType,
    ceo::{CampaignCeos, ceo_effects, ceo_ids, scripted_permissions, sections},
    field,
};

mod armour;
use armour::{ArmourAppearance, ArmourModels};

pub type EquipmentCatalog = BTreeMap<String, Equipment>;

pub struct Equipment {
    pub slot: &'static str,
    pub weapon_type: Option<WeaponType>,
    armour_appearance: ArmourAppearance,
    pub title: String,
    pub description: String,
    pub icon: String,
    pub icon_source: usize,
    /// The large picture the game's item card shows, as (pack index, path): the
    /// `_xlarge` art where the item has one, which can differ from its small icon.
    pub art: (usize, String),
    /// What the weapon does to the enemies it strikes, as the game's item card lists it.
    pub battle_effect: Option<BattleEffect>,
    pub rarity: String,
    pub removable: bool,
    pub modes: EquipmentModes,
    pub stats: EquipmentStats,
    pub sets: Vec<Arc<EquipmentSet>>,
    pub character_owned: bool,
    /// The historical character a unique item belongs to, by name.
    pub owner: Option<String>,
    pub(crate) initial_node: String,
    pub(crate) world_limit: Option<u32>,
    pub permission: Option<String>,
    classes: String,
    pub unavailable: Option<&'static str>,
    /// The animation table a weapon gives its wielder in each mode, indexed by
    /// `Mode::index`; empty when it keeps the character's own.
    animations: [String; 2],
}

/// A weapon's contact effect, such as the Blue Blade's Damaged Armour.
pub struct BattleEffect {
    pub name: String,
    /// The effect's icon, as (pack index, path).
    pub icon: Option<(usize, String)>,
    /// Each stat it changes, as (value, stat): ("-50%", "Armour").
    pub stats: Vec<(String, String)>,
}

pub struct EquipmentSet {
    pub key: String,
    pub title: String,
    pub members: Vec<(String, String)>,
    pub bonuses: Vec<SetBonus>,
}

impl EquipmentSet {
    pub fn missing_members(&self, character: &CharacterBuild) -> Vec<&(String, String)> {
        self.missing_from_loadout(&character.starting_ancillaries)
    }

    pub(crate) fn missing_from_loadout(
        &self,
        loadout: &BTreeMap<String, String>,
    ) -> Vec<&(String, String)> {
        self.members
            .iter()
            .filter(|(key, _)| !loadout.values().any(|equipped| equipped == key))
            .collect()
    }
}

pub struct SetBonus {
    pub(crate) effect_list: String,
    pub pieces: u32,
    pub effects: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EquipmentMode {
    Romance,
    Records,
    Dynasty,
}

pub struct EquipmentModes {
    romance: bool,
    records: bool,
    dynasty: bool,
}

impl EquipmentModes {
    pub fn campaign_restriction(&self) -> Option<&'static str> {
        match (self.romance, self.records) {
            (true, false) => Some("Romance variant"),
            (false, true) => Some("Records variant"),
            _ => None,
        }
    }

    pub fn includes(&self, mode: EquipmentMode) -> bool {
        match mode {
            EquipmentMode::Romance => self.romance,
            EquipmentMode::Records => self.records,
            EquipmentMode::Dynasty => self.dynasty,
        }
    }
}

impl Equipment {
    /// The animation table this weapon gives its wielder in `mode`, such as
    /// "cavalry_2h175_hero", if it sets one.
    pub(crate) fn animation(&self, mode: crate::startpos::Mode) -> Option<&str> {
        Some(self.animations[mode.index()].as_str()).filter(|table| !table.is_empty())
    }

    pub fn armour_model_note(&self, mode: Option<EquipmentMode>) -> Option<String> {
        self.armour_appearance.note(&self.modes, mode)
    }

    pub fn supports_class(&self, element: &str) -> bool {
        self.classes.is_empty() || self.classes.split_ascii_whitespace().any(|c| c == element)
    }

    pub fn fits(&self, element: &str) -> bool {
        self.unavailable.is_none() && self.supports_class(element)
    }
}

/// Names the character each personal item belongs to. The game binds an item to a
/// character with a personal permission (armour, which names the character) or by giving
/// it a `_faction` twin to pass it on (weapons, bows); the owner is then the one historical
/// character who starts with it (`starters`). Generic unique items have neither, even when
/// a character happens to start with one, and name nobody.
pub(crate) fn name_owners(catalog: &mut EquipmentCatalog, starters: &BTreeMap<String, String>) {
    let owners = catalog
        .iter()
        .filter(|(_, item)| item.rarity == "unique")
        .filter_map(|(key, item)| {
            let named = item
                .permission
                .as_deref()
                .and_then(|permission| permission.split_once("_character_specific_"))
                .map(|(_, slug)| slug);
            let passed_on = catalog.contains_key(&format!("{key}_faction"));
            let owner = if named.is_some() || passed_on {
                starters.get(key).cloned().or_else(|| named.map(words))
            } else {
                None
            };
            Some((key.clone(), owner?))
        })
        .collect::<Vec<_>>();
    for (key, owner) in owners {
        if let Some(twin) = catalog.get_mut(&format!("{key}_faction")) {
            twin.owner = Some(owner.clone());
        }
        if let Some(item) = catalog.get_mut(&key) {
            item.owner = Some(owner);
        }
    }
}

pub struct EquipmentStats {
    pub effects: Vec<String>,
    /// Effects as the game's tooltip lists them: icon, text and scope, in its order.
    pub lines: Vec<super::EffectLine>,
    pub battle: Vec<String>,
    pub records: Option<Vec<String>>,
}

impl Game {
    pub fn equipment(&self, campaign_packs: Option<[&Pack; 2]>) -> Result<EquipmentCatalog> {
        self.campaign_ceos(campaign_packs)?.equipment()
    }
}

impl CampaignCeos<'_> {
    pub(crate) fn equipment(&self) -> Result<EquipmentCatalog> {
        let Self { doc, loc, packs } = self;
        let sources = Sources::new(packs[0], packs[1..].iter().copied());
        let mut armour_models = ArmourModels::new(&sources, packs)?;
        let effects = ceo_effects(doc, loc, |_| true);
        let details = super::ceo::effect_details(packs)?;
        // Effects that enable a battle ability, so the item card can show that ability.
        let enables: BTreeMap<String, String> = sources
            .effective(
                "effect_bonus_value_unit_ability_junctions",
                &["effect", "bonus_value_id", "unit_ability"],
            )?
            .into_iter()
            .filter(|row| field(row, "bonus_value_id") == "enable")
            .map(|row| {
                (
                    field(&row, "effect").to_owned(),
                    field(&row, "unit_ability").to_owned(),
                )
            })
            .collect();
        let lines = super::ceo::map_ceo_effects(
            doc,
            loc,
            |_| true,
            |effect, value, scope, template, _| {
                super::ceo::effect_line(template, value, scope, loc, details.get(effect)).map(
                    |mut line| {
                        line.ability = enables.get(effect).cloned();
                        line
                    },
                )
            },
        );
        let mut variants = BTreeMap::<String, BTreeMap<String, Row>>::new();
        for row in sources.effective("ceos_to_equipment_variants", &["ceos_key", "game_mode"])? {
            let key = field(&row, "ceos_key");
            variants
                .entry(key.to_owned())
                .or_default()
                .insert(field(&row, "game_mode").to_owned(), row);
        }

        let dynasty_loadouts: BTreeSet<_> = sources
            .effective("dynasty_mode_characters", &["character"])?
            .iter()
            .map(|r| field(r, "loadout").to_owned())
            .collect();
        let dynasty_items: BTreeSet<_> = sources
            .effective("custom_battle_loadouts_to_ceos", &["loadout", "ceo"])?
            .iter()
            .filter(|r| dynasty_loadouts.contains(field(r, "loadout")))
            .map(|r| field(r, "ceo").to_owned())
            .collect();

        let mut tables: BTreeMap<&str, BTreeMap<String, Row>> = BTreeMap::new();
        for name in [
            "melee_weapons",
            "missile_weapons",
            "projectiles",
            "projectiles_explosions",
            "unit_armour_types",
            "unit_shield_types",
            "mounts",
            "battle_entities",
        ] {
            let rows = sources
                .effective(name, &["key"])
                .with_context(|| format!("Read equipment data from {name}"))?;
            tables.insert(
                name,
                rows.into_iter()
                    .map(|row| (field(&row, "key").to_owned(), row))
                    .collect(),
            );
        }

        let phases: BTreeMap<String, Row> = sources
            .effective("special_ability_phases", &["id"])?
            .into_iter()
            .map(|row| (field(&row, "id").to_owned(), row))
            .collect();
        let mut phase_stats = BTreeMap::<String, Vec<Row>>::new();
        for row in sources.effective("special_ability_phase_stat_effects", &["phase", "stat"])? {
            phase_stats
                .entry(field(&row, "phase").to_owned())
                .or_default()
                .push(row);
        }
        let locate = |path: &str| {
            packs
                .iter()
                .rposition(|p| p.file(path, true).is_some())
                .map(|index| (index, path.to_owned()))
        };
        let contact_effect = |variant: &Row| -> Option<BattleEffect> {
            let weapon = tables["melee_weapons"].get(field(variant, "primary_melee_weapon"))?;
            let phase = field(weapon, "contact_phase");
            phases.get(phase)?;
            let stats = phase_stats
                .get(phase)
                .into_iter()
                .flatten()
                .map(|row| {
                    let stat = field(row, "stat");
                    let value = row["value"].as_f64().unwrap_or_default();
                    let shown = if field(row, "how") == "mult" {
                        format!("{:+}%", ((value - 1.) * 100.).round())
                    } else {
                        format!("{value:+}")
                    };
                    let label = loc
                        .get(&format!("unit_stat_localisations_onscreen_name_{stat}"))
                        .filter(|text| !text.trim().is_empty())
                        .cloned()
                        .unwrap_or_else(|| {
                            words(
                                stat.trim_start_matches("scalar_")
                                    .trim_start_matches("stat_"),
                            )
                        });
                    (shown, label)
                })
                .collect();
            Some(BattleEffect {
                name: loc
                    .get(&format!("special_ability_phases_onscreen_name_{phase}"))
                    .filter(|text| !text.trim().is_empty())
                    .cloned()
                    .unwrap_or_else(|| words(phase)),
                icon: locate(&format!("ui/battle ui/ability_icons/{phase}.png")),
                stats,
            })
        };
        let ids = ceo_ids(doc)?;
        let nodes = sections(doc, "CEO_NODE_TABLE_POPULATE")?;
        let thresholds = sections(doc, "CEO_THRESHOLD_TABLE_POPULATE")?;
        let permissions = scripted_permissions(doc)?;
        let managers = doc.one(&doc.root, "CEO_TEMPLATE_MANAGER_TABLE_POPULATE")?;
        let world = managers
            .groups
            .iter()
            .find(|r| doc.text(&r[0]) == Some("3k_main_ceo_template_manager_world_generic"))
            .context("Missing world equipment limits")?;
        let mut world_limits = BTreeMap::new();
        for limits in doc.find(&world[1], "CEO_LIMITS_BLOCK") {
            for r in &limits.groups {
                if let (Some(key), Some(limit)) = (doc.text(&r[0]), doc.number(&r[1])) {
                    world_limits.insert(key, limit);
                }
            }
        }
        let mut items = BTreeMap::new();
        for (key, data) in sections(doc, "CEO_TABLE_POPULATE")? {
            let text = |field| data.get(field).and_then(|n| doc.text(n)).unwrap_or("");
            let category = text(0).strip_prefix("3k_main_ceo_category_ancillary_");
            let Some((slot, _)) = SLOTS.into_iter().find(|(slot, _)| Some(*slot) == category)
            else {
                continue;
            };
            let threshold = thresholds
                .get(text(13))
                .with_context(|| format!("Missing equipment node threshold for {key}"))?;
            let node = threshold
                .get(6)
                .and_then(|block| block.fields().first())
                .and_then(|section| section.fields().first())
                .and_then(|key| doc.text(key))
                .unwrap_or("");
            let presentation = |field| {
                nodes
                    .get(node)
                    .and_then(|row| row.get(field))
                    .and_then(|n| doc.text(n))
                    .unwrap_or("")
            };
            let modes = variants.get(key);
            let variant = |mode| modes.and_then(|modes| modes.get(mode).or_else(|| modes.get("")));
            let armour_appearance = if slot == "armour" && text(18) == "unique" {
                armour_models.appearance(variant("romance"), variant("historical"))
            } else {
                ArmourAppearance::default()
            };
            let battle = variant("romance").map_or_else(Vec::new, |row| battle_stats(row, &tables));
            let records =
                variant("historical").map_or_else(Vec::new, |row| battle_stats(row, &tables));
            let character_owned = data.get(6).and_then(|field| doc.number(field)) == Some(0);
            let id = *ids.get(key).context("Missing equipment ID")?;
            let available_permissions = permissions
                .iter()
                .filter(|p| p.character == character_owned && p.includes(id))
                .map(|p| p.key)
                .collect::<Vec<_>>();
            let permission = character_owned
                .then(|| personal_permission(&available_permissions))
                .flatten()
                .map(str::to_owned);
            let class_access = class_permissions(slot, &available_permissions);
            let icon = presentation(4).replace('\\', "/").to_ascii_lowercase();
            let icon = if icon.starts_with("ui/") {
                icon
            } else {
                format!("ui/ancillaries/{icon}")
            };
            // A faction-owned weapon without a battle record (190 Expanded's MTU weapons)
            // takes its type and classes from the icon, the only place that names it.
            let icon_weapon = (slot == "weapon"
                && modes.is_none()
                && available_permissions.as_slice()
                    == ["3k_main_ceo_permissions_ancillary_weapon_enable"]
                && !LEGACY_EQUIPMENT.contains_key(key))
            .then(|| WeaponType::from_icon(&icon))
            .flatten();
            let weapon_type = (slot == "weapon").then(|| {
                if let Some((kind, _)) = icon_weapon {
                    return kind;
                }
                let row = variant("romance").or_else(|| variant("historical"));
                let melee =
                    row.and_then(|r| tables["melee_weapons"].get(field(r, "primary_melee_weapon")));
                WeaponType::from_campaign(row, melee, &available_permissions)
            });
            let dynasties = key.starts_with("ep_dyn_");
            // Accessories and followers often have no battle variant. They work in both campaigns.
            // Dynasty-only copies reuse Romance battle data but cannot start a campaign.
            let supported_modes = EquipmentModes {
                romance: !dynasties && (modes.is_none() || variant("romance").is_some()),
                records: !dynasties && (modes.is_none() || variant("historical").is_some()),
                dynasty: dynasties || dynasty_items.contains(key),
            };
            let removable = match data.get(20).map(|n| doc.raw(n)) {
                Some([0x12] | [1, 1]) => true,
                Some([0x13] | [1, 0]) => false,
                _ => anyhow::bail!("Invalid can_be_unequipped flag for {key}"),
            };
            let alias = key.ends_with("_faction")
                && nodes
                    .get(node)
                    .and_then(|r| r.first())
                    .and_then(|n| doc.text(n))
                    .is_some_and(|owner| owner != key);
            let classes = LEGACY_EQUIPMENT
                .get(key)
                .map(|item| item.classes.as_str())
                .unwrap_or_else(|| {
                    if !class_access.is_empty() {
                        return class_access.as_str();
                    }
                    if slot != "weapon" {
                        return "";
                    }
                    if let Some((_, classes)) = icon_weapon {
                        return classes;
                    }
                    let (weapon, animation) = variant("romance")
                        .or_else(|| variant("historical"))
                        .map_or(("", ""), |record| {
                            (
                                field(record, "primary_melee_weapon"),
                                field(record, "man_animation"),
                            )
                        });
                    if weapon.contains("staff") || key.contains("ball_mace") {
                        "wood"
                    } else if weapon.contains("_dw")
                        || (weapon.contains("_1h") && weapon.contains("axe"))
                    {
                        "earth metal"
                    } else if weapon.contains("_2h") || weapon.contains("short_ji") {
                        "wood fire"
                    } else if weapon.contains("_1h") {
                        "earth metal water"
                    } else if animation.contains("_dw") {
                        "earth metal"
                    } else {
                        ""
                    }
                });
            let unavailable = if dynasties {
                Some("Dynasty Mode equipment")
            } else if alias {
                Some("Transfer variant. Choose the matching personal item.")
            } else if key == "3k_main_ancillary_accessory_the_emperor" || node.is_empty() {
                Some("Campaign event equipment")
            } else if slot == "weapon"
                && available_permissions.as_slice()
                    == ["3k_main_ceo_permissions_ancillary_weapon_enable"]
                && (classes.is_empty() || (modes.is_none() && icon_weapon.is_none()))
                && !LEGACY_EQUIPMENT.contains_key(key)
            {
                // Faction-owned weapons can use the normal class rules when their battle
                // record identifies a weapon family. Some overhaul items lack that record.
                Some("Weapon class could not be determined in this campaign")
            } else if LEGACY_EQUIPMENT.contains_key(key)
                || (!available_permissions.is_empty()
                    && (!character_owned || permission.is_some() || !class_access.is_empty()))
            {
                None
            } else {
                Some("Requires a different character or campaign setup")
            };
            let icon_source = packs
                .iter()
                .rposition(|p| p.file(&icon, true).is_some())
                .unwrap_or(0);
            // The game's item card shows the `_xlarge` art, beside the icon or in `large/`.
            let art = icon
                .strip_suffix(".png")
                .and_then(|stem| {
                    let (folder, name) = stem.rsplit_once('/')?;
                    locate(&format!("{stem}_xlarge.png"))
                        .or_else(|| locate(&format!("{folder}/large/{name}_xlarge.png")))
                })
                .unwrap_or_else(|| (icon_source, icon.clone()));
            let battle_effect = variant("romance")
                .or_else(|| variant("historical"))
                .and_then(contact_effect);
            let title = loc
                .get(presentation(2))
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| {
                    let name = key
                        .split_once("ancillary_")
                        .or_else(|| key.split_once("ancilliary_"))
                        .map_or(key, |(_, name)| name);
                    words(name.strip_prefix(&format!("{slot}_")).unwrap_or(name))
                });
            let description = loc.get(presentation(3)).cloned().unwrap_or_default();
            let animations = crate::startpos::Mode::ALL.map(|mode| {
                variant(mode.key())
                    .map(|row| field(row, "man_animation").to_owned())
                    .unwrap_or_default()
            });
            items.insert(
                key.to_owned(),
                Equipment {
                    initial_node: node.to_owned(),
                    world_limit: world_limits.get(key).copied(),
                    slot,
                    weapon_type,
                    armour_appearance,
                    title,
                    description,
                    icon,
                    icon_source,
                    art,
                    battle_effect,
                    rarity: text(18).into(),
                    removable,
                    modes: supported_modes,
                    sets: Vec::new(),
                    stats: EquipmentStats {
                        // Transfer and alternate-category items can reuse another CEO's effects.
                        effects: effects
                            .get(presentation(0))
                            .or_else(|| effects.get(node))
                            .or_else(|| effects.get(key))
                            .cloned()
                            .unwrap_or_default(),
                        lines: {
                            let mut lines: Vec<_> = lines
                                .get(node)
                                .or_else(|| lines.get(key))
                                .into_iter()
                                .flatten()
                                .flatten()
                                .cloned()
                                .collect();
                            lines.sort_by_key(|line| line.priority);
                            lines
                        },
                        records: (records != battle).then_some(records),
                        battle,
                    },
                    character_owned,
                    owner: None,
                    permission,
                    classes: classes.into(),
                    unavailable,
                    animations,
                },
            );
        }
        ensure!(!items.is_empty(), "The game equipment catalog is empty");
        self.attach_sets(&mut items, &effects)?;
        Ok(items)
    }

    fn attach_sets(
        &self,
        items: &mut EquipmentCatalog,
        effects: &BTreeMap<&str, Vec<String>>,
    ) -> Result<()> {
        let doc = &self.doc;
        for (key, set) in sections(doc, "EQUIPPED_SET_BONUS_TABLE_POPULATE")? {
            // Location 0 is a character inventory. Faction collections also live in this table.
            if set.first().and_then(|n| doc.number(n)) != Some(0) {
                continue;
            }
            let keys = doc.text_array(set.get(1).context("Missing equipment set members")?)?;
            let mut bonuses = Vec::new();
            for row in &set
                .get(2)
                .context("Missing equipment set thresholds")?
                .groups
            {
                let pieces = doc.id(row.first().context("Missing equipment set piece count")?)?;
                if pieces == 0 {
                    continue;
                }
                let effect_key = row
                    .get(1)
                    .and_then(|n| doc.text(n))
                    .context("Missing equipment set bonus")?;
                bonuses.push(SetBonus {
                    effect_list: effect_key.to_owned(),
                    pieces,
                    effects: effects.get(effect_key).cloned().unwrap_or_default(),
                });
            }
            if bonuses.is_empty() || !keys.iter().any(|k| items.contains_key(*k)) {
                continue;
            }
            bonuses.sort_by_key(|b| b.pieces);
            let title = set
                .get(3)
                .and_then(|n| doc.text(n))
                .and_then(|k| self.loc.get(k))
                .filter(|s| !s.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| {
                    words(key.split_once("item_set_").map_or(key, |(_, name)| name))
                });
            let members = keys
                .iter()
                .map(|&k| {
                    (
                        k.to_owned(),
                        items
                            .get(k)
                            .map(|i| i.title.clone())
                            .unwrap_or_else(|| words(k)),
                    )
                })
                .collect();
            let set = Arc::new(EquipmentSet {
                key: key.to_owned(),
                title,
                members,
                bonuses,
            });
            for key in keys {
                if let Some(item) = items.get_mut(key) {
                    item.sets.push(set.clone());
                }
            }
        }
        Ok(())
    }
}

fn personal_permission<'a>(permissions: &[&'a str]) -> Option<&'a str> {
    permissions.iter().copied().find(|key| {
        (key.contains("_character_specific_") && !key.ends_with("_specific_enable"))
            || key.contains("_armour_nanman_")
    })
}

fn class_permissions(slot: &str, permissions: &[&str]) -> String {
    [
        (
            "earth",
            &[
                "axe_dual",
                "axe_one_handed",
                "sword_dual",
                "sword_one_handed",
            ][..],
        ),
        (
            "metal",
            &[
                "mace_dual",
                "axe_dual",
                "axe_one_handed",
                "sword_dual",
                "sword_one_handed",
            ][..],
        ),
        ("water", &["sword_one_handed"][..]),
        (
            "wood",
            &[
                "axe_two_handed",
                "spear_two_handed",
                "spear_two_handed_long",
                "staff_two_handed",
                "mace_two_handed",
            ][..],
        ),
        (
            "fire",
            &[
                "axe_two_handed",
                "spear_two_handed",
                "spear_two_handed_long",
            ][..],
        ),
    ]
    .into_iter()
    .filter(|(element, types)| match slot {
        "armour" => permissions.iter().any(|key| {
            key.strip_prefix("3k_main_ceo_permissions_ancillary_armour_character_")
                .and_then(|key| key.strip_suffix("_enable"))
                == Some(*element)
        }),
        "weapon" => permissions.iter().any(|key| {
            key.split_once("_weapon_character_")
                .and_then(|(_, suffix)| suffix.strip_suffix("_enable"))
                .is_some_and(|kind| types.contains(&kind))
        }),
        _ => false,
    })
    .map(|(element, _)| element)
    .collect::<Vec<_>>()
    .join(" ")
}

fn battle_stats(variant: &Row, tables: &BTreeMap<&str, BTreeMap<String, Row>>) -> Vec<String> {
    let mut stats = Vec::new();
    let find = |table: &str, row: &Row, key: &str| tables[table].get(field(row, key));
    if let Some(weapon) = find("melee_weapons", variant, "primary_melee_weapon") {
        add_stats(
            &mut stats,
            weapon,
            &[
                ("damage", "Melee damage - base", ""),
                ("ap_damage", "Melee damage - armour-piercing", ""),
            ],
        );
        // As the game shows it: attacks a minute.
        if let Some(interval) = weapon["melee_attack_interval"].as_f64().filter(|i| *i > 0.) {
            stats.push(format!("Melee attack rate {}", (60. / interval).round()));
        }
    }
    if let Some(projectile) = find("missile_weapons", variant, "primary_missile_weapon")
        .and_then(|weapon| find("projectiles", weapon, "default_projectile"))
    {
        add_stats(
            &mut stats,
            projectile,
            &[
                ("damage", "Ranged damage", ""),
                ("ap_damage", "Armour-piercing ranged damage", ""),
                ("effective_range", "Range", " m"),
                ("base_reload_time", "Reload time", " s"),
            ],
        );
        if let Some(explosion) = find("projectiles_explosions", projectile, "explosion_type") {
            add_stats(
                &mut stats,
                explosion,
                &[
                    ("detonation_damage", "Explosive damage", ""),
                    (
                        "detonation_damage_ap",
                        "Armour-piercing explosive damage",
                        "",
                    ),
                ],
            );
        }
    }
    if let Some(armour) = find("unit_armour_types", variant, "armour") {
        add_stats(&mut stats, armour, &[("armour_value", "Armour", "")]);
    }
    if let Some(shield) = find("unit_shield_types", variant, "shield") {
        add_stats(
            &mut stats,
            shield,
            &[
                ("shield_defence_value", "Shield defence", ""),
                ("shield_armour_value", "Shield armour", ""),
                ("missile_block_chance", "Missile block chance", "%"),
            ],
        );
    }
    if let Some(entity) =
        find("mounts", variant, "mount").and_then(|mount| find("battle_entities", mount, "entity"))
    {
        add_stats(
            &mut stats,
            entity,
            &[
                ("run_speed", "Mount run speed", " m/s"),
                ("mass", "Mount mass", ""),
            ],
        );
    }
    stats
}

fn add_stats(output: &mut Vec<String>, row: &Row, fields: &[(&str, &str, &str)]) {
    for &(column, label, units) in fields {
        if let Some(value) = row.get(column).and_then(|value| value.as_f64()) {
            let text = format!("{value:.2}");
            let text = text.trim_end_matches('0').trim_end_matches('.');
            output.push(format!("{label} {text}{units}"));
        }
    }
}
