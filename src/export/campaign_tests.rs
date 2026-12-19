use super::*;

const COMMITTED: &str = "3k_ytr_ceo_trait_personality_land_aspiring";
const BOOK_OF_HEAVEN: &str = "3k_ytr_ancillary_accessory_book_of_heaven";
const BLUE_BLADE: &str = "3k_main_ancillary_weapon_the_blue_blade";
const ZHAO_ARMOUR: &str = "3k_main_ancillary_armour_zhao_yuns_armour_unique";
const EMPRESS_ARMOUR: &str = "3k_dlc04_ancillary_armour_empress_hes_armour_unique";

#[test]
#[ignore = "requires installed Three Kingdoms, TROM 5.2 and 190 Expanded packs"]
fn copy_installed_historical_officer_builds() -> Result<()> {
    use crate::game::skills;
    const ZHAO: &str = "3k_main_template_historical_zhao_yun_hero_metal";
    const EMPRESS: &str = "3k_dlc04_template_historical_empress_he_fire";
    const LU_BU: &str = "3k_main_template_historical_lu_bu_hero_fire";
    const INVINCIBLE: &str = "3k_mtu_ancillary_weapon_invincible";
    let game = Game::open(&game::discover_game().context("Three Kingdoms installation")?)?;
    let output = tempfile::tempdir()?;
    let sample: Config = serde_json::from_str(include_str!("../../configs/white_lotus.json"))?;
    let workshop = game::workshop_packs();
    for (trom, expanded, rank) in [(false, false, 3), (true, false, 3), (false, true, 2)] {
        let paths = if trom {
            Some(crate::trom::packs(&workshop)?)
        } else if expanded {
            Some(crate::expanded::packs(&workshop)?)
        } else {
            None
        };
        let overlays = paths
            .map(|[a, b]| -> Result<_> { Ok([game::open_pack(&a)?, game::open_pack(&b)?]) })
            .transpose()?;
        let overlays = overlays.as_ref().map(|[a, b]| [a, b]);
        let ceos = game.campaign_ceos(overlays)?;
        let equipment = ceos.equipment()?;
        let traits = ceos.traits()?;
        let attributes = ceos.attributes()?;
        let skills = game.skill_trees(overlays.as_slice().as_flattened())?;
        let builds = ceos.historical_builds(&equipment, Some(&skills))?;
        let budgets = skills.rank_points.clone();
        assert_eq!(budgets[&1], 0);
        assert_eq!(budgets[&rank], rank - 1);
        let mut config = Config {
            sect_name: format!("Template Test {trom} {expanded}"),
            trom_compat: trom,
            expanded_compat: expanded,
            ..sample.clone()
        };
        if expanded {
            config.start_region = "ironic_region_lelang_capital".into();
        }
        for (index, key) in [ZHAO, EMPRESS, LU_BU].into_iter().enumerate() {
            let mode = if trom {
                Mode::Historical
            } else {
                Mode::Romance
            };
            let (mut copy, omitted) = builds.officer(
                key,
                mode,
                &attributes,
                &equipment,
                &traits,
                config.character_family(),
            )?;
            eprintln!(
                "{key} {trom} {expanded}: {} / {:?} / {:?} / omitted {omitted:?}",
                copy.art_set, copy.starting_ancillaries, copy.starting_traits
            );
            assert_eq!(copy.attributes.len(), Attribute::ALL.len(), "{key}");
            assert_eq!(copy.skill_trees.len(), 2, "{key}");
            if key == ZHAO {
                if trom || expanded {
                    assert!(!copy.starting_ancillaries.contains_key("weapon"));
                    assert!(omitted.contains(&equipment[INVINCIBLE].title));
                }
                assert_eq!(copy.starting_rank, Some(rank));
                assert_eq!(copy.starting_ancillaries["armour"], ZHAO_ARMOUR);
                assert_eq!(
                    copy.starting_career.as_deref(),
                    Some("3k_main_ceo_career_historical_zhao_yun")
                );
                assert!(copy.legendary && !copy.female && !copy.starting_traits.is_empty());
                assert_eq!(builds.source(key, mode), Some("190 opening build"));
                for mode in Mode::ALL {
                    let tree = &copy.skill_trees[&mode];
                    let preset = skills.resolve(tree, mode, copy.starting_rank.unwrap_or(1))?;
                    assert_eq!(tree.preset, "3k_main_skillset_historical_zhao_yun");
                    assert!(preset.starting(mode, tree).count() >= 3);
                }
            } else if key == EMPRESS {
                assert!(copy.female);
                assert_eq!(copy.art_set, "3k_dlc04_art_set_historical_empress_he_fire");
                assert_eq!(copy.starting_ancillaries["armour"], EMPRESS_ARMOUR);
                assert!(
                    copy.starting_traits
                        .iter()
                        .any(|key| key == "3k_main_ceo_trait_personality_ambitious")
                );
                assert_eq!(builds.source(key, mode), Some("Historical template"));
            } else {
                assert_eq!(
                    copy.starting_ancillaries["weapon"],
                    "3k_main_ancillary_weapon_trident_halberd"
                );
            }
            copy.surname = "Cao".into();
            copy.forename = ["Ming", "Lan", "Zhi"][index].into();
            copy.validate()?;
            config.officers.push(copy);
        }
        let faction = config.key();
        let pack = game::open_pack(&build(&game, config.clone(), output.path(), |_| {})?)?;
        let modes = game::rows_at(&pack, &db_path(CLASS_TABLE, &format!("{faction}_officers")))?;
        let nodes = game::rows_at(&pack, &db_path(skills::NODES, &faction))?;
        let rules = String::from_utf8(raw(
            &pack,
            &format!("script/campaign/mod/{faction}_rules.lua"),
        )?)?;
        for (index, officer) in config.officers.iter().enumerate() {
            let key = Officer::key(&faction, index);
            assert!(rules.contains(&key));
            for value in officer.starting_ancillaries.values() {
                assert!(rules.contains(value));
            }
            for mode in Mode::ALL {
                let tree_key = super::skill_trees::tree_key(&key, mode);
                let row = modes
                    .iter()
                    .find(|row| {
                        field(row, "character_generation_template") == key
                            && field(row, "game_mode") == mode.key()
                    })
                    .context("Missing copy's mode row")?;
                assert_eq!(field(row, "skill_set_override"), tree_key);
                assert_eq!(
                    row["min_rank"].as_u64(),
                    officer.starting_rank.map(|rank| u64::from(rank - 1))
                );
                let tree = &officer.skill_trees[&mode];
                let preset = skills.resolve(tree, mode, officer.starting_rank.unwrap_or(1))?;
                let expected_balance = match index {
                    0 => Some(0),
                    2 if expanded => Some(1),
                    2 => Some(0),
                    _ => None,
                };
                let mut deferred = 0;
                for (node, skill) in preset.starting(mode, tree) {
                    let starting = nodes
                        .iter()
                        .find(|row| {
                            field(row, "character_skill_node_set_key") == tree_key
                                && field(row, "character_skill_key") == skill
                                && row["tier"] == node.row["tier"]
                                && row["indent"] == node.row["indent"]
                        })
                        .and_then(|row| row["points_on_creation"].as_i64())
                        .context("Missing exported starting skill")?;
                    let intended = node.starting_points(Some(tree));
                    assert!(starting <= intended);
                    deferred += intended - starting;
                }
                // Every officer spends the points their rank awards on their chosen nodes,
                // keeping only a copied opening build's own balance.
                let budget = i64::from(budgets[&officer.starting_rank.unwrap_or(1)]);
                let balance = budget - deferred;
                if let Some(expected) = expected_balance {
                    assert_eq!(balance, expected, "{key} {mode:?}");
                }
                if deferred > 0 {
                    assert!(
                        rules.contains(&format!("[\"{}\"] = {{ unspent = {balance}", mode.key())),
                        "missing plan for {trom} {expanded} {key} {mode:?}"
                    );
                }
            }
        }
        for mode in Mode::ALL {
            let (_, world) = trom::campaign_documents(&raw(
                &pack,
                &format!("campaigns/{CAMPAIGN}/startpos_{}.esf", mode.key()),
            )?)?;
            assert!(world.record("PERSISTENT_CHARACTER", 10, ZHAO).is_ok());
        }
    }
    Ok(())
}

fn check_character_catalog(
    game: &Game,
    overlays: &[PathBuf],
    trom: bool,
    expanded: bool,
) -> Result<()> {
    use crate::config::{CLASSES, CharacterBuild, WarlordFamily};
    let packs = overlays
        .iter()
        .map(|p| game::open_pack(p))
        .collect::<Result<Vec<_>>>()?;
    let data = game.campaign_ceos(match packs.as_slice() {
        [a, b] => Some([a, b]),
        [] => None,
        _ => unreachable!(),
    })?;
    let traits = data.traits()?;
    let gear = data.equipment()?;
    for key in [ZHAO_ARMOUR, EMPRESS_ARMOUR] {
        assert!(gear[key].character_owned);
        assert!(gear[key].permission.is_some());
        assert_eq!(gear[key].world_limit, Some(1));
    }
    let zhao_set = gear[BLUE_BLADE]
        .sets
        .iter()
        .find(|set| set.members.iter().any(|(key, _)| key == ZHAO_ARMOUR));
    if trom || expanded {
        let set = zhao_set.context("Zhao Yun's armour and The Blue Blade set")?;
        assert!(
            set.bonuses
                .iter()
                .any(|b| b.pieces == 2 && !b.effects.is_empty())
        );
    }
    let committed = traits
        .iter()
        .find(|t| t.key == COMMITTED)
        .context("Committed trait")?;
    assert_eq!(committed.title, "Committed");
    assert!(committed.icon.is_some() && !committed.effects.is_empty());
    for family in [
        WarlordFamily::Han,
        WarlordFamily::Bandit,
        WarlordFamily::YellowTurban,
        WarlordFamily::Nanman,
    ] {
        for (subtype, ..) in CLASSES {
            assert!(committed.fits(family, subtype), "{family:?} {subtype}");
        }
    }
    let character = CharacterBuild {
        starting_traits: vec!["3k_main_ceo_trait_personality_indecisive".into()],
        ..Default::default()
    };
    assert!(
        committed
            .selection_issue(WarlordFamily::Han, &character, &traits, &[])
            .is_some_and(|s| s.contains("Indecisive"))
    );
    assert!(
        !traits
            .iter()
            .any(|t| t.key == "3k_ytr_ceo_learning_student_non_yt"
                || t.key == "3k_ytr_ceo_trait_physical_wound")
    );
    let items = data.equipment()?;
    for (book, bonus) in [
        ("earth", "+10 resolve"),
        ("heaven", "+10 expertise"),
        ("people", "+10 authority"),
    ] {
        let item = &items[&format!("3k_ytr_ancillary_accessory_book_of_{book}")];
        assert!(item.stats.effects.iter().any(|effect| effect == bonus));
    }
    if expanded {
        assert!(
            items["3k_main_ancillary_weapon_crossbow_common"]
                .stats
                .effects
                .iter()
                .any(|effect| effect == "+10 cunning")
        );
        for rarity in ["refined", "exceptional", "unique"] {
            let item = &items[&format!("3k_main_ancillary_weapon_sword_and_shield_{rarity}")];
            assert!(item.fits("metal") && !item.fits("wood"));
        }
        assert!(!items["3k_mtu_ancillary_weapon_invincible"].fits("wood"));
    }
    let stats = data.attributes()?;
    for (class, ..) in CLASSES {
        let mut build = CharacterBuild {
            subtype: class.into(),
            ..Default::default()
        };
        for mode in Mode::ALL {
            let base = BTreeMap::new();
            for gender in [None, Some(false), Some(true)] {
                let initial =
                    stats.preview(&build, gender, false, &base, mode, &items, None, false)?;
                let reference = stats.class_defaults(build.element(), gender, false, mode)?;
                assert_eq!(reference.map(|v| v as f64), initial.base);
                let legendary_reference =
                    stats.class_defaults(build.element(), gender, true, mode)?;
                let legendary =
                    stats.preview(&build, gender, true, &base, mode, &items, None, false)?;
                assert_eq!(legendary_reference.map(|v| v as f64), legendary.base);
                assert!(initial.total.iter().all(|v| v.is_finite() && *v >= 5.));
                if trom && class == "3k_general_wood" && gender.is_none() {
                    let expected = match mode {
                        Mode::Romance => [52., 37., 83., 52., 50.],
                        Mode::Historical => [52., 33., 83., 52., 58.],
                    };
                    assert_eq!(initial.total, expected, "TROM {mode:?} founder");
                }
                if !trom && !expanded && class == "3k_general_wood" {
                    assert_eq!(initial.rolled_traits, gender.is_some());
                    assert_eq!(reference, [40, 30, 50, 45, 35]);
                    assert_eq!(legendary_reference[2], 130);
                    let custom = BTreeMap::from([(Attribute::Resolve, 197)]);
                    assert_eq!(
                        stats
                            .preview(&build, gender, true, &custom, mode, &items, None, false)?
                            .base[2],
                        197.
                    );
                    if gender.is_none() {
                        assert_eq!(initial.traits, [12., 0., 2., 0., 10.]);
                        assert_eq!(initial.career, [0., 5., 5., 0., 5.]);
                        assert_eq!(initial.gear, [0., -2., 6., 7., 0.]);
                        assert_eq!(initial.skills[2], 12.);
                    }
                }
            }
        }
        build.starting_career = Some("3k_main_ceo_career_historical_zhao_yun".into());
        build.starting_traits = vec![COMMITTED.into()];
        build
            .starting_ancillaries
            .insert("mount".into(), "3k_main_ancillary_mount_red_hare".into());
        let boosted = BTreeMap::from([(Attribute::Resolve, 197)]);
        for mode in Mode::ALL {
            let picked = stats.preview(
                &build,
                Some(false),
                false,
                &boosted,
                mode,
                &items,
                None,
                false,
            )?;
            assert!(!picked.rolled_traits);
            if !trom && !expanded {
                assert_eq!(picked.traits, [6., 0., 2., 0., 0.]);
                assert_eq!(picked.career, [0., 20., 30., 10., 0.]);
                assert_eq!(picked.total[2], 200.);
                if class == "3k_general_wood" {
                    assert_eq!(picked.gear, [0., 3., 4., 17., 0.]);
                    let override_legendary =
                        stats.preview(&build, None, true, &boosted, mode, &items, None, false)?;
                    assert_eq!(override_legendary.base[2], 197.);
                }
            }
        }
    }
    use game::EquipmentMode::{Dynasty, Records, Romance};
    let dynasty_armour = &items["ep_dyn_ancillary_armour_lu_bus_armour_unique"];
    assert!(dynasty_armour.modes.includes(Dynasty) && !dynasty_armour.fits("fire"));
    assert!(!dynasty_armour.modes.includes(Romance) && !dynasty_armour.modes.includes(Records));
    let follower = &items["3k_main_ancillary_follower_elite_trainer"];
    assert!(follower.modes.includes(Romance) && follower.modes.includes(Records));
    assert!(items["3k_main_ancillary_mount_red_hare"].removable);
    assert!(!items["3k_main_ancillary_armour_lu_bus_armour_unique"].removable);
    let spear = &items["3k_main_ancillary_weapon_two_handed_spear_common"];
    assert!(spear.fits("wood") && !spear.supports_class("earth"));
    let sets: BTreeMap<_, _> = items
        .values()
        .flat_map(|i| &i.sets)
        .map(|s| (s.key.as_str(), s))
        .collect();
    for set in sets.values() {
        for (member, _) in &set.members {
            assert!(
                items.contains_key(member),
                "Unresolved member {member} of {}",
                set.key
            );
        }
        for bonus in &set.bonuses {
            assert!(
                (1..=set.members.len()).contains(&(bonus.pieces as usize))
                    && !bonus.effects.is_empty(),
                "Incomplete bonus for {}",
                set.key
            );
        }
    }
    assert_eq!(
        sets.contains_key("3k_mtu_item_set_changshan_zhaozilong"),
        trom || expanded
    );
    assert_eq!(
        sets.contains_key("3k_ironic_item_set_amongst_men"),
        expanded
    );
    let fortress = sets["3k_main_item_set_the_fortress"];
    assert_eq!(fortress.members.len(), 2);
    let weapon = "3k_main_ancillary_weapon_halberd_unique";
    let armour = "3k_main_ancillary_armour_heavy_armour_wood_unique";
    let mut founder = CharacterBuild {
        starting_ancillaries: BTreeMap::from([("weapon".into(), weapon.into())]),
        ..Default::default()
    };
    let officer = CharacterBuild {
        starting_ancillaries: BTreeMap::from([("armour".into(), armour.into())]),
        ..Default::default()
    };
    assert_eq!(fortress.missing_members(&founder)[0].0, armour);
    founder
        .starting_ancillaries
        .insert("armour".into(), armour.into());
    assert!(fortress.missing_members(&founder).is_empty());
    assert_eq!(fortress.missing_members(&officer)[0].0, weapon);
    for key in [
        "3k_main_ancillary_weapon_halberd_unique",
        "3k_main_ancillary_armour_heavy_armour_wood_unique",
    ] {
        assert!(
            fortress
                .members
                .iter()
                .any(|(k, name)| k == key && name == &items[key].title)
        );
        assert!(items[key].sets.iter().any(|s| s.key == fortress.key));
    }
    assert_eq!(fortress.bonuses.len(), 1);
    assert_eq!(fortress.bonuses[0].pieces, 2);
    let effect = fortress.bonuses[0].effects.join(" ").to_lowercase();
    assert!(
        effect.contains(if expanded { "armour" } else { "morale" })
            && effect.contains(if expanded { "+10" } else { "+3" }),
        "{effect}"
    );
    eprintln!(
        "TROM={trom} Expanded={expanded}: {} traits and {} personal equipment sets. {}: {effect}",
        traits.len(),
        sets.len(),
        fortress.title
    );
    Ok(())
}

#[test]
fn white_lotus_keeps_its_starting_city_when_migrated() -> Result<()> {
    let project = include_str!("../../configs/white_lotus.json");
    let current: Config = serde_json::from_str(project)?;
    assert_eq!(current.start_region, "3k_main_jianan_capital");
    let legacy: Config = serde_json::from_str(&project.replace("startRegion", "cityRegion"))?;
    let migrated = serde_json::to_value(legacy)?;
    assert_eq!(migrated["startRegion"], current.start_region);
    assert!(migrated.get("cityRegion").is_none());
    Ok(())
}

#[test]
#[ignore = "requires installed Three Kingdoms, TROM 5.2 and 190 Expanded packs"]
fn export_against_installed_campaigns() -> Result<()> {
    use crate::relationships::{Person, Relationship, Tie};
    use crate::{config::SkillTree, game::skills};
    let game = Game::open(&game::discover_game().context("Three Kingdoms installation")?)?;
    let out = tempfile::tempdir()?;
    let sample: Config = serde_json::from_str(include_str!("../../configs/white_lotus.json"))?;
    assert!(!sample.adult_historical_recruits);
    const SPEAR: &str = "3k_ironic_ancillary_weapon_pang_de_spear_unique";
    const YOUNG_DRAGON: &str = "3k_mtu_ancillary_weapon_young_dragon";
    const CLEAVER: &str = "3k_main_ancillary_weapon_cleaver_of_mountains_unique";
    const PROGRESSION: &str = "script/campaign/_shared/3k_campaign_progression_extended.lua";
    const LIU_BEI: &str = "3k_main_template_historical_liu_bei_hero_earth";
    const GONGSUN_ZAN: &str = "3k_main_template_historical_gongsun_zan_hero_fire";
    const EMPRESS_HE: &str = "3k_dlc04_template_historical_empress_he_fire";
    const GUAN_YU: &str = "3k_main_template_historical_guan_yu_hero_wood";
    const DENG_AI: &str = "3k_main_template_historical_deng_ai_hero_metal";
    const LIU_CHENG: &str = "3k_dlc04_template_historical_liu_cheng_hero_earth";
    const CAO_PI: &str = "3k_main_template_historical_cao_pi_hero_earth";
    const SUN_QUAN: &str = "3k_main_template_historical_sun_quan_hero_earth";
    let workshop = game::workshop_packs();
    for (trom_compat, expanded_compat) in [(false, false), (true, false), (false, true)] {
        let overlays = if trom_compat {
            trom::packs(&workshop)?.to_vec()
        } else if expanded_compat {
            expanded::packs(&workshop)?.to_vec()
        } else {
            Vec::new()
        };
        check_character_catalog(&game, &overlays, trom_compat, expanded_compat)?;
        let skill_overlays = overlays
            .iter()
            .map(|p| game::open_pack(p))
            .collect::<Result<Vec<_>>>()?;
        let skill_sources: Vec<_> = skill_overlays.iter().collect();
        let skill_catalog = game.skill_trees(&skill_sources)?;
        let roster = crate::relationships::Roster::read(&game, &overlays)?;
        assert_eq!(roster.recruits[EMPRESS_HE].name, "Empress He");
        assert!(!roster.people.contains_key(EMPRESS_HE));
        assert!(roster.people.contains_key(GUAN_YU));
        assert!(roster.recruit_status(DENG_AI, false).contains("197"));
        assert!(roster.recruit_status(LIU_CHENG, false).contains("Inactive"));
        assert!(
            roster
                .recruit_status(CAO_PI, true)
                .contains("18 on turn one")
        );
        assert!(roster.recruit_status(CAO_PI, false).contains("age 3"));
        let liu = roster
            .people
            .get(LIU_BEI)
            .context("Liu Bei must be selectable")?;
        assert_eq!(liu.name, "Liu Bei");
        assert!(liu.male && liu.age.is_some() && !liu.faction.is_empty());
        // 190 - 49 coincides with a donor identifier.
        let mut config = Config {
            historical_officers: [EMPRESS_HE, GUAN_YU, DENG_AI, LIU_CHENG, CAO_PI]
                .map(str::to_owned)
                .into(),
            adult_historical_recruits: true,
            officers: vec![crate::config::Officer {
                starting_rank: None,
                voice: None,
                surname: "He".into(),
                forename: "Qing".into(),
                title: String::new(),
                age: Some(19),
                character: crate::config::CharacterBuild {
                    subtype: "3k_general_water".into(),
                    art_set: "3k_main_art_set_historical_zheng_jiang_general".into(),
                    starting_career: Some("3k_main_ceo_career_historical_cao_pi".into()),
                    starting_traits: vec![
                        "3k_main_ceo_trait_personality_ambitious".into(),
                        COMMITTED.into(),
                    ],
                    starting_ancillaries: BTreeMap::from([(
                        "follower".into(),
                        "3k_main_ancillary_follower_elite_trainer".into(),
                    )]),
                    ..Default::default()
                },
                legendary: true,
                attributes: BTreeMap::from([(Attribute::Cunning, 107)]),
                female: true,
            }],
            relationships: vec![
                Relationship {
                    first: Person::Historical(EMPRESS_HE.into()),
                    tie: Tie::Friend,
                    second: Person::Historical(DENG_AI.into()),
                },
                Relationship {
                    first: Person::Founder,
                    tie: Tie::Parent,
                    second: Person::Officer(0),
                },
                Relationship {
                    first: Person::Officer(0),
                    tie: Tie::Friend,
                    second: Person::Historical(LIU_BEI.into()),
                },
                Relationship {
                    first: Person::Historical(GONGSUN_ZAN.into()),
                    tie: Tie::Nemesis,
                    second: Person::Historical(LIU_BEI.into()),
                },
                Relationship {
                    first: Person::Founder,
                    tie: Tie::Oathsworn,
                    second: Person::Officer(0),
                },
            ],
            trom_compat,
            expanded_compat,
            ..sample.clone()
        };
        config.founder.age = Some(49);
        config.founder.character.starting_traits = vec![
            COMMITTED.into(),
            "3k_main_ceo_trait_physical_one-eyed".into(),
        ];
        config
            .founder
            .starting_ancillaries
            .insert("armour".into(), ZHAO_ARMOUR.into());
        for mode in Mode::ALL {
            let zhao = skill_catalog
                .preset("3k_main_skillset_historical_zhao_yun", mode)
                .context("Zhao Yun's skill tree")?;
            let starting = zhao
                .nodes(mode)
                .find(|n| n.visible() && n.points() > 0)
                .context("Zhao Yun's starting node")?;
            let (replacement, _) = skill_catalog
                .choices(zhao, starting, None, mode, 1)
                .find(|(key, _)| *key != starting.skill())
                .context("Replacement starting skill")?;
            config.founder.character.skill_trees.insert(
                mode,
                SkillTree {
                    starting_points: BTreeMap::new(),
                    preset: zhao.key().into(),
                    replacements: BTreeMap::from([(starting.key().into(), replacement.into())]),
                },
            );
            let liu = skill_catalog
                .preset("3k_main_skillset_historical_liu_bei", mode)
                .context("Liu Bei's skill tree")?;
            let linked: std::collections::BTreeSet<_> = liu
                .links(mode)
                .map(|link| field(link, "child_key"))
                .collect();
            let (officer_node, officer_skill) = liu
                .nodes(mode)
                .filter(|node| node.visible() && node.points() == 0 && linked.contains(node.key()))
                .find_map(|node| {
                    skill_catalog
                        .choices(liu, node, None, mode, 1)
                        .find(|(key, _)| *key != node.skill())
                        .map(|(key, _)| (node.key(), key))
                })
                .context("Liu Bei's learnable replacement")?;
            config.officers[0].skill_trees.insert(
                mode,
                SkillTree {
                    starting_points: BTreeMap::new(),
                    preset: "3k_main_skillset_historical_liu_bei".into(),
                    replacements: BTreeMap::from([(officer_node.into(), officer_skill.into())]),
                },
            );
        }
        let mut empress = Config::default().founder;
        empress.female = true;
        empress.subtype = "3k_general_earth".into();
        empress.art_set = empress.default_portrait().into();
        empress
            .starting_ancillaries
            .insert("armour".into(), EMPRESS_ARMOUR.into());
        config.officers.push(empress);
        let weapon = if trom_compat {
            YOUNG_DRAGON
        } else if expanded_compat {
            SPEAR
        } else {
            CLEAVER
        };
        config
            .founder
            .starting_ancillaries
            .insert("weapon".into(), weapon.into());
        if expanded_compat {
            config.start_region = "ironic_region_lelang_capital".into();
            config
                .founder
                .starting_ancillaries
                .insert("accessory".into(), BOOK_OF_HEAVEN.into());
            config.officers[0]
                .starting_ancillaries
                .insert("weapon".into(), BLUE_BLADE.into());
        }
        const RED_HARE: &str = "3k_main_ancillary_mount_red_hare";
        config.founder.character.art_set = "3k_main_art_set_historical_zhao_yun_general".into();
        config.officers[0]
            .starting_ancillaries
            .insert("mount".into(), RED_HARE.into());
        config.starting_gold = Some(12_345);
        let key = config.key();
        let region = config.start_region.clone();
        let pack = game::open_pack(&build(&game, config.clone(), out.path(), |_| {})?)?;
        let rules =
            String::from_utf8(raw(&pack, &format!("script/campaign/mod/{key}_rules.lua"))?)?;
        assert!(rules.contains("local starting_gold = 12345"));
        for historical in [EMPRESS_HE, GUAN_YU, DENG_AI, LIU_CHENG] {
            assert!(rules.contains(&format!(
                "{{\"{historical}\", \"{}\"}}",
                roster.recruits[historical].subtype
            )));
        }
        assert!(rules.contains(&format!(
            r#"local starting_traits = {{ "{COMMITTED}", "3k_main_ceo_trait_physical_one-eyed" }}"#
        )));
        assert!(rules.contains(&format!("local starting_region = \"{region}\"")));
        assert!(rules.contains(&format!(
            "{{\"{key}_leader\", \"parent\", \"{key}_officer_1\"}}"
        )));
        assert!(rules.contains(&format!("{{\"{key}_officer_1\", \"friend\", \"3k_main_template_historical_liu_bei_hero_earth\"}}")));
        assert!(rules.contains(&format!(
            "{{\"{GONGSUN_ZAN}\", \"nemesis\", \"{LIU_BEI}\"}}"
        )));
        assert!(rules.contains(&format!(
            "{{\"{key}_leader\", \"oathsworn\", \"{key}_officer_1\"}}"
        )));
        for (tie, sign) in [("oathsworn", "positive"), ("nemesis", "negative")] {
            let trigger = format!("{key}_bond_{tie}");
            let effects = game::rows_at(
                &pack,
                &db_path("character_relationship_trigger_effects", &trigger),
            )?;
            assert_eq!(effects.len(), 1);
            assert_eq!(field(&effects[0], "trigger"), trigger);
            assert_eq!(
                field(&effects[0], "effect"),
                format!("relationship_effect_permanent_{sign}_max")
            );
        }
        let officer_key = Officer::key(&key, 0);
        let officer_rows = game::rows_at(
            &pack,
            &db_path("character_generation_templates", &format!("{key}_officers")),
        )?;
        let officer = &officer_rows[0];
        assert_eq!(field(officer, "key"), officer_key);
        assert_eq!(officer["unique"], true);
        assert_eq!(officer["is_male"], false);
        assert_eq!(
            field(officer, "art_set_override"),
            format!("{officer_key}_portrait")
        );
        let art_rows = |name: &str| game::rows_at(&pack, &db_path("campaign_character_arts", name));
        assert_ne!(art_rows(&key)?[0]["id"], art_rows(&officer_key)?[0]["id"]);
        let loadout = rules
            .lines()
            .find(|line| line.contains(&format!(r#""{officer_key}", "3k_general_water""#)))
            .context("Officer loadout")?;
        for key in [
            COMMITTED,
            "3k_main_ceo_trait_personality_ambitious",
            "3k_main_ceo_career_historical_cao_pi",
            "3k_main_ancillary_follower_elite_trainer",
            RED_HARE,
        ] {
            assert!(
                loadout.contains(key),
                "Missing {key} in the officer loadout"
            );
        }
        assert!(rules.contains(&format!(
            r#""{EMPRESS_ARMOUR}", "3k_main_ceo_category_ancillary_armour", true"#
        )));
        for mode in Mode::ALL {
            let bytes = raw(
                &pack,
                &format!("campaigns/{CAMPAIGN}/startpos_{}.esf", mode.key()),
            )?;
            let (_, world) = trom::campaign_documents(&bytes)?;
            let family = world.find(&world.root, "FAMILY_MEMBER");
            for (template, expected_year, adult) in [(CAO_PI, 172, 0x12), (SUN_QUAN, 182, 0x13)] {
                let character = world.record("PERSISTENT_CHARACTER", 10, template)?;
                assert_eq!(
                    world.number(&character.fields()[7].fields()[0]),
                    Some(expected_year),
                    "{template} in {mode:?}"
                );
                let id = world.id(&character.fields()[0])?;
                let record = family
                    .iter()
                    .find(|member| world.number(&member.fields()[1]) == Some(id))
                    .with_context(|| format!("Missing family record for {template}"))?
                    .fields();
                let date = record
                    .iter()
                    .rposition(|node| world.name(node) == "DATE")
                    .context("Missing family dates")?;
                assert_eq!(
                    world.raw(&record[date + 2]),
                    [adult],
                    "{template} in {mode:?}"
                );
            }
            let owned = world.one(&world.root, "ALL_OWNED_CEOS")?;
            let founder = world.record("PERSISTENT_CHARACTER", 10, &format!("{key}_leader"))?;
            let founder_tree = super::skill_trees::tree_key(&format!("{key}_leader"), mode);
            let officer_tree = super::skill_trees::tree_key(&officer_key, mode);
            let preset = skill_catalog.resolve(&config.founder.skill_trees[&mode], mode, 1)?;
            let saved = world.one(founder, "CAMPAIGN_SKILLS")?;
            assert_eq!(world.text(&saved.fields()[1]), Some(founder_tree.as_str()));
            let learned = world.one(saved, "CAMPAIGN_SKILLS_BLOCK")?;
            assert_eq!(
                learned
                    .groups
                    .iter()
                    .filter_map(|group| world.text(&group[0]))
                    .collect::<Vec<_>>(),
                preset
                    .starting(mode, &config.founder.skill_trees[&mode])
                    .map(|(_, skill)| skill)
                    .collect::<Vec<_>>()
            );
            let sets = game::rows_at(&pack, &db_path(skills::SETS, &key))?;
            let nodes = game::rows_at(&pack, &db_path(skills::NODES, &key))?;
            let links = game::rows_at(&pack, &db_path(skills::LINKS, &key))?;
            let project = &config.officers[0].skill_trees[&mode];
            let preset = skill_catalog.resolve(project, mode, 1)?;
            let (node_key, chosen_skill) = project.replacements.first_key_value().unwrap();
            let index = preset
                .nodes(mode)
                .position(|n| n.key() == node_key)
                .unwrap();
            let replaced_key = format!("{officer_tree}_{index}");
            assert!(nodes.iter().any(|r| field(r, "key") == replaced_key
                && field(r, "character_skill_key") == chosen_skill));
            let original_links = preset
                .links(mode)
                .filter(|r| field(r, "child_key") == node_key || field(r, "parent_key") == node_key)
                .count();
            let exported_links = links
                .iter()
                .filter(|r| {
                    field(r, "child_key") == replaced_key || field(r, "parent_key") == replaced_key
                })
                .count();
            assert!(original_links > 0);
            assert_eq!(exported_links, original_links);
            for tree in [&founder_tree, &officer_tree] {
                assert!(sets.iter().any(|row| field(row, "key") == tree));
                assert!(
                    nodes
                        .iter()
                        .any(|row| field(row, "character_skill_node_set_key") == tree)
                );
                assert!(
                    links
                        .iter()
                        .any(|row| field(row, "parent_key").starts_with(tree)
                            && field(row, "child_key").starts_with(tree))
                );
            }
            let officers = game::rows_at(&pack, &db_path(CLASS_TABLE, &format!("{key}_officers")))?;
            assert!(
                officers
                    .iter()
                    .any(
                        |row| field(row, "character_generation_template") == officer_key
                            && field(row, "game_mode") == mode.key()
                            && field(row, "skill_set_override") == officer_tree
                    )
            );
            let founder_id = world.id(&founder.fields()[0])?;
            let manager = &world
                .one(&world.root, "CHARACTERS_CONNECTED_CEO_MANAGEMENT")?
                .groups
                .iter()
                .find(|r| world.number(&r[0]) == Some(founder_id))
                .context("Founder equipment manager")?[1];
            let manager_id =
                world.id(&world.one(manager, "CONNECTED_CEO_MANAGEMENT")?.fields()[0])?;
            let slots = world
                .find(manager, "CEO_EQUIPMENT_SLOT")
                .into_iter()
                .map(|slot| world.id(&slot.fields()[0]))
                .collect::<Result<std::collections::BTreeSet<_>>>()?;
            let mut equipped = std::collections::BTreeSet::new();
            let mut equipped_keys = std::collections::BTreeSet::new();
            for item in owned
                .groups
                .iter()
                .filter(|item| world.number(&item[1].fields()[1]) == Some(manager_id))
            {
                let fields = item[1].fields();
                let slot = world.id(&fields[5])?;
                if slot != 0 {
                    let name = world.text(&item[0]).context("Founder CEO key")?;
                    assert!(
                        slots.contains(&slot),
                        "{name} uses a slot outside the founder's manager"
                    );
                    assert!(
                        equipped.insert(slot),
                        "Founder slot {slot} has two equipped CEOs"
                    );
                    equipped_keys.insert(name);
                }
            }
            for item in [
                "3k_main_ancillary_mount_brown_horse",
                "3k_main_ancillary_weapon_two_handed_spear_common",
                "3k_main_ancillary_armour_medium_armour_wood_and_fire_common",
            ] {
                assert!(
                    equipped_keys.contains(item),
                    "{item} is missing from the founder's starting kit"
                );
            }
            let faction = world.record("FACTION", 1, &key)?;
            let faction_id = world.id(&faction.fields()[0])?;
            let managers = world.one(&world.root, "FACTIONS_CONNECTED_CEO_MANAGEMENT")?;
            let manager = managers
                .groups
                .iter()
                .find(|r| world.number(&r[0]) == Some(faction_id))
                .context("Custom faction inventory")?;
            let inventory_id =
                world.id(&world.one(&manager[1], "CONNECTED_CEO_MANAGEMENT")?.fields()[0])?;
            for item in [ZHAO_ARMOUR, EMPRESS_ARMOUR] {
                assert!(
                    !owned.groups.iter().any(|r| {
                        world.text(&r[0]) == Some(item)
                            && world.number(&r[1].fields()[1]) == Some(inventory_id)
                    }),
                    "The personal item {item} must be granted by its wearer's inventory"
                );
            }
            if expanded_compat {
                for item in [BOOK_OF_HEAVEN, BLUE_BLADE] {
                    assert!(
                        owned.groups.iter().any(|r| {
                            world.text(&r[0]) == Some(item)
                                && world.number(&r[1].fields()[1]) == Some(inventory_id)
                                && world.number(&r[1].fields()[5]) == Some(0)
                        }),
                        "Reserve a loose copy of {item} before the overhaul's opening awards"
                    );
                }
            }
            let mounts: std::collections::BTreeSet<_> = owned
                .groups
                .iter()
                .filter(|r| world.text(&r[0]) == Some(RED_HARE))
                .map(|r| world.id(&r[1].fields()[0]))
                .collect::<Result<_>>()?;
            assert!(
                mounts.len() >= 2,
                "Preserve the historical mount and reserve an independent copy"
            );
            let attr = format!("{officer_key}_attributes_{}", mode.key());
            let rows = game::rows_at(&pack, &db_path("character_attributes", &attr))?;
            assert!(
                rows.iter()
                    .any(|r| field(r, "attribute_type") == "cunning" && r["base_value"] == 107)
            );
        }
        let ages = game::rows_at(
            &pack,
            &db_path(
                "character_generation_spawn_age_ranges",
                &format!("{key}_officers"),
            ),
        )?;
        assert!(
            ages.iter()
                .any(|r| field(r, "key") == format!("{key}_officer_1") && r["birth_year"] == 171)
        );
        let ccd_bytes = raw(&pack, "campaigns/ceo_data.ccd")?;
        let ccd = crate::caab::Document::read_catalog(&ccd_bytes)?;
        let world = ccd.group(
            "CEO_TEMPLATE_MANAGER_TABLE_POPULATE",
            0,
            "3k_main_ceo_template_manager_world_generic",
        )?;
        let items = [ZHAO_ARMOUR, EMPRESS_ARMOUR].into_iter().chain(
            [BOOK_OF_HEAVEN, BLUE_BLADE]
                .into_iter()
                .filter(|_| expanded_compat),
        );
        for item in items {
            assert!(
                ccd.find(&world[1], "CEO_LIMITS_BLOCK")
                    .iter()
                    .any(|limits| {
                        limits
                            .groups
                            .iter()
                            .any(|r| ccd.text(&r[0]) == Some(item) && ccd.number(&r[1]) == Some(2))
                    }),
                "Reserve an extra copy of {item} beside the campaign's original supply"
            );
        }
        assert!(rules.contains(&format!(r#"{{"{ZHAO_ARMOUR}", "3k_main_ceo_category_ancillary_armour", true, "3k_main_ceo_permissions_ancillary_armour_character_specific_zhao_yun"}}"#)));
        assert!(rules.contains(&format!(
            r#"{{"{weapon}", "3k_main_ceo_category_ancillary_weapon", false, ""}}"#
        )));
        if expanded_compat {
            let [_, characters] = expanded::packs(&game::workshop_packs())?;
            let native = String::from_utf8(raw(&game::open_pack(&characters)?, PROGRESSION)?)?;
            let generated = String::from_utf8(raw(&pack, PROGRESSION)?)?;
            let anchor = "local function get_progression_data(faction_key)";
            let (prefix, rest) = native
                .split_once(anchor)
                .context("Native progression lookup")?;
            let (patched, suffix) = generated
                .split_once(anchor)
                .context("Exported progression lookup")?;
            let addition = patched
                .strip_prefix(prefix)
                .context("Overhaul progression was replaced")?;
            assert!(addition.contains(&format!("point_keys[\"{key}\"]")));
            assert_eq!(suffix, rest);
        }
    }
    Ok(())
}
