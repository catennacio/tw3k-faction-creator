use std::{collections::HashMap, path::PathBuf};

use anyhow::{Context, Result, ensure};
use rpfm_lib::files::pack::Pack;

use crate::{
    caab::{Document, Node},
    config::{CAMPAIGN, HAN, Settlement},
    game::{self, raw},
    startpos::{Mode, place_frontend_marker},
    trom,
};

const REGION_PACK: (&str, &str) = ("3240150507", "!!190_expanded_region.pack");
const CHARACTER_PACK: (&str, &str) = ("2875547086", "!!190_expanded_with_characters.pack");
const OVERHAUL_PACK: (&str, &str) = ("3010906135", "!!190_expanded_overhauladdition.pack");
/// MTU, the mod 190 Expanded builds on. Its `3k_mtu_` equipment art ships only here.
const MTU_PACK: (&str, &str) = ("1812159400", "[mod]Lady_bian_FLC.pack");
pub(crate) const REBELS: &str = "3k_dlc04_faction_rebels";

pub(crate) fn packs(workshop: &[PathBuf]) -> Result<[PathBuf; 2]> {
    let find = |(id, file), title| {
        workshop
            .iter()
            .find(|path| path.ends_with(std::path::Path::new(id).join(file)))
            .cloned()
            .with_context(|| format!("Install 190 Expanded {title} from Steam Workshop."))
    };
    Ok([
        find(REGION_PACK, "Extra Regions")?,
        find(CHARACTER_PACK, "Factions & Characters")?,
    ])
}

/// The optional 190 Expanded Overhaul Addition, which rebalances what attributes do.
pub(crate) fn overhaul_pack(workshop: &[PathBuf]) -> Option<PathBuf> {
    workshop_pack(workshop, OVERHAUL_PACK)
}

/// The MTU pack, which holds the icons of the MTU equipment 190 Expanded uses.
pub(crate) fn mtu_pack(workshop: &[PathBuf]) -> Option<PathBuf> {
    workshop_pack(workshop, MTU_PACK)
}

fn workshop_pack(workshop: &[PathBuf], (id, file): (&str, &str)) -> Option<PathBuf> {
    workshop
        .iter()
        .find(|path| path.ends_with(std::path::Path::new(id).join(file)))
        .cloned()
}

fn path(mode: Mode) -> String {
    format!("campaigns/{CAMPAIGN}/startpos_{}.esf", mode.key())
}

fn ownership(world: &Document) -> Result<HashMap<&str, &str>> {
    world
        .one(&world.root, "REGION_OWNERSHIPS")?
        .groups
        .iter()
        .map(|row| {
            let [key, owner] = row.as_slice() else {
                anyhow::bail!("Unexpected 190 Expanded ownership record");
            };
            Ok((
                world.text(key).context("Missing region key")?,
                world.text(owner).context("Missing region owner")?,
            ))
        })
        .collect()
}

fn capital(world: &Document, faction: &Node) -> Option<u32> {
    let fields = faction.fields();
    let army = fields.iter().position(|n| world.name(n) == "ARMY_ARRAY")?;
    let shroud = usize::from(world.name(fields.get(army + 3)?) == "CAMPAIGN_SHROUD");
    world.number(fields.get(army + 3 + shroud)?)
}

// Both the ownership roster and the simulated region must agree before export can transfer it.
fn transferable(world: &Document) -> Result<HashMap<&str, &str>> {
    let roster = ownership(world)?;
    let factions: HashMap<_, _> = world
        .find(&world.root, "FACTION")
        .into_iter()
        .map(|f| {
            Ok((
                world.id(&f.fields()[0])?,
                world.text(&f.fields()[1]).context("Missing faction key")?,
            ))
        })
        .collect::<Result<_>>()?;
    let han_capital =
        capital(world, world.record("FACTION", 1, HAN)?).context("Missing Han capital")?;
    Ok(world
        .find(&world.root, "REGION")
        .into_iter()
        .filter_map(|r| {
            let fields = r.fields();
            let key = world.text(fields.get(1)?)?;
            let simulated = *factions.get(&world.number(fields.get(7)?)?)?;
            // The world stores abandoned land under its unnamed faction. The roster calls it "rebels".
            let owner = if simulated.is_empty() {
                "rebels"
            } else {
                simulated
            };
            (roster.get(key) == Some(&owner)
                && matches!(owner, HAN | "rebels" | REBELS)
                && !(owner == HAN && world.number(fields.first()?) == Some(han_capital)))
            .then_some((key, owner))
        })
        .collect())
}

pub(crate) struct UnavailableSite {
    pub key: String,
    pub reason: &'static str,
    pub name: String,
    pub owner: String,
    pub x: u16,
    pub y: u16,
}

pub(crate) struct MapFaction {
    pub key: String,
    pub position: (f32, f32),
    pub colours: [u32; 2],
    pub flag: String,
    pub leader_names: [String; 2],
    pub art_set: String,
}

pub(crate) struct CampaignMap {
    pub sites: Vec<Settlement>,
    pub unavailable: Vec<UnavailableSite>,
    pub factions: Vec<MapFaction>,
}

fn frontend_position(frontend: &Document, row: &[Node]) -> Option<(f32, f32)> {
    let [0x4c, 8, xa, xb, xc, xd, ya, yb, yc, yd] = frontend.raw(row.get(11)?) else {
        return None;
    };
    let x = f32::from_le_bytes([*xa, *xb, *xc, *xd]);
    let y = f32::from_le_bytes([*ya, *yb, *yc, *yd]);
    (x > 0. && x <= 1. && y > 0. && y <= 1.).then_some((x, y))
}

fn map_factions(
    frontend: &Document,
    world: &Document,
    seats: &HashMap<&str, Vec<(u32, u16, u16)>>,
) -> Result<Vec<MapFaction>> {
    let front: HashMap<_, _> = frontend
        .one(&frontend.root, "FACTION_INFOS")?
        .groups
        .iter()
        .filter_map(|row| Some((frontend.text(row.first()?)?, row)))
        .collect();
    // Some Expanded factions share the same placeholder frontend marker, far from their land.
    let mut position_counts = HashMap::new();
    for position in front
        .values()
        .filter_map(|row| frontend_position(frontend, row))
    {
        *position_counts
            .entry((position.0.to_bits(), position.1.to_bits()))
            .or_insert(0usize) += 1;
    }
    let mut officials = HashMap::new();
    for character in world.find(&world.root, "PERSISTENT_CHARACTER") {
        if let Some(active) = character
            .fields()
            .iter()
            .find(|n| world.name(n) == "ACTIVE_CHARACTER")
            && let Some(post) = active
                .fields()
                .get(11)
                .and_then(|n| world.number(n))
                .filter(|p| *p != 0)
        {
            officials.insert(post, character);
        }
    }
    let mut factions = Vec::new();
    for f in world.find(&world.root, "FACTION") {
        let key = world.text(&f.fields()[1]).context("Missing faction key")?;
        if matches!(key, "rebels" | REBELS) {
            continue;
        }
        let owned = seats.get(key);
        let row = front.get(key);
        let marker = row.and_then(|row| frontend_position(frontend, row));
        let position = marker
            .filter(|(x, y)| position_counts[&(x.to_bits(), y.to_bits())] == 1)
            .or_else(|| {
                let owned = owned?;
                let capital_id = capital(world, f);
                let (_, x, y) = owned
                    .iter()
                    .find(|(id, _, _)| Some(*id) == capital_id)
                    .or_else(|| owned.first())?;
                Some((f32::from(*x) / 892., f32::from(*y) / 702.5))
            })
            .or(marker);
        let Some(position) = position else { continue };
        let leader = world
            .find(f, "CHARACTER_POST")
            .into_iter()
            .filter(|post| world.text(&post.fields()[1]) == Some("faction_leader"))
            .find_map(|post| {
                officials
                    .get(&world.number(post.fields().first()?)?)
                    .copied()
            });
        if owned.is_none() && leader.is_none() {
            continue;
        }
        let flags = world.one(f, "FACTION_FLAG_AND_COLOURS")?.fields();
        let rgb = |offset| -> Result<u32> {
            let mut colour = 0;
            for n in &flags[offset..offset + 3] {
                colour = (colour << 8) | u32::from(u8::try_from(world.id(n)?)?);
            }
            Ok(colour)
        };
        let leader_name = |i: usize| {
            leader
                .and_then(|c| c.fields().get(3)?.fields().get(i)?.fields().first())
                .and_then(|n| world.text(n))
                .unwrap_or_default()
                .to_owned()
        };
        factions.push(MapFaction {
            key: key.to_owned(),
            position,
            colours: [rgb(1)?, rgb(4)?],
            flag: world
                .text(&flags[0])
                .unwrap_or_default()
                .replace('\\', "/")
                .trim_start_matches("data/")
                .to_owned(),
            leader_names: [leader_name(2), leader_name(0)],
            art_set: leader
                .and_then(|c| c.fields().get(4)?.fields().get(6))
                .and_then(|n| world.text(n))
                .unwrap_or_default()
                .to_owned(),
        });
    }
    factions.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(factions)
}

pub(crate) fn starting_sites(pack: &Pack) -> Result<Vec<Settlement>> {
    Ok(read_map(pack, false)?.sites)
}

pub(crate) fn catalog(pack: &Pack) -> Result<CampaignMap> {
    read_map(pack, true)
}

fn read_map(pack: &Pack, include_pins: bool) -> Result<CampaignMap> {
    let (frontend, romance) = trom::campaign_documents(&raw(pack, &path(Mode::Romance))?)?;
    let (_, records) = trom::campaign_documents(&raw(pack, &path(Mode::Historical))?)?;
    let owners = ownership(&romance)?;
    let romance_starts = transferable(&romance)?;
    let records_starts = transferable(&records)?;
    let map_data = crate::startpos::MAP_DATA;
    let map = Document::read(&raw(pack, map_data)?)?;
    let names = game::localization(pack, "text/db/regions.loc")?;
    let region_positions: HashMap<_, _> = map
        .find(&map.root, "REGION_DATA")
        .into_iter()
        .filter_map(|entry| Some((map.text(entry.fields().get(1)?)?, entry)))
        .collect();
    let mut sites = Vec::new();
    let mut unavailable = Vec::new();
    let mut seats = HashMap::<_, Vec<_>>::new();
    for region in romance.find(&romance.root, "REGION") {
        let fields = region.fields();
        let Some(key) = fields.get(1).and_then(|node| romance.text(node)) else {
            continue;
        };
        let Some(&owner) = owners.get(key) else {
            continue;
        };
        let Some(entry) = region_positions.get(key) else {
            continue;
        };
        let position = map.one(entry, "SETTLEMENT_INFO")?.fields();
        let x = u16::try_from(map.id(&position[1])?)?;
        let y = u16::try_from(map.id(&position[2])?)?;
        if x >= 892 || y >= 703 {
            continue;
        }
        let Some(name) = names.get(&format!("regions_onscreen_{key}")) else {
            continue;
        };
        seats
            .entry(owner)
            .or_default()
            .push((romance.id(&fields[0])?, x, y));
        let unavailable_site = |reason| UnavailableSite {
            key: key.into(),
            name: name.clone(),
            owner: owner.into(),
            x,
            y,
            reason,
        };
        if romance_starts.get(key) != Some(&owner) || records_starts.get(key) != Some(&owner) {
            unavailable.push(unavailable_site("Unavailable"));
            continue;
        }
        let Ok(town) = romance.one(region, "SETTLEMENT") else {
            unavailable.push(unavailable_site("No starting settlement"));
            continue;
        };
        let buildings = if romance.raw(&fields[19]) == [0x12] {
            let old = romance
                .text(&town.fields()[9])
                .context("Missing settlement building")?;
            let Some(stem) = old.strip_suffix("_0") else {
                unavailable.push(unavailable_site(
                    "Cannot establish a starting settlement here",
                ));
                continue;
            };
            Some((old.to_owned(), format!("{stem}_1"), [0, 0]))
        } else {
            None
        };
        sites.push(Settlement {
            key: key.into(),
            name: name.clone(),
            x,
            y,
            county: key.contains("_resource_"),
            han: owner == HAN,
            buildings,
            owner: Some(owner.into()),
        });
    }
    sites.sort_by(|a, b| (&a.name, &a.key).cmp(&(&b.name, &b.key)));
    ensure!(
        !sites.is_empty(),
        "No eligible 190 Expanded starting settlements were found."
    );
    let factions = if include_pins {
        map_factions(&frontend, &romance, &seats)?
    } else {
        Vec::new()
    };
    Ok(CampaignMap {
        sites,
        unavailable,
        factions,
    })
}

pub(crate) fn merge(
    pack: &Pack,
    generated: &[u8],
    mode: Mode,
    key: &str,
    site: &Settlement,
    retinue: Option<&[trom::RetinueSlot]>,
) -> Result<Vec<u8>> {
    let donor = place_frontend_marker(generated.to_vec(), key, site)?;
    trom::transplant_campaign(&raw(pack, &path(mode))?, &donor, key, site, retinue)
}
