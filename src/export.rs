use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use rpfm_lib::files::{Container, pack::Pack};
use serde_json::Value;

#[cfg(test)]
mod campaign_tests;
mod officers;
pub(crate) mod skill_trees;
mod starting_inventory;
use crate::game::historical_officers::{self, RecruitCatalog};

use crate::{
    buildings, campaign_actions,
    config::{
        Attribute, BASE_KEY, CAMPAIGN, CLASSES, CharacterBuild, Config, HAN, HEPU, Officer, SLOTS,
        Settlement, Variant,
    },
    doctrines, expanded,
    game::{self, Game, Localization, Row, add, add_loc, add_rows, db_path, field, raw, rows, set},
    portraits::{self, FounderArt},
    startpos::{self, ClassStart, Mode},
    trom, unlocks, warlords,
};

const BANDIT: &str = "3k_main_faction_zhang_yan";
const CLASS_TABLE: &str = "character_generation_template_game_mode_details";
pub const TERRITORY: &str = "Hold one commandery. Taking a settlement in another moves your base and abandons the old holdings.";
const PATRON: &str = "To choose a patron, negotiate with a warlord in Diplomacy. Under Trade and Marriage, choose Make Regular Payments as the only term. After the warlord accepts, confirm the sponsorship in the Choose a Patron event on your next turn.";
const TABLES: [(&str, &str); 19] = [
    ("factions", "key"),
    ("names", "id"),
    ("character_generation_templates", "key"),
    (CLASS_TABLE, "character_generation_template"),
    ("frontend_factions", "faction"),
    (
        "frontend_faction_to_frontend_faction_leaders",
        "frontend_faction",
    ),
    ("frontend_faction_leaders", "key"),
    ("frontend_characters", "key"),
    ("building_chain_availabilities", "faction"),
    ("cai_personality_group_overrides", "faction_key"),
    ("campaign_group_member_criteria_factions", "faction"),
    ("campaign_map_attrition_faction_immunities", "faction"),
    ("campaign_stances_factions_junctions", "faction"),
    ("faction_agent_permitted_subtypes", "faction"),
    ("faction_banners", "key"),
    ("faction_civil_war_setups", "primary_faction"),
    ("faction_to_name_groups", "faction"),
    ("faction_uniform_colours", "faction_name"),
    ("unit_banners", "key"),
];

macro_rules! row {
    ($($tokens:tt)*) => { serde_json::json!({ $($tokens)* }).as_object().unwrap().clone() };
}
pub(crate) use row;

pub fn build(game: &Game, config: Config, output: &Path, report: impl Fn(&str)) -> Result<PathBuf> {
    let config = config.validated()?;
    config.require_founder()?;
    let key = config.key();
    let filename = config.filename();
    let cult = config.variant == Variant::Bandit;
    let warlord = config.warlord();
    let mut dependencies = BTreeSet::new();
    let expanded_packs = if config.expanded_compat {
        report("Reading 190 Expanded’s Extra Regions");
        let paths = expanded::packs(&game::workshop_packs())?;
        dependencies.extend(
            paths
                .iter()
                .filter_map(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned()),
        );
        Some([game::open_pack(&paths[0])?, game::open_pack(&paths[1])?])
    } else {
        None
    };
    let expanded_pack = expanded_packs.as_ref().map(|[regions, _]| regions);
    let expanded_sites = expanded_pack.map(expanded::starting_sites).transpose()?;
    let site = match &expanded_sites {
        Some(sites) => sites.iter().find(|site| site.key == config.start_region),
        None => config.settlement(),
    }
    .context("Choose an eligible starting settlement in the selected 190 CE campaign.")?;
    let mut pack = game::new_pack(&filename);
    let template = game::template()?;
    let class = if config.founder.subtype != CLASSES[0].0 {
        Some(class_details(&game.pack, config.founder.element())?)
    } else {
        None
    };
    let technology = if cult
        || warlord.is_some_and(|entry| entry.family == crate::config::WarlordFamily::Bandit)
    {
        if config.expanded_compat && config.settlement().is_none() {
            None
        } else {
            Some(bandit_network(&game.pack, &config.start_region)?)
        }
    } else {
        None
    };
    let characters = std::iter::once(&config.founder.character)
        .chain(config.officers.iter().map(|o| &o.character));
    let trom_packs = if config.trom_compat {
        report("Reading TROM 5.2 campaign");
        let parts = trom::packs(&game::workshop_packs())?;
        dependencies.extend(
            parts
                .iter()
                .map(|part| part.file_name().unwrap().to_string_lossy().into_owned()),
        );
        Some([game::open_pack(&parts[0])?, game::open_pack(&parts[1])?])
    } else {
        None
    };
    let trom_pack = trom_packs.as_ref().map(|[part, _]| part);
    let campaign_packs = expanded_packs
        .as_ref()
        .or(trom_packs.as_ref())
        .map(|[a, b]| [a, b]);
    let skill_catalog = characters
        .clone()
        .any(|character| !character.skill_trees.is_empty())
        .then(|| game.skill_trees(campaign_packs.as_slice().as_flattened()))
        .transpose()?;
    let (equipment, trait_keys, historical_builds) =
        starting_loadout(game, &config, campaign_packs, skill_catalog.as_ref())?;
    let founder_key = format!("{key}_leader");
    let opening_skills = if let Some(catalog) = &skill_catalog {
        let budgets = &catalog.rank_points;
        let mut trees = skill_trees::SkillTrees::default();
        trees.copy(
            catalog,
            &config.founder.character,
            &founder_key,
            1,
            BTreeMap::new(),
        )?;
        for (index, officer) in config.officers.iter().enumerate() {
            let rank = officer.starting_rank.unwrap_or(1);
            let budget = *budgets
                .get(&rank)
                .with_context(|| format!("The campaign awards no skill points at rank {rank}"))?;
            // Spend every point the rank awards, unless the officer copies a historical
            // opening build that starts with some left.
            let balances = officer
                .skill_trees
                .iter()
                .map(|(&mode, tree)| {
                    let unspent = historical_builds
                        .as_ref()
                        .and_then(|builds| {
                            builds.original_balance(&officer.character, mode, rank, tree)
                        })
                        .unwrap_or(0);
                    (mode, (budget, unspent))
                })
                .collect();
            trees.copy(
                catalog,
                &officer.character,
                &Officer::key(&key, index),
                rank,
                balances,
            )?;
        }
        trees.write(&game.pack, &mut pack, &key)?
    } else {
        BTreeMap::new()
    };
    let recruits = if config.historical_officers.is_empty() {
        RecruitCatalog::new()
    } else {
        let sources = unlocks::Sources::new(&game.pack, campaign_packs.into_iter().flatten());
        let mut candidates = historical_officers::catalog(&sources, &Localization::new())?;
        config.historical_officers.iter().map(|key| {
            let person = candidates.remove(key).with_context(|| format!("Historical officer {key} is unavailable in the selected campaign. Remove them or switch campaign compatibility."))?;
            Ok((key.clone(), person))
        }).collect::<Result<RecruitCatalog>>()?
    };
    if characters.clone().any(|c| c.starting_career.is_some()) {
        let careers = match (&expanded_packs, &trom_packs) {
            (Some([regions, characters]), _) => game.expanded_careers(regions, characters)?,
            (_, Some([part1, part2])) => game.careers(&[part1, part2])?,
            _ => game.careers(&[])?,
        };
        for career in characters
            .clone()
            .filter_map(|c| c.starting_career.as_ref())
        {
            ensure!(
                careers.iter().any(|item| &item.key == career),
                "Starting career {career} is unavailable in this campaign."
            );
        }
    }
    let warlord_sources = warlords::Sources::new(&game.pack, trom_pack);
    let playstyle = warlord
        .map(|entry| warlord_sources.playstyle(entry))
        .transpose()?;
    report("Preparing character artwork");
    let mut artwork = character_artwork(
        game,
        campaign_packs.as_slice().as_flattened(),
        &config,
        &mut pack,
        &mut dependencies,
    )?;
    let art = artwork.remove(&key).context("Missing founder artwork")?;

    let mut donor_config = config.clone();
    let mut equipment_capacity = BTreeMap::new();
    if config.expanded_compat {
        donor_config.start_region = HEPU.into();
    }
    for mode in Mode::ALL {
        report(&format!("Writing the {} campaign start", mode.key()));
        let path = format!("campaigns/{CAMPAIGN}/startpos_{}.esf", mode.key());
        let class_start = class.as_ref().map(|details| &details[mode.key()].1);
        let mut generated = startpos::customize(
            &raw(&template, &path)?,
            mode,
            &donor_config,
            &key,
            &art,
            class_start,
            technology.as_deref(),
        )
        .with_context(|| format!("Customize {} start position", mode.key()))?;
        let role = match mode {
            Mode::Romance => "hero",
            Mode::Historical => "general",
        };
        let founder_retinue = officers::founder_retinue(
            &unlocks::Sources::new(&game.pack, campaign_packs.into_iter().flatten()),
            &config.founder,
            &class_start.map_or_else(
                || format!("3k_main_{role}_generic_wood"),
                |class| class.retinue.clone(),
            ),
        )?;
        let founder_retinue = founder_retinue.as_deref();
        if let Some(trom) = trom_pack {
            generated = trom::merge(
                &raw(trom, &path)?,
                &generated,
                mode,
                &key,
                &config,
                founder_retinue,
            )
            .with_context(|| format!("Merge the {} TROM campaign", mode.key()))?;
        }
        if let Some(expanded) = expanded_pack {
            generated = expanded::merge(expanded, &generated, mode, &key, site, founder_retinue)
                .with_context(|| format!("Merge the {} 190 Expanded campaign", mode.key()))?;
        } else if trom_pack.is_none() && founder_retinue.is_some() {
            // The bundled start places the founder's army itself; a chosen retinue needs
            // the founder in reserve, so move the faction into the retail campaign.
            let donor = startpos::place_frontend_marker(generated, &key, site)?;
            generated = trom::transplant_campaign(
                &raw(&game.pack, &path)?,
                &donor,
                &key,
                site,
                founder_retinue,
            )
            .with_context(|| format!("Place the founder's {} retinue", mode.key()))?;
        }
        if let Some(warlord) = warlord {
            // A 194 CE leader's faction state lives in that campaign's start.
            let source = if warlord.family.source_campaign() == CAMPAIGN {
                raw(trom_pack.or(expanded_pack).unwrap_or(&game.pack), &path)?
            } else {
                let source_path = format!(
                    "campaigns/{}/startpos_{}.esf",
                    warlord.family.source_campaign(),
                    mode.key()
                );
                raw(&game.pack, &source_path)?
            };
            generated =
                warlords::startpos(&source, &generated, warlord, &key).with_context(|| {
                    format!("Apply {}’s {} campaign playstyle", warlord.name, mode.key())
                })?;
        }
        if let Some(project) = config.founder.skill_trees.get(&mode)
            && let Some(catalog) = &skill_catalog
        {
            generated = skill_trees::patch_founder(
                &generated,
                &founder_key,
                mode,
                catalog,
                catalog.resolve(project, mode, 1)?,
                project,
            )
            .with_context(|| format!("Set the founder’s {} skill tree", mode.label()))?;
        }
        let generated = officers::bring_historical_recruits_of_age(generated, &config, &key)
            .with_context(|| format!("Set historical recruits' ages in {}", mode.key()))?;
        let generated = crate::relationships::prepare_startpos(
            generated,
            &config.relationships,
            &config.historical_officers,
        )
        .with_context(|| format!("Set starting social relationships in {}", mode.key()))?;
        let generated =
            starting_inventory::prepare(generated, &config, &equipment, &mut equipment_capacity)?;
        add(&mut pack, &path, &generated)?;
    }
    starting_inventory::preserve_world_capacity(
        &mut pack,
        std::iter::once(game.pack.as_ref()).chain(campaign_packs.into_iter().flatten()),
        equipment_capacity,
    )?;

    report("Writing faction, doctrines, and victory rules");
    let unlocks = unlocks::Sources::new(&game.pack, trom_pack);
    let permission_group = if warlord.is_some() {
        None
    } else {
        unlocks::write_recruitment(&unlocks, &mut pack, &template, &config, &key)?
    };
    faction_rows(
        &game.pack,
        &template,
        &mut pack,
        &config,
        site,
        &key,
        &art,
        class.as_ref(),
        permission_group.as_deref(),
        playstyle.as_ref(),
    )?;
    let mut loc = localization(&config, site, &key);
    officers::write(
        &game.pack,
        &template,
        &mut pack,
        &mut loc,
        &config,
        &key,
        &artwork,
        campaign_packs.as_slice().as_flattened(),
    )?;
    variant(&game.pack, &mut pack, &mut loc, &config, &key)?;
    if let Some(entry) = warlord {
        warlord_sources.write(&mut pack, entry, &key)?;
    } else {
        campaign_actions::write(&game.pack, &mut pack, &mut loc, config.variant, &key)?;
        doctrines::write(
            &game.pack,
            campaign_packs.as_slice().as_flattened(),
            &mut pack,
            &mut loc,
            &config,
            &key,
        )?;
        unlocks::write_buildings(&unlocks, &mut pack, &mut loc, &config, &key)?;
        buildings::write(&unlocks, &mut pack, &mut loc, &config, &key)?;
    }
    if let Some(trom) = trom_pack {
        trom::write_supplies_tooltips(&game.pack, trom, &mut pack, &key)?;
    }
    if !cult && warlord.is_none() {
        if let Some(trom) = trom_pack {
            add(
                &mut pack,
                trom::REFORMS,
                &trom::reforms(&raw(trom, trom::REFORMS)?, &key)?,
            )?;
        }
    }
    crate::relationships::write_bond_triggers(&mut pack, &key, &config.relationships)?;
    scripts(
        &mut pack,
        &config,
        site,
        &key,
        &equipment,
        &recruits,
        &trait_keys,
        &opening_skills,
    )?;
    add_loc(&mut pack, &format!("text/db/{key}.loc"), loc)?;
    pack.set_dependencies(dependencies.into_iter().map(|name| (true, name)).collect());

    report("Verifying the mod pack");
    fs::create_dir_all(output)?;
    let stage = tempfile::Builder::new()
        .prefix(".tw3kfc-")
        .tempdir_in(output)?;
    let staged = stage.path().join(&filename);
    game::save(&mut pack, &staged)?;
    let saved = game::open_pack(&staged)?;
    verify(&pack, &saved, &config, &recruits)?;
    if let Some(playstyle) = &playstyle {
        warlords::Sources::validate_pack(&saved, playstyle, &key)?;
    } else {
        buildings::verify(&saved)?;
    }
    drop(saved);
    let published = output.join(&filename);
    // The staged file and output are on the same volume.
    tempfile::TempPath::try_from_path(staged)?
        .persist(&published)
        .with_context(|| {
            format!(
                "Publish {}. Close any application holding the pack and retry.",
                published.display()
            )
        })?;
    Ok(published)
}

fn character_artwork(
    game: &Game,
    campaign: &[&Pack],
    config: &Config,
    pack: &mut Pack,
    dependencies: &mut BTreeSet<String>,
) -> Result<BTreeMap<String, FounderArt>> {
    let faction = config.key();
    let mut sources = BTreeMap::<_, Vec<_>>::new();
    sources
        .entry(config.founder.portrait_pack.as_deref())
        .or_default()
        .push((
            faction.clone(),
            &config.founder.character,
            config.founder.art_set.as_str(),
            None,
            0,
        ));
    for (i, officer) in config.officers.iter().enumerate() {
        // Some selected armour sets don't supply portrait layers for a generated face.
        // Give those officers a class-matched art set with an explicit outfit fallback.
        let art_set =
            if officer.art_set.is_empty() && officer.starting_ancillaries.contains_key("armour") {
                officer.default_portrait()
            } else {
                &officer.art_set
            };
        if !art_set.is_empty() {
            sources
                .entry(officer.portrait_pack.as_deref())
                .or_default()
                .push((
                    Officer::key(&faction, i),
                    &officer.character,
                    art_set,
                    Some(officer),
                    i + 1,
                ));
        }
    }
    let mut result = BTreeMap::new();
    for (path, people) in sources {
        let source = path
            .map(|p| -> Result<_> {
                ensure!(
                    p.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("pack")),
                    "Choose a portrait .pack file"
                );
                dependencies.insert(
                    p.file_name()
                        .context("Invalid portrait pack name")?
                        .to_string_lossy()
                        .into_owned(),
                );
                game::open_pack(p)
            })
            .transpose()?;
        let catalog = portraits::campaign_catalog(&game.pack, campaign, source.as_ref())?;
        for (key, character, art_set, officer, ordinal) in people {
            let portrait = catalog
                .iter()
                .find(|p| p.matches_key(art_set))
                .with_context(|| {
                    format!("{key}: portrait {art_set} is missing from the chosen source")
                })?;
            ensure!(
                portrait.can_export
                    || (portrait.needs_model()
                        && character
                            .portrait_model
                            .is_some_and(|model| portrait.supports_model(model))),
                "{key}: choose a campaign model for this artwork or select a complete portrait."
            );
            let art = portraits::export_campaign(
                &game.pack,
                campaign,
                source.as_ref(),
                pack,
                &key,
                1_900_001_400 + u32::try_from(ordinal)?,
                portrait,
                character.element(),
                character
                    .starting_ancillaries
                    .get("armour")
                    .map(String::as_str),
                character.portrait_model,
            )?;
            if let Some(o) = officer {
                ensure!(
                    o.female != art.is_male,
                    "The portrait gender differs from officer {} {}.",
                    o.surname,
                    o.forename
                );
            }
            result.insert(key, art);
        }
    }
    Ok(result)
}

fn verify(original: &Pack, saved: &Pack, config: &Config, recruits: &RecruitCatalog) -> Result<()> {
    ensure!(
        original.dependencies() == saved.dependencies(),
        "Saved pack dependencies differ from the export"
    );
    for path in original.files().keys() {
        ensure!(
            saved.file(path, false).is_some(),
            "Saved pack is missing {path}"
        );
    }
    for mode in Mode::ALL {
        let path = format!("campaigns/{CAMPAIGN}/startpos_{}.esf", mode.key());
        let bytes = raw(saved, &path)?;
        ensure!(
            bytes == raw(original, &path)?,
            "Saved start position differs for {}",
            mode.key()
        );
        let (frontend, world) = trom::campaign_documents(&bytes)?;
        let key = config.key();
        let founder = world.record("PERSISTENT_CHARACTER", 10, &format!("{key}_leader"))?;
        if !config.relationships.is_empty() {
            let mut roster =
                crate::relationships::Roster::from_world(&world, &Localization::new())?;
            roster.recruits = recruits.clone();
            let gender = founder.fields()[4]
                .fields()
                .get(5)
                .context("Missing founder gender")?;
            roster
                .validate(config, world.raw(gender) == [0x12], &config.relationships)
                .with_context(|| format!("Invalid starting relationships in {}", mode.key()))?;
        }
        let birth = founder
            .fields()
            .get(7)
            .context("Missing founder birth date")?;
        ensure!(
            world.name(birth) == "DATE"
                && birth.fields().first().and_then(|year| world.number(year))
                    == Some(190 - u32::from(config.founder_age())),
            "The {} campaign has a different founder age from the project",
            mode.key()
        );
        if config.trom_compat || config.expanded_compat {
            for doc in [&frontend, &world] {
                let ownership = doc.group("REGION_OWNERSHIPS", 0, &config.start_region)?;
                ensure!(
                    ownership.get(1).and_then(|owner| doc.text(owner)) == Some(key.as_str()),
                    "The founder does not own the selected {} settlement",
                    mode.key()
                );
            }
        }
    }
    Ok(())
}

type Classes = BTreeMap<&'static str, (Row, ClassStart)>;

fn class_details(game: &Pack, element: &str) -> Result<Classes> {
    let key = format!("3k_main_template_generic_{element}_minister_normal_m_hero");
    let donors = rows(game, CLASS_TABLE)?
        .into_iter()
        .filter(|row| field(row, "character_generation_template") == key)
        .collect::<Vec<_>>();
    let romance = donors
        .iter()
        .find(|row| field(row, "game_mode") == "romance")
        .context("Missing Romance class donor")?;
    let skill_set = field(romance, "skill_set_override");
    let skills = rows(game, "character_skill_nodes")?
        .into_iter()
        .filter(|row| {
            field(row, "character_skill_node_set_key") == skill_set
                && row["points_on_creation"].as_i64() == Some(1)
        })
        .collect::<Vec<_>>();
    let skill = |mode| -> Result<String> {
        let mut entries = skills.iter().filter(|row| field(row, "game_mode") == mode);
        let first = entries
            .next()
            .with_context(|| format!("Missing starting skill for {element} {mode}"))?;
        ensure!(
            entries.next().is_none(),
            "Unexpected starting skill list for {element} {mode}"
        );
        Ok(field(first, "character_skill_key").into())
    };
    let mut classes = Classes::new();
    for mode in Mode::ALL {
        let donor = donors
            .iter()
            .find(|row| field(row, "game_mode") == mode.key())
            .context("Missing starting class data")?;
        let subset: Row = [
            "initial_ceos",
            "retinue",
            "attribute_set",
            "skill_set_override",
        ]
        .into_iter()
        .filter_map(|key| donor.get(key).map(|value| (key.into(), value.clone())))
        .collect();
        classes.insert(
            mode.key(),
            (
                subset,
                ClassStart {
                    skill_set: field(donor, "skill_set_override").into(),
                    mastery: skill("")?,
                    ability: skill(mode.key())?,
                    retinue: field(donor, "retinue").into(),
                },
            ),
        );
    }
    Ok(classes)
}

fn bandit_network(game: &Pack, region: &str) -> Result<String> {
    let region_name = region
        .trim_start_matches("3k_main_")
        .split("_resource_")
        .next()
        .unwrap()
        .trim_end_matches("_capital");
    let suffix = format!(
        "_{}",
        if region_name == "yizhou_island" {
            "tongan"
        } else {
            region_name
        }
    );
    let techs = rows(game, "technology_nodes")?
        .into_iter()
        .filter_map(|row| {
            let key = field(&row, "technology_key");
            (key.starts_with("3k_dlc05_tech_bandit_network_") && key.ends_with(&suffix))
                .then(|| key.to_owned())
        })
        .collect::<Vec<_>>();
    ensure!(
        techs.len() == 1,
        "Could not find Bandit Network research for {region}"
    );
    Ok(techs.into_iter().next().unwrap())
}

fn faction_rows(
    game: &Pack,
    template: &Pack,
    pack: &mut Pack,
    config: &Config,
    site: &Settlement,
    key: &str,
    art: &FounderArt,
    class: Option<&Classes>,
    permission_group: Option<&str>,
    playstyle: Option<&warlords::Playstyle>,
) -> Result<()> {
    let cult = config.variant == Variant::Bandit;
    let donor = if let Some(playstyle) = playstyle {
        Some(playstyle.faction.clone())
    } else if cult {
        Some(
            rows(game, "factions")?
                .into_iter()
                .find(|row| field(row, "key") == BANDIT)
                .context("Missing Bandit faction donor")?,
        )
    } else {
        None
    };
    let element = config.founder.element();
    let separatists = format!("{BASE_KEY}_separatists");
    for (table, column) in TABLES {
        if playstyle.is_some()
            && matches!(
                table,
                "building_chain_availabilities"
                    | "campaign_group_member_criteria_factions"
                    | "faction_agent_permitted_subtypes"
                    | "faction_to_name_groups"
                    | "campaign_map_attrition_faction_immunities"
                    | "campaign_stances_factions_junctions"
            )
        {
            continue;
        }
        if cult
            && matches!(
                table,
                "building_chain_availabilities" | "campaign_group_member_criteria_factions"
            )
        {
            continue;
        }
        let targets = match table {
            "names" => vec!["1900000001".into(), "1900000002".into()],
            "character_generation_templates" | CLASS_TABLE => vec![format!("{BASE_KEY}_leader")],
            "frontend_characters" => vec![format!("{BASE_KEY}_leader_faction_leader")],
            "frontend_faction_leaders" => vec![format!("{BASE_KEY}_ruler")],
            "frontend_factions"
            | "frontend_faction_to_frontend_faction_leaders"
            | "faction_civil_war_setups" => vec![BASE_KEY.into()],
            _ => vec![BASE_KEY.into(), separatists.clone()],
        };
        let minimum = match table {
            "names" | "factions" | CLASS_TABLE => 2,
            "character_generation_templates" => 1,
            name if name.starts_with("frontend_") => 1,
            _ => 0,
        };
        let path = db_path(table, "data__");
        let mut subset = if template.file(&path, true).is_some() {
            rows(template, table)?
                .into_iter()
                .filter(|row| {
                    let value = &row[column];
                    value.as_str().map_or_else(
                        || targets.contains(&value.to_string()),
                        |value| targets.iter().any(|target| target == value),
                    )
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        ensure!(
            subset.len() >= minimum,
            "The template is missing {table} rows"
        );
        if cult && table == "campaign_stances_factions_junctions" {
            let stances: BTreeSet<_> = subset
                .iter()
                .filter(|row| field(row, "faction") == BASE_KEY)
                .map(|row| field(row, "stance").to_owned())
                .collect();
            for mut row in rows(game, table)? {
                if field(&row, "faction") == BANDIT && !stances.contains(field(&row, "stance")) {
                    set(&mut row, "faction", BASE_KEY);
                    subset.push(row);
                }
            }
        }
        for row in &mut subset {
            for value in row.values_mut() {
                if let Value::String(value) = value
                    && value.contains(BASE_KEY)
                {
                    *value = value.replace(BASE_KEY, key);
                }
            }
            match table {
                "factions" => {
                    if let Some(donor) = &donor {
                        for name in [
                            "subculture",
                            "ui_skin",
                            "military_group",
                            "campaign_unit_permission_group",
                            "feature_forest",
                            "text_replacement_key",
                        ] {
                            set(row, name, donor[name].clone());
                        }
                    }
                    if field(row, "key") == key
                        && let Some(group) = permission_group
                    {
                        set(row, "campaign_unit_permission_group", group);
                    }
                    let stem = if field(row, "key").ends_with("_separatists") {
                        format!("{key}_sep_")
                    } else {
                        format!("{key}_")
                    };
                    for name in [
                        "screen_name",
                        "screen_adjective",
                        "attack_desc",
                        "defend_desc",
                    ] {
                        set(row, name, format!("{stem}{name}"));
                    }
                    for name in [
                        "primary_colour_hex",
                        "uniform_colour_hex",
                        "card_colour_hex",
                    ] {
                        set(row, name, config.primary_colour.as_str());
                    }
                    set(
                        row,
                        "secondary_colour_hex",
                        config.secondary_colour.as_str(),
                    );
                }
                "character_generation_templates" => {
                    set(row, "art_set_override", art.key.as_str());
                    set(row, "is_male", art.is_male);
                    set(row, "unique", config.founder.legendary);
                    set(row, "subtype", config.founder.subtype.as_str());
                    let voice = config
                        .founder
                        .voice
                        .clone()
                        .unwrap_or_else(|| crate::config::default_voice(!art.is_male, element));
                    set(row, "voiceover_actor", voice);
                }
                CLASS_TABLE => {
                    if let Some(class) = class.and_then(|class| class.get(field(row, "game_mode")))
                    {
                        row.extend(class.0.clone());
                    }
                    if let Some(mode) = Mode::ALL
                        .into_iter()
                        .find(|mode| field(row, "game_mode") == mode.key())
                    {
                        skill_trees::assign(
                            row,
                            &format!("{key}_leader"),
                            &config.founder.character,
                            mode,
                        );
                    }
                    if config.founder.legendary || !config.founder.attributes.is_empty() {
                        set_character_attributes(
                            game,
                            pack,
                            row,
                            &format!("{key}_founder"),
                            element,
                            config.founder.legendary,
                            &config.founder.attributes,
                        )?;
                    }
                }
                "frontend_characters" => {
                    set(
                        row,
                        "optional_specialisation",
                        format!("{key}_specialisation"),
                    );
                    set(
                        row,
                        "optional_general_type",
                        format!(
                            "3k_main_hero_{}",
                            if element == "water" {
                                "strategist_water"
                            } else {
                                element
                            }
                        ),
                    );
                }
                "frontend_factions" => set(row, "playstyle", key),
                "frontend_faction_leaders" => {
                    if let Some(playstyle) = playstyle {
                        set(
                            row,
                            "starting_progression_level",
                            playstyle.leader["starting_progression_level"].clone(),
                        );
                    } else if cult {
                        set(row, "starting_progression_level", "3k_dlc05_bandit_1");
                    }
                    let colour = CLASSES
                        .iter()
                        .find(|class| class.0 == config.founder.subtype)
                        .unwrap()
                        .2;
                    set(
                        row,
                        "victory_screen_image",
                        format!("ui/post_campaign_background/campaign_victory_{colour}.png"),
                    );
                    if config.start_region != HEPU {
                        set(row, "override_force_location_x", site.x);
                        set(row, "override_force_location_y", site.y);
                    }
                }
                _ => {}
            }
        }
        add_rows(pack, table, key, subset)?;
    }
    let ruler = format!("{key}_ruler");
    let council = format!("{key}_council");
    add_rows(
        pack,
        "faction_to_faction_groups_junctions",
        key,
        vec![row! {
            "faction_group_key": playstyle.map_or(if cult { "3k_bandits" } else { "3k_the_coalition" }, |style| style.group.as_str()),
            "faction_key": key, "optional_campaign_key": CAMPAIGN
        }],
    )?;
    add_rows(
        pack,
        "political_parties",
        key,
        vec![
            row! {"key": ruler, "playable": true, "effect_bundle": "3k_main_dummy_effect_bundle", "initial_power": 60},
            row! {"key": council, "playable": false, "effect_bundle": "3k_main_dummy_effect_bundle", "initial_power": 40},
        ],
    )?;
    add_rows(
        pack,
        "faction_political_parties_junctions",
        key,
        vec![
            row! {"faction_key": key, "political_party_key": ruler},
            row! {"faction_key": format!("{key}_separatists"), "political_party_key": council},
        ],
    )?;
    add_rows(
        pack,
        "political_parties_frontend_leaders_junctions",
        key,
        vec![row! {"frontend_leader": ruler, "political_party": ruler}],
    )
}

fn set_character_attributes(
    game: &Pack,
    pack: &mut Pack,
    template: &mut Row,
    key: &str,
    element: &str,
    legendary: bool,
    values: &BTreeMap<Attribute, u16>,
) -> Result<()> {
    let original = field(template, "attribute_set");
    let mode = field(template, "game_mode");
    let set_key = format!("{key}_attributes_{mode}");
    let mut attributes: Vec<_> = rows(game, "character_attributes")?
        .into_iter()
        .filter(|attribute| field(attribute, "set_name") == original)
        .collect();
    for attribute in Attribute::ALL {
        let key = attribute.db_key(mode);
        let row = attributes
            .iter_mut()
            .find(|row| field(row, "attribute_type") == key)
            .with_context(|| format!("Missing {key} in the {original} attribute set"))?;
        let base = row["base_value"]
            .as_i64()
            .context("Invalid base attribute")?;
        let max = row["max_range"].as_i64().context("Invalid attribute cap")?;
        set(
            row,
            "base_value",
            attribute.starting_value(
                element,
                legendary,
                values.get(&attribute).copied(),
                base,
                max,
            ),
        );
    }
    for attribute in &mut attributes {
        set(attribute, "set_name", set_key.as_str());
    }
    add_rows(pack, "character_attributes", &set_key, attributes)?;
    add_rows(
        pack,
        "character_attribute_sets",
        &set_key,
        vec![row! {"set_name": set_key.as_str()}],
    )?;
    set(template, "attribute_set", set_key);
    Ok(())
}

fn localization(config: &Config, site: &Settlement, key: &str) -> Localization {
    let name = &config.sect_name;
    let site = &site.name;
    let mut loc = BTreeMap::from([
        (
            "names_name_1900000001".into(),
            config.founder.forename.clone(),
        ),
        (
            "names_name_1900000002".into(),
            config.founder.surname.clone(),
        ),
        (
            "start_pos_factions_description_1900000000".into(),
            name.clone(),
        ),
        (
            "start_pos_factions_long_description_1900000000".into(),
            name.clone(),
        ),
        (
            "start_pos_factions_description_1900000050".into(),
            format!("{name} Separatists"),
        ),
        (
            "start_pos_factions_long_description_1900000050".into(),
            format!("{name} Separatists"),
        ),
        (
            format!("frontend_faction_leaders_localised_subtitle_{key}_ruler"),
            if config.founder.title.is_empty() {
                name.clone()
            } else {
                config.founder.title.clone()
            },
        ),
        (
            format!("frontend_faction_leaders_localised_description_{key}_ruler"),
            format!("{name} begins in {site} in 190 CE."),
        ),
    ]);
    for (faction, display, stem) in [
        (key.into(), name.clone(), format!("{key}_")),
        (
            format!("{key}_separatists"),
            format!("{name} Separatists"),
            format!("{key}_sep_"),
        ),
    ] {
        loc.extend([
            (format!("factions_screen_name_{faction}"), display.clone()),
            (
                format!("factions_screen_adjective_{faction}"),
                display.clone(),
            ),
            (
                format!("factions_screen_name_when_rebels_{faction}"),
                format!("{display} Renegades"),
            ),
            (format!("{stem}screen_name"), display.clone()),
            (format!("{stem}screen_adjective"), display.clone()),
            (
                format!("{stem}attack_desc"),
                format!("You are attacking a {display} force."),
            ),
            (
                format!("{stem}defend_desc"),
                format!("You are defending against a {display} force."),
            ),
        ]);
    }
    loc
}

pub fn dummy_effect(game: &Pack) -> Result<Row> {
    rows(game, "effects")?
        .into_iter()
        .find(|row| field(row, "effect") == "3k_main_dummy_effect_background_income")
        .context("Missing vanilla effect template")
}

pub fn bundle(key: &str) -> Row {
    row! {"key": key, "localised_title": "", "localised_description": "", "ui_icon": "technology.png",
    "bundle_target": "faction", "icon_supplement_colour_type": "positive", "show_in_generic_bundle_display": true}
}

fn variant(
    game: &Pack,
    pack: &mut Pack,
    loc: &mut Localization,
    config: &Config,
    key: &str,
) -> Result<()> {
    let preview = format!("{key}_specialisation");
    let suffix = format!("{key}_variant");
    let mut descriptions = match config.variant {
        Variant::Sect => vec![
            "Research doctrines to grow Sect Influence and increase follower donations.",
            PATRON,
            config.variant.objective(),
        ],
        Variant::Bandit => vec![
            "Research warband reforms in the Bandit Network and take contracts for new raids.",
            config.variant.objective(),
        ],
        Variant::Warlord => vec![
            config
                .warlord()
                .context("Missing warlord playstyle")?
                .description
                .as_str(),
        ],
    };
    if config.sect_mode {
        descriptions.push(TERRITORY);
    }
    let dummy = dummy_effect(game)?;
    let mut effects = Vec::new();
    let mut generalised = Vec::new();
    let mut junctions = Vec::new();
    for (index, description) in descriptions.into_iter().enumerate() {
        let effect = format!("{preview}_{}", index + 1);
        let mut row = dummy.clone();
        set(&mut row, "effect", effect.as_str());
        set(&mut row, "generalised_description", effect.as_str());
        set(&mut row, "icon", "technology.png");
        set(&mut row, "priority", ((index + 1) * 10) as u32);
        effects.push(row);
        generalised.push(row! {"key": effect});
        junctions.push(row!{"effect_bundle_key": preview, "effect_key": effect, "effect_scope": "faction_to_faction_own_unseen",
            "value": 0, "advancement_stage": "start_turn_completed"});
        loc.insert(
            format!("effects_generalised_descriptions_localised_description_{effect}"),
            format!("• {description}"),
        );
    }
    let title = match config.variant {
        Variant::Sect => {
            loc.extend([
                (
                    format!("event_feed_strings_text_{key}_patron_title"),
                    "Patron chosen".into(),
                ),
                (
                    format!("event_feed_strings_text_{key}_patron_detail"),
                    "Your sect has pledged its support.".into(),
                ),
                (
                    format!("event_feed_strings_text_{key}_patron_body"),
                    format!("You will win if this warlord becomes Emperor or Empress. {PATRON}"),
                ),
                (
                    format!("event_feed_strings_text_{key}_chapter_title"),
                    "A New Chapter".into(),
                ),
                (
                    format!("event_feed_strings_text_{key}_chapter_body"),
                    "Each endowed chapter contributes 1 Influence every three turns.".into(),
                ),
            ]);
            for count in 1..=5 {
                loc.insert(
                    format!("event_feed_strings_text_{key}_chapter_{count}"),
                    format!("{count} of 5 chapters endowed."),
                );
            }
            "Crown a Warlord"
        }
        Variant::Bandit => {
            loc.insert(
                format!("event_feed_strings_text_{key}_sack_title"),
                "City sacked".into(),
            );
            for count in 1..30 {
                loc.insert(
                    format!("event_feed_strings_text_{key}_sack_{count}"),
                    format!("{count} of 30 cities sacked."),
                );
            }
            "Sack 30 Cities"
        }
        Variant::Warlord => config
            .warlord()
            .context("Missing warlord playstyle")?
            .focus
            .as_str(),
    };
    loc.extend([
        (
            format!("frontend_faction_leader_playstyles_localised_title_{key}"),
            format!("{} · {title}", config.variant.label()),
        ),
        (
            format!("effect_bundles_localised_title_{preview}"),
            title.into(),
        ),
        (
            format!("effect_bundles_localised_description_{preview}"),
            config.variant.objective().into(),
        ),
    ]);
    for (table, rows) in [
        ("effects", effects),
        ("effects_generalised_descriptions", generalised),
        (
            "frontend_faction_leader_playstyles",
            vec![row! {"key": key}],
        ),
        ("effect_bundles", vec![bundle(&preview)]),
        ("effect_bundles_to_effects_junctions", junctions),
    ] {
        add_rows(pack, table, &suffix, rows)?;
    }
    Ok(())
}

fn starting_loadout(
    game: &Game,
    config: &Config,
    campaign_packs: Option<[&Pack; 2]>,
    skills: Option<&game::skills::SkillCatalog>,
) -> Result<(
    game::EquipmentCatalog,
    Vec<String>,
    Option<game::historical_builds::HistoricalBuilds>,
)> {
    let characters = std::iter::once((&config.founder.forename, &config.founder.character))
        .chain(config.officers.iter().map(|o| (&o.forename, &o.character)));
    let has_traits = characters
        .clone()
        .any(|(_, c)| !c.starting_traits.is_empty());
    let has_items = characters
        .clone()
        .any(|(_, c)| !c.starting_ancillaries.is_empty());
    let has_historical = characters
        .clone()
        .any(|(_, c)| c.historical_source.is_some());
    if !has_traits && !has_items && !has_historical {
        return Ok((BTreeMap::new(), Vec::new(), None));
    }
    let catalog = game.campaign_ceos(campaign_packs)?;
    let traits = if has_traits {
        catalog.traits()?
    } else {
        Vec::new()
    };
    let items = if has_items {
        catalog.equipment()?
    } else {
        BTreeMap::new()
    };
    let donors = has_historical
        .then(|| catalog.historical_builds(&items, skills))
        .transpose()?;
    for (name, character) in characters {
        let donor = donors.as_ref().and_then(|donors| donors.donor(character));
        let historical_traits = donor.map_or(&[][..], game::historical_builds::Build::traits);
        for key in &character.starting_traits {
            let item = traits.iter().find(|t| &t.key == key).with_context(|| {
                format!("{name}’s starting trait {key} is unavailable in this campaign.")
            })?;
            if let Some(reason) = item.selection_issue(
                config.character_family(),
                character,
                &traits,
                historical_traits,
            ) {
                anyhow::bail!("Cannot give {} to {name}: {reason}", item.title);
            }
        }
        for (slot, key) in &character.starting_ancillaries {
            let item = items
                .get(key)
                .with_context(|| format!("Starting item {key} is missing from this campaign."))?;
            ensure!(
                item.slot == slot
                    && (item.fits(character.element())
                        || donor.is_some_and(|donor| donor.permits_gear(key, item))),
                "{} cannot be equipped in the {slot} slot for a {}.",
                item.title,
                character.subtype
            );
        }
    }
    Ok((
        items,
        traits.into_iter().map(|trait_| trait_.key).collect(),
        donors,
    ))
}

fn scripts(
    pack: &mut Pack,
    config: &Config,
    site: &Settlement,
    key: &str,
    selected: &game::EquipmentCatalog,
    recruits: &RecruitCatalog,
    trait_keys: &[String],
    opening_skills: &skill_trees::OpeningSkillPlans,
) -> Result<()> {
    add(
        pack,
        &format!("script/campaign/three_kingdoms_early/factions/{key}/{key}_start.lua"),
        b"-- Campaign initialization is registered by the TW3K Faction Creator campaign rules.\n",
    )?;
    let traits_for = |character: &CharacterBuild| {
        character
            .starting_traits
            .iter()
            .map(|key| format!("\"{key}\""))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let equipment_for = |character: &CharacterBuild| {
        SLOTS
        .iter()
        .filter_map(|(slot, _)| {
            character.starting_ancillaries.get(*slot).map(|key| {
                let item = &selected[key];
                let permission = item.permission.as_deref().unwrap_or("");
                format!(
                    "{{\"{key}\", \"3k_main_ceo_category_ancillary_{slot}\", {}, \"{permission}\"}}",
                    item.character_owned
                )
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
    };
    let traits = traits_for(&config.founder.character);
    let campaign_traits = trait_keys
        .iter()
        .map(|key| format!("\"{key}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let equipment = equipment_for(&config.founder.character);
    let mut rules = include_str!("script/sect_rules.lua").to_owned();
    let relationships = config
        .relationships
        .iter()
        .map(|r| {
            format!(
                "{{\"{}\", \"{}\", \"{}\"}}",
                r.first.key(config),
                r.tie.key(),
                r.second.key(config)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let warlord = config.variant == Variant::Warlord;
    let gains = if warlord {
        String::new()
    } else {
        doctrines::gains(config.variant)
    };
    let tiers = doctrines::influence_thresholds(config.variant);
    let influence_cap = doctrines::influence_cap(config.variant).to_string();
    let starting_gold = config
        .starting_gold
        .map_or_else(|| "nil".to_owned(), |gold| gold.to_string());
    let start_x = site.x.to_string();
    let start_y = site.y.to_string();
    let officers = config
        .officers
        .iter()
        .enumerate()
        .map(|(index, officer)| {
            format!(
                "{{\"{}\", \"{}\", {{{}}}, \"{}\", {{{}}}}}",
                Officer::key(key, index),
                officer.subtype,
                traits_for(&officer.character),
                officer.starting_career.as_deref().unwrap_or(""),
                equipment_for(&officer.character)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let historical = recruits
        .iter()
        .map(|(template, recruit)| format!("{{\"{template}\", \"{}\"}}", recruit.subtype))
        .collect::<Vec<_>>()
        .join(", ");
    let opening = opening_skills
        .iter()
        .map(|(template, plans)| {
            let modes = plans
                .iter()
                .map(|(mode, plan)| {
                    let purchases = plan
                        .purchases
                        .iter()
                        .map(|(skill, level)| format!("{{\"{skill}\", {level}}}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "[\"{}\"] = {{ unspent = {}, purchases = {{ {purchases} }} }}",
                        mode.key(),
                        plan.unspent
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("[\"{template}\"] = {{ {modes} }}")
        })
        .collect::<Vec<_>>()
        .join(", ");
    for (marker, value) in [
        ("__FACTION_KEY__", key),
        ("__STARTING_TRAITS__", traits.as_str()),
        ("__CAMPAIGN_TRAITS__", campaign_traits.as_str()),
        ("__FOUNDER_ELEMENT__", config.founder.character.element()),
        (
            "__STARTING_CAREER__",
            config.founder.starting_career.as_deref().unwrap_or(""),
        ),
        ("__STARTING_OFFICERS__", officers.as_str()),
        ("__HISTORICAL_OFFICERS__", historical.as_str()),
        ("__OPENING_SKILLS__", opening.as_str()),
        ("__STARTING_RELATIONSHIPS__", relationships.as_str()),
        ("__STARTING_ANCILLARIES__", equipment.as_str()),
        ("__START_REGION__", site.key.as_str()),
        ("__START_X__", start_x.as_str()),
        ("__START_Y__", start_y.as_str()),
        (
            "__EXPANDED_START__",
            if config.expanded_compat || !config.founder.retinue.is_empty() {
                "true"
            } else {
                "false"
            },
        ),
        (
            "__START_PREPLACED__",
            if config.trom_compat || config.expanded_compat || !config.founder.retinue.is_empty() {
                "true"
            } else {
                "false"
            },
        ),
        ("__START_OWNER__", if site.han { HAN } else { "rebels" }),
        (
            "__START_BUILDING__",
            site.buildings.as_ref().map_or("", |(_, new, _)| new),
        ),
        (
            "__SECT_MODE__",
            if config.sect_mode { "true" } else { "false" },
        ),
        (
            "__IS_CULT__",
            if config.variant == Variant::Bandit {
                "true"
            } else {
                "false"
            },
        ),
        ("__DOCTRINE_GAINS__", gains.as_str()),
        ("__INFLUENCE_TIERS__", tiers.as_str()),
        ("__INFLUENCE_CAP__", influence_cap.as_str()),
        ("__IS_WARLORD__", if warlord { "true" } else { "false" }),
        ("__STARTING_GOLD__", starting_gold.as_str()),
    ] {
        rules = rules.replace(marker, value);
    }
    add(
        pack,
        &format!("script/campaign/mod/{key}_rules.lua"),
        rules.as_bytes(),
    )?;
    if warlord {
        return Ok(());
    }
    let victory = include_str!("script/sect_victory.lua")
        .replace("__FACTION_KEY__", key)
        .replace(
            "__IS_CULT__",
            if config.variant == Variant::Bandit {
                "true"
            } else {
                "false"
            },
        )
        .replace("__CULT_SACK_TARGET__", "30")
        .replace("__HAN_EMPIRE__", HAN);
    add(
        pack,
        &format!("script/campaign/mod/{key}_victory.lua"),
        victory.as_bytes(),
    )
}
