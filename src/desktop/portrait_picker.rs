use std::{collections::HashMap, io::Cursor, sync::Arc};

use anyhow::Result;
use image::{ImageFormat, RgbaImage, imageops};
use rpfm_lib::files::{Container, pack::Pack};
use sha2::{Digest, Sha256};

use super::{Artwork, Portrait, asset, game};
use crate::{portraits::artwork as raster, unlocks::Sources};
use raster::quality;

#[cfg(test)]
mod audit;

/// "All" leaves a filter off; "Unknown" matches portraits without that information.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct PortraitFilters {
    pub gender: &'static str,
    pub class: &'static str,
    pub kind: &'static str,
    pub culture: &'static str,
}

impl Default for PortraitFilters {
    fn default() -> Self {
        Self {
            gender: "All",
            class: "All",
            kind: "All",
            culture: "All",
        }
    }
}

impl PortraitFilters {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn matches(&self, item: &Portrait) -> bool {
        let fits = |filter: &str, value: Option<&str>| {
            filter == "All" || filter == value.unwrap_or("Unknown")
        };
        fits(self.gender, Some(item.gender))
            && fits(self.class, item.class())
            && fits(
                self.kind,
                Some(if item.historical() {
                    "Historical"
                } else {
                    "Generic"
                }),
            )
            && fits(self.culture, item.culture())
    }
}

pub(super) struct Gallery {
    pub rows: Vec<Portrait>,
    pub groups: Vec<Vec<usize>>,
    /// What each portrait shows. The sampled pixels used to build the gallery are not kept.
    pub previews: HashMap<String, Shown>,
    workshop_id: Option<usize>,
    composed_id: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PreviewKind {
    Portrait,
    FaceLayer,
    UnitCard,
    Headshot,
}

/// The artwork a gallery tile uses: a [`Preview`] without its sampled pixels.
pub(super) struct Shown {
    kind: PreviewKind,
    // Read by the portrait audits.
    #[cfg_attr(not(test), allow(dead_code))]
    source: Layer,
    #[cfg_attr(not(test), allow(dead_code))]
    digest: [u8; 32],
    #[cfg_attr(not(test), allow(dead_code))]
    layers: Option<PortraitLayers>,
}

#[derive(Clone)]
pub(super) struct Preview {
    source: Layer,
    kind: PreviewKind,
    digest: [u8; 32],
    size: (u32, u32),
    sample: Arc<RgbaImage>,
    layers: Option<PortraitLayers>,
}

struct Visual {
    pixels: Vec<u8>,
    edges: u64,
}

impl Visual {
    fn new(sample: &RgbaImage) -> Option<Self> {
        let cropped = raster::crop(sample)?;
        let thumbnail = image::DynamicImage::ImageRgba8(cropped).thumbnail_exact(24, 32);
        let mut pixels = thumbnail.into_rgba8();
        for pixel in pixels.pixels_mut() {
            for channel in 0..3 {
                pixel[channel] = (u16::from(pixel[channel]) * u16::from(pixel[3]) / 255) as u8;
            }
        }
        let luma = |x, y| {
            let p = pixels.get_pixel(x, y);
            u16::from(p[0]) + 2 * u16::from(p[1]) + u16::from(p[2])
        };
        let mut edges = 0u64;
        for row in 0..8 {
            for column in 0..8 {
                edges = (edges << 1)
                    | u64::from(
                        luma(column * 2 + 3, row * 4 + 2) > luma(column * 2 + 5, row * 4 + 2),
                    );
            }
        }
        Some(Self {
            pixels: pixels.into_raw(),
            edges,
        })
    }

    fn resembles(&self, other: &Self) -> bool {
        if (self.edges ^ other.edges).count_ones() > 5 {
            return false;
        }
        // Compare the face separately. Generic portraits often share the whole outfit.
        let half = self.pixels.len() / 2;
        self.pixels
            .chunks_exact(half)
            .zip(other.pixels.chunks_exact(half))
            .enumerate()
            .all(|(index, (a, b))| {
                let differences = a.iter().zip(b).map(|(&a, &b)| u32::from(a.abs_diff(b)));
                differences.sum::<u32>() * 4 <= half as u32 * if index == 0 { 2 } else { 4 }
            })
    }
}

#[derive(Clone)]
struct Layer {
    id: usize,
    path: String,
}

#[derive(Clone)]
struct OutfitSlot {
    prefix: String,
    suffix: String,
}

impl OutfitSlot {
    fn for_face(path: &str, root: &str) -> Option<Self> {
        let relative = path.strip_prefix(root)?;
        if let Some(still) = relative.strip_prefix("stills/") {
            let (size, tail) = still.split_once('/')?;
            let face = tail.strip_prefix("faces/")?;
            let scale = if face.starts_with("large/") {
                "large/"
            } else {
                ""
            };
            return Some(Self {
                prefix: format!("{root}stills/{size}/{scale}"),
                suffix: ".png".into(),
            });
        }
        let (_, variant) = relative
            .strip_prefix("composites/faces/")?
            .split_once('/')?;
        let (panel, _) = variant.split_once('/')?;
        matches!(panel, "large_panel" | "small_panel").then(|| Self {
            prefix: format!("{root}composites/"),
            suffix: format!("/{variant}"),
        })
    }

    fn path(&self, name: &str) -> String {
        format!("{}{name}{}", self.prefix, self.suffix)
    }
}

#[derive(Clone)]
struct PortraitLayers {
    outfit: Layer,
    outfit_slot: OutfitSlot,
    gender: &'static str,
}

pub(super) struct ComposedAssets {
    packs: Vec<(usize, Arc<Pack>)>,
    portraits: HashMap<String, (Layer, Option<PortraitLayers>)>,
}

impl ComposedAssets {
    pub fn load(&self, path: &str) -> Result<Option<Vec<u8>>> {
        let Some((key, armour)) = path.split_once('/') else {
            return Ok(None);
        };
        let Some((source, layers)) = self.portraits.get(key) else {
            return Ok(None);
        };
        let bytes = |layer: &Layer| {
            let (_, pack) = self
                .packs
                .iter()
                .find(|(id, _)| *id == layer.id)
                .expect("A portrait layer belongs to one of the gallery's packs");
            game::raw(pack, &layer.path)
        };
        let Some(mut image) = raster::decode(&bytes(source)?) else {
            return Ok(None);
        };
        if let Some(layers) = layers {
            let mut selected = None;
            if let Some(armour) = armour.strip_suffix(".png").filter(|a| {
                *a != "default"
                    && a.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            }) {
                for key in [
                    format!("{armour}_{}", layers.gender),
                    format!("{armour}_shared_{}", layers.gender),
                    armour.to_owned(),
                ] {
                    let path = layers.outfit_slot.path(&key);
                    if let Some((_, pack)) = provider(&self.packs, None, &path)
                        && let Ok(outfit) = game::raw(pack, &path)
                        && let Some(pixels) = raster::decode(&outfit)
                        && pixels.dimensions() == image.dimensions()
                        && raster::has_outfit(&raster::sample(pixels.clone()))
                    {
                        selected = Some(pixels);
                        break;
                    }
                }
            }
            let Some(outfit) = selected.or_else(|| raster::decode(&bytes(&layers.outfit).ok()?))
            else {
                return Ok(None);
            };
            imageops::overlay(&mut image, &outfit, 0, 0);
        }
        let Some(image) = raster::trim(&image) else {
            return Ok(None);
        };
        let mut output = Cursor::new(Vec::new());
        image.write_to(&mut output, ImageFormat::Png)?;
        Ok(Some(output.into_inner()))
    }
}

fn read_preview(pack: &Pack, id: usize, path: &str) -> Option<Preview> {
    let pixels = raster::decode(&game::raw(pack, path).ok()?)?;
    let size = pixels.dimensions();
    if size.0.max(size.1) <= 1 {
        return None;
    }
    let sample = raster::sample(pixels);
    let visual = Visual::new(&sample)?;
    let kind = match quality(path).0 {
        5 => PreviewKind::UnitCard,
        6 | 7 => PreviewKind::Headshot,
        _ if raster::can_show_standalone(path, &sample) => PreviewKind::Portrait,
        _ => PreviewKind::FaceLayer,
    };
    Some(Preview {
        source: Layer {
            id,
            path: path.to_owned(),
        },
        kind,
        digest: Sha256::digest(visual.pixels).into(),
        size,
        sample: Arc::new(sample),
        layers: None,
    })
}

fn provider<'a>(
    packs: &'a [(usize, Arc<Pack>)],
    only: Option<usize>,
    path: &str,
) -> Option<&'a (usize, Arc<Pack>)> {
    packs.iter().rev().find(|(id, pack)| {
        only.is_none_or(|wanted| wanted == *id) && pack.file(path, true).is_some()
    })
}

type PreviewCache = HashMap<(usize, String), Option<Preview>>;

fn candidate(
    packs: &[(usize, Arc<Pack>)],
    cache: &mut PreviewCache,
    only: Option<usize>,
    path: &str,
) -> Option<(Layer, Preview)> {
    let (id, pack) = provider(packs, only, path)?;
    let found = cache
        .entry((*id, path.to_owned()))
        .or_insert_with(|| read_preview(pack, *id, path))
        .clone()?;
    Some((
        Layer {
            id: *id,
            path: path.to_owned(),
        },
        found,
    ))
}

fn dressed(
    packs: &[(usize, Arc<Pack>)],
    cache: &mut PreviewCache,
    row: &Portrait,
    face: Layer,
    preview: &Preview,
    sets: &HashMap<String, Vec<String>>,
) -> Option<Preview> {
    let (_, set) = row.preview_outfit()?;
    let (folder, _) = face
        .path
        .split_once("/stills/")
        .or_else(|| face.path.split_once("/composites/"))?;
    let root = format!("{folder}/");
    let slot = OutfitSlot::for_face(&face.path, &root)?;
    let members = sets.get(set).into_iter().flatten().map(String::as_str);
    for member in members.chain(std::iter::once(set)) {
        let Some((outfit, body)) = candidate(packs, cache, None, &slot.path(member)) else {
            continue;
        };
        if body.size != preview.size || !raster::has_outfit(&body.sample) {
            continue;
        }
        let mut sample = (*preview.sample).clone();
        imageops::overlay(&mut sample, body.sample.as_ref(), 0, 0);
        if !raster::has_outfit(&sample) {
            continue;
        }
        let mut composite = preview.clone();
        composite.digest = Sha256::digest(Visual::new(&sample)?.pixels).into();
        composite.sample = Arc::new(sample);
        composite.kind = PreviewKind::Portrait;
        composite.layers = Some(PortraitLayers {
            outfit,
            outfit_slot: slot,
            gender: if row.gender == "Female" {
                "female"
            } else {
                "male"
            },
        });
        return Some(composite);
    }
    None
}

impl Gallery {
    #[cfg(test)]
    pub fn new(
        rows: Vec<Portrait>,
        packs: &[(usize, Arc<Pack>)],
        workshop_id: Option<usize>,
        artwork: &Artwork,
    ) -> Self {
        Self::build(rows, packs, workshop_id, artwork, None, None)
    }

    /// A gallery with artwork for only the portraits `keys` name: the characters a project
    /// and the library already use. It takes milliseconds, where the whole gallery takes
    /// seconds, so their portraits show while [`Gallery::complete_from`] builds the rest.
    pub fn partial(
        rows: Vec<Portrait>,
        packs: &[(usize, Arc<Pack>)],
        workshop_id: Option<usize>,
        artwork: &Artwork,
        keys: &[String],
    ) -> Self {
        Self::build(rows, packs, workshop_id, artwork, Some(keys), None)
    }

    /// The whole gallery that `partial` began. Its portraits keep their image addresses,
    /// so those already on screen are not loaded again.
    pub fn complete_from(
        (workshop_id, composed_id): (Option<usize>, Option<usize>),
        rows: Vec<Portrait>,
        packs: &[(usize, Arc<Pack>)],
        artwork: &Artwork,
    ) -> Self {
        Self::build(rows, packs, workshop_id, artwork, None, composed_id)
    }

    /// The Workshop pack and composed portrait ids, for [`Gallery::complete_from`].
    pub fn artwork_ids(&self) -> (Option<usize>, Option<usize>) {
        (self.workshop_id, self.composed_id)
    }

    fn build(
        rows: Vec<Portrait>,
        packs: &[(usize, Arc<Pack>)],
        workshop_id: Option<usize>,
        artwork: &Artwork,
        only: Option<&[String]>,
        composed_id: Option<usize>,
    ) -> Self {
        let mut cache = PreviewCache::new();
        let mut previews = HashMap::new();
        let mut groups = Vec::<Vec<usize>>::new();
        let mut by_art = HashMap::new();
        let mut visuals = Vec::<(usize, Visual)>::new();
        let sets = |exclude: Option<usize>| {
            Sources::new(
                &packs[0].1,
                packs[1..]
                    .iter()
                    .filter(|(id, _)| Some(*id) != exclude)
                    .map(|(_, p)| p.as_ref()),
            )
            .effective("ui_display_set_items", &["set", "image"])
        };
        let mut outfits = HashMap::<String, Vec<String>>::new();
        for row in sets(None)
            .or_else(|err| {
                if workshop_id.is_some() {
                    sets(workshop_id)
                } else {
                    Err(err)
                }
            })
            .unwrap_or_default()
        {
            outfits
                .entry(game::field(&row, "set").to_owned())
                .or_default()
                .push(game::field(&row, "image").to_owned());
        }
        for (index, row) in rows.iter().enumerate() {
            if only.is_some_and(|keys| !keys.iter().any(|key| row.matches_key(key))) {
                continue;
            }
            let mut preview = row.standalone_path().and_then(|path| {
                candidate(packs, &mut cache, workshop_id, path).map(|(_, artwork)| artwork)
            });
            let mut incomplete = None;
            // An explicit Workshop replacement can depict a different person than the base art.
            for (paths, only) in [(&row.mod_paths, workshop_id), (&row.game_paths, None)] {
                if preview.is_some() {
                    break;
                }
                let mut paths: Vec<_> = paths.iter().map(|p| p.to_ascii_lowercase()).collect();
                paths.sort_by(|a, b| quality(a).cmp(&quality(b)));
                paths.dedup();
                for path in &paths {
                    let Some((layer, pic)) = candidate(packs, &mut cache, only, path) else {
                        continue;
                    };
                    let longest_side = pic.size.0.max(pic.size.1);
                    if longest_side >= 72 {
                        if pic.kind == PreviewKind::Portrait
                            && (only.is_some() || !path.contains("/faces/"))
                        {
                            preview = Some(pic);
                            break;
                        }
                        if path.contains("/faces/")
                            && let Some(composed) =
                                dressed(packs, &mut cache, row, layer, &pic, &outfits)
                        {
                            preview = Some(composed);
                            break;
                        }
                        if pic.kind == PreviewKind::Portrait {
                            preview = Some(pic);
                            break;
                        }
                    }
                    if incomplete.as_ref().is_none_or(|best: &Preview| {
                        let size = best.size.0.max(best.size.1);
                        size < 72 && longest_side > size
                    }) {
                        incomplete = Some(pic);
                    }
                }
                if preview.is_some() || (only.is_some() && !paths.is_empty()) {
                    break;
                }
            }
            if let Some(pic) = preview.or(incomplete) {
                let group = *by_art.entry(pic.digest).or_insert_with(|| {
                    let signature = (pic.kind == PreviewKind::Portrait)
                        .then(|| Visual::new(&pic.sample))
                        .flatten();
                    if let Some(signature) = &signature
                        && let Some((group, _)) =
                            visuals.iter().find(|(_, other)| signature.resembles(other))
                    {
                        return *group;
                    }
                    let group = groups.len();
                    groups.push(Vec::new());
                    if let Some(signature) = signature {
                        visuals.push((group, signature));
                    }
                    group
                });
                groups[group].push(index);
                previews.insert(row.key.clone(), pic);
            } else {
                groups.push(vec![index]);
            }
        }
        let portraits = previews
            .iter()
            .filter(|(_, pic)| pic.kind == PreviewKind::Portrait)
            .map(|(key, pic)| (key.clone(), (pic.source.clone(), pic.layers.clone())))
            .collect::<HashMap<_, _>>();
        let composed_id = (!portraits.is_empty()).then(|| {
            artwork.register_portraits(
                composed_id,
                ComposedAssets {
                    packs: packs.to_vec(),
                    portraits,
                },
            )
        });
        // Drop the sampled pixels: thousands of 144-pixel samples would otherwise stay resident.
        let previews = previews
            .into_iter()
            .map(|(key, pic)| {
                let shown = Shown {
                    kind: pic.kind,
                    source: pic.source,
                    digest: pic.digest,
                    layers: pic.layers,
                };
                (key, shown)
            })
            .collect();
        Self {
            rows,
            groups,
            previews,
            workshop_id,
            composed_id,
        }
    }

    pub fn image(&self, item: &Portrait, armour: Option<&str>) -> Option<String> {
        let preview = self.previews.get(&item.key)?;
        if preview.kind == PreviewKind::Portrait
            && let Some(id) = self.composed_id
        {
            let armour = armour.unwrap_or("default");
            return Some(asset(id, &format!("{}/{armour}.png", item.key)));
        }
        None
    }

    pub fn discard(&self, artwork: &Artwork) {
        if let Some(id) = self.workshop_id {
            artwork.discard(id);
        }
        if let Some(id) = self.composed_id {
            artwork.discard(id);
        }
    }

    pub fn find(&self, key: &str) -> Option<&Portrait> {
        self.rows.iter().find(|p| p.matches_key(key))
    }

    pub fn complete(&self, item: &Portrait) -> bool {
        self.previews
            .get(&item.key)
            .is_some_and(|p| p.kind == PreviewKind::Portrait)
    }

    pub fn tiles(
        &self,
        filters: &PortraitFilters,
        query: &str,
        selected: Option<&str>,
    ) -> Vec<&Portrait> {
        let mut matches = Vec::new();
        for members in &self.groups {
            let mut preferred: Option<&Portrait> = None;
            for &index in members {
                let item = &self.rows[index];
                if !self.complete(item)
                    || !(item.can_export || item.needs_model())
                    || !filters.matches(item)
                    || !super::matches_text(
                        query,
                        &[
                            &item.label,
                            &item.search,
                            &item.key,
                            item.gender,
                            item.class().unwrap_or_default(),
                            item.culture().unwrap_or_default(),
                        ],
                    )
                {
                    continue;
                }
                if preferred.is_none_or(|previous| {
                    (Some(item.key.as_str()) == selected, item.can_export)
                        > (Some(previous.key.as_str()) == selected, previous.can_export)
                }) {
                    preferred = Some(item);
                }
            }
            if let Some(item) = preferred {
                matches.push(item);
            }
        }
        matches
    }

    pub fn detail(&self, item: &Portrait) -> &'static str {
        match self.previews.get(&item.key).map(|p| p.kind) {
            None => "No visible artwork",
            Some(PreviewKind::UnitCard) => "Unit card only",
            Some(PreviewKind::Headshot) => "Headshot only",
            Some(PreviewKind::FaceLayer) => "Missing outfit art",
            _ if item.needs_model() => "Choose model",
            _ if !item.can_export => "No campaign model",
            _ => item.gender,
        }
    }
}

impl super::Editor {
    pub(super) fn portrait_filter_bar(&self, cx: &mut gpui::Context<Self>) -> gpui::Div {
        use gpui::prelude::*;
        let filters = self.portrait_filters;
        let mut classes = vec![("All", "All classes")];
        classes.extend(crate::portraits::PORTRAIT_CLASSES.map(|(_, label)| (label, label)));
        classes.push(("Unknown", "Unknown"));
        super::row_ui()
            .gap_2()
            .items_end()
            .flex_wrap()
            .child(super::catalog::filter_menu(
                "Class",
                classes,
                filters.class,
                |this, v| this.portrait_filters.class = v,
                cx,
            ))
            .child(super::catalog::filter_menu(
                "Type",
                vec![
                    ("All", "Historical and generic"),
                    ("Historical", "Historical characters"),
                    ("Generic", "Generic faces"),
                ],
                filters.kind,
                |this, v| this.portrait_filters.kind = v,
                cx,
            ))
            .child(super::catalog::filter_menu(
                "Culture",
                vec![
                    ("All", "All cultures"),
                    ("Han Chinese", "Han Chinese"),
                    ("Nanman", "Nanman"),
                    ("Unknown", "Unknown"),
                ],
                filters.culture,
                |this, v| this.portrait_filters.culture = v,
                cx,
            ))
            .when(!filters.is_default(), |row| {
                row.child(
                    super::control("portrait-filters-reset", false)
                        .h(super::ui_length(28.))
                        .child("Clear filters")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.portrait_filters = PortraitFilters::default();
                            this.set_results_page(0);
                            cx.notify();
                        })),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::{Config, Officer},
        expanded, export, portraits, trom,
    };
    use anyhow::{Context, Result};
    use gpui::AssetSource;
    use image::{Rgba, RgbaImage};
    use std::io::Cursor;

    #[test]
    fn dresses_aligned_faces_and_preserves_complete_workshop_art() -> Result<()> {
        use crate::export::row;

        let mut base = game::new_pack("base.pack");
        let mut workshop = game::new_pack("art.pack");
        let mut sets = Vec::new();
        let mut arts = Vec::new();
        for (index, name) in ["layered", "complete", "missing"].into_iter().enumerate() {
            sets.push(row! {"art_set_id":name,"agent_type":"general","is_male":true});
            arts.push(
                row! {"id":index+1,"art_set_id":name,"has_come_of_age":true,"portrait":name,
                "card":name,"fallback_composite_display":"default_outfit"},
            );
        }
        game::add_rows(&mut base, "campaign_character_art_sets", "data__", sets)?;
        game::add_rows(&mut base, "campaign_character_arts", "data__", arts)?;
        game::add_rows(
            &mut base,
            "ui_display_set_items",
            "data__",
            vec![row! {"set":"default_outfit","image":"blue_coat"}],
        )?;
        let png = |width, colour, top, bottom| -> Result<Vec<u8>> {
            let mut image = RgbaImage::new(width, 100);
            for y in top..bottom {
                for x in 22..78 {
                    image.put_pixel(x, y, Rgba(colour));
                }
            }
            let mut bytes = Cursor::new(Vec::new());
            image.write_to(&mut bytes, ImageFormat::Png)?;
            Ok(bytes.into_inner())
        };
        let face = png(100, [240, 170, 140, 255], 22, 39)?;
        let coat = png(100, [30, 100, 150, 255], 37, 97)?;
        let dress = png(100, [160, 50, 50, 255], 10, 96)?;
        for name in ["layered", "complete", "missing"] {
            let root = format!("ui/characters/{name}/stills/halfbody_large");
            game::add(
                &mut workshop,
                &format!("{root}/faces/large/{name}.png"),
                if name == "complete" { &dress } else { &face },
            )?;
            if name != "missing" {
                game::add(&mut base, &format!("{root}/large/blue_coat.png"), &coat)?;
            }
        }
        let root = "ui/characters/layered/stills/halfbody_large";
        let green = png(100, [50, 140, 70, 255], 37, 97)?;
        game::add(
            &mut base,
            &format!("{root}/large/green_coat_male.png"),
            &green,
        )?;
        game::add(
            &mut base,
            &format!("{root}/large/bad_coat.png"),
            &png(102, [50, 140, 70, 255], 37, 97)?,
        )?;

        let artwork = Artwork::default();
        let rows = portraits::catalog(&base, Some(&workshop))?;
        let packs = [base, workshop].map(|pack| {
            let pack = Arc::new(pack);
            (artwork.register(pack.clone()), pack)
        });
        let gallery = Gallery::new(rows, &packs, Some(packs[1].0), &artwork);
        let image = |key, armour| -> Result<_> {
            let item = gallery.find(key).context("character")?;
            let uri = gallery.image(item, armour).context("preview URI")?;
            let bytes = artwork.load(&uri)?.context("preview art")?;
            raster::decode(&bytes).context("preview PNG")
        };
        let assembled = image("layered", None)?;
        assert_eq!(assembled[(20, 10)], Rgba([240, 170, 140, 255]));
        assert_eq!(assembled[(20, 52)], Rgba([30, 100, 150, 255]));
        assert_eq!(
            image("layered", Some("green_coat"))?[(20, 52)],
            Rgba([50, 140, 70, 255])
        );
        assert_eq!(image("layered", Some("bad_coat"))?, assembled);
        assert_eq!(
            image("complete", Some("green_coat"))?,
            raster::trim(&raster::decode(&dress).unwrap()).unwrap()
        );
        assert_eq!(
            gallery.tiles(&PortraitFilters::default(), "", None).len(),
            2
        );
        assert!(
            gallery
                .image(gallery.find("missing").unwrap(), None)
                .is_none()
        );
        assert_eq!(
            gallery.detail(gallery.find("missing").unwrap()),
            "Missing outfit art"
        );
        let uri = gallery
            .image(gallery.find("layered").unwrap(), None)
            .unwrap();
        gallery.discard(&artwork);
        assert!(artwork.load(&uri)?.is_none());
        Ok(())
    }

    #[test]
    #[ignore = "requires the installed Three Kingdoms artwork"]
    fn installed_vanilla_layered_portrait_displays_its_outfit() -> Result<()> {
        let game = game::Game::open(&game::discover_game().context("Three Kingdoms")?)?;
        let artwork = Artwork::default();
        let base_id = artwork.register(game.pack.clone());
        let rows = portraits::catalog(&game.pack, None)?;
        let gallery = Gallery::new(rows, &[(base_id, game.pack)], None, &artwork);
        let yun_wei = gallery
            .find("3k_main_art_set_generic_male_48_general_wood")
            .context("Yun Wei")?;
        let uri = gallery.image(yun_wei, None).context("Yun Wei's preview")?;
        assert!(!uri.starts_with(&format!("forge-art/{base_id}/")));
        let bytes = artwork.load(&uri)?.context("Yun Wei's assembled preview")?;
        let image = raster::decode(&bytes).context("assembled portrait")?;
        assert!(image.height() >= 250 && image.width() >= 150);
        assert!(
            image
                .enumerate_pixels()
                .any(|(_, y, p)| y > image.height() / 2 && p[3] > 32)
        );
        Ok(())
    }

    #[test]
    fn groups_duplicate_art_and_searches_aliases() -> Result<()> {
        use crate::export::row;
        let mut base = game::new_pack("base.pack");
        let mut records = game::new_pack("campaign.pack");
        let mut workshop = game::new_pack("art.pack");
        let mut sets = Vec::new();
        let mut arts = Vec::new();
        for (id, name) in ["first", "second"].into_iter().enumerate() {
            sets.push(row! {"art_set_id":name, "agent_type":"general","is_male":true});
            arts.push(row!{"id":id+1,"art_set_id":name,"has_come_of_age":true,"portrait":name,"card":name});
        }
        for (table, rows) in [
            ("campaign_character_art_sets", sets),
            ("campaign_character_arts", arts),
        ] {
            game::add_rows(&mut base, table, "data__", rows[..1].to_vec())?;
            game::add_rows(&mut records, table, "characters", rows)?;
        }
        let art = |comment: &str| -> Result<Vec<u8>> {
            let mut bytes = Vec::new();
            let mut png = png::Encoder::new(&mut bytes, 80, 100);
            png.set_color(png::ColorType::Rgba);
            png.add_text_chunk("Comment".into(), comment.into())?;
            png.write_header()?
                .write_image_data(&[55, 88, 22, 255].repeat(8000))?;
            Ok(bytes)
        };
        for name in ["first", "second"] {
            game::add(
                &mut workshop,
                &format!("ui/characters/{name}/stills/halfbody_large/large/{name}.png"),
                &art(name)?,
            )?;
        }
        game::add(
            &mut workshop,
            "ui/characters/unmatched/stills/unitcards/large/unmatched.png",
            &art("unmatched")?,
        )?;
        game::add(
            &mut workshop,
            "ui/characters/first/composites/large_panel/norm/noanim.png",
            include_bytes!("../data/blank.png"),
        )?;
        game::add(
            &mut workshop,
            "ui/characters/empty/stills/unitcards/empty.png",
            include_bytes!("../data/blank.png"),
        )?;
        let rows = portraits::campaign_catalog(&base, &[&records], Some(&workshop))?;
        let gallery = Gallery::new(
            rows,
            &[
                (0, Arc::new(base)),
                (1, Arc::new(records)),
                (2, Arc::new(workshop)),
            ],
            Some(2),
            &Artwork::default(),
        );
        let tiles = gallery.tiles(&PortraitFilters::default(), "second", Some("second"));
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].key, "second");
        assert!(
            gallery.previews["first"]
                .source
                .path
                .contains("/halfbody_large/large/")
        );
        assert_eq!(
            gallery.tiles(&PortraitFilters::default(), "first", None)[0].key,
            "first"
        );
        assert_eq!(
            gallery.tiles(&PortraitFilters::default(), "", None).len(),
            1
        );
        let unmatched = gallery
            .rows
            .iter()
            .find(|p| p.label == "Unmatched")
            .unwrap();
        assert_eq!(gallery.detail(unmatched), "Unit card only");
        assert!(
            gallery
                .tiles(
                    &PortraitFilters {
                        gender: "Female",
                        ..Default::default()
                    },
                    "",
                    None
                )
                .is_empty()
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires Three Kingdoms, TROM, 190 Expanded and the AW Workshop packs"]
    fn installed_aw_picker_and_exports_for_founder_and_officer() -> Result<()> {
        let game = game::Game::open(&game::discover_game().context("Three Kingdoms")?)?;
        let workshop = game::workshop_packs();
        let output = tempfile::tempdir()?;
        for (name, campaign, people) in [
            (
                "AW RGGRBG_MTU.pack",
                "Vanilla",
                [
                    "sad_artsets/sad_shi_jiejin_water",
                    "sad_artsets/sad_shi_mengjuan_water",
                ],
            ),
            (
                "AW-Design All in One 3 Historical Figures.pack",
                "TROM",
                [
                    "3k_mtu_hero_special_metal_jian_yong/3k_mtu_hero_special_metal_jian_yong",
                    "3k_mtu_hero_special_water_yan_xiang/3k_mtu_hero_special_water_yan_xiang",
                ],
            ),
            (
                "AW-Design All in One 3 190 expansion.pack",
                "190 Expanded",
                [
                    "3k_main_hero_special_bao_xin_metal/sad_bao_xin_metal",
                    "3k_main_hero_special_bao_dan_water/sad_bao_dan_water",
                ],
            ),
            ("AW Addon-MinWUJang72.pack", "Vanilla", ["", ""]),
        ] {
            let file = workshop
                .iter()
                .find(|p| p.file_name().unwrap().to_string_lossy() == name)
                .context(name)?;
            let source = Arc::new(game::open_pack(file)?);
            let mut packs = vec![(0, game.pack.clone())];
            let paths = match campaign {
                "TROM" => Some(trom::packs(&workshop)?),
                "190 Expanded" => Some(expanded::packs(&workshop)?),
                _ => None,
            };
            for path in paths.into_iter().flatten() {
                packs.push((packs.len(), Arc::new(game::open_pack(&path)?)));
            }
            let base: Vec<_> = packs[1..].iter().map(|(_, p)| p.as_ref()).collect();
            let rows = portraits::campaign_catalog(&game.pack, &base, Some(&source))?;
            let id = packs.len();
            packs.push((id, source.clone()));
            let gallery = Gallery::new(rows, &packs, Some(id), &Artwork::default());
            if name.contains("MinWU") {
                let group = gallery
                    .groups
                    .iter()
                    .find(|g| {
                        g.iter()
                            .filter(|&&i| gallery.rows[i].label == "Lady Xiahou Water")
                            .count()
                            == 2
                    })
                    .context("Lady Xiahou pixel-identical aliases")?;
                let keys: Vec<_> = group.iter().map(|&i| &gallery.rows[i].key).collect();
                assert_ne!(keys[0], keys[1]);
                assert!(group.iter().all(|&i| gallery.rows[i].can_export));
                assert!(group.iter().any(|&i| gallery.complete(&gallery.rows[i])));
                continue;
            }
            if name.contains("RGGR") {
                let fan = gallery
                    .rows
                    .iter()
                    .find(|p| p.label == "Earth Fan Liyan")
                    .unwrap();
                assert!(!fan.can_export);
                assert!(
                    gallery.previews[&fan.key]
                        .source
                        .path
                        .contains("/unitcards/faces/large/")
                );
            }
            let vanilla = portraits::catalog(&game.pack, Some(&source))?;
            if campaign != "Vanilla" {
                let recovered = vanilla
                    .iter()
                    .filter(|old| {
                        !old.can_export
                            && gallery.find(&old.key).is_some_and(|p| {
                                p.can_export && gallery.previews.contains_key(&p.key)
                            })
                    })
                    .count();
                eprintln!(
                    "{campaign} + {name}: {recovered} formerly preview-only entries now have selectable artwork"
                );
            }
            let mut config = Config::default();
            config.trom_compat = campaign == "TROM";
            config.expanded_compat = campaign == "190 Expanded";
            if config.expanded_compat {
                config.start_region = expanded::starting_sites(&packs[1].1)?[0].key.clone();
            }
            for (i, identity) in people.iter().enumerate() {
                let row = gallery
                    .rows
                    .iter()
                    .find(|p| p.search.eq_ignore_ascii_case(identity) && p.can_export)
                    .with_context(|| format!("{campaign} {identity}"))?;
                let preview = &gallery.previews[&row.key];
                assert!(gallery.complete(row), "{campaign}: {}", row.label);
                assert!(
                    preview.source.path.contains("/large_panel/"),
                    "{campaign} {} {}",
                    row.label,
                    preview.source.path
                );
                let old = vanilla
                    .iter()
                    .find(|p| p.search.eq_ignore_ascii_case(identity))
                    .unwrap();
                if campaign != "Vanilla" {
                    assert!(!old.can_export);
                    assert!(row.matches_key(&old.key));
                }
                if i == 0 {
                    config.founder.art_set = row.key.clone();
                    config.founder.portrait_pack = Some(file.clone());
                } else {
                    // Also exercise projects which saved the Workshop asset key before enabling compatibility.
                    let mut o: Officer = serde_json::from_value(
                        serde_json::json!({"forename":"An","surname":"Li","female":row.gender=="Female"}),
                    )?;
                    o.art_set = old.key.clone();
                    o.portrait_pack = Some(file.clone());
                    config.officers.push(o);
                }
            }
            let key = config.key();
            let officer = Officer::key(&key, 0);
            let pack = game::open_pack(&export::build(&game, config, output.path(), |_| {})?)?;
            for who in [key, officer] {
                let table = game::rows_at(&pack, &game::db_path("campaign_character_arts", &who))?;
                let art = game::field(&table[0], "card");
                assert_eq!(art, format!("{who}_portrait"));
                for role in [
                    format!("stills/unitcards/{art}.png"),
                    format!("stills/halfbody_large/{art}.png"),
                    "composites/large_panel/norm/noanim.png".into(),
                    "composites/small_panel/norm/noanim.png".into(),
                ] {
                    let path = format!("ui/characters/{art}/{role}");
                    let pic = read_preview(&pack, 0, &path).or_else(|| {
                        path.strip_suffix("/noanim.png")
                            .and_then(|base| read_preview(&pack, 0, &format!("{base}/norm.png")))
                    });
                    assert!(
                        pic.is_some(),
                        "{campaign} {path} should contain visible pixels"
                    );
                }
            }
            eprintln!("{campaign}: verified founder and officer exports");
        }
        Ok(())
    }
}
