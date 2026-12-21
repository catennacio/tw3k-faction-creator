use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use rpfm_lib::files::pack::Pack;

use crate::{
    caab::{Edit, integer},
    config::{CharacterBuild, SkillTree},
    game::{
        self, Row, db_path, field, set,
        skills::{self, Preset, SkillCatalog},
    },
    startpos::Mode,
    trom,
};

#[derive(Debug)]
pub(super) struct OpeningSkills {
    pub unspent: u8,
    pub purchases: Vec<(String, i64)>,
}

pub(super) type OpeningSkillPlans = BTreeMap<String, BTreeMap<Mode, OpeningSkills>>;

#[derive(Default)]
pub(super) struct SkillTrees {
    sets: Vec<Row>,
    nodes: Vec<Row>,
    links: Vec<Row>,
    pub opening: OpeningSkillPlans,
}

pub(super) fn tree_key(character: &str, mode: Mode) -> String {
    format!("{character}_skills_{}", mode.key())
}

pub(super) fn assign(row: &mut Row, character: &str, build: &CharacterBuild, mode: Mode) {
    if build.skill_trees.contains_key(&mode) {
        set(row, "skill_set_override", tree_key(character, mode));
    }
}

impl SkillTrees {
    pub fn copy(
        &mut self,
        catalog: &SkillCatalog,
        build: &CharacterBuild,
        character: &str,
        starting_rank: u8,
        original_balances: BTreeMap<Mode, (u8, u8)>,
    ) -> Result<()> {
        for (&mode, project) in &build.skill_trees {
            let preset = catalog
                .resolve(project, mode, starting_rank)
                .with_context(|| format!("Set {character}'s {} skill tree", mode.label()))?;
            let key = tree_key(character, mode);
            let (initial, plan) = exported_levels(
                preset,
                catalog,
                project,
                mode,
                starting_rank,
                original_balances.get(&mode).copied(),
            )?;
            let mut set_row = preset.row.clone();
            set(&mut set_row, "key", key.as_str());
            // Generation templates and the founder record reference these sets directly.
            // Leaving the subtype empty prevents them from becoming class fallback trees.
            set(&mut set_row, "agent_subtype_key", "");
            set(&mut set_row, "game_mode", mode.key());
            self.sets.push(set_row);
            let mut ids = BTreeMap::new();
            for (index, node) in preset.nodes(mode).enumerate() {
                let mut row = node.row.clone();
                let id = format!("{key}_{index}");
                set(&mut row, "key", id.as_str());
                set(&mut row, "character_skill_node_set_key", key.as_str());
                set(&mut row, "character_skill_key", node.chosen(Some(project)));
                set(&mut row, "points_on_creation", initial[node.key()]);
                ids.insert(node.key(), id);
                self.nodes.push(row);
            }
            for link in preset.links(mode) {
                let parent = &ids[field(link, "parent_key")];
                let child = &ids[field(link, "child_key")];
                let mut row = link.clone();
                set(&mut row, "parent_key", parent.as_str());
                set(&mut row, "child_key", child.as_str());
                self.links.push(row);
            }
            if let Some(plan) = plan {
                self.opening
                    .entry(character.into())
                    .or_default()
                    .insert(mode, plan);
            }
        }
        Ok(())
    }

    pub fn write(self, retail: &Pack, pack: &mut Pack, faction: &str) -> Result<OpeningSkillPlans> {
        for (table, rows) in [
            (skills::SETS, self.sets),
            (skills::NODES, self.nodes),
            (skills::LINKS, self.links),
        ] {
            game::add_rows_like(
                pack,
                table,
                faction,
                rows,
                retail,
                &db_path(table, "data__"),
            )?;
        }
        Ok(self.opening)
    }
}

/// The points each node is exported with and the purchases that buy the rest at campaign
/// start, for a character of `rank`. `balance`, the points the rank awards and those a
/// copied opening build leaves unspent, is `None` for the founder, whose record lists its
/// starting skills itself.
fn exported_levels<'a>(
    preset: &'a Preset,
    catalog: &SkillCatalog,
    project: &SkillTree,
    mode: Mode,
    rank: u8,
    balance: Option<(u8, u8)>,
) -> Result<(BTreeMap<&'a str, i64>, Option<OpeningSkills>)> {
    let plan = balance.and_then(|(budget, unspent)| {
        opening_points(preset, catalog, project, mode, rank, budget, unspent)
    });
    // Nodes the plan buys back at campaign start keep their exported points.
    let (initial, plan) = match plan {
        Some((initial, plan)) => (initial, plan),
        None => (
            preset
                .nodes(mode)
                .map(|node| (node.key(), node.starting_points(Some(project))))
                .collect(),
            None,
        ),
    };
    complete_tree(preset, catalog, project, mode, rank, initial, plan)
}

/// The level each node holds once the campaign has started, as the export sets the
/// character up: its exported points, then what the opening purchases buy. An officer of
/// `rank` spends every point the rank awards; the founder starts at rank 1.
pub(crate) fn held_at_start<'a>(
    catalog: &SkillCatalog,
    preset: &'a Preset,
    project: &SkillTree,
    mode: Mode,
    rank: u8,
    officer: bool,
) -> Result<BTreeMap<&'a str, i64>> {
    let balance = officer.then(|| (catalog.rank_points.get(&rank).copied().unwrap_or(0), 0));
    let rank = if officer { rank } else { 1 };
    let (mut held, plan) = exported_levels(preset, catalog, project, mode, rank, balance)?;
    for (skill, level) in plan.iter().flat_map(|plan| &plan.purchases) {
        if let Some(node) = preset
            .nodes(mode)
            .find(|node| node.chosen(Some(project)) == skill)
        {
            held.insert(node.key(), *level);
        }
    }
    Ok(held)
}

/// Tops up the free points in `initial` until they and every point the ranks award
/// cover the whole tree by the campaign's maximum rank, whatever rank the character
/// starts at: a character of rank `r` also receives the points ranks 1 to `r` award, which
/// `plan` spends at campaign start. A node bought back at campaign start is not yet
/// learned when the character is created, so the nodes behind it cannot start free. When
/// the top-up stops there, the earliest purchase becomes free instead, leaving its point
/// for the player, and the top-up goes on from it.
fn complete_tree<'a>(
    preset: &'a Preset,
    catalog: &SkillCatalog,
    project: &SkillTree,
    mode: Mode,
    rank: u8,
    mut initial: BTreeMap<&'a str, i64>,
    mut plan: Option<OpeningSkills>,
) -> Result<(BTreeMap<&'a str, i64>, Option<OpeningSkills>)> {
    let node_of = |skill: &str| {
        preset
            .nodes(mode)
            .find(|node| node.chosen(Some(project)) == skill)
            .map(skills::Node::key)
    };
    loop {
        let bought: BTreeSet<&str> = plan
            .iter()
            .flat_map(|plan| &plan.purchases)
            .filter_map(|(skill, _)| node_of(skill))
            .collect();
        let (_, short) = catalog.complete_by_max_rank(
            preset,
            Some(project),
            mode,
            rank,
            &mut initial,
            &bought,
        );
        let Some(opening) = plan.as_mut().filter(|plan| short > 0 && !plan.purchases.is_empty())
        else {
            break;
        };
        let (skill, level) = opening.purchases.remove(0);
        let node = node_of(&skill).context("Missing purchased skill node")?;
        initial.insert(node, level);
        opening.unspent += 1;
        if opening.purchases.is_empty() {
            plan = None;
        }
    }
    Ok((initial, plan))
}

/// How the starting nodes become the skills a character of `rank` holds. The game grants
/// each node's `points_on_creation` for free and then awards the rank's skill points on
/// top, so a character starts owning the preset's innate points plus every point its rank
/// awards. Points beyond the innate ones are exported unlearned and bought back with the
/// rank's points at campaign start; innate points stay free, because buying one back would
/// cost a rank point. Nodes the rank cannot pay for are dropped, and whatever the chosen
/// nodes leave of the rank's points stays unspent for the player.
fn opening_points<'a>(
    preset: &'a Preset,
    catalog: &SkillCatalog,
    project: &SkillTree,
    mode: Mode,
    rank: u8,
    budget: u8,
    unspent: u8,
) -> Option<(BTreeMap<&'a str, i64>, Option<OpeningSkills>)> {
    let nodes: Vec<_> = preset.nodes(mode).collect();
    let mut initial: BTreeMap<_, _> = nodes
        .iter()
        .map(|node| (node.key(), node.starting_points(Some(project))))
        .collect();
    let innate: BTreeMap<_, _> = nodes
        .iter()
        .map(|node| (node.key(), node.points()))
        .collect();
    let chosen: i64 = initial.values().sum();
    let to_spend = i64::from(budget.saturating_sub(unspent));
    let excess = (chosen - innate.values().sum::<i64>() - to_spend).max(0);
    if to_spend == 0 && excess == 0 {
        return None;
    }

    let mut levels: BTreeSet<_> = initial
        .iter()
        .filter_map(|(&node, &points)| (points > 0).then_some(node))
        .collect();
    let rules = preset.prerequisites(mode);
    let eligible = nodes
        .iter()
        .filter(|node| {
            let skill = node.chosen(Some(project));
            node.visible()
                && initial[node.key()] > node.points()
                && catalog
                    .skills
                    .get(skill)
                    .is_some_and(|s| s.rank < i64::from(rank))
                && nodes
                    .iter()
                    .filter(|n| n.chosen(Some(project)) == skill)
                    .count()
                    == 1
        })
        .collect::<Vec<_>>();
    // Working backwards guarantees each purchased node has its prerequisites when
    // replayed in the opposite order, and that the nodes kept still reach one another.
    let mut purchases = Vec::new();
    for step in 0..excess + to_spend {
        let Some(node) = eligible.iter().copied().find(|node| {
            let key = node.key();
            if initial[key] <= node.points() {
                return false;
            }
            if initial[key] > 1 {
                return rules.get(key).is_none_or(|rule| rule.met(&levels));
            }
            // A node another held node needs must wait until that node is taken off,
            // or the other could never be bought back and would stay free.
            let before = levels.clone();
            levels.remove(key);
            let can_relearn = rules.get(key).is_none_or(|rule| rule.met(&levels))
                && levels.iter().all(|other| {
                    initial[other] <= innate[other]
                        || rules
                            .get(other)
                            .is_none_or(|rule| rule.met(&levels) || !rule.met(&before))
                });
            levels.insert(key);
            can_relearn
        }) else {
            break;
        };
        let points = initial.get_mut(node.key())?;
        // The first removals are the nodes the rank cannot pay for; the rest are bought.
        if step >= excess {
            purchases.push((node.chosen(Some(project)).into(), *points));
        }
        *points -= 1;
        if *points == 0 {
            levels.remove(node.key());
        }
    }
    purchases.reverse();
    let unspent = budget - u8::try_from(purchases.len()).ok()?;
    let plan = (!purchases.is_empty()).then_some(OpeningSkills { unspent, purchases });
    Some((initial, plan))
}

pub(super) fn patch_founder(
    bytes: &[u8],
    character: &str,
    mode: Mode,
    catalog: &SkillCatalog,
    preset: &Preset,
    project: &SkillTree,
) -> Result<Vec<u8>> {
    // The founder starts at rank 1 and is created from this record, not from the tree's
    // points on creation, so it lists the same levels the exported tree starts with.
    let levels = catalog.starting_levels(preset, Some(project), mode, 1);
    let (frontend, world) = trom::campaign_documents(bytes)?;
    let founder = world.record("PERSISTENT_CHARACTER", 10, character)?;
    let skills = world.one(founder, "CAMPAIGN_SKILLS")?;
    let fields = skills.fields();
    let set = fields.get(1).context("Missing founder skill set")?;
    ensure!(world.text(set).is_some(), "Invalid founder skill set");
    let block = world.one(skills, "CAMPAIGN_SKILLS_BLOCK")?;
    let mut edit = Edit::new(&world);
    edit.replace_text(set, &tree_key(character, mode));
    let mut learned = Vec::new();
    for node in preset.nodes(mode).filter(|node| levels[node.key()] > 0) {
        let skill = node.chosen(Some(project));
        let (tier, indent) = node.position();
        ensure!(
            tier >= 0. && tier.fract() == 0.,
            "Invalid starting skill tier"
        );
        let mut row = edit.text_reference(skill);
        row.extend(integer(tier as u32));
        row.push(0x0a); // CAAB 32-bit float
        row.extend((indent as f32).to_le_bytes());
        row.extend(integer(u32::try_from(levels[node.key()])?));
        learned.push(row);
    }
    let learned = edit.array_like(block, &learned)?;
    edit.replace(block, learned);
    trom::finish_campaign(Edit::new(&frontend), edit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(starting_points: &[(&str, u8)]) -> SkillTree {
        SkillTree {
            preset: "preset".into(),
            replacements: BTreeMap::new(),
            starting_points: starting_points
                .iter()
                .map(|&(key, points)| (key.into(), points))
                .collect(),
        }
    }

    #[test]
    fn rank_points_go_on_top_of_the_free_nodes() {
        let catalog = skills::tests::fixture();
        let mode = Mode::Historical;
        let preset = catalog.preset("preset", mode).unwrap();
        // Rank 4 awards 3 points. With only the free node chosen, it stays free and all
        // 3 points are left to spend in the campaign.
        let project = tree(&[]);
        let (initial, plan) = opening_points(preset, &catalog, &project, mode, 4, 3, 0).unwrap();
        assert_eq!(initial["starter"], 1);
        assert!(plan.is_none());
        // A chosen node beyond the free one is bought with one of them.
        let project = tree(&[("backtrack", 1)]);
        let (initial, plan) = opening_points(preset, &catalog, &project, mode, 4, 3, 0).unwrap();
        let plan = plan.unwrap();
        assert_eq!((initial["starter"], initial["backtrack"]), (1, 0));
        assert_eq!(plan.purchases, [("backtrack".to_owned(), 1)]);
        assert_eq!(plan.unspent, 2);
    }

    #[test]
    fn a_higher_starting_rank_still_learns_the_whole_tree() {
        // Rank 3 awards 2 points, spent on the chain at campaign start, and rank 10 only 1
        // in all: the root alone is free, so the tree is 1 point short. The child sits
        // behind the bought parent, so the parent starts free instead and its point stays
        // unspent for the child.
        let mut catalog = skills::tests::chain_fixture();
        catalog.rank_points.insert(skills::MAX_RANK, 1);
        let mode = Mode::Historical;
        let preset = catalog.preset("preset", mode).unwrap();
        let project = tree(&[("parent", 1), ("child", 1)]);
        let (initial, plan) = opening_points(preset, &catalog, &project, mode, 3, 2, 0).unwrap();
        let (initial, plan) =
            complete_tree(preset, &catalog, &project, mode, 3, initial, plan).unwrap();
        let plan = plan.unwrap();
        assert_eq!(
            (initial["root"], initial["parent"], initial["child"]),
            (1, 1, 0)
        );
        assert_eq!(plan.purchases, [("child".to_owned(), 1)]);
        assert_eq!(plan.unspent, 1);
        // Free points and every point by rank 10 cover all three nodes.
        assert_eq!(initial.values().sum::<i64>() + 1, 3);
    }

    #[test]
    fn the_sheet_shows_what_the_starting_rank_pays_for() {
        let catalog = skills::tests::chain_fixture();
        let mode = Mode::Historical;
        let preset = catalog.preset("preset", mode).unwrap();
        let project = tree(&[("parent", 1)]);
        let held = |rank, officer| {
            let held = held_at_start(&catalog, preset, &project, mode, rank, officer).unwrap();
            ["root", "parent", "child"].map(|key| held.get(key).copied().unwrap_or_default())
        };
        // Rank 1 awards nothing, so an officer keeps only the free root.
        assert_eq!(held(1, true), [1, 0, 0]);
        // The founder's record lists the chosen skill itself.
        assert_eq!(held(1, false), [1, 1, 0]);
        // Rank 3 awards 2 points: the chosen parent is bought, one point stays unspent.
        assert_eq!(held(3, true), [1, 1, 0]);
    }

    #[test]
    fn a_chosen_chain_is_bought_back_child_last() {
        // Rank 3 awards 2 points, and both go to the chain: none stays free or unspent.
        let catalog = skills::tests::chain_fixture();
        let mode = Mode::Historical;
        let preset = catalog.preset("preset", mode).unwrap();
        let project = tree(&[("parent", 1), ("child", 1)]);
        let (initial, plan) = opening_points(preset, &catalog, &project, mode, 3, 2, 0).unwrap();
        let plan = plan.unwrap();
        assert_eq!(
            (initial["root"], initial["parent"], initial["child"]),
            (1, 0, 0)
        );
        assert_eq!(
            plan.purchases,
            [("parent".to_owned(), 1), ("child".to_owned(), 1)]
        );
        assert_eq!(plan.unspent, 0);
    }
}
