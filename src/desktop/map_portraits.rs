use std::{collections::HashMap, sync::Arc};

use gpui::RenderImage;
use image::{Frame, ImageFormat, RgbaImage, imageops};
use rpfm_lib::files::pack::Pack;

use crate::{config::WARLORDS, game};

pub(super) struct WarlordPin {
    pub key: String,
    pub label: String,
    pub faction_name: String,
    pub position: (f32, f32),
    pub colours: [u32; 2],
    pub image: Option<Arc<RenderImage>>,
    /// The base game's leaders: their family, playstyle focus and its description.
    pub family: Option<&'static str>,
    pub focus: Option<String>,
    pub description: Option<String>,
}

pub(super) fn load(pack: &Pack) -> Vec<WarlordPin> {
    WARLORDS
        .iter()
        // 194 CE leaders have no seat on the 190 CE map.
        .filter(|w| w.family != crate::config::WarlordFamily::Start194)
        .map(|w| WarlordPin {
            key: w.faction.clone(),
            label: w.name.clone(),
            faction_name: w.name.clone(),
            position: (f32::from(w.x) / 892., f32::from(w.y) / 702.5),
            colours: [
                super::colour(&w.primary, super::LINE),
                super::colour(&w.secondary, super::GOLD),
            ],
            image: portrait(&[pack], &w.portrait, &w.portrait).map(render),
            family: Some(w.family.label()),
            focus: Some(w.focus.clone()).filter(|focus| !focus.is_empty()),
            description: Some(w.description.clone()).filter(|text| !text.is_empty()),
        })
        .collect()
}

pub(super) fn expanded(
    game: &game::Game,
    regions: &Pack,
    characters: &Pack,
    map: &crate::expanded::CampaignMap,
) -> Vec<WarlordPin> {
    let labels = game
        .relationship_labels([regions, characters])
        .unwrap_or_default();
    let portraits = crate::portraits::catalog(&game.pack, Some(characters)).unwrap_or_default();
    let faces: HashMap<_, _> = portraits
        .iter()
        .filter_map(|p| Some((p.key.as_str(), p.map_face()?)))
        .collect();
    let sources = [characters, regions, &game.pack];
    map.factions
        .iter()
        .map(|f| {
            let faction_name = labels
                .get(&format!("factions_screen_name_{}", f.key))
                .map(|name| name.trim())
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    crate::portraits::words(f.key.split("_faction_").last().unwrap_or(&f.key))
                });
            let leader = f
                .leader_names
                .iter()
                .filter_map(|k| labels.get(k))
                .map(|n| n.trim())
                .filter(|n| !n.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let label = if leader.is_empty() || faction_name == leader {
                faction_name.clone()
            } else {
                format!("{leader} · {faction_name}")
            };
            let image = faces
                .get(f.art_set.as_str())
                .and_then(|(folder, card)| portrait(&sources, folder, card))
                .or_else(|| {
                    ["mon_256", "mon_64", "mon_24"]
                        .iter()
                        .find_map(|size| png(&sources, &format!("{}/{size}.png", f.flag)))
                })
                .map(render);
            WarlordPin {
                key: f.key.clone(),
                label,
                faction_name,
                position: f.position,
                colours: f.colours,
                image,
                family: None,
                focus: None,
                description: None,
            }
        })
        .collect()
}

fn render(mut pixels: RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2); // GPUI takes BGRA.
    }
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}

fn png(packs: &[&Pack], path: &str) -> Option<RgbaImage> {
    packs.iter().find_map(|pack| {
        let bytes = game::raw(pack, path).ok()?;
        Some(
            image::load_from_memory_with_format(&bytes, ImageFormat::Png)
                .ok()?
                .into_rgba8(),
        )
    })
}

fn portrait(packs: &[&Pack], folder: &str, card: &str) -> Option<RgbaImage> {
    ["bobbleheads/large", "bobbleheads", "mini/large", "mini"]
        .into_iter()
        .find_map(|variant| {
            let image = ["", "faces/"].into_iter().find_map(|face| {
                png(
                    packs,
                    &format!("ui/characters/{folder}/stills/{variant}/{face}{card}.png"),
                )
            })?;
            if !variant.starts_with("bobbleheads") {
                return Some(image);
            }
            // The large headshots share a 134 × 220 canvas with space above the headdress.
            // Frame the face in a 96 × 96 square, proportionally for the smaller variant.
            let (width, height) = image.dimensions();
            let side = (width * 96 / 134).clamp(1, width.min(height));
            let x = (width - side) / 2;
            let y = (height * 2 / 5).min(height - side);
            Some(imageops::crop_imm(&image, x, y, side, side).to_image())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder, Rgba, codecs::png::PngEncoder};

    #[test]
    #[ignore = "requires the installed game and 190 Expanded Workshop packs"]
    fn expanded_map_distinguishes_warlord_seats_from_available_starts() -> anyhow::Result<()> {
        use crate::expanded;
        let game = game::Game::open(&game::discover_game().expect("Three Kingdoms installation"))?;
        let [regions, characters] = expanded::packs(&game::workshop_packs())?;
        let regions = game::open_pack(&regions)?;
        let map = expanded::catalog(&regions)?;
        let pins = super::expanded(&game, &regions, &game::open_pack(&characters)?, &map);
        for faction in [
            "goguryeo",
            "bakaja",
            "shitla",
            "buyeo",
            "korea_ye",
            "gaya",
            "tamno",
            "xianbei_kuitou",
        ] {
            let key = format!("ironic_faction_{faction}");
            let pin = pins
                .iter()
                .find(|p| p.key == key)
                .expect("Missing Expanded faction");
            assert!(pin.image.is_some(), "Missing map artwork for {key}");
            assert!(!pin.label.is_empty());
            assert!(map.unavailable.iter().any(|s| s.owner == key));
            eprintln!("{key}: {} at {:?}", pin.label, pin.position);
        }
        // Buyeo has no frontend coordinates. Its map marker belongs on its own land.
        let buyeo = pins
            .iter()
            .find(|p| p.key == "ironic_faction_buyeo")
            .unwrap();
        assert!(map.unavailable.iter().any(|s| s.owner == buyeo.key
            && (f32::from(s.x) / 892., f32::from(s.y) / 702.5) == buyeo.position));
        let markers: Vec<_> = [
            "3k_main_faction_xindu",
            "3k_main_faction_yellow_turban_generic",
            "ironic_faction_su_dai",
            "ironic_faction_hu_mao",
        ]
        .iter()
        .map(|key| pins.iter().find(|p| &p.key == key).unwrap().position)
        .collect();
        for (i, pos) in markers.iter().enumerate() {
            assert!(!markers[..i].contains(pos));
        }
        assert!(pins.iter().all(|p| !p.key.ends_with("_separatists")));
        for city in [
            "dongokjeo",
            "baekje",
            "gyeongju",
            "hyunto",
            "kimhae",
            "wuyuan",
        ] {
            assert!(
                !map.sites
                    .iter()
                    .any(|s| s.key == format!("ironic_region_{city}_capital")),
                "Wrongly selectable: {city}"
            );
        }
        for key in [
            "3k_dlc06_jiameng_pass",
            "3k_dlc06_hulao_pass",
            "3k_main_luoyang_capital",
        ] {
            assert!(map.unavailable.iter().any(|s| s.key == key));
            assert!(!map.sites.iter().any(|s| s.key == key));
        }
        for (key, owner) in [
            ("lelang_capital", crate::config::HAN),
            ("xi_resource_1", "rebels"),
            ("hanseong_capital", "3k_dlc04_faction_rebels"),
        ] {
            assert!(
                map.sites
                    .iter()
                    .any(|s| s.key == format!("ironic_region_{key}")
                        && s.owner.as_deref() == Some(owner)),
                "Missing eligible start: {key}"
            );
        }
        eprintln!(
            "{} faction pins, {} with artwork, {} unavailable settlements, {} eligible starts",
            pins.len(),
            pins.iter().filter(|p| p.image.is_some()).count(),
            map.unavailable.len(),
            map.sites.len()
        );
        Ok(())
    }

    #[test]
    fn map_pins_prefer_a_face_crop_and_fall_back_to_square_miniatures() {
        let mut pack = game::new_pack("portraits.pack");
        let add = |pack: &mut Pack, variant: &str, image: RgbaImage| {
            let mut bytes = Vec::new();
            PngEncoder::new(&mut bytes)
                .write_image(
                    image.as_raw(),
                    image.width(),
                    image.height(),
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
            game::add(
                pack,
                &format!("ui/characters/leader/stills/{variant}/leader.png"),
                &bytes,
            )
            .unwrap();
        };
        add(&mut pack, "mini/large", RgbaImage::new(48, 48));
        game::add(
            &mut pack,
            "ui/characters/leader/stills/bobbleheads/large/leader.png",
            b"invalid",
        )
        .unwrap();
        assert_eq!(
            portrait(&[&pack], "leader", "leader").unwrap().dimensions(),
            (48, 48)
        );

        let face = RgbaImage::from_fn(134, 220, |x, y| Rgba([x as u8, y as u8, 0, 255]));
        add(&mut pack, "bobbleheads/large", face);
        let pin = portrait(&[&pack], "leader", "leader").unwrap();
        assert_eq!(pin.dimensions(), (96, 96));
        assert_eq!(pin.get_pixel(48, 48), &Rgba([67, 136, 0, 255]));
    }
}
