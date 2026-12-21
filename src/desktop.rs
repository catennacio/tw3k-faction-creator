use std::{
    borrow::Cow,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use anyhow::{Context as _, Result};
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Application, AssetSource, Bounds, Context, Div,
    Entity, FocusHandle, Hsla, ObjectFit, PathPromptOptions, Pixels, Point, Render, RenderImage,
    Rgba, ScrollHandle, ScrollWheelEvent, SharedString, Stateful, StyledImage as _, Subscription,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, ease_in_out, img, linear_color_stop,
    linear_gradient, point, prelude::*, px, relative, rgb, rgba, size, svg,
};
use gpui_component::{
    Disableable, Root, Selectable, Sizable, Theme, ThemeMode, WindowExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
    input::{Input, InputEvent, InputState},
    menu::DropdownMenu as _,
    scroll::{Scrollbar, ScrollbarAxis, ScrollbarShow},
    select::{SearchableVec, Select, SelectEvent, SelectState},
};
use rpfm_lib::files::{Container, pack::Pack};

use crate::{
    config::{
        Attribute, CLASSES, Config, HEPU, SETTLEMENTS, Seat, Settlement, Variant, WarlordFamily,
        output_dir,
    },
    expanded, export,
    game::{self, Career, EquipmentCatalog, Game, MAP_IMAGE, Trait, TraitCategory},
    portraits::{self, Portrait},
    trom,
};

mod attribute_preview;
mod campaign_setup;
mod catalog;
use campaign_setup::{Campaign, CampaignPreview};
mod equipment_picker;
mod folders;
mod founder_options;
mod founder_seat;
mod game_font;
mod historical_cards;
mod hover_card;
mod lazy_cards;
mod map_portraits;
mod military_picker;
mod portrait_picker;
mod unit_tooltip;
mod visible_images;
use portrait_picker::{Gallery, PortraitFilters};
mod name_generator;
mod officer_card;
mod officer_library;
mod relationship_editor;
mod save_repair_panel;
mod skill_editor;
mod skill_tree;
mod text_size;
use text_size::{TextSize, ui_length};
#[cfg(any(windows, target_os = "macos"))]
mod updater;
mod voice_player;
mod warlord_picker;
use catalog::{Catalog, CatalogPage, RARITIES, TRAIT_CATEGORIES};
use equipment_picker::EquipmentFilters;
use folders::Folder;
use game_font::GameHeadingFont;
use military_picker::UnitFilters;
use name_generator::Gender;
use officer_library::{CourtView, Leave};

/// Portrait tiles that load artwork before the grid has been laid out.
const PORTRAIT_WINDOW: usize = 24;
// The app's palette. Interface code uses only these; the game-replica tooltips and
// character sheet keep the game's own colours, named in their modules.
const INK: u32 = 0x0d141a;
const RAIL: u32 = 0x101a22;
const CARD: u32 = 0x15232e;
const LIFT: u32 = 0x1e303c;
const LINE: u32 = 0x2d4251;
const PAPER: u32 = 0xece3cf;
const MUTED: u32 = 0xa8b4b7;
const GOLD: u32 = 0xd9b46a;
/// The most the Starting gold field accepts.
const MAX_STARTING_GOLD: u32 = 1_000_000_000;
const GOLD_HOVER: u32 = 0xe6c584;
const JADE: u32 = 0x7cc4a3;
const CINNABAR: u32 = 0xeb967e;
/// The settlement map's size filters: every settlement, or only the cities and counties
/// of commanderies with one (or no) county, two, or three or more.
const CITY_SIZES: [&str; 4] = ["Any size", "1 county", "2 counties", "3+ counties"];
/// The settlement map's kind filters: cities and counties, or either alone.
const SITE_KINDS: [&str; 3] = ["Cities & counties", "Cities only", "Counties only"];
/// The ring around a selectable city whose commandery has two counties.
const LARGE_CITY: u32 = 0x7fb2e5;
/// The ring around a selectable city whose commandery has three or more counties.
const GREAT_CITY: u32 = 0xb89ce6;
/// The border and fill of a selected control, tile or the founder's card.
const SELECTED_LINE: u32 = 0x806742;
const SELECTED_FILL: u32 = 0x343122;
/// A control's border under the pointer.
const HOVER_LINE: u32 = 0x597080;
/// The track of a switch that is on.
const SWITCH_ON: u32 = 0x3f7f66;
/// The dimming behind popups and the busy overlay.
const SCRIM: u32 = 0x000000b8;
/// Gains and losses in tooltips, as the game shows them.
const GAIN: u32 = 0x5fcf4a;
const LOSS: u32 = 0xd05a4e;
/// Gold flavour and description text in tooltips, like the game's gold italics.
const FLAVOUR: u32 = 0xc8a85a;
/// Legendary characters' names, in the game's gold.
const LEGENDARY_GOLD: u32 = 0xd2ab55;
const RAIL_WIDTH: f32 = 190.;
const PAGE_PAD: f32 = 20.;
const APP_ICON_SIZE: f32 = 32.;

#[derive(Clone, Default)]
struct Artwork {
    packs: Arc<RwLock<HashMap<usize, Arc<Pack>>>>,
    portraits: Arc<RwLock<HashMap<usize, Arc<portrait_picker::ComposedAssets>>>>,
    next: Arc<AtomicUsize>,
}

impl Artwork {
    fn register(&self, pack: Arc<Pack>) -> usize {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.packs.write().unwrap().insert(id, pack);
        id
    }

    /// The pack at `path`, shared with whoever already has it open for artwork.
    fn open(&self, path: &Path) -> Result<Arc<Pack>> {
        let wanted = path.to_string_lossy().replace('\\', "/");
        let open = self.packs.read().unwrap();
        if let Some(pack) = open.values().find(|pack| pack.disk_file_path() == &wanted) {
            return Ok(pack.clone());
        }
        drop(open);
        Ok(Arc::new(game::open_pack(path)?))
    }

    fn discard(&self, id: usize) {
        self.packs.write().unwrap().remove(&id);
        self.portraits.write().unwrap().remove(&id);
    }

    /// Registers composed portraits, under `id` to replace what it held.
    fn register_portraits(
        &self,
        id: Option<usize>,
        portraits: portrait_picker::ComposedAssets,
    ) -> usize {
        let id = id.unwrap_or_else(|| self.next.fetch_add(1, Ordering::Relaxed));
        self.portraits
            .write()
            .unwrap()
            .insert(id, Arc::new(portraits));
        id
    }
}

impl AssetSource for Artwork {
    fn load(&self, key: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(icon) = rail_icon(key) {
            return Ok(Some(Cow::Borrowed(icon)));
        }
        if let Some((inner, size)) = key.rsplit_once(FIT_SUFFIX)
            && let Ok(size) = size.parse::<u32>()
        {
            return Ok(self
                .load(inner)?
                .map(|bytes| Cow::Owned(fitted_image(bytes.into_owned(), size))));
        }
        if key == "icons/loader.svg" {
            return Ok(Some(Cow::Borrowed(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 3a9 9 0 1 1-9 9" fill="none" stroke="black" stroke-width="3" stroke-linecap="round"/></svg>"#)));
        }
        let Some((id, path)) = key
            .strip_prefix("forge-art/")
            .and_then(|rest| rest.split_once('/'))
        else {
            return Ok(None);
        };
        let Ok(id) = id.parse::<usize>() else {
            return Ok(None);
        };
        let (path, trim) = if let Some(path) = path.strip_suffix(CARD_SUFFIX) {
            (path, Some(Some(CARD_ASPECT)))
        } else if let Some(path) = path.strip_suffix(TRIM_SUFFIX) {
            (path, Some(None))
        } else {
            (path, None)
        };
        let pack = self.packs.read().unwrap().get(&id).cloned();
        if let Some(pack) = pack {
            let bytes = game::raw(&pack, path)?;
            return Ok(Some(Cow::Owned(match trim {
                Some(aspect) => trimmed_image(bytes, aspect),
                None => bytes,
            })));
        }
        let portraits = self.portraits.read().unwrap().get(&id).cloned();
        match portraits {
            Some(portraits) => Ok(portraits.load(path)?.map(Cow::Owned)),
            None => Ok(None),
        }
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

struct Library {
    game: Arc<Game>,
    art_id: usize,
    map_portraits: Vec<map_portraits::WarlordPin>,
    careers: Result<Vec<Career>, String>,
    trom_careers: Option<Result<Vec<Career>, String>>,
    catalog: Result<CharacterCatalog, String>,
    trom_catalog: Option<Result<CharacterCatalog, String>>,
    trom_art: Option<[usize; 2]>,
    /// Class descriptions by subtype, for the career card.
    class_text: std::collections::BTreeMap<String, String>,
    /// Commandery and building names for the settlement map's hover cards.
    settlement_text: game::Localization,
    /// Every region of the base campaign with its settlement's main building at the start.
    regions: Vec<crate::startpos::RegionStart>,
}

struct ExpandedMap {
    map: expanded::CampaignMap,
    pins: Vec<map_portraits::WarlordPin>,
    art: [usize; 2],
    /// MTU's pack, where 190 Expanded's `3k_mtu_` equipment finds its icons.
    mtu_art: Option<(usize, Arc<Pack>)>,
    careers: Result<Vec<Career>, String>,
    catalog: Result<CharacterCatalog, String>,
    /// 190 Expanded's own commandery and building names, over the base game's.
    settlement_text: game::Localization,
    /// Every region of 190 Expanded's campaign with its settlement's main building.
    regions: Vec<crate::startpos::RegionStart>,
}

struct CharacterCatalog {
    attributes: Result<game::attributes::AttributeCatalog, String>,
    /// What each attribute does in this campaign.
    attribute_effects: Result<game::attribute_effects::AttributeEffects, String>,
    traits: Result<Vec<Trait>, String>,
    equipment: Result<EquipmentCatalog, String>,
    skills: Result<game::skills::SkillCatalog, String>,
    historical: Result<game::historical_builds::HistoricalBuilds, String>,
    units: Result<game::units::UnitCatalog, String>,
    voices: Result<Vec<game::voices::Voice>, String>,
}

impl CharacterCatalog {
    /// `extra` packs only add to the attribute effects.
    fn read(game: &Game, packs: Option<[&Pack; 2]>, extra: &[&Pack]) -> Result<Self> {
        let data = game.campaign_ceos(packs)?;
        let equipment = data.equipment().map_err(|e| format!("{e:#}"));
        let skills = game
            .skill_trees(packs.as_slice().as_flattened())
            .map_err(|e| format!("{e:#}"));
        let units = game
            .unit_catalog(packs.as_slice().as_flattened())
            .map_err(|e| format!("{e:#}"));
        let historical = equipment
            .as_ref()
            .and_then(|equipment| {
                skills
                    .as_ref()
                    .map(|skills| data.historical_builds(equipment, Some(skills)))
            })
            .map_err(Clone::clone)
            .and_then(|result| result.map_err(|e| format!("{e:#}")));
        let voices = game::voices::catalog(&crate::unlocks::Sources::new(
            &game.pack,
            packs.into_iter().flatten(),
        ))
        .map_err(|e| format!("{e:#}"));
        let mut equipment = equipment;
        if let (Ok(items), Ok(builds)) = (&mut equipment, &historical) {
            // Names are only a caption, so items keep no owner when they can't be read.
            let names = game
                .relationship_labels(packs.into_iter().flatten())
                .and_then(|loc| {
                    let sources =
                        crate::unlocks::Sources::new(&game.pack, packs.into_iter().flatten());
                    game::historical_officers::catalog(&sources, &loc)
                })
                .map(|recruits| {
                    recruits
                        .into_iter()
                        .map(|(key, recruit)| (key, recruit.name))
                        .collect()
                })
                .unwrap_or_default();
            let starters = builds.unique_starters(items, &names);
            game::name_owners(items, &starters);
        }
        Ok(Self {
            attributes: data.attributes().map_err(|e| format!("{e:#}")),
            attribute_effects: data
                .attribute_effects(extra)
                .map(|effects| effects.with_descriptions(game.attribute_descriptions()))
                .map_err(|e| format!("{e:#}")),
            traits: data.traits().map_err(|e| format!("{e:#}")),
            equipment,
            skills,
            historical,
            units,
            voices,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Identity,
    Officers,
    Relationships,
    Settlement,
    Review,
    /// The officer library, shared by every project; opened from its own rail button.
    Library,
}

/// Text sizes for everything that isn't a heading. Every text uses one of these:
/// - [`TEXT_TINY`]: the densest labels on the character sheet, such as equipment slots.
/// - [`TEXT_CAPTION`]: captions, field labels and small controls.
/// - [`TEXT_SMALL`]: status lines, badges, sheet section labels and tooltip notes.
/// - [`TEXT_BODY`]: body text, buttons and tooltip text.
/// - [`TEXT_BASE`]: the window's default size and values that stand out.
/// - [`TEXT_NAME`]: a bold name on a card or tooltip.
const TEXT_TINY: f32 = 10.;
const TEXT_CAPTION: f32 = 12.;
const TEXT_SMALL: f32 = 13.;
const TEXT_BODY: f32 = 14.;
const TEXT_BASE: f32 = 15.;
const TEXT_NAME: f32 = 16.;

/// Heading sizes. Every heading uses one of three:
/// - [`PAGE_TITLE_SIZE`]: a page's title, including sub-pages such as the officer library
///   and the historical recruit list.
/// - [`SECTION_TITLE_SIZE`]: a panel, popup or overlay title.
/// - [`ITEM_TITLE_SIZE`]: the name on a card or tile.
const PAGE_TITLE_SIZE: f32 = 32.;
const SECTION_TITLE_SIZE: f32 = 24.;
const ITEM_TITLE_SIZE: f32 = 20.;

/// The rail's page icons, served by [`Artwork`]. They share one 24-unit grid, a
/// 2-unit stroke with round ends, and solid fills, after the banner in the app icon.
fn rail_icon(key: &str) -> Option<&'static [u8]> {
    macro_rules! icon {
        ($body:literal) => {
            concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="black" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</svg>"
            )
            .as_bytes()
        };
    }
    Some(match key {
        // A hanging banner: a rod with two finials and a pennant ending in a point.
        "icons/flag.svg" => icon!(
            r#"<path d="M3 3.5H21" fill="none"/><circle cx="3" cy="3.5" r="0.6"/><circle cx="21" cy="3.5" r="0.6"/><path d="M6 5.5H18V18L12 21L6 18Z" stroke="none"/>"#
        ),
        // A court: an official's winged hat above a seated figure's shoulders.
        "icons/court.svg" => icon!(
            r#"<path d="M2.5 6.5H21.5" fill="none"/><path d="M8 7V4.5Q8 3 9.5 3H14.5Q16 3 16 4.5V7Z" stroke="none"/><circle cx="12" cy="11" r="3" stroke="none"/><path d="M4.5 21.5Q4.5 15.5 12 15.5Q19.5 15.5 19.5 21.5Z" stroke="none"/>"#
        ),
        // Two figures, linked.
        "icons/relationships.svg" => icon!(
            r#"<circle cx="7.5" cy="7" r="3" stroke="none"/><circle cx="16.5" cy="7" r="3" stroke="none"/><path d="M1.5 19.5Q1.5 13 7.5 13Q10.5 13 12 14.6Q13.5 13 16.5 13Q22.5 13 22.5 19.5Z" stroke="none"/>"#
        ),
        // A walled city gate under a tiered roof.
        "icons/settlement.svg" => icon!(
            r#"<path d="M2 9.5L12 4L22 9.5Z"/><path d="M4 11.5H20V21H14.5V16.5Q14.5 14 12 14Q9.5 14 9.5 16.5V21H4Z" stroke="none"/><path d="M2.5 21H21.5" fill="none"/>"#
        ),
        // A county: one thatched hut, its door open, simpler than the city's walled gate.
        "icons/county.svg" => icon!(
            r#"<path d="M2.5 12L12 4.5L21.5 12Z"/><path d="M6 12.5H18V20.5H14V16Q14 14.5 12 14.5Q10 14.5 10 16V20.5H6Z" stroke="none"/>"#
        ),
        // An arrow rising out of a tray.
        "icons/export.svg" => icon!(
            r#"<path d="M12 3.5V13" fill="none"/><path d="M7.5 8L12 3.5L16.5 8" fill="none"/><path d="M3 13.5H8.5V16.5H15.5V13.5H21V21H3Z" stroke="none"/>"#
        ),
        _ => return None,
    })
}

impl Page {
    /// Each page's rail title and icon, served by [`rail_icon`].
    const ALL: [(Self, &'static str, &'static str); 5] = [
        (Self::Identity, "Faction", "icons/flag.svg"),
        (Self::Officers, "Court", "icons/court.svg"),
        (
            Self::Relationships,
            "Relationships",
            "icons/relationships.svg",
        ),
        (Self::Settlement, "Settlement", "icons/settlement.svg"),
        (Self::Review, "Review & export", "icons/export.svg"),
    ];

    /// The page's rail icon; the officer library has none.
    fn icon(self) -> Option<&'static str> {
        Self::ALL
            .iter()
            .find(|(page, ..)| *page == self)
            .map(|(.., icon)| *icon)
    }
}

/// Catalogs that open in a popup over the character editor.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Popup {
    Career,
    Portrait,
    Traits,
    /// One equipment slot, showing only items the character's class can equip.
    Equipment(&'static str),
    /// Personal details: name, age and the other identity fields.
    Details,
    /// The skill tree editor.
    Skills,
    /// The units the character brings as a retinue.
    Military,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharacterTab {
    /// No tab open below the character sheet. Personal details are edited in a popup.
    Identity,
}

/// A list's scroll positions, results page and search text.
struct ListPlace {
    workspace: Point<Pixels>,
    results: Point<Pixels>,
    results_page: usize,
    query: String,
}

struct Editor {
    text_size: TextSize,
    text_size_save_failed: bool,
    config: Config,
    saved_project: Config,
    close_prompt_open: bool,
    game_path: Option<PathBuf>,
    artwork: Artwork,
    heading_font: Option<GameHeadingFont>,
    library: Option<Library>,
    expanded_map: Option<Result<ExpandedMap, String>>,
    expanded_loading: bool,
    /// 190 Expanded's region and character packs, registered for artwork as soon as they
    /// open so portraits need not wait for the rest of the campaign to read.
    expanded_art: Option<[usize; 2]>,
    campaign_preview: Option<CampaignPreview>,
    /// The step the game loader is on, written by its background thread.
    load_stage: Arc<std::sync::Mutex<String>>,
    /// Whether a timer is redrawing the loading overlay.
    load_ticker: bool,
    source: Option<PathBuf>,
    galleries: HashMap<Option<PathBuf>, Result<Gallery, String>>,
    pending_galleries: std::collections::HashSet<Option<PathBuf>>,
    /// Held while a gallery is built. Each build decodes thousands of full-size images,
    /// and builds running side by side raise the peak the allocator then keeps.
    gallery_builds: Arc<std::sync::Mutex<()>>,
    gallery_epoch: u64,
    workshop: Vec<PathBuf>,
    show_workshop: bool,
    source_request: u64,
    source_error: Option<String>,
    loading: bool,
    error: Option<String>,
    output: PathBuf,
    project_folder: Option<PathBuf>,
    exported: Option<PathBuf>,
    exporting: bool,
    export_status: Option<String>,
    page: Page,
    slot: &'static str,
    equipment_filters: EquipmentFilters,
    unit_filters: UnitFilters,
    sheet_tab: skill_tree::SheetTab,
    attribute_mode: crate::startpos::Mode,
    /// The character sheet shows attributes at rank 10, with every reachable skill learned.
    attributes_at_lv10: bool,
    /// The header attribute whose base value is being edited.
    editing_attribute: Option<usize>,
    /// The text an attribute box held when editing began, which Escape puts back.
    attribute_edit_original: String,
    /// The skill tree node being inspected.
    skill_node: Option<String>,
    skill_template_preview: Option<String>,
    skill_candidate: Option<String>,
    trait_category: Option<TraitCategory>,
    /// The trait popup's Scope filter: traits with an effect at this scope.
    trait_scope: game::career_search::Scope,
    /// The trait popup's Sort by choice.
    trait_sort: game::career_search::Sort,
    /// The trait clicked in the trait popup, shown in full beside the cards.
    trait_candidate: Option<String>,
    /// The career clicked in the career popup, shown in full beside the cards.
    career_candidate: Option<String>,
    /// Plays voice samples; started the first time one is played.
    voice_player: Option<voice_player::VoicePlayer>,
    /// Why the last voice sample did not play.
    voice_problem: Option<String>,
    /// The unit clicked in the Military popup, shown above the cards.
    unit_candidate: Option<String>,
    /// Retinue slots in the Military popup left empty between chosen units, after removing
    /// one, so that the next unit added can take its place. The saved retinue has no gaps.
    retinue_gaps: std::collections::BTreeSet<usize>,
    career_filters: game::career_search::CareerFilters,
    portrait_filters: PortraitFilters,
    city_filter: &'static str,
    /// Which settlements the map shows by their commandery's county count: one of
    /// [`CITY_SIZES`].
    size_filter: &'static str,
    /// Whether the settlement map shows cities, counties or both: one of [`SITE_KINDS`].
    kind_filter: &'static str,
    results_page: usize,
    workshop_page: usize,
    workspace_scroll: ScrollHandle,
    results_scroll: ScrollHandle,
    /// Where the Roster or Officer Library list was when a card opened the character
    /// screen, so going back returns to the same spot.
    list_place: Option<ListPlace>,
    career_scroll: ScrollHandle,
    /// The open catalog popup, with the tab to return to afterwards.
    popup: Option<(Popup, CharacterTab)>,
    /// The popup's size once the user has resized it, and the drag in progress
    /// (pointer and size when it started).
    popup_size: Option<gpui::Size<Pixels>>,
    /// The same for the skill tree popup, which opens as large as the window allows.
    skill_popup_size: Option<gpui::Size<Pixels>>,
    popup_drag: Option<(Point<Pixels>, gpui::Size<Pixels>)>,
    /// The project as it was when the popup opened, then after each change made in it
    /// (serialized for comparison), so Undo can step back through them. A portrait can
    /// also change the character's name and gender, so the whole project is kept.
    popup_history: Vec<(String, Config)>,
    /// Focus for the open popup, so Escape reaches it even when nothing inside is focused.
    popup_focus: FocusHandle,
    /// Frames left for the open popup's list to scroll its selected item into view.
    reveal_passes: u8,
    /// The character on the character screen as opened or last saved, so leaving knows
    /// whether there are changes to confirm.
    character_baseline: Option<(Seat, String)>,
    /// The project when that baseline was taken, so Don't save can put the character back.
    character_snapshot: Option<Config>,
    /// While a saved officer from the library is on the character screen, the editor works
    /// on a stand-in project holding just that officer; this keeps the real project.
    library_edit: Option<(uuid::Uuid, Config)>,
    /// While a historical character from Copy a historical officer or Recruit historical
    /// officers is on the character screen, read-only, the list to go back to.
    historical_preview: Option<CourtView>,
    /// Origin and saved project while the player edits a prospective first founder.
    founder_draft: Option<(Page, Config)>,
    /// A Roster officer opened for editing with Edit. Its library edit stays out of the
    /// library until saved, over the original or as a new officer.
    roster_edit: bool,
    /// The Officer Library's sort: the key and whether ascending.
    library_sort: officer_library::OfficerSort,
    /// The Officer Library page's class filter (a class subtype), or every class.
    library_class: Option<&'static str>,
    /// How Starting officers sorts the court.
    court_sort: officer_library::OfficerSort,
    /// The Roster court list's class filter (a class subtype), or every class.
    court_class: Option<&'static str>,
    /// The Officer Library and the Roster court show officers at rank 10, with every
    /// reachable skill learned; each list sorts by what it shows.
    library_at_lv10: bool,
    court_at_lv10: bool,
    /// Copy a historical officer's and Recruit historical officers' sort, class filter and
    /// level 10 view, as the Officer Library's; each list keeps its own.
    copy_filters: historical_cards::HistoricalFilters,
    recruit_filters: historical_cards::HistoricalFilters,
    /// Copy a historical officer's cards near the visible area, and the builds they show,
    /// filled while rendering.
    historical_cards: lazy_cards::LazyCards,
    historical_cache: std::cell::RefCell<historical_cards::HistoricalCache>,
    workshop_scroll: ScrollHandle,
    scale_factor: f32,
    app_icon: Option<Arc<RenderImage>>,
    /// The founder's flag is held in front of the portrait while the mouse is down on it.
    flag_raised: bool,
    zoom: f32,
    map_scroll: ScrollHandle,
    map_view_size: gpui::Size<Pixels>,
    /// A drag panning the settlement map: where it started, the map's scroll offset then,
    /// and the button held.
    map_drag: Option<(Point<Pixels>, Point<Pixels>, gpui::MouseButton)>,
    /// Whether the current or last press moved the map, so releasing it over a settlement
    /// doesn't also select it.
    map_dragged: bool,
    warlords: bool,
    /// Whether the settlement screen shows its right panel; hidden, the map takes the width.
    site_panel: bool,
    playstyle_family: WarlordFamily,
    inspecting: Option<String>,
    /// Portrait tiles in or near view. Only these load artwork, so the unpaged grid
    /// doesn't compose every portrait at once.
    portrait_window: std::ops::Range<usize>,
    /// The portrait picker's images, dropped with the picker. See [`VisibleImages`].
    portrait_images: std::cell::RefCell<Option<Entity<visible_images::VisibleImages>>>,
    /// Whether this render drew the portrait picker.
    portrait_images_drawn: std::cell::Cell<bool>,
    /// Career and equipment cards render in full only near the visible area.
    career_cards: lazy_cards::LazyCards,
    equipment_cards: lazy_cards::LazyCards,
    trait_cards: lazy_cards::LazyCards,
    skill_cards: lazy_cards::LazyCards,
    skill_filters: skill_editor::SkillFilters,
    /// How the skill popup orders its choices.
    skill_sort: skill_editor::SkillSort,
    motion: usize,
    /// The faction name, then the primary and secondary colours.
    fields: [Entity<InputState>; 3],
    /// The faction's starting treasury; empty keeps the game's own amount.
    gold_field: Entity<InputState>,
    colour_pickers: [Entity<ColorPickerState>; 2],
    officer_editor: Option<founder_options::OfficerEditor>,
    court_view: CourtView,
    saved_officers: officer_library::SavedOfficers,
    officer_notice: Option<(String, u32)>,
    relationship_editor: relationship_editor::RelationshipEditor,
    #[cfg(any(windows, target_os = "macos"))]
    update_status: updater::Status,
    search: Entity<InputState>,
    pack_search: Entity<InputState>,
    /// The Roster's court list has its own search, apart from the library list's.
    court_search: Entity<InputState>,
    court_scroll: ScrollHandle,
    subscriptions: Vec<Subscription>,
}

impl Editor {
    /// A page title led by the page's rail icon. Every page title shares one size and sits
    /// `gap_3` above the content (a `gap_2` column adds `mb_1` to its title row), so
    /// switching pages leaves the content in place.
    fn page_heading(&self, page: Page, text: impl Into<SharedString>) -> Div {
        let icon_size = px(PAGE_TITLE_SIZE * self.text_size.factor() * 0.75);
        row_ui()
            .min_w_0()
            .items_center()
            .gap_3()
            .children(page.icon().map(|icon| {
                svg()
                    .path(icon)
                    .size(icon_size)
                    .flex_shrink_0()
                    .text_color(rgb(MUTED))
            }))
            .child(self.heading(text, PAGE_TITLE_SIZE))
    }

    fn heading(&self, text: impl Into<SharedString>, size: f32) -> Div {
        self.heading_in(text, size, PAPER)
    }

    /// A heading in the game's font, drawn in `colour`.
    fn heading_in(&self, text: impl Into<SharedString>, size: f32, colour: u32) -> Div {
        let text = text.into();
        let size = size * self.text_size.factor();
        let height = px(size * 1.16);
        let element = row_ui()
            .min_w_0()
            .max_w_full()
            .h(height)
            .min_h(height)
            .items_center()
            .overflow_hidden();
        let pixel_em = (size * self.scale_factor).round() as u16;
        if let Some(heading) = self
            .heading_font
            .as_ref()
            .and_then(|font| font.heading_in(text.as_ref(), pixel_em, colour))
        {
            return element.child(
                img(heading.image)
                    .w(px(size * heading.width_em))
                    .h(px(size * heading.height_em))
                    .max_w_full()
                    .object_fit(ObjectFit::Contain),
            );
        }
        element.child(
            div()
                .min_w_0()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(colour))
                .text_size(px(size))
                .line_height(height)
                .truncate()
                .child(text),
        )
    }

    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        artwork: Artwork,
        game_path: Option<PathBuf>,
        heading_font: Option<GameHeadingFont>,
        text_size: TextSize,
    ) -> Self {
        let defaults = Config::default();
        let config = Config {
            sect_name: name_generator::faction_name(
                defaults.variant,
                Some(Gender::Male),
                &defaults.sect_name,
            ),
            founder_pending: true,
            ..defaults
        };
        let fields = [
            config.sect_name.as_str(),
            config.primary_colour.as_str(),
            config.secondary_colour.as_str(),
        ]
        .map(|value| cx.new(|cx| InputState::new(window, cx).default_value(value.to_owned())));
        let gold_field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Game default")
                .default_value(
                    config
                        .starting_gold
                        .map_or_else(String::new, |gold| gold.to_string()),
                )
        });
        let colour_pickers = [&config.primary_colour, &config.secondary_colour].map(|hex| {
            cx.new(|cx| ColorPickerState::new(window, cx).default_value(rgb(colour(hex, LINE))))
        });
        let mut subscriptions = Vec::new();
        // Remember the window's size and place for the next launch.
        subscriptions.push(cx.observe_window_bounds(window, |_, window, cx| {
            save_window_bounds(window, cx);
        }));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search by name"));
        let court_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search the court"));
        let pack_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Filter packs by name or Workshop ID")
        });
        for (index, input) in fields.iter().enumerate() {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                move |editor, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        if index >= 1 {
                            let hex = value.trim().trim_start_matches('#');
                            if hex.len() == 6
                                && let Ok(colour) = u32::from_str_radix(hex, 16)
                            {
                                editor.colour_pickers[index - 1].update(cx, |picker, cx| {
                                    picker.set_value(rgb(colour), window, cx);
                                });
                            }
                        }
                        match index {
                            0 if editor.config.sect_name != value => {
                                editor.config.sect_name = value;
                                editor.config.faction_key = None;
                            }
                            0 => {}
                            1 => editor.config.primary_colour = value,
                            _ => editor.config.secondary_colour = value,
                        }
                        editor.exported = None;
                        cx.notify();
                    }
                },
            ));
        }
        subscriptions.push(cx.subscribe_in(
            &gold_field,
            window,
            |editor, input, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let value = input.read(cx).value().to_string();
                let digits: String = value.chars().filter(char::is_ascii_digit).collect();
                if digits != value {
                    input.update(cx, |input, cx| input.set_value(digits.clone(), window, cx));
                }
                // Too many digits for the treasury: hold at the largest amount.
                let gold = (!digits.is_empty()).then(|| {
                    digits
                        .parse::<u32>()
                        .unwrap_or(MAX_STARTING_GOLD)
                        .min(MAX_STARTING_GOLD)
                });
                if editor.config.starting_gold != gold {
                    editor.config.starting_gold = gold;
                    editor.exported = None;
                    cx.notify();
                }
            },
        ));
        for (index, picker) in colour_pickers.iter().enumerate() {
            subscriptions.push(cx.subscribe_in(
                picker,
                window,
                move |editor, _, event: &ColorPickerEvent, window, cx| {
                    if let ColorPickerEvent::Change(Some(colour)) = event {
                        let Rgba { r, g, b, .. } = Rgba::from(*colour);
                        let [r, g, b] = [r, g, b].map(|channel| (channel * 255.).round() as u8);
                        let hex = format!("{r:02X}{g:02X}{b:02X}");
                        editor.fields[index + 1].update(cx, |input, cx| {
                            input.set_value(hex, window, cx);
                        });
                    }
                },
            ));
        }
        subscriptions.push(cx.subscribe(&search, |editor, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                editor.set_results_page(0);
                cx.notify();
            }
        }));
        subscriptions.push(cx.subscribe(&court_search, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        subscriptions.push(cx.subscribe(&pack_search, |editor, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                editor.set_workshop_page(0);
                cx.notify();
            }
        }));
        let mut editor = Self {
            text_size,
            text_size_save_failed: false,
            saved_project: config.clone(),
            close_prompt_open: false,
            config,
            game_path,
            artwork,
            heading_font,
            library: None,
            expanded_map: None,
            expanded_loading: false,
            expanded_art: None,
            campaign_preview: None,
            load_stage: Default::default(),
            load_ticker: false,
            source: None,
            galleries: HashMap::new(),
            pending_galleries: Default::default(),
            gallery_builds: Default::default(),
            gallery_epoch: 0,
            workshop: Vec::new(),
            show_workshop: false,
            source_request: 0,
            source_error: None,
            loading: false,
            error: None,
            output: Folder::Export.load().unwrap_or_else(output_dir),
            project_folder: Folder::Project.load(),
            exported: None,
            exporting: false,
            export_status: None,
            page: Page::Identity,
            slot: "weapon",
            equipment_filters: EquipmentFilters::default(),
            unit_filters: UnitFilters::default(),
            sheet_tab: skill_tree::SheetTab::default(),
            attribute_mode: crate::startpos::Mode::Romance,
            attributes_at_lv10: false,
            editing_attribute: None,
            attribute_edit_original: String::new(),
            skill_node: None,
            skill_template_preview: None,
            skill_candidate: None,
            trait_category: None,
            trait_scope: Default::default(),
            trait_sort: Default::default(),
            trait_candidate: None,
            career_candidate: None,
            voice_player: None,
            voice_problem: None,
            unit_candidate: None,
            retinue_gaps: Default::default(),
            career_filters: Default::default(),
            portrait_filters: PortraitFilters::default(),
            city_filter: "All",
            size_filter: CITY_SIZES[0],
            kind_filter: SITE_KINDS[0],
            results_page: 0,
            workshop_page: 0,
            workspace_scroll: ScrollHandle::new(),
            results_scroll: ScrollHandle::new(),
            list_place: None,
            career_scroll: ScrollHandle::new(),
            popup: None,
            popup_size: None,
            skill_popup_size: None,
            popup_history: Vec::new(),
            popup_focus: cx.focus_handle(),
            reveal_passes: 0,
            character_baseline: None,
            character_snapshot: None,
            library_edit: None,
            historical_preview: None,
            founder_draft: None,
            roster_edit: false,
            library_sort: None,
            library_class: None,
            court_sort: None,
            court_class: None,
            library_at_lv10: false,
            copy_filters: Default::default(),
            recruit_filters: Default::default(),
            historical_cards: Default::default(),
            historical_cache: Default::default(),
            court_at_lv10: false,
            popup_drag: None,
            workshop_scroll: ScrollHandle::new(),
            scale_factor: window.scale_factor(),
            app_icon: None,
            flag_raised: false,
            zoom: 1.,
            map_scroll: ScrollHandle::new(),
            map_view_size: size(px(0.), px(0.)),
            map_drag: None,
            map_dragged: false,
            warlords: true,
            site_panel: true,
            playstyle_family: WarlordFamily::Han,
            inspecting: None,
            portrait_window: 0..PORTRAIT_WINDOW,
            portrait_images: Default::default(),
            portrait_images_drawn: Default::default(),
            career_cards: Default::default(),
            equipment_cards: Default::default(),
            trait_cards: Default::default(),
            skill_cards: Default::default(),
            skill_filters: Default::default(),
            skill_sort: Default::default(),
            motion: 0,
            fields,
            gold_field,
            colour_pickers,
            officer_editor: None,
            court_view: CourtView::Roster,
            saved_officers: Default::default(),
            officer_notice: None,
            relationship_editor: Default::default(),
            #[cfg(any(windows, target_os = "macos"))]
            update_status: updater::Status::Current,
            search,
            pack_search,
            court_search,
            court_scroll: ScrollHandle::new(),
            subscriptions,
        };
        editor.load_library();
        editor.reopen_last_project(window, cx);
        editor.load_game(cx);
        #[cfg(any(windows, target_os = "macos"))]
        editor.check_for_update(cx);
        editor
    }

    fn load_game(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.exporting {
            return;
        }
        self.loading = true;
        self.error = None;
        let chosen = self.game_path.clone();
        let artwork = self.artwork.clone();
        let stage = self.load_stage.clone();
        let report = move |text: String| {
            if let Ok(mut current) = stage.lock() {
                *current = text;
            }
        };
        let work = cx.background_executor().spawn(async move {
            let path = chosen.context("Choose the folder where Three Kingdoms is installed.")?;
            let game = Arc::new(Game::open_with(&path, &report)?);
            report("Loading campaign map portraits".into());
            let map_portraits = map_portraits::load(&game.pack);
            report("Finding Workshop packs".into());
            let workshop = game::workshop_packs();
            report("Reading careers".into());
            let careers = game.careers(&[]).map_err(|error| format!("{error:#}"));
            report("Reading traits, equipment and skills".into());
            let catalog =
                CharacterCatalog::read(&game, None, &[]).map_err(|error| format!("{error:#}"));
            let mut trom_art = None;
            let mut trom_careers = None;
            let trom_catalog = trom::packs(&workshop).ok().map(|[part_one, part_two]| {
                report("Reading TROM".into());
                (|| -> Result<_> {
                    let a = Arc::new(game::open_pack(&part_one)?);
                    let b = Arc::new(game::open_pack(&part_two)?);
                    trom_careers = Some(
                        game.careers(&[&a, &b])
                            .map_err(|error| format!("{error:#}")),
                    );
                    let catalog = CharacterCatalog::read(&game, Some([&a, &b]), &[]);
                    trom_art = Some([artwork.register(a), artwork.register(b)]);
                    let catalog = catalog?;
                    Ok(catalog)
                })()
                .map_err(|error| format!("{error:#}"))
            });
            report("Indexing artwork".into());
            let art_id = artwork.register(game.pack.clone());
            let class_text = game.class_descriptions();
            let settlement_text = game
                .settlement_labels(std::iter::empty::<&Pack>())
                .unwrap_or_default();
            let regions = game::template()
                .and_then(|template| crate::startpos::region_starts(&template, &game.pack))
                .unwrap_or_default();
            Ok::<_, anyhow::Error>((
                path,
                Library {
                    game,
                    art_id,
                    map_portraits,
                    careers,
                    trom_careers,
                    catalog,
                    trom_catalog,
                    trom_art,
                    class_text,
                    settlement_text,
                    regions,
                },
                workshop,
            ))
        });
        cx.spawn(async move |entity, cx| {
            let result = work.await;
            entity
                .update(cx, |editor, cx| {
                    editor.loading = false;
                    match result {
                        Ok((path, library, workshop)) => {
                            editor.game_path = Some(path);
                            if let Some(old) = editor.library.replace(library) {
                                editor.artwork.discard(old.art_id);
                                for id in old.trom_art.into_iter().flatten() {
                                    editor.artwork.discard(id);
                                }
                            }
                            editor.workshop = workshop;
                            editor.relationship_editor = Default::default();
                            editor.load_campaign_roster(cx);
                            editor.expanded_loading = false;
                            let mtu = match editor.expanded_map.take() {
                                Some(Ok(map)) => map.mtu_art.map(|(id, _)| id),
                                _ => None,
                            };
                            let art = editor.expanded_art.take().into_iter().flatten();
                            for id in art.chain(mtu) {
                                editor.artwork.discard(id);
                            }
                            editor.clear_galleries();
                            editor.load_expanded(cx);
                            editor.restore_portrait_source(cx);
                        }
                        Err(error) => editor.error = Some(format!("{error:#}")),
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
        cx.notify();
    }

    fn load_source(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let source = Some(game::real_path(&path));
        if self.galleries.get(&source).is_some_and(Result::is_err) {
            self.galleries.remove(&source);
        }
        self.browse_portraits(source, cx);
    }

    fn clear_galleries(&mut self) {
        for gallery in self.galleries.drain().filter_map(|(_, g)| g.ok()) {
            gallery.discard(&self.artwork);
        }
        self.source_error = None;
        self.pending_galleries.clear();
        self.gallery_epoch += 1;
        self.inspecting = None;
    }

    fn browse_portraits(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.source = path;
        self.source_request += 1;
        self.show_workshop = false;
        self.source_error = None;
        self.inspecting = None;
        self.set_results_page(0);
        self.refresh_galleries(cx);
        cx.notify();
    }

    /// Pages that list the Officer Library's characters with their portraits.
    fn shows_library_portraits(&self) -> bool {
        self.officer_editor.is_none()
            && (self.page == Page::Library
                || matches!(
                    self.court_view,
                    CourtView::Library | CourtView::PickFounder(_)
                ))
    }

    fn refresh_galleries(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = &self.library else { return };
        let overlays = if self.config.expanded_compat {
            if let Some(Err(e)) = &self.expanded_map {
                self.source_error = Some(e.clone());
                return;
            }
            let Some(ids) = self.expanded_art else { return };
            Some(ids)
        } else if self.config.trom_compat {
            let Some(ids) = lib.trom_art else {
                self.source_error =
                    Some("Install both TROM packs to browse TROM portraits.".into());
                return;
            };
            Some(ids)
        } else {
            None
        };
        let mut packs = vec![(lib.art_id, lib.game.pack.clone())];
        if let Some(ids) = overlays {
            let registry = self.artwork.packs.read().unwrap();
            for id in ids {
                packs.push((id, registry[&id].clone()));
            }
        }
        // Officers' packs too, so the starting officers list can show their portraits.
        let mut needed = vec![
            self.source.clone(),
            self.config.founder.portrait_pack.clone(),
            self.character().portrait_pack.clone(),
        ];
        for officer in &self.config.officers {
            if !needed.contains(&officer.portrait_pack) {
                needed.push(officer.portrait_pack.clone());
            }
        }
        // Historical builds use the campaign's own portraits.
        if (self.court_view.copies_historical() || self.court_view == CourtView::Historical)
            && !needed.contains(&None)
        {
            needed.push(None);
        }
        // Only request library packs while browsing saved officers. Retain completed reads
        // until their last reference disappears or the campaign changes.
        if self.shows_library_portraits() {
            for (_, officer) in self.saved_officers.entries() {
                if !needed.contains(&officer.portrait_pack) {
                    needed.push(officer.portrait_pack.clone());
                }
            }
        }
        self.galleries.retain(|path, gallery| {
            if needed.contains(path)
                || self
                    .saved_officers
                    .entries()
                    .any(|(_, officer)| &officer.portrait_pack == path)
            {
                return true;
            }
            if let Ok(gallery) = gallery {
                gallery.discard(&self.artwork);
            }
            false
        });
        for path in needed {
            if self.galleries.contains_key(&path) || !self.pending_galleries.insert(path.clone()) {
                continue;
            }
            // The characters already using this pack: their portraits are built first.
            let keys: Vec<String> = [&self.config.founder.character, self.character()]
                .into_iter()
                .chain(self.config.officers.iter().map(|o| &o.character))
                .chain(self.saved_officers.entries().map(|(_, o)| &o.character))
                .filter(|c| c.portrait_pack == path && !c.art_set.is_empty())
                .map(|c| c.art_set.clone())
                .collect();
            let artwork = self.artwork.clone();
            let epoch = self.gallery_epoch;
            let mut providers = packs.clone();
            let chosen = path.clone();
            let builds = self.gallery_builds.clone();
            let executor = cx.background_executor().clone();
            let first = executor.spawn(async move {
                let source = chosen
                    .as_deref()
                    .map(|path| artwork.open(path))
                    .transpose()?;
                let campaign: Vec<_> = providers[1..].iter().map(|(_, p)| p.as_ref()).collect();
                let rows =
                    portraits::campaign_catalog(&providers[0].1, &campaign, source.as_deref())?;
                let workshop_id = source.map(|pack| {
                    let id = artwork.register(pack.clone());
                    providers.push((id, pack));
                    id
                });
                let partial =
                    Gallery::partial(rows.clone(), &providers, workshop_id, &artwork, &keys);
                Ok::<_, anyhow::Error>((partial, rows, providers, artwork))
            });
            cx.spawn(async move |entity, cx| {
                let (partial, rows, providers, artwork) = match first.await {
                    Ok(first) => first,
                    Err(error) => {
                        let error = format!("{error:#}");
                        entity
                            .update(cx, |editor, cx| {
                                if editor.gallery_epoch == epoch {
                                    editor.pending_galleries.remove(&path);
                                    editor.offer_gallery(path, Err(error));
                                    cx.notify();
                                }
                            })
                            .ok();
                        return;
                    }
                };
                // Show the characters' portraits now; the picker waits for the rest, which
                // reuses the partial gallery's artwork ids.
                let ids = partial.artwork_ids();
                let rest = executor.spawn(async move {
                    let _one_at_a_time = builds.lock().unwrap_or_else(|e| e.into_inner());
                    Gallery::complete_from(ids, rows, &providers, &artwork)
                });
                let shown = entity
                    .update(cx, |editor, cx| {
                        if editor.gallery_epoch != epoch {
                            partial.discard(&editor.artwork);
                            return false;
                        }
                        cx.notify();
                        editor.offer_gallery(path.clone(), Ok(partial))
                    })
                    .unwrap_or(false);
                let gallery = rest.await;
                entity
                    .update(cx, |editor, cx| {
                        if editor.gallery_epoch == epoch {
                            editor.pending_galleries.remove(&path);
                            cx.notify();
                            // Replace the partial gallery while it is still in use. Once it
                            // was released, so were the ids the whole one shares.
                            if shown && editor.galleries.contains_key(&path) {
                                editor.galleries.insert(path, Ok(gallery));
                                return;
                            }
                        }
                        gallery.discard(&editor.artwork);
                    })
                    .ok();
            })
            .detach();
        }
    }

    /// Keeps a gallery the project or library still uses, or releases its artwork.
    /// Returns whether it was kept.
    fn offer_gallery(&mut self, path: Option<PathBuf>, gallery: Result<Gallery, String>) -> bool {
        let wanted = [
            &self.source,
            &self.config.founder.portrait_pack,
            &self.character().portrait_pack,
        ]
        .contains(&&path)
            || self
                .config
                .officers
                .iter()
                .any(|officer| officer.portrait_pack == path)
            || self
                .saved_officers
                .entries()
                .any(|(_, officer)| officer.portrait_pack == path);
        if wanted {
            self.galleries.insert(path, gallery);
            return true;
        }
        if let Ok(gallery) = gallery {
            gallery.discard(&self.artwork);
        }
        false
    }

    /// Repair save: restores the skill points a campaign save lost. Characters of this
    /// project's faction show by name.
    fn open_save_repair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.library.as_ref().map(|library| library.game.clone()) else {
            return;
        };
        let project = self.project_config();
        let key = project.key();
        let names = std::iter::once((format!("{key}_leader"), project.founder.name()))
            .chain(
                project
                    .officers
                    .iter()
                    .enumerate()
                    .map(|(index, officer)| (crate::config::Officer::key(&key, index), officer.name())),
            )
            .collect();
        save_repair_panel::open(game, names, window, cx);
    }

    fn pick_game_folder(&mut self, cx: &mut Context<Self>) {
        let choice = choose_path(cx, "Choose the Three Kingdoms installation", true);
        cx.spawn(async move |entity, cx| {
            let result = choice.await;
            entity
                .update(cx, |editor, cx| {
                    match result {
                        Ok(Some(path)) => {
                            if editor.game_path.as_ref() != Some(&path)
                                || editor.heading_font.is_none()
                            {
                                editor.heading_font = GameHeadingFont::load(&path);
                            }
                            editor.game_path = Some(path);
                            editor.load_game(cx);
                        }
                        Ok(None) => {}
                        Err(error) => editor.export_status = Some(format!("{error:#}")),
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    fn open_pack_dialog(&mut self, cx: &mut Context<Self>) {
        let choice = choose_path(cx, "Open a Three Kingdoms portrait pack", false);
        let request = self.source_request;
        cx.spawn(async move |entity, cx| {
            let result = choice.await;
            entity
                .update(cx, |editor, cx| {
                    if editor.source_request != request {
                        return;
                    }
                    match result {
                        Ok(Some(path))
                            if path
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("pack")) =>
                        {
                            editor.load_source(path, cx)
                        }
                        Ok(Some(_)) => editor.source_error = Some("Choose a .pack file.".into()),
                        Ok(None) => {}
                        Err(error) => editor.source_error = Some(format!("{error:#}")),
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    fn change_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.end_library_edit(cx);
        if self.page != page {
            self.campaign_preview = None;
            if self.officer_editor.take().is_some() {
                self.restore_portrait_source(cx);
            }
            self.court_view = CourtView::Roster;
            self.officer_notice = None;
            self.page = page;
            self.mark_character_unchanged();
            // Load every gallery this page shows, such as all officers' portraits.
            self.refresh_galleries(cx);
            self.load_campaign_roster(cx);
            self.clear_search(window, cx);
            self.motion += 1;
            cx.notify();
        }
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_results_page(0);
        self.inspecting = None;
        self.workspace_scroll.set_offset(point(px(0.), px(0.)));
        let placeholder =
            if self.in_character_editor() && matches!(self.popup, Some((Popup::Career, _))) {
                "Search a name, stat or bonus, e.g. reduced faction-wide army upkeep"
            } else if self.court_view.copies_historical() {
                "Search historical officers by name or class"
            } else if self.page == Page::Officers && self.court_view == CourtView::Historical {
                "Search historical officers by name, faction or class"
            } else if self.page == Page::Library
                || matches!(
                    self.court_view,
                    CourtView::Library | CourtView::PickFounder(_)
                )
            {
                "Search saved officers by name, class or title"
            } else {
                "Search by name"
            };
        self.search.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
            input.set_value("", window, cx);
        });
    }

    /// Puts the faction name box back to the project's name, keeping its faction key.
    fn show_faction_name(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let faction = self.config.faction_key.clone();
        self.fields[0].update(cx, |input, cx| input.set_value(name, window, cx));
        // Typing a sect name clears the faction; keep the restored one.
        self.config.faction_key = faction;
    }

    fn open_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choice = folders::dialog(
            window,
            "Open a TW3K Faction Creator project",
            self.project_folder.as_deref(),
        )
        .add_filter("TW3K Faction Creator project", &["json"])
        .pick_file();
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |entity, cx| {
            let result: Result<Option<(Config, PathBuf)>> = async {
                let Some(file) = choice.await else {
                    return Ok(None);
                };
                let path = file.path().to_owned();
                anyhow::ensure!(
                    path.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("json")),
                    "Choose a .json project."
                );
                executor
                    .spawn(async move {
                        let config = folders::read_project(&path)?;
                        Ok(Some((config, path)))
                    })
                    .await
            }
            .await;
            entity
                .update_in(cx, |editor, window, cx| {
                    match result {
                        Ok(Some((config, path))) => {
                            editor.use_project(config, &path, window, cx);
                            editor.load_campaign_roster(cx);
                            editor.load_expanded(cx);
                            editor.clear_galleries();
                            editor.restore_portrait_source(cx);
                            editor.clear_search(window, cx);
                            editor.exported = None;
                            editor.export_status = None;
                        }
                        Ok(None) => {}
                        Err(error) => editor.export_status = Some(format!("{error:#}")),
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    fn pick_output_folder(&self, window: &Window, cx: &mut Context<Self>) {
        let choice =
            folders::dialog(window, "Choose the export folder", Some(&self.output)).pick_folder();
        cx.spawn(async move |entity, cx| {
            if let Some(folder) = choice.await {
                entity
                    .update(cx, |editor, cx| {
                        editor.output = folder.path().to_owned();
                        if let Err(error) = Folder::Export.remember(&editor.output) {
                            editor.export_status =
                                Some(format!("Could not remember the export folder: {error:#}"));
                        }
                        cx.notify();
                    })
                    .ok();
            }
        })
        .detach();
    }

    /// Puts a project's settings into the editor and remembers it for the next launch.
    fn use_project(
        &mut self,
        config: Config,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Opening a project ends any library edit; the stand-in is simply dropped.
        self.library_edit = None;
        self.historical_preview = None;
        self.roster_edit = false;
        self.founder_draft = None;
        self.zoom = 1.;
        self.map_scroll.set_offset(point(px(0.), px(0.)));
        self.map_drag = None;
        self.campaign_preview = None;
        for (index, value) in [
            (0, &config.sect_name),
            (1, &config.primary_colour),
            (2, &config.secondary_colour),
        ] {
            let input = &self.fields[index];
            input.update(cx, |input, cx| {
                input.set_value(value.to_owned(), window, cx)
            });
        }
        let gold = config
            .starting_gold
            .map_or_else(String::new, |gold| gold.to_string());
        self.gold_field
            .update(cx, |input, cx| input.set_value(gold, window, cx));
        self.officer_editor = None;
        self.court_view = CourtView::Roster;
        self.officer_notice = None;
        self.relationship_editor.clear_selection();
        if let Some(warlord) = config.warlord() {
            self.playstyle_family = warlord.family;
        }
        self.saved_project = config.clone();
        self.config = config;
        // The Roster and founder are the library's characters.
        self.link_project_to_library();
        self.remember_project_folder(path);
    }

    /// Reopens the project last opened or saved. Called before the game loads, which then
    /// reads the campaign data and portraits this project uses.
    fn reopen_last_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = Folder::LastProject.load().filter(|path| path.is_file()) else {
            return;
        };
        match folders::read_project(&path) {
            Ok(config) => {
                self.use_project(config, &path, window, cx);
                self.export_status = Some(format!("Reopened {}", filename(&path)));
            }
            Err(error) => {
                self.export_status =
                    Some(format!("Could not reopen {}: {error:#}", filename(&path)));
            }
        }
    }

    fn remember_project_folder(&mut self, file: &Path) {
        if let Some(folder) = file.parent() {
            self.project_folder = Some(folder.to_owned());
            if let Err(error) = Folder::Project.remember(folder) {
                self.export_status =
                    Some(format!("Could not remember the project folder: {error:#}"));
            }
        }
        if let Err(error) = Folder::LastProject.remember(file) {
            self.export_status = Some(format!("Could not remember the project: {error:#}"));
        }
    }

    fn save_project(&self, window: &Window, cx: &mut Context<Self>) {
        let config = self.project_config().clone();
        let choice = folders::dialog(
            window,
            "Save TW3K Faction Creator project",
            self.project_folder.as_deref(),
        )
        .add_filter("TW3K Faction Creator project", &["json"])
        .set_file_name(config.project_filename())
        .save_file();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |entity, cx| {
            let result: Result<Option<(PathBuf, Config)>> = async {
                let Some(file) = choice.await else {
                    return Ok(None);
                };
                let mut path = file.path().to_owned();
                if path.extension().is_none() {
                    path.set_extension("json");
                }
                executor
                    .spawn(async move {
                        folders::write_project(&path, config.clone())?;
                        Ok(Some((path, config)))
                    })
                    .await
            }
            .await;
            entity
                .update(cx, |editor, cx| {
                    match result {
                        Ok(Some((path, saved))) => {
                            editor.saved_project = saved;
                            editor.export_status = Some(format!("Saved {}", filename(&path)));
                            editor.remember_project_folder(&path);
                        }
                        Ok(None) => {}
                        Err(error) => editor.export_status = Some(format!("{error:#}")),
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        if self.exporting {
            return;
        }
        let Some(game) = self.library.as_ref().map(|data| data.game.clone()) else {
            return;
        };
        let config = self.project_config().clone();
        let output = self.output.clone();
        let (send, receive) = async_channel::unbounded();
        self.exporting = true;
        self.exported = None;
        self.export_status = Some("Preparing the campaign…".into());
        let work = cx.background_executor().spawn(async move {
            let path = export::build(&game, config, &output, |message| {
                let _ = send.try_send(message.to_owned());
            })?;
            // Keep the latest campaign save in step with the new pack, so skills swapped
            // in slots a character learned stay learned.
            let _ = send.try_send("Updating your latest save…".to_owned());
            let save = crate::save_repair::update_latest_save(&game, &path)
                .map_err(|error| format!("{error:#}"));
            drop(send);
            anyhow::Ok((path, save))
        });
        cx.spawn(async move |entity, cx| {
            while let Ok(message) = receive.recv().await {
                if entity
                    .update(cx, |editor, cx| {
                        editor.export_status = Some(message);
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = work.await;
            entity
                .update(cx, |editor, cx| {
                    editor.exporting = false;
                    match result {
                        Ok((path, save)) => {
                            editor.export_status = Some(format!(
                                "Exported {}.{}",
                                filename(&path),
                                save_update_note(&save)
                            ));
                            editor.exported = Some(path);
                        }
                        Err(error) => editor.export_status = Some(format!("{error:#}")),
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
        cx.notify();
    }

    /// The seat of the officer on the character screen; the founder when none is open.
    fn seat(&self) -> Seat {
        self.officer_editor
            .as_ref()
            .map_or(Seat::Founder, |editor| editor.seat)
    }

    /// The officer on the character screen.
    fn member(&self) -> &crate::config::Officer {
        self.config.member(self.seat())
    }

    fn member_mut(&mut self) -> &mut crate::config::Officer {
        let seat = self.seat();
        self.config.member_mut(seat)
    }

    fn character(&self) -> &crate::config::CharacterBuild {
        &self.member().character
    }

    fn character_mut(&mut self) -> &mut crate::config::CharacterBuild {
        &mut self.member_mut().character
    }

    fn restore_portrait_source(&mut self, cx: &mut Context<Self>) {
        self.browse_portraits(self.character().portrait_pack.clone(), cx);
    }

    fn gallery(&self, path: &Option<PathBuf>) -> Option<&Gallery> {
        self.galleries.get(path)?.as_ref().ok()
    }

    fn art(&self, path: &str) -> Option<String> {
        let data = self.library.as_ref()?;
        data.game.pack.file(path, true)?;
        Some(asset(data.art_id, path))
    }

    fn campaign_map_art(&self) -> Option<String> {
        if self.config.expanded_compat {
            self.expanded_map
                .as_ref()?
                .as_ref()
                .ok()
                .map(|map| asset(map.art[0], MAP_IMAGE))
        } else {
            self.art(MAP_IMAGE)
        }
    }

    fn load_expanded(&mut self, cx: &mut Context<Self>) {
        if !(self.config.expanded_compat
            || self
                .campaign_preview
                .as_ref()
                .is_some_and(|p| p.target == Campaign::Expanded))
            || self.loading
            || self.expanded_loading
            || self.expanded_map.is_some()
        {
            return;
        }
        let [path, character_path] = match expanded::packs(&self.workshop) {
            Ok(paths) => paths,
            Err(error) => {
                self.expanded_map = Some(Err(error.to_string()));
                return;
            }
        };
        let Some(game) = self.library.as_ref().map(|library| library.game.clone()) else {
            return;
        };
        self.expanded_loading = true;
        let installation = game.clone();
        let (opened, packs_open) = async_channel::bounded(1);
        let work = cx.background_executor().spawn(async move {
            let pack = Arc::new(game::open_pack(&path)?);
            anyhow::ensure!(
                pack.file(MAP_IMAGE, true).is_some(),
                "190 Expanded’s campaign map image is missing."
            );
            let characters = Arc::new(game::open_pack(&character_path)?);
            // Portraits need only these packs; the rest takes several seconds more.
            opened.try_send([pack.clone(), characters.clone()]).ok();
            drop(opened);
            let map = expanded::catalog(&pack)?;
            let pins = map_portraits::expanded(&game, &pack, &characters, &map);
            let settlement_text = game.settlement_labels([pack.as_ref()]).unwrap_or_default();
            let regions = crate::startpos::region_starts(&pack, &pack).unwrap_or_default();
            let careers = game
                .expanded_careers(&pack, &characters)
                .map_err(|error| format!("{error:#}"));
            let workshop = game::workshop_packs();
            let overhaul = expanded::overhaul_pack(&workshop)
                .map(|path| game::open_pack(&path))
                .transpose()?;
            // Artwork only: without MTU the items keep working and show the placeholder.
            let mtu = expanded::mtu_pack(&workshop)
                .and_then(|path| game::open_pack(&path).ok())
                .map(Arc::new);
            let catalog = CharacterCatalog::read(
                &game,
                Some([&pack, &characters]),
                overhaul.as_slice().iter().collect::<Vec<_>>().as_slice(),
            )
            .map_err(|error| format!("{error:#}"));
            Ok::<_, anyhow::Error>((
                [pack, characters],
                mtu,
                map,
                pins,
                careers,
                catalog,
                (settlement_text, regions),
            ))
        });
        cx.spawn(async move |entity, cx| {
            let current = move |editor: &Editor| {
                editor
                    .library
                    .as_ref()
                    .is_some_and(|lib| Arc::ptr_eq(&lib.game, &installation))
            };
            // Closed without a message when the packs could not be read.
            if let Ok(packs) = packs_open.recv().await {
                entity
                    .update(cx, |editor, cx| {
                        if !current(editor) || editor.expanded_art.is_some() {
                            return;
                        }
                        editor.expanded_art = Some(packs.map(|pack| editor.artwork.register(pack)));
                        if editor.config.expanded_compat {
                            editor.refresh_galleries(cx);
                        }
                        cx.notify();
                    })
                    .ok();
            }
            let result = work.await;
            entity
                .update(cx, |editor, cx| {
                    if !current(editor) {
                        return;
                    }
                    editor.expanded_loading = false;
                    editor.expanded_map = Some(match result {
                        Ok((
                            packs,
                            mtu,
                            map,
                            pins,
                            careers,
                            catalog,
                            (settlement_text, regions),
                        )) => Ok(ExpandedMap {
                            map,
                            pins,
                            art: *editor.expanded_art.get_or_insert_with(|| {
                                packs.map(|pack| editor.artwork.register(pack))
                            }),
                            mtu_art: mtu.map(|pack| (editor.artwork.register(pack.clone()), pack)),
                            careers,
                            catalog,
                            settlement_text,
                            regions,
                        }),
                        Err(error) => Err(format!("{error:#}")),
                    });
                    if editor.config.expanded_compat {
                        editor.refresh_galleries(cx);
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    fn starting_sites(&self) -> &[Settlement] {
        self.sites_for(Campaign::of(&self.config))
            .unwrap_or_default()
    }

    fn starting_site(&self) -> Option<&Settlement> {
        self.starting_sites()
            .iter()
            .find(|site| site.key == self.config.start_region)
    }

    fn character_catalog(&self) -> Result<&CharacterCatalog, &str> {
        self.catalog_for(Campaign::of(&self.config))
    }

    fn equipment_catalog(&self) -> Result<&EquipmentCatalog, &str> {
        self.character_catalog()?
            .equipment
            .as_ref()
            .map_err(String::as_str)
    }

    fn catalog_art(&self, source: usize, path: &str) -> Option<String> {
        let expanded = self
            .config
            .expanded_compat
            .then(|| self.expanded_map.as_ref()?.as_ref().ok())
            .flatten();
        let overlays = if self.config.expanded_compat {
            expanded.map(|map| map.art)
        } else if self.config.trom_compat {
            self.library.as_ref()?.trom_art
        } else {
            None
        };
        match (source, overlays) {
            (1, Some([id, _])) | (2, Some([_, id])) => Some(asset(id, path)),
            _ => self.art(path).or_else(|| {
                let (id, pack) = expanded?.mtu_art.as_ref()?;
                pack.file(path, true)?;
                Some(asset(*id, path))
            }),
        }
    }

    fn historical_donor(&self) -> Option<&game::historical_builds::Build> {
        self.character_catalog()
            .ok()?
            .historical
            .as_ref()
            .ok()?
            .donor(self.character())
    }

    fn assigned_portrait(
        &self,
        character: &crate::config::CharacterBuild,
    ) -> Option<(&Portrait, &Gallery)> {
        let gallery = self.gallery(&character.portrait_pack)?;
        Some((gallery.find(&character.art_set)?, gallery))
    }

    fn selected_art(&self) -> Option<String> {
        let founder = &self.config.founder.character;
        let (portrait, gallery) = self.assigned_portrait(founder)?;
        gallery.image(
            portrait,
            founder
                .starting_ancillaries
                .get("armour")
                .map(String::as_str),
        )
    }

    fn founder_gender(&self) -> Gender {
        if self.config.founder.female {
            Gender::Female
        } else {
            Gender::Male
        }
    }

    /// Gives the officer on the character screen a portrait. A portrait of known gender sets
    /// theirs, with a matching given name; the founder's also retitles the faction.
    fn choose_portrait(
        &mut self,
        key: &str,
        pack: Option<PathBuf>,
        gender: Option<Gender>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let model = self
            .gallery(&pack)
            .and_then(|gallery| gallery.find(key))
            .filter(|item| item.needs_model())
            .and(gender);
        let seat = self.seat();
        let o = self.config.member_mut(seat);
        if o.art_set == key && o.portrait_pack == pack && o.portrait_model == model {
            cx.notify();
            return;
        }
        o.art_set = key.into();
        o.portrait_pack = pack;
        o.portrait_model = model;
        if let Some(gender) = gender {
            let female = gender == Gender::Female;
            if o.female != female {
                o.female = female;
                // Voices belong to one gender.
                o.voice = None;
                let name = name_generator::given_name(gender, &o.forename);
                match &self.officer_editor {
                    Some(e) => e.names[1].update(cx, |input, cx| input.set_value(name, window, cx)),
                    None => o.forename = name.into(),
                }
            }
            // The founder leads the faction, whose title follows their gender.
            if seat == Seat::Founder
                && let Cow::Owned(title) =
                    name_generator::faction_title(&self.config.sect_name, gender)
                && title.chars().count() <= 64
            {
                self.fields[0].update(cx, |input, cx| input.set_value(title, window, cx));
            }
        }
        self.edited(cx);
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        if self.popup_undoable() {
            let state = self.popup_state();
            if self.popup_history.last().map(|(last, _)| last) != Some(&state) {
                self.popup_history.push((state, self.config.clone()));
            }
        }
        self.exported = None;
        self.export_status = None;
        // The Roster's characters live in the officer library; every edit goes there.
        self.sync_library();
        // An edit can add an officer or change a portrait pack; load any gallery it needs.
        self.refresh_galleries(cx);
        cx.notify();
    }

    fn search_box(&self) -> impl IntoElement {
        Input::new(&self.search)
            .prefix(div().text_color(rgb(GOLD)).child("⌕"))
            .w_full()
    }

    fn colour_field(&self, index: usize, label: &'static str) -> Div {
        col()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(caption(label))
            .child(
                row_ui()
                    .items_center()
                    .gap_1()
                    .child(ColorPicker::new(&self.colour_pickers[index]).cursor_pointer())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.fields[index + 1]).w_full()),
                    ),
            )
    }

    fn starting_gold_field(&self) -> Div {
        col()
            .gap_2()
            .child(caption("Starting gold"))
            .child(
                div()
                    .w(px(180.))
                    .max_w_full()
                    .child(Input::new(&self.gold_field).w_full()),
            )
            .child(caption(
                "Treasury on the first turn. Leave empty to keep the game's amount.",
            ))
    }

    fn faction_name_field(&self, cx: &mut Context<Self>) -> Div {
        col()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(caption("Faction name"))
            .child(
                row_ui()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.fields[0]).w_full()),
                    )
                    .child(
                        action_button("reroll-faction-name", cx)
                            .compact()
                            .label("Reroll")
                            .tooltip("Randomize faction name")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let current = this.fields[0].read(cx).value();
                                let next = name_generator::faction_name(
                                    this.config.variant,
                                    Some(this.founder_gender()),
                                    &current,
                                );
                                this.fields[0]
                                    .update(cx, |input, cx| input.set_value(next, window, cx));
                                this.edited(cx);
                            })),
                    ),
            )
    }

    fn rail(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let status = if self.loading {
            "Reading game data"
        } else if self.library.is_some() {
            "Game connected"
        } else {
            "Game setup required"
        };
        let colour = if self.library.is_some() { JADE } else { GOLD };
        col()
            .id("sidebar")
            .overflow_y_scroll()
            .w(ui_length(RAIL_WIDTH))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(RAIL))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(
                col()
                    .px_3()
                    .pt_4()
                    .pb_4()
                    .gap_1()
                    .child(
                        row_ui()
                            .items_center()
                            .gap_3()
                            .children(self.app_icon.iter().map(|icon| {
                                img(icon.clone())
                                    .size(ui_length(APP_ICON_SIZE))
                                    .flex_shrink_0()
                            }))
                            .child(self.heading("TW3K Faction Creator", 24.)),
                    )
                    .child(
                        div()
                            .text_size(ui_length(TEXT_CAPTION))
                            .text_color(rgb(MUTED))
                            .child("TOTAL WAR · THREE KINGDOMS"),
                    ),
            )
            .child(
                col()
                    .gap_1()
                    .px_3()
                    .children(Page::ALL.map(|(page, title, glyph)| {
                        let selected = page == self.page;
                        control(format!("nav-{title}"), selected)
                            .h(ui_length(36.))
                            .w_full()
                            .justify_start()
                            .gap_3()
                            .px_3()
                            .child(
                                svg()
                                    .path(glyph)
                                    .size(ui_length(16.))
                                    .flex_shrink_0()
                                    .text_color(rgb(MUTED)),
                            )
                            .child(title)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.leave_character(Leave::To(page), window, cx)
                            }))
                    })),
            )
            .child(div().flex_1())
            .child(
                col()
                    .gap_2()
                    .p_4()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        row_ui()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .text_size(ui_length(TEXT_SMALL))
                            .text_color(rgb(colour))
                            .child(
                                row_ui()
                                    .items_center()
                                    .gap_2()
                                    .child(dot(colour, 7.))
                                    .child(status),
                            )
                            .child(caption(concat!("v", env!("CARGO_PKG_VERSION")))),
                    )
                    .child(self.text_size_control(cx))
                    .children(self.update_notice(cx))
                    .child(
                        control("game-folder", false)
                            .justify_start()
                            .child("Game folder…")
                            .on_click(cx.listener(|this, _, _, cx| this.pick_game_folder(cx))),
                    )
                    .when(self.library.is_some(), |column| {
                        column.child(
                            control("repair-save", false)
                                .justify_start()
                                .child("Repair save…")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_save_repair(window, cx)
                                })),
                        )
                    }),
            )
    }

    fn update_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = cx;
            None
        }
        #[cfg(any(windows, target_os = "macos"))]
        {
            let status = match &self.update_status {
                updater::Status::Available(update) => {
                    let update = update.clone();
                    control("install-update", false)
                        .child(format!("Update to v{}", update.version))
                        .on_click(cx.listener(move |editor, _, _, cx| {
                            editor.stage_update(update.clone(), cx)
                        }))
                        .into_any_element()
                }
                updater::Status::Downloading => {
                    return Some(body("Downloading update…").into_any_element());
                }
                #[cfg(windows)]
                updater::Status::Ready => {
                    return Some(
                        notice("Update installs when you close TW3K Faction Creator.", JADE)
                            .into_any_element(),
                    );
                }
                #[cfg(target_os = "macos")]
                updater::Status::Ready => {
                    return Some(
                        col()
                            .gap_1()
                            .child(notice("Update is ready to install.", JADE))
                            .child(
                                action_button("restart-after-update", cx)
                                    .small()
                                    .label("Quit to install")
                                    .on_click(|_, _, cx| cx.quit()),
                            )
                            .into_any_element(),
                    );
                }
                updater::Status::Checking => body("Checking for updates…").into_any_element(),
                updater::Status::Current => {
                    body("TW3K Faction Creator is up to date.").into_any_element()
                }
                updater::Status::Error(error) => body(error.clone()).into_any_element(),
            };
            Some(
                col()
                    .gap_1()
                    .child(status)
                    .when(
                        matches!(self.update_status, updater::Status::Error(_)),
                        |status| {
                            status.child(
                                action_button("open-releases", cx)
                                    .small()
                                    .label("Open GitHub releases")
                                    .on_click(|_, _, cx| cx.open_url(updater::RELEASES_URL)),
                            )
                        },
                    )
                    .child(
                        action_button("check-for-updates", cx)
                            .small()
                            .disabled(matches!(self.update_status, updater::Status::Checking))
                            .label("Check for updates")
                            .on_click(cx.listener(|editor, _, _, cx| editor.check_for_update(cx))),
                    )
                    .into_any_element(),
            )
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn check_for_update(&mut self, cx: &mut Context<Self>) {
        if !matches!(
            self.update_status,
            updater::Status::Current | updater::Status::Available(_) | updater::Status::Error(_)
        ) {
            return;
        }
        self.update_status = updater::Status::Checking;
        let work = cx.background_executor().spawn(async { updater::check() });
        cx.spawn(async move |entity, cx| {
            let result = work.await;
            entity
                .update(cx, |editor, cx| {
                    editor.update_status = match result {
                        Ok(Some(update)) => updater::Status::Available(Arc::new(update)),
                        Ok(None) => updater::Status::Current,
                        Err(error) => updater::Status::Error(format!("{error:#}")),
                    };
                    cx.notify();
                })
                .ok();
        })
        .detach();
        cx.notify();
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn stage_update(&mut self, update: Arc<updater::Update>, cx: &mut Context<Self>) {
        if !matches!(self.update_status, updater::Status::Available(_)) {
            return;
        }
        self.update_status = updater::Status::Downloading;
        let work = cx
            .background_executor()
            .spawn(async move { updater::stage(&update) });
        cx.spawn(async move |entity, cx| {
            let result = work.await;
            entity
                .update(cx, |editor, cx| {
                    editor.update_status = match result {
                        Ok(()) => updater::Status::Ready,
                        Err(error) => updater::Status::Error(format!("{error:#}")),
                    };
                    cx.notify();
                })
                .ok();
        })
        .detach();
        cx.notify();
    }

    fn identity(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let stacked = window.viewport_size().width < px(920. * self.text_size.factor());
        col().gap_3()
            .child(self.page_heading(Page::Identity, "Faction"))
            .child(row_ui().gap_3().items_start().when(stacked, |row| row.flex_col())
                .child(col().flex_1().min_w_0().gap_3().when(stacked, |col| col.w_full().flex_none())
                    .child(panel().gap_2().child(self.heading("Campaign rules", SECTION_TITLE_SIZE))
                        .child(self.campaign_selector(window, cx))
                        .child(self.toggle("sect-mode", "Sect Mode", if self.config.variant == Variant::Warlord { "Limit territorial control to one commandery." } else { "Hold one commandery and research paid alternatives to imported building materials." }, self.config.sect_mode,
                            |this, _| this.config.sect_mode = !this.config.sect_mode, cx)))
                    .child(panel().gap_2().child(self.heading("190 CE playstyle", SECTION_TITLE_SIZE))
                        .child(row_ui().gap_2().flex_wrap().children([Variant::Sect, Variant::Bandit, Variant::Warlord].map(|variant| {
                            let selected = self.config.variant == variant;
                            control(format!("variant-{}", variant.label()), selected).flex_1().min_w_0().h_auto().px_3().py_1()
                                .flex_col().items_start().gap_1()
                                .child(self.heading(variant.label(), ITEM_TITLE_SIZE))
                                .on_click(cx.listener(move |this, _, _, cx| { this.select_variant(variant, cx); }))
                                .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                        this.select_variant(variant, cx);
                                    }
                                }))
                        })))
                        .child(self.playstyle_briefing())
                        .when(self.config.variant == Variant::Warlord, |panel| panel.child(self.warlord_picker(cx)))))
                .child(col().w(relative(0.40)).min_w(px(250.)).flex_shrink_0().gap_3().when(stacked, |col| col.w_full())
                    .child(self.banner(window, cx))
                    .child(panel().gap_2().child(self.heading("Banner", SECTION_TITLE_SIZE))
                        .child(self.faction_name_field(cx))
                        .child(row_ui().gap_2().child(self.colour_field(0, "Primary colour")).child(self.colour_field(1, "Secondary colour")))
                        .child(row_ui().gap_2().items_center().flex_wrap()
                            .children([("A34434","D3AD6C"), ("326151","D2BA78"), ("34496D","D0D7DD"), ("644F73","CEADD4"), ("3E422C","B4AF75")].map(|(primary, secondary)| {
                                control(format!("palette-{primary}"), self.config.primary_colour == primary && self.config.secondary_colour == secondary)
                                    .gap_0().px_2().child(dot(colour(primary, LINE), 16.)).child(dot(colour(secondary, LINE), 12.))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        for (index, colour) in [(1, primary), (2, secondary)] {
                                            this.fields[index].update(cx, |input, cx| input.set_value(colour, window, cx));
                                        }
                                        this.edited(cx);
                                    }))
                            }))))
                    .child(panel().gap_2().child(self.heading("Settings", SECTION_TITLE_SIZE))
                        .child(self.starting_gold_field()))))
            .into_any_element()
    }

    fn banner(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let primary = colour(&self.config.primary_colour, 0x783d30);
        let secondary = colour(&self.config.secondary_colour, GOLD);
        let place = self
            .starting_site()
            .map_or("Choose a settlement", |site| site.name.as_str())
            .to_owned();
        let title = if self.config.sect_name.trim().is_empty() {
            "Your faction"
        } else {
            &self.config.sect_name
        };
        let founder_present = !self.config.founder_pending;
        let art_height = (window.viewport_size().height * 0.55).clamp(px(340.), px(520.));
        let title_block = || {
            col()
                .w_full()
                .p_3()
                .gap_1()
                .child(caption("190 CE · CAMPAIGN PREVIEW").text_color(rgb(GOLD)))
                .child(
                    div()
                        .w_full()
                        .text_size(ui_length(ITEM_TITLE_SIZE))
                        .line_height(ui_length(ITEM_TITLE_SIZE * 1.2))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(PAPER))
                        .child(title.to_owned()),
                )
        };
        col()
            .w_full()
            .rounded(px(PANEL_RADIUS))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(LINE))
            .child(
                col()
                    .relative()
                    .w_full()
                    .when(founder_present, |art| art.h(art_height))
                    .when(!founder_present, |art| {
                        art.min_h(ui_length(90.)).justify_end()
                    })
                    .flex_shrink_0()
                    .overflow_hidden()
                    .when(founder_present, |art| art.bg(rgb(ICON_TILE)))
                    .when(!founder_present, |art| {
                        art.bg(linear_gradient(
                            155.,
                            linear_color_stop(rgb(primary), 0.),
                            linear_color_stop(rgb(CARD), 1.),
                        ))
                    })
                    .when_some(
                        self.campaign_map_art().filter(|_| !founder_present),
                        |element, art| {
                            element.child(
                                img(art)
                                    .absolute()
                                    .inset_0()
                                    .size_full()
                                    .object_fit(ObjectFit::Cover)
                                    .opacity(0.12),
                            )
                        },
                    )
                    .when(founder_present, |element| {
                        let flag = || {
                            icon_banner(primary, secondary, self.config.sect_name.trim())
                                .absolute()
                                .inset_0()
                                .size_full()
                        };
                        let lower = |this: &mut Self, cx: &mut Context<Self>| {
                            if std::mem::take(&mut this.flag_raised) {
                                cx.notify();
                            }
                        };
                        element
                            .when(!self.flag_raised, |element| element.child(flag()))
                            .when_some(self.selected_art(), |element, art| {
                                element.child(
                                    img(art)
                                        .absolute()
                                        .bottom(px(0.))
                                        .left(relative(0.06))
                                        .w(relative(0.88))
                                        .h(relative(0.98))
                                        .object_fit(ObjectFit::Contain),
                                )
                            })
                            .when(self.flag_raised, |element| element.child(flag()))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.flag_raised = true;
                                    cx.notify();
                                }),
                            )
                            .on_mouse_up(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| lower(this, cx)),
                            )
                            .on_mouse_up_out(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| lower(this, cx)),
                            )
                    })
                    .when(!founder_present, |art| {
                        art.child(title_block().bg(linear_gradient(
                            180.,
                            linear_color_stop(rgba(0x00000000), 0.),
                            linear_color_stop(rgba(0x000000aa), 1.),
                        )))
                    }),
            )
            .child(
                row_ui()
                    .h(px(4.))
                    .child(div().flex_1().bg(rgb(primary)))
                    .child(div().w(relative(0.25)).bg(rgb(secondary))),
            )
            .when(founder_present, |card| {
                card.child(title_block().bg(rgb(CARD)).pb_0())
            })
            .child(
                col()
                    .bg(rgb(CARD))
                    .p_3()
                    .gap_1()
                    .when(self.config.founder_pending, |summary| {
                        summary.child(self.empty_founder_seat(cx).pb_3())
                    })
                    .when(!self.config.founder_pending, |summary| {
                        summary.child(
                            div()
                                .text_size(ui_length(TEXT_BASE))
                                .child(self.config.founder.name()),
                        )
                    })
                    .child(body(format!(
                        "{place}  ·  {}",
                        self.config
                            .warlord()
                            .map_or(self.config.variant.label(), |entry| entry.name.as_str())
                    ))),
            )
    }

    fn toggle(
        &self,
        id: &'static str,
        label: &'static str,
        description: &'static str,
        enabled: bool,
        change: impl Fn(&mut Editor, &mut Context<Editor>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        control(id, false)
            .w_full()
            .h_auto()
            .py_3()
            .px_3()
            .justify_between()
            .gap_3()
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .gap_1()
                    .child(label)
                    .child(body(description).w_full()),
            )
            .child(
                row_ui()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .text_size(ui_length(TEXT_SMALL))
                    .text_color(rgb(if enabled { JADE } else { MUTED }))
                    .child(if enabled { "On" } else { "Off" })
                    .child(switch(enabled)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                change(this, cx);
                this.edited(cx);
            }))
    }

    /// Remembers where the list is before a card opens the character screen.
    fn remember_list_place(&mut self, cx: &mut Context<Self>) {
        self.list_place = Some(ListPlace {
            workspace: self.workspace_scroll.offset(),
            results: self.results_scroll.offset(),
            results_page: self.results_page,
            query: self.search.read(cx).value().to_string(),
        });
    }

    /// Puts the list back where it was when the character screen opened: the same search,
    /// results page and scroll position.
    fn restore_list_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.list_place.take() else {
            return;
        };
        self.search
            .update(cx, |input, cx| input.set_value(place.query, window, cx));
        // Changing the search text resets the results page and scroll once its event
        // arrives, so put them back after that.
        cx.defer_in(window, move |this, _, cx| {
            this.set_results_page(place.results_page);
            this.workspace_scroll.set_offset(place.workspace);
            this.results_scroll.set_offset(place.results);
            cx.notify();
        });
    }

    fn return_to_officers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A historical character goes back to the list it was opened from.
        if let Some(view) = self.historical_preview {
            self.end_library_edit(cx);
            self.court_view = view;
            self.officer_notice = None;
            self.clear_search(window, cx);
            self.restore_list_place(window, cx);
            self.motion += 1;
            self.refresh_galleries(cx);
            cx.notify();
            return;
        }
        if self.library_edit.is_some() {
            self.end_library_edit(cx);
            if self.page == Page::Library {
                self.open_officer_library(window, cx);
                self.restore_list_place(window, cx);
                return;
            }
            // A roster edit returns to its original place in the court.
        }
        if self.officer_editor.take().is_some() {
            self.restore_portrait_source(cx);
        }
        self.court_view = CourtView::Roster;
        self.officer_notice = None;
        self.clear_search(window, cx);
        self.restore_list_place(window, cx);
        self.motion += 1;
        // The roster shows every officer's portrait.
        self.refresh_galleries(cx);
        cx.notify();
    }

    fn in_character_editor(&self) -> bool {
        (matches!(self.page, Page::Officers | Page::Library) && self.officer_editor.is_some())
    }

    /// Roster sheets open read-only until Edit is selected. A new founder being created or copied, not yet in the
    /// library, is the one exception; a founder chosen from the library stays read-only.
    fn character_read_only(&self) -> bool {
        if self.previewing_historical() {
            return true;
        }
        self.page == Page::Officers
            && self.officer_editor.is_some()
            && !self.roster_edit
            && !(self.founder_draft.is_some()
                && self
                    .config
                    .founder
                    .library_id
                    .is_none_or(|id| self.saved_officers.get(id).is_none()))
    }

    /// Whether a historical character is open on the character screen, to look at only.
    fn previewing_historical(&self) -> bool {
        self.historical_preview.is_some() && self.officer_editor.is_some()
    }

    /// Opens a historical character on the character screen, read-only. Like a library
    /// officer, they stand in a copy of the project, so the project is left untouched; with
    /// no library id they never reach the library.
    fn preview_historical_officer(
        &mut self,
        mut officer: crate::config::Officer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.court_view;
        // Going back returns to this spot in the list.
        self.remember_list_place(cx);
        if self.popup.is_some() {
            self.close_popup(window, cx);
        }
        self.end_library_edit(cx);
        officer.library_id = None;
        let mut stand_in = self.config.clone();
        stand_in.officers = vec![officer];
        stand_in.relationships.clear();
        stand_in.historical_officers.clear();
        let project = std::mem::replace(&mut self.config, stand_in);
        self.library_edit = Some((uuid::Uuid::nil(), project));
        self.historical_preview = Some(view);
        self.edit_officer(Seat::Court(0), window, cx);
    }

    /// Project saves always use confirmed characters.
    fn project_config(&self) -> &Config {
        if let Some((_, project)) = &self.founder_draft {
            return project;
        }
        self.library_edit
            .as_ref()
            .map_or(&self.config, |(_, project)| project)
    }

    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.close_prompt_open {
            return false;
        }
        let unsaved_officer = self.library_edit.as_ref().is_some_and(|(id, _)| {
            !self.character_read_only() && self.saved_officers.get(*id) != Some(self.member())
        });
        if self.project_config() == &self.saved_project
            && self.founder_draft.is_none()
            && !unsaved_officer
        {
            return true;
        }

        self.close_prompt_open = true;
        let editor = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let editor = editor.clone();
            dialog
                .title("Close TW3K Faction Creator?")
                .child(body(
                    "You have unsaved changes. Keep editing to save your work.",
                ))
                .confirm()
                .button_props(dialog_buttons(cx).ok_text("Keep editing"))
                .footer(|ok, _, window, cx| {
                    vec![
                        action_button("discard-and-close", cx)
                            .label("Close without saving")
                            .on_click(|_, window, _| window.remove_window())
                            .into_any_element(),
                        ok(window, cx),
                    ]
                })
                .on_close(move |_, _, cx| {
                    let _ = editor.update(cx, |editor, _| editor.close_prompt_open = false);
                })
        });
        false
    }

    /// Opens a saved officer from the library on the character screen. The real project
    /// is set aside, untouched, until editing ends.
    fn edit_saved_officer(&mut self, id: uuid::Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = self.saved_officers.get(id) else {
            return;
        };
        let officer = saved.clone();
        self.edit_library_officer(id, officer, window, cx);
    }

    /// Starts a new officer in the library and opens it on the character screen.
    fn create_saved_officer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = uuid::Uuid::new_v4();
        self.edit_library_officer(id, founder_options::new_officer(Some(id)), window, cx);
        // In the library from the start, like every character.
        self.sync_library();
    }

    fn edit_library_officer(
        &mut self,
        id: uuid::Uuid,
        mut officer: crate::config::Officer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        officer.library_id = Some(id);
        self.end_library_edit(cx);
        let mut stand_in = self.config.clone();
        stand_in.officers = vec![officer];
        stand_in.relationships.clear();
        stand_in.historical_officers.clear();
        let project = std::mem::replace(&mut self.config, stand_in);
        self.library_edit = Some((id, project));
        self.edit_officer(Seat::Court(0), window, cx);
    }

    /// Ends a library edit, putting the real project back.
    fn end_library_edit(&mut self, cx: &mut Context<Self>) {
        self.roster_edit = false;
        self.historical_preview = None;
        let Some((_, project)) = self.library_edit.take() else {
            return;
        };
        self.officer_editor = None;
        self.config = project;
        // Take any edit just made to a character this project also uses.
        self.link_project_to_library();
        self.restore_portrait_source(cx);
        cx.notify();
    }

    fn character_tab(&self) -> CharacterTab {
        self.officer_editor
            .as_ref()
            .map_or(CharacterTab::Identity, |editor| editor.tab)
    }

    fn in_character_catalog(&self) -> bool {
        self.page == Page::Relationships
            || (matches!(self.page, Page::Officers | Page::Library)
                && self.officer_editor.is_none())
            || (self.in_character_editor() && self.character_tab() != CharacterTab::Identity)
    }

    fn character_editor(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let actions = row_ui()
            .items_center()
            .justify_between()
            .child(
                control("back-to-officers", false)
                    .child(if self.founder_draft.is_some() {
                        "Cancel"
                    } else if self.previewing_historical() {
                        "← Historical characters"
                    } else if self.page == Page::Library {
                        "← Officer Library"
                    } else {
                        "← Court"
                    })
                    .on_click(cx.listener(|s, _, window, cx| {
                        if s.founder_draft.is_some() {
                            s.finish_founder_draft(false, Leave::Back, window, cx);
                        } else {
                            s.leave_character(Leave::Back, window, cx);
                        }
                    })),
            )
            .when(!self.character_read_only(), |row| {
                row.child(
                    control("reset-character", false)
                        .child("Reset")
                        .on_click(cx.listener(|s, _, window, cx| s.reset_character(window, cx))),
                )
            })
            .when(
                self.character_read_only()
                    && self.founder_draft.is_none()
                    && !self.previewing_historical(),
                |row| {
                    row.child(
                        control("edit-roster-officer", false)
                            .child("Edit")
                            .on_click(
                                cx.listener(|s, _, window, cx| s.edit_roster_officer(window, cx)),
                            ),
                    )
                },
            );
        let sheet = if self.in_character_catalog() {
            self.catalog_column().w_full()
        } else {
            col()
        };
        sheet
            .gap_1()
            .child(actions)
            .child(self.character_sheet(window, cx))
            .into_any_element()
    }

    /// Compact class buttons for the character sheet header, beside the class title.
    fn class_picker(&self, cx: &mut Context<Self>) -> Div {
        row_ui()
            .gap_1()
            .flex_wrap()
            .children(CLASSES.map(|(class, name, _, tone)| {
                let selected = self.character().subtype == class;
                control(class, selected)
                    .tooltip(
                        hover_card::HoverCard::new(
                            cx.weak_entity(),
                            hover_card::Subject::Class(class.to_owned()),
                        )
                        .builder(),
                    )
                    // Focus returns to the clicked button when the confirmation closes, so a
                    // focus border would make a cancelled class look chosen. Only the
                    // character's actual class is highlighted.
                    .focus(move |style| {
                        style.border_color(rgb(if selected { SELECTED_LINE } else { LINE }))
                    })
                    .h(ui_length(22.))
                    .px_2()
                    .gap_1()
                    .text_size(ui_length(TEXT_CAPTION))
                    .child(dot(tone, 7.))
                    .child(name)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.character().subtype == class {
                            return;
                        }
                        // Changing class drops equipment the new class can't use, so ask first.
                        let editor = cx.weak_entity();
                        window.open_dialog(cx, move |dialog, _, cx| {
                            let editor = editor.clone();
                            dialog
                                .title("Change class?")
                                .child(body(
                                    "Changing class will also remove some equipped items not \
                                     available for the new class. Proceed?",
                                ))
                                .confirm()
                                .button_props(
                                    dialog_buttons(cx).ok_text("Proceed").cancel_text("Cancel"),
                                )
                                .on_ok(move |_, _, cx| {
                                    let _ = editor.update(cx, |this, cx| {
                                        this.character_mut().subtype = class.into();
                                        if let Ok(catalog) = this.character_catalog() {
                                            let removed = campaign_setup::incompatible_slots(
                                                this.character(),
                                                catalog,
                                            );
                                            for slot in removed {
                                                this.character_mut()
                                                    .starting_ancillaries
                                                    .remove(&slot);
                                            }
                                        }
                                        this.set_results_page(0);
                                        this.edited(cx);
                                    });
                                    true
                                })
                        });
                    }))
            }))
    }

    fn portraits(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(_) = &self.library else {
            return self.game_notice(cx);
        };
        let campaign = Campaign::of(&self.config).label();
        let source_label = self.source.as_ref().map_or(campaign, |path| filename(path));
        let header = self
            .catalog_column()
            .gap_2()
            .child(
                row_ui()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        col()
                            .min_w_0()
                            .gap_1()
                            .child(caption("Portrait source"))
                            .child(div().truncate().child(source_label.to_owned())),
                    )
                    .child(
                        row_ui()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                control("vanilla", self.source.is_none() && !self.show_workshop)
                                    .child(campaign)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse_portraits(None, cx);
                                        this.clear_search(window, cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                control("workshop", self.show_workshop)
                                    .child(if self.show_workshop {
                                        "Back to portraits"
                                    } else {
                                        "Workshop"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_workshop = !this.show_workshop;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                control("open-pack", false).child("Open pack…").on_click(
                                    cx.listener(|this, _, _, cx| this.open_pack_dialog(cx)),
                                ),
                            ),
                    ),
            )
            .when(
                self.pending_galleries.contains(&self.source)
                    || (self.config.expanded_compat && self.expanded_loading),
                |element| element.child(body("Reading campaign portraits and artwork…")),
            )
            .when_some(self.source_error.as_ref(), |element, error| {
                element.child(notice(error.clone(), CINNABAR))
            });
        if self.show_workshop {
            return header.child(self.workshop(cx)).into_any_element();
        }
        let Some(gallery) = self.gallery(&self.source) else {
            if let Some(Err(error)) = self.galleries.get(&self.source) {
                return header
                    .child(notice(error.clone(), CINNABAR))
                    .into_any_element();
            }
            return header.into_any_element();
        };
        let query = self.query(cx);
        let selected = (self.source == self.character().portrait_pack)
            .then(|| gallery.find(&self.character().art_set))
            .flatten()
            .map(|p| p.key.as_str());
        let matches = gallery.tiles(&self.portrait_filters, &query, selected);
        let page = self.catalog_page(Catalog::Portraits, matches.len());
        let visible = &matches[page.range()];
        // Keep the selected portrait visible while browsing other candidates.
        let preview = self
            .inspecting
            .as_ref()
            .and_then(|key| gallery.find(key))
            .map(|item| (item, gallery, Some(item.key.as_str()) == selected))
            .or_else(|| {
                self.assigned_portrait(self.character())
                    .map(|(item, gallery)| (item, gallery, true))
            });
        let factor = self.text_size.factor();
        let popup_inner = f32::from(self.popup_size(window).width) - 24. * factor - 2.;
        let preview_width = (popup_inner * 0.30).clamp(185., 360.);
        // Account for the gap beside the preview and the results scrollbar gutter.
        let grid_width = popup_inner - preview_width - 20. * factor;
        let gap = 8. * factor;
        let columns = ((grid_width + gap) / (122. * factor + gap))
            .floor()
            .clamp(1., 8.) as u16;
        let tile_width = (grid_width + gap) / f32::from(columns) - gap;
        let tile_height = px((tile_width * 1.05).clamp(116., 170.) + 49. * factor);
        self.portrait_images_drawn.set(true);
        let images = self
            .portrait_images
            .borrow_mut()
            .get_or_insert_with(|| visible_images::VisibleImages::new(cx))
            .clone();
        images.update(cx, |images, _| images.next_render());
        let portraits = visible
            .iter()
            .enumerate()
            .map(|(index, &item)| {
                // Tiles away from the visible area are plain boxes of the same size, so
                // each frame lays out only a few dozen full tiles.
                if !self.portrait_window.contains(&index) {
                    return div()
                        .w_full()
                        .h(tile_height)
                        .flex_shrink_0()
                        .rounded(px(5.))
                        .bg(rgb(CARD))
                        .into_any_element();
                }
                let key = item.key.clone();
                let label = item.label.clone();
                let current = Some(item.key.as_str()) == selected;
                let from = self.source.clone();
                let playable = item.can_export && gallery.complete(item);
                let gender = Gender::from_label(item.gender);
                let status = if current {
                    Some("Selected")
                } else if playable {
                    None
                } else {
                    Some(gallery.detail(item))
                };
                let status = status.unwrap_or(item.gender);
                let details = item.class().map_or_else(
                    || status.to_owned(),
                    |label| {
                        let class = label.split(" (").next().unwrap_or(label);
                        format!("{status} · {class}")
                    },
                );
                let full = gallery.image(item, None);
                let art = full.clone().map(|uri| fitted(uri, TILE_PIXELS));
                let hover_art = full.map(|uri| fitted(uri, HOVER_PIXELS));
                let hover_label = label.clone();
                let hover_images = images.clone();
                control(format!("portrait-{key}"), current)
                    .w_full()
                    .min_w_0()
                    .h(tile_height)
                    .flex_shrink_0()
                    .p_0()
                    .flex_col()
                    .items_start()
                    .justify_start()
                    .gap_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .min_h_0()
                            .flex_1()
                            .w_full()
                            .overflow_hidden()
                            .bg(rgb(INK))
                            // The plain picture is composed once and shared with earlier
                            // views; the selected panel shows the current armour.
                            .child(div().absolute().inset_0().size_full().flex().child(picture(
                                art,
                                "◇",
                                ObjectFit::Contain,
                            ))),
                    )
                    .child(
                        col()
                            .w_full()
                            .flex_shrink_0()
                            .px_2()
                            .py_1()
                            .child(
                                body(label)
                                    .truncate()
                                    .text_color(rgb(PAPER))
                                    .font_weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .child(caption(details).truncate().text_color(rgb(if current {
                                GOLD
                            } else {
                                MUTED
                            }))),
                    )
                    .tooltip(move |window, cx| {
                        let art = hover_art.clone();
                        let name = hover_label.clone();
                        let images = hover_images.clone();
                        gpui_component::tooltip::Tooltip::element(move |window, _| {
                            let height =
                                (window.viewport_size().height * 0.38).clamp(px(170.), px(320.));
                            col()
                                .gap_1()
                                .w(height * 0.72)
                                .child(
                                    div()
                                        .flex()
                                        .w(height * 0.72)
                                        .h(height)
                                        .overflow_hidden()
                                        .child(
                                            gpui::image_cache(images.clone()).size_full().child(
                                                picture(art.clone(), "◇", ObjectFit::Contain),
                                            ),
                                        ),
                                )
                                .child(body(name.clone()).text_color(rgb(PAPER)))
                        })
                        .build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if playable {
                            this.inspecting = None;
                            this.choose_portrait(&key, from.clone(), gender, window, cx);
                        } else {
                            this.inspecting = Some(key.clone());
                            cx.notify();
                        }
                    }))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let previous_window = self.portrait_window.clone();
        let editor = cx.weak_entity();
        // Opening the popup scrolls to the selected portrait.
        let reveal = lazy_cards::reveal_selection(
            self.reveal_passes,
            visible
                .iter()
                .position(|item| Some(item.key.as_str()) == selected),
            self.results_scroll.clone(),
            cx,
        );
        let grid = gpui::image_cache(images).w_full().child(
            div()
                .grid()
                .grid_cols(columns)
                .gap_2()
                .children(portraits)
                .on_children_prepainted(move |tiles, window, cx| {
                    reveal(&tiles, window, cx);
                    let viewport = window.content_mask().bounds;
                    let within = |screens: f32| {
                        let reach = viewport.size.height * screens;
                        let near = |bounds: &Bounds<Pixels>| {
                            bounds.bottom() >= viewport.top() - reach
                                && bounds.top() <= viewport.bottom() + reach
                        };
                        tiles
                            .iter()
                            .position(near)
                            .map(|first| first..tiles.iter().rposition(near).unwrap_or(first) + 1)
                    };
                    // Render tiles within 1.5 screens of the view, but only move that range once
                    // the view comes within half a screen of its edge. Most scroll frames then
                    // need no update and no re-render.
                    let needed = within(0.5);
                    let covered = needed.as_ref().is_none_or(|needed| {
                        previous_window.start <= needed.start && needed.end <= previous_window.end
                    });
                    if !covered {
                        let window_range =
                            within(1.5).unwrap_or_else(|| 0..PORTRAIT_WINDOW.min(tiles.len()));
                        let editor = editor.clone();
                        let window_range = window_range.clone();
                        cx.defer(move |cx| {
                            let _ = editor.update(cx, |editor, cx| {
                                editor.portrait_window = window_range;
                                cx.notify();
                            });
                        });
                    }
                }),
        );
        header
            .child(
                row_ui()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(self.search_box()))
                    .children(["All", "Male", "Female", "Unknown"].map(|filter| {
                        control(
                            format!("portrait-filter-{filter}"),
                            self.portrait_filters.gender == filter,
                        )
                        .child(filter)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.portrait_filters.gender = filter;
                            this.set_results_page(0);
                            cx.notify();
                        }))
                    })),
            )
            .child(self.portrait_filter_bar(cx))
            .when(self.officer_editor.is_some(), |view| {
                view.child(
                    row_ui().child(
                        control(
                            "officer-default-portrait",
                            self.character().art_set.is_empty(),
                        )
                        .child("Campaign default")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let character = this.character_mut();
                            character.art_set.clear();
                            character.portrait_pack = None;
                            character.portrait_model = None;
                            this.restore_portrait_source(cx);
                            this.edited(cx);
                        })),
                    ),
                )
            })
            .child(self.pagination(Catalog::Portraits, page, cx))
            .child(
                row_ui()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .child(
                        self.catalog_results(
                            Catalog::Portraits,
                            col()
                                .gap_3()
                                .child(grid)
                                .when(matches.is_empty(), |element| {
                                    let message =
                                        if query.is_empty() && self.portrait_filters.is_default() {
                                            "This source has no complete character portraits."
                                        } else {
                                            "No portraits match this search."
                                        };
                                    element.child(notice(message, MUTED))
                                }),
                        ),
                    )
                    .child(self.portrait_preview(preview, cx).w(px(preview_width))),
            )
            .into_any_element()
    }

    fn portrait_preview(
        &self,
        preview: Option<(&Portrait, &Gallery, bool)>,
        cx: &mut Context<Self>,
    ) -> Div {
        let frame = panel()
            .h_full()
            .max_h(px(560.))
            .flex_shrink_0()
            .p_0()
            .overflow_hidden();
        let Some((item, gallery, selected)) = preview else {
            return frame
                .items_center()
                .justify_center()
                .p_3()
                .child(body("Select a portrait to preview it here."));
        };
        let armour = self
            .character()
            .starting_ancillaries
            .get("armour")
            .map(String::as_str);
        let status = if selected {
            "Selected"
        } else if item.can_export && gallery.complete(item) {
            "Click to select"
        } else {
            gallery.detail(item)
        };
        let gender = if selected {
            self.character()
                .portrait_model
                .map_or(item.gender, Gender::label)
        } else {
            item.gender
        };
        let choose_model =
            item.needs_model() && self.inspecting.as_deref() == Some(item.key.as_str());
        frame
            .child(
                div()
                    .relative()
                    .min_h_0()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .bg(rgb(INK))
                    .child(div().absolute().inset_0().size_full().flex().child(picture(
                        gallery.image(item, armour),
                        "◇",
                        ObjectFit::Contain,
                    ))),
            )
            .child(
                col()
                    .flex_shrink_0()
                    .p_3()
                    .gap_1()
                    .child(self.heading(item.label.clone(), ITEM_TITLE_SIZE))
                    .child(
                        caption(format!("{gender} · {status}")).text_color(rgb(if selected {
                            GOLD
                        } else {
                            MUTED
                        })),
                    )
                    .when(
                        gallery.detail(item) != status
                            && gallery.detail(item) != item.gender
                            && !(selected && gallery.complete(item)),
                        |details| details.child(caption(gallery.detail(item))),
                    )
                    .when(choose_model, |details| {
                        details
                            .child(body("Choose the in-game body and voice for this artwork."))
                            .child(
                                row_ui().flex_wrap().gap_1().children(
                                    [Gender::Male, Gender::Female]
                                        .into_iter()
                                        .filter(|&model| item.supports_model(model))
                                        .map(|model| {
                                            let key = item.key.clone();
                                            let source = self.source.clone();
                                            control(
                                                format!("portrait-model-{}", model.label()),
                                                false,
                                            )
                                            .child(format!(
                                                "Use {} model",
                                                model.label().to_lowercase()
                                            ))
                                            .on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    this.inspecting = None;
                                                    this.choose_portrait(
                                                        &key,
                                                        source.clone(),
                                                        Some(model),
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                            )
                                        }),
                                ),
                            )
                    }),
            )
    }

    fn workshop(&self, cx: &mut Context<Self>) -> Div {
        let query = self.pack_search.read(cx).value().to_lowercase();
        let matches: Vec<_> = self
            .workshop
            .iter()
            .filter(|path| {
                query.is_empty()
                    || matches_text(
                        &query,
                        &[
                            filename(path),
                            path.parent().map(filename).unwrap_or_default(),
                        ],
                    )
            })
            .collect();
        let page = self.catalog_page(Catalog::Workshop, matches.len());
        panel()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(Input::new(&self.pack_search).w_full())
            .child(self.pagination(Catalog::Workshop, page, cx))
            .child(
                self.catalog_results(
                    Catalog::Workshop,
                    col()
                        .gap_1()
                        .children(matches[page.range()].iter().map(|&path| {
                            let selected =
                                self.source.as_ref().is_some_and(|source| source == path);
                            let chosen = path.clone();
                            control(format!("workshop-{}", path.display()), selected)
                                .w_full()
                                .flex_shrink_0()
                                .gap_3()
                                .justify_start()
                                .child(div().flex_1().truncate().child(filename(path).to_owned()))
                                .child(body(
                                    path.parent().map(filename).unwrap_or_default().to_owned(),
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.load_source(chosen.clone(), cx)
                                }))
                        }))
                        .when(matches.is_empty(), |element| {
                            element.child(body(if self.workshop.is_empty() {
                                "No installed Three Kingdoms Workshop packs were found."
                            } else {
                                "No Workshop packs match this search."
                            }))
                        }),
                ),
            )
    }

    fn traits(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.library.is_none() {
            return self.game_notice(cx);
        }
        let traits = match self
            .character_catalog()
            .and_then(|c| c.traits.as_deref().map_err(String::as_str))
        {
            Ok(traits) => traits,
            Err(error) => return notice(error.to_owned(), GOLD).into_any_element(),
        };
        let query = self.query(cx);
        // As in the career popup: a searchable menu of what trait effects change.
        let editor = cx.weak_entity();
        let effect_picker = window.use_keyed_state(
            ("trait-effect", traits.as_ptr() as usize),
            cx,
            |window, cx| {
                cx.subscribe(
                    &cx.entity(),
                    move |_, _, _: &SelectEvent<SearchableVec<String>>, cx| {
                        let _ = editor.update(cx, |this, cx| {
                            this.set_results_page(0);
                            cx.notify();
                        });
                    },
                )
                .detach();
                let topics: std::collections::BTreeSet<_> = traits
                    .iter()
                    .flat_map(|item| &item.lines)
                    .map(|line| line.topic.clone())
                    .collect();
                SelectState::new(
                    SearchableVec::new(topics.into_iter().collect::<Vec<_>>()),
                    None,
                    window,
                    cx,
                )
                .searchable(true)
            },
        );
        let topic = effect_picker.read(cx).selected_value().cloned();
        let topic = topic.as_deref();
        let mut entries = traits
            .iter()
            .filter(|item| {
                self.trait_category
                    .is_none_or(|category| item.category == Some(category))
            })
            .filter(|item| {
                (topic.is_none() && self.trait_scope == game::career_search::Scope::Any)
                    || item
                        .lines
                        .iter()
                        .any(|line| self.trait_effect_matches(line, topic))
            })
            .filter(|item| {
                let mut fields = vec![
                    item.title.as_str(),
                    item.description.as_str(),
                    item.key.as_str(),
                ];
                fields.extend(item.effects.iter().map(String::as_str));
                matches_text(&query, &fields)
            })
            .collect::<Vec<_>>();
        // As in the career popup. Traits with nothing to sort by follow, in name order.
        match self.trait_sort {
            game::career_search::Sort::Name => {}
            game::career_search::Sort::LowestPoints => entries.sort_by_cached_key(|item| {
                self.attribute_points(&item.key).map_or((1, 0), |p| (0, p))
            }),
            game::career_search::Sort::HighestPoints => entries.sort_by_cached_key(|item| {
                self.attribute_points(&item.key).map_or((1, 0), |p| (0, -p))
            }),
            sort => {
                let mut keyed: Vec<_> = entries
                    .into_iter()
                    .map(|item| {
                        let value = self
                            .trait_sort_line(item, topic)
                            .and_then(|line| line.value);
                        (value, item)
                    })
                    .collect();
                keyed.sort_by(|a, b| sort.compare(a.0, b.0));
                entries = keyed.into_iter().map(|(_, item)| item).collect();
            }
        }
        let page = self.catalog_page(Catalog::Traits, entries.len());
        let columns = self.choice_columns(window);
        let chosen = &self.character().starting_traits;
        // A clicked card shows in full on the right; otherwise the last trait chosen does.
        let shown = self
            .trait_candidate
            .as_deref()
            .or(chosen.last().map(String::as_str))
            .and_then(|key| traits.iter().find(|item| item.key == key));
        let previewing = shown.is_some_and(|item| !chosen.contains(&item.key));
        let picks = chosen
            .iter()
            .map(|key| {
                let item = traits.iter().find(|item| item.key == *key);
                let issue = item.map_or_else(
                    || Some("Unavailable in this campaign".into()),
                    |t| {
                        t.selection_issue(
                            self.config.character_family(),
                            self.character(),
                            traits,
                            self.historical_donor()
                                .map_or(&[][..], game::historical_builds::Build::traits),
                        )
                    },
                );
                let key = key.clone();
                let card = item.map(|_| {
                    hover_card::HoverCard::new(
                        cx.weak_entity(),
                        hover_card::Subject::Trait(key.clone()),
                    )
                });
                control(format!("trait-chip-{key}"), true)
                    .when_some(card, |chip, card| chip.tooltip(card.builder()))
                    .gap_2()
                    .child(div().size(px(22.)).child(picture(
                        item.and_then(|t| self.catalog_art(t.icon_source, t.icon.as_deref()?)),
                        "◇",
                        ObjectFit::Contain,
                    )))
                    .child(item.map_or_else(|| key.clone(), |t| t.title.clone()))
                    .when_some(issue, |chip, reason| {
                        chip.child(caption(reason).text_color(rgb(CINNABAR)))
                    })
                    // Only the × removes the trait; clicking the chip shows it in the side
                    // panel, as clicking its card does.
                    .child(
                        div()
                            .id(SharedString::from(format!("remove-{key}")))
                            .px_1()
                            .cursor_pointer()
                            .hover(|cross| cross.text_color(rgb(CINNABAR)))
                            .child("×")
                            .on_click(cx.listener({
                                let key = key.clone();
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.character_mut()
                                        .starting_traits
                                        .retain(|item| item != &key);
                                    this.edited(cx);
                                }
                            })),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.trait_candidate = Some(key.clone());
                        cx.notify();
                    }))
            })
            .collect::<Vec<_>>();
        let grid = col()
            .gap_2()
            .when(columns > 1, |grid| {
                grid.grid().grid_cols(columns).items_start()
            })
            .children(
                entries[page.range()]
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        if self.trait_cards.shows(index) {
                            self.trait_card(
                                item,
                                traits,
                                shown.map(|t| t.key.as_str()),
                                &query,
                                topic,
                                cx,
                            )
                        } else {
                            self.trait_placeholder(item)
                        }
                    }),
            )
            .on_children_prepainted(
                self.trait_cards.track(
                    entries[page.range()]
                        .iter()
                        .map(|item| item.key.clone())
                        .collect(),
                    |editor| &mut editor.trait_cards,
                    cx,
                ),
            )
            .when(entries.is_empty(), |element| {
                element.child(notice("No matching traits.", MUTED))
            });
        let categories = row_ui().gap_2().flex_wrap().children(
            std::iter::once((None, "All", MUTED))
                .chain(
                    TRAIT_CATEGORIES.map(|(category, label, tone)| (Some(category), label, tone)),
                )
                .map(|(category, label, tone)| {
                    control(
                        format!("trait-category-{label}"),
                        self.trait_category == category,
                    )
                    .h(ui_length(30.))
                    .gap_2()
                    .when(category.is_some(), |filter| filter.child(dot(tone, 7.)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.trait_category = category;
                        this.set_results_page(0);
                        cx.notify();
                    }))
                }),
        );
        // As in the career popup.
        let filter_bar = {
            use game::career_search::{Scope, Sort};
            use gpui_component::button::ButtonVariants as _;
            let filtered =
                topic.is_some() || self.trait_scope != Scope::Any || self.trait_sort != Sort::Name;
            let effect_picker = effect_picker.clone();
            row_ui()
                .gap_2()
                .flex_wrap()
                .items_end()
                .child(
                    col()
                        .w(ui_length(190.))
                        .gap_1()
                        .child(caption("Stat or effect"))
                        .child(
                            Select::new(&effect_picker)
                                .small()
                                .w_full()
                                .menu_width(ui_length(340.))
                                .placeholder("Any stat or effect")
                                .search_placeholder("Find a stat or effect")
                                .cleanable(true),
                        ),
                )
                .child(catalog::filter_menu(
                    "Scope",
                    vec![
                        (Scope::Any, "Any scope"),
                        (Scope::Personal, "Character"),
                        (Scope::Army, "Own army or retinue"),
                        (Scope::Commandery, "Administered commandery"),
                        (Scope::Faction, "Faction-wide"),
                        (Scope::Minister, "As minister"),
                    ],
                    self.trait_scope,
                    |this, v| this.trait_scope = v,
                    cx,
                ))
                .child(catalog::filter_menu(
                    "Sort by",
                    vec![
                        (Sort::Name, "Trait name"),
                        (Sort::Lowest, "Lowest matching value"),
                        (Sort::Highest, "Highest matching value"),
                        (Sort::HighestPoints, "Highest total points"),
                        (Sort::LowestPoints, "Lowest total points"),
                    ],
                    self.trait_sort,
                    |this, v| this.trait_sort = v,
                    cx,
                ))
                .when(filtered, |row| {
                    row.child(
                        Button::new("clear-trait-filters")
                            .ghost()
                            .small()
                            .label("Reset filters")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                effect_picker.update(cx, |picker, cx| {
                                    picker.set_selected_index(None, window, cx)
                                });
                                this.trait_scope = Default::default();
                                this.trait_sort = Default::default();
                                this.set_results_page(0);
                                cx.notify();
                            })),
                    )
                })
        };
        let results = col()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .gap_1()
            .child(self.search_box())
            .child(categories)
            .child(filter_bar)
            .child(self.pagination(Catalog::Traits, page, cx))
            .child(self.catalog_results(Catalog::Traits, grid));
        let detail = match shown {
            Some(item) => self.trait_detail(item, traits, cx).into_any_element(),
            None => body("Click a trait to see it in full here.").into_any_element(),
        };
        self.catalog_column()
            .gap_2()
            .child(
                panel()
                    .gap_2()
                    .child(
                        row_ui()
                            .justify_between()
                            .items_center()
                            .gap_3()
                            .child(self.heading("Starting traits", SECTION_TITLE_SIZE))
                            .child(caption(format!("{} / 3 selected", chosen.len()))),
                    )
                    .child(body("Choose up to three traits, including one physical trait. Leave empty to keep the campaign defaults."))
                    .child(row_ui().gap_2().flex_wrap().children(picks)),
            )
            .child(
                // As in the skill and career popups: the traits on the left, the inspected one
                // on the right.
                row_ui().flex_1().min_h_0().gap_2().child(results).child(
                    skill_editor::selection_panel(
                        "selected-trait",
                        if previewing {
                            "PREVIEW TRAIT"
                        } else {
                            "SELECTED TRAIT"
                        },
                        None,
                        detail,
                    )
                    .build(),
                ),
            )
            .into_any_element()
    }

    /// The trait in the side panel: whether it can be taken, the button that adds or removes
    /// it, the classes that can have it, then the trait as its hover card shows it.
    fn trait_detail(&self, item: &Trait, traits: &[Trait], cx: &mut Context<Self>) -> Div {
        let selected = self.character().starting_traits.contains(&item.key);
        let family = self.config.character_family();
        let issue = item.selection_issue(
            family,
            self.character(),
            traits,
            self.historical_donor()
                .map_or(&[][..], game::historical_builds::Build::traits),
        );
        let full = self.character().starting_traits.len() >= 3;
        let can_add = !full && issue.is_none();
        let classes: Vec<_> = CLASSES
            .iter()
            .filter(|(subtype, ..)| item.fits(family, subtype))
            .map(|(_, name, ..)| *name)
            .collect();
        let access = match classes.len() {
            0 => "No eligible classes in this playstyle".to_owned(),
            5 => "All five classes".to_owned(),
            _ => classes.join(", "),
        };
        let reason = issue
            .or_else(|| (!selected && full).then(|| "Three traits are already selected".into()));
        let key = item.key.clone();
        col()
            .gap_2()
            .child(caption(access))
            .when(!selected, |detail| {
                detail.when_some(reason, |detail, reason| {
                    detail.child(caption(reason).text_color(rgb(CINNABAR)))
                })
            })
            .child(
                Button::new("toggle-trait")
                    .when(selected, |button| button.custom(secondary_button(cx)))
                    .when(!selected, |button| button.primary())
                    .disabled(!selected && !can_add)
                    .label(if selected {
                        format!("Remove {}", item.title)
                    } else {
                        format!("Add {}", item.title)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let traits = &mut this.character_mut().starting_traits;
                        if let Some(at) = traits.iter().position(|item| item == &key) {
                            traits.remove(at);
                        } else if traits.len() < 3 {
                            traits.push(key.clone());
                        } else {
                            return;
                        }
                        this.edited(cx);
                    })),
            )
            .child(hover_card::subject_details(
                self,
                &hover_card::Subject::Trait(item.key.clone()),
                true,
            ))
    }

    /// Compact trait summary, the size of a skill card. Hovering shows the full trait;
    /// clicking shows it in the side panel, where it can be added or removed. An effect that
    /// matches the search is the one summarised, highlighted.
    fn trait_card(
        &self,
        item: &Trait,
        traits: &[Trait],
        shown: Option<&str>,
        query: &str,
        topic: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selected = self.character().starting_traits.contains(&item.key);
        let available = selected
            || (self.character().starting_traits.len() < 3
                && item
                    .selection_issue(
                        self.config.character_family(),
                        self.character(),
                        traits,
                        self.historical_donor()
                            .map_or(&[][..], game::historical_builds::Build::traits),
                    )
                    .is_none());
        let key = item.key.clone();
        let kind = if item.physical {
            "Physical"
        } else {
            "Personality"
        };
        let current = if selected { "Selected · " } else { "" };
        let points = self
            .attribute_points(&item.key)
            .filter(|points| *points != 0);
        let category = TRAIT_CATEGORIES
            .iter()
            .find(|(category, _, _)| Some(*category) == item.category);
        let icon = item
            .icon
            .as_deref()
            .and_then(|path| self.catalog_art(item.icon_source, path));
        let searched = !query.trim().is_empty();
        // With an effect, scope or value sort chosen, the effect that matches them; otherwise
        // the first effect the search matches.
        let scoped = (topic.is_some()
            || self.trait_scope != game::career_search::Scope::Any
            || self.trait_sort.by_effect())
        .then(|| {
            self.trait_sort_line(item, topic)
                .map(|line| line.label.as_str())
        })
        .flatten();
        let (summary, matched) = match scoped.or_else(|| {
            item.effects
                .iter()
                .find(|effect| searched && matches_text(query, &[effect.as_str()]))
                .map(String::as_str)
        }) {
            Some(effect) => (effect, true),
            None => match item.effects.first() {
                Some(effect) => (effect.as_str(), false),
                None => (item.description.as_str(), false),
            },
        };
        let button = Button::new(SharedString::from(format!("trait-choice-{key}")))
            .outline()
            .w_full()
            .h(ui_length(72.))
            .justify_start()
            .px_2()
            .overflow_hidden()
            .selected(shown == Some(key.as_str()))
            .child(
                row_ui()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .when(!available, |card| card.opacity(0.62))
                    .child(div().size(ui_length(30.)).flex_shrink_0().child(picture(
                        icon,
                        "◇",
                        ObjectFit::Contain,
                    )))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .child(
                                body(item.title.clone())
                                    .w_full()
                                    .truncate()
                                    .text_color(rgb(if selected { GOLD } else { PAPER })),
                            )
                            .child(
                                row_ui()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1()
                                    .child(caption(format!("{current}{kind}")).flex_shrink_0())
                                    .when_some(category, |line, (_, label, tone)| {
                                        line.child(caption("·"))
                                            .child(dot(*tone, 7.))
                                            .child(caption(*label).flex_shrink_0())
                                    })
                                    // The attribute points the trait adds, as career cards show.
                                    .when_some(points, |line, points| {
                                        line.child(
                                            caption(format!("· {points} points"))
                                                .min_w_0()
                                                .truncate(),
                                        )
                                    }),
                            )
                            .child(
                                caption(summary.to_owned())
                                    .w_full()
                                    .truncate()
                                    .when(matched, |text| text.text_color(rgb(GOLD))),
                            ),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.trait_candidate = Some(key.clone());
                cx.notify();
            }));
        div()
            .id(SharedString::from(format!(
                "trait-choice-hover-{}",
                item.key
            )))
            .w_full()
            .min_w_0()
            .child(button)
            .tooltip(
                hover_card::HoverCard::new(
                    cx.weak_entity(),
                    hover_card::Subject::Trait(item.key.clone()),
                )
                .builder(),
            )
    }

    /// The trait effect its card summarises: the first that matches the effect and scope
    /// filters, or with Sort by on a value, the matching effect that sorts first.
    fn trait_sort_line<'a>(
        &self,
        item: &'a Trait,
        topic: Option<&str>,
    ) -> Option<&'a game::EffectLine> {
        let mut matching = item
            .lines
            .iter()
            .filter(|line| self.trait_effect_matches(line, topic));
        if self.trait_sort.by_effect() {
            matching.min_by(|a, b| self.trait_sort.compare(a.value, b.value))
        } else {
            matching.next()
        }
    }

    /// Whether a trait effect is of the chosen kind, if any, and at the chosen scope.
    fn trait_effect_matches(&self, line: &game::EffectLine, topic: Option<&str>) -> bool {
        topic.is_none_or(|topic| line.topic == topic) && self.trait_scope.matches(&line.scope_key)
    }

    /// An empty card the size of a trait card out of view.
    fn trait_placeholder(&self, item: &Trait) -> Stateful<Div> {
        panel()
            .id(SharedString::from(format!("trait-choice-{}", item.key)))
            .min_w_0()
            .p_0()
            .h(ui_length(72.))
    }

    /// The loading overlay's heading: what kind of work is running.
    fn busy_title(&self) -> &'static str {
        if self.exporting && !self.loading {
            "Exporting"
        } else {
            "Loading"
        }
    }

    /// What is loading right now, if anything, in words for the loading overlay.
    fn busy_message(&self) -> Option<String> {
        if self.exporting && !self.loading {
            return Some(
                self.export_status
                    .clone()
                    .unwrap_or_else(|| "Building the mod pack".into()),
            );
        }
        if self.loading {
            let stage = self
                .load_stage
                .lock()
                .map(|s| s.clone())
                .unwrap_or_default();
            return Some(if stage.is_empty() {
                "Reading the game files".into()
            } else {
                stage
            });
        }
        None
    }

    fn background_activity(&self) -> Option<&'static str> {
        if self.expanded_loading {
            return Some("Reading 190 Expanded");
        }
        if !self.pending_galleries.is_empty() {
            return Some("Loading portraits");
        }
        if self.founder_draft.is_none()
            && !matches!(self.court_view, CourtView::PickFounder(_))
            && matches!(
                self.page,
                Page::Officers | Page::Relationships | Page::Library
            )
            && self
                .relationship_editor
                .rosters
                .get(&Campaign::of(&self.config).flags())
                .is_some_and(Option::is_none)
        {
            return Some("Reading historical characters");
        }
        None
    }

    /// Startup and pack export need exclusive access. Catalog reads remain interactive.
    fn busy_overlay(&mut self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let message = self.busy_message()?;
        // Redraw while visible so the step stays current.
        if !self.load_ticker {
            self.load_ticker = true;
            cx.spawn(async move |entity, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(200))
                        .await;
                    let busy = entity
                        .update(cx, |editor, cx| {
                            let busy = editor.busy_message().is_some();
                            if !busy {
                                editor.load_ticker = false;
                            }
                            cx.notify();
                            busy
                        })
                        .unwrap_or(false);
                    if !busy {
                        break;
                    }
                }
            })
            .detach();
        }
        Some(
            div()
                .id("busy-overlay")
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(SCRIM))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    panel()
                        .w(ui_length(420.))
                        .p_5()
                        .gap_3()
                        .items_center()
                        .child(self.heading(self.busy_title(), SECTION_TITLE_SIZE))
                        .child(body(message).text_center().text_color(rgb(PAPER)))
                        .child(
                            div()
                                .w_full()
                                .h(px(3.))
                                .rounded(px(2.))
                                .bg(rgb(LINE))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(0.3))
                                        .bg(rgb(GOLD))
                                        .with_animation(
                                            "busy-bar",
                                            Animation::new(Duration::from_millis(1850)).repeat(),
                                            |bar, phase| {
                                                let position = (1.
                                                    - (phase * std::f32::consts::TAU).cos())
                                                    / 2.;
                                                bar.ml(relative(position * 0.7))
                                            },
                                        ),
                                ),
                        ),
                ),
        )
    }

    /// The edited character's starting equipment, including campaign defaults.
    fn worn_equipment(&self) -> std::collections::BTreeMap<String, String> {
        // The founder's defaults come from the faction leader's template, not a gendered one.
        let gender = (self.seat() != Seat::Founder).then_some(self.member().female);
        self.character_catalog()
            .ok()
            .and_then(|c| c.attributes.as_ref().ok())
            .and_then(|attrs| {
                attrs
                    .starting_equipment(self.character(), gender, self.attribute_mode)
                    .ok()
            })
            .unwrap_or_else(|| self.character().starting_ancillaries.clone())
    }

    fn choice_columns(&self, window: &Window) -> u16 {
        let width = f32::from(self.popup_size(window).width) / self.text_size.factor();
        ((width * 0.66 - 36.) / 245.).floor().clamp(1., 4.) as u16
    }

    fn equipment(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if self.library.is_none() {
            return self.game_notice(cx);
        }
        let query = self.query(cx);
        let slot = self.slot;
        let catalog = match self.equipment_catalog() {
            Ok(items) => items,
            Err(error) => return notice(error.to_owned(), GOLD).into_any_element(),
        };
        let element = self.character().element();
        let worn = self.worn_equipment();
        let donor = self.historical_donor();
        let signature = |key: &str, item: &game::Equipment| {
            donor.is_some_and(|donor| donor.permits_gear(key, item))
        };
        let mut entries = catalog
            .iter()
            .filter(|(key, item)| {
                item.slot == slot
                    && self
                        .equipment_filters
                        .matches(item, element, signature(key, item))
                    && (matches_text(
                        &query,
                        &[
                            &item.title,
                            key,
                            &item.rarity,
                            &item.description,
                            item.weapon_type.map_or("", |kind| kind.label()),
                        ],
                    ) || item
                        .sets
                        .iter()
                        .any(|set| matches_text(&query, &[&set.title])))
            })
            .collect::<Vec<_>>();
        // The equipped item keeps its place; opening the popup scrolls to it.
        let equipped = worn.get(slot).map(String::as_str);
        entries.sort_by_cached_key(|(key, item)| {
            (
                !(item.fits(element) || signature(key, item)),
                item.title.to_lowercase(),
            )
        });
        let page = self.catalog_page(Catalog::Equipment, entries.len());
        let equipped_index = entries[page.range()]
            .iter()
            .position(|(key, _)| Some(key.as_str()) == equipped);
        // The selected item panel takes about a third of the width.
        let columns = self.choice_columns(window);
        self.catalog_column()
            .gap_2()
            // Whether this slot uses the campaign's item or a chosen one, with a way back.
            .child(row_ui().gap_3().items_center().flex_wrap().map(|row| {
                if self.character().starting_ancillaries.contains_key(slot) {
                    row.child(caption("Your choice replaces the campaign default."))
                        .child(
                            control("gear-default", false)
                                .h(ui_length(26.))
                                .px_2()
                                .child("Use campaign default")
                                .on_click(cx.listener(move |editor, _, _, cx| {
                                    editor.character_mut().starting_ancillaries.remove(slot);
                                    editor.inspecting = None;
                                    editor.edited(cx);
                                })),
                        )
                } else {
                    row.child(caption("Using the campaign default."))
                }
            }))
            .child(self.search_box())
            .child(self.equipment_filter_bar(catalog, cx))
            .when(slot == "weapon", |view| {
                view.child(equipment_picker::class_weapon_guide(
                    catalog,
                    &self.character().subtype,
                ))
            })
            .child(self.pagination(Catalog::Equipment, page, cx))
            .child(
                // As in the portrait popup: the items on the left, the equipped one on the right.
                row_ui()
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .child(
                        self.catalog_results(
                            Catalog::Equipment,
                            col()
                                .gap_2()
                                .children(self.equipped_set_summaries(catalog, &worn, cx))
                                .child(
                                    col()
                                        .gap_2()
                                        .when(columns > 1, |grid| {
                                            grid.grid().grid_cols(columns).items_start()
                                        })
                                        .children(entries[page.range()].iter().enumerate().map(
                                            |(index, (key, item))| {
                                                if self.equipment_cards.shows(index) {
                                                    self.equipment_card(
                                                        key, item, &worn, element, cx,
                                                    )
                                                } else {
                                                    self.equipment_placeholder(key)
                                                }
                                            },
                                        ))
                                        .on_children_prepainted(
                                            self.equipment_cards.track_revealing(
                                                entries[page.range()]
                                                    .iter()
                                                    .map(|(key, _)| (*key).clone())
                                                    .collect(),
                                                |editor| &mut editor.equipment_cards,
                                                equipped_index,
                                                &self.results_scroll,
                                                self.reveal_passes,
                                                cx,
                                            ),
                                        ),
                                )
                                .when(entries.is_empty(), |element| {
                                    element.child(notice(
                                        "No equipment matches the current filters.",
                                        MUTED,
                                    ))
                                }),
                        ),
                    )
                    .child(equipment_picker::selection_panel_for(self, slot, &worn, cx).build()),
            )
            .into_any_element()
    }

    /// Why the edited character can't equip `item`, if it can't.
    fn equip_issue(
        &self,
        key: &str,
        item: &game::Equipment,
        element: &str,
    ) -> Option<&'static str> {
        item.unavailable.or_else(|| {
            let signature = self
                .historical_donor()
                .is_some_and(|donor| donor.permits_gear(key, item));
            (!(item.fits(element) || signature)).then_some("Requires a different character class")
        })
    }

    /// An equipment card, laid out like the career cards. The preview panel's Equip button
    /// equips it.
    fn equipment_card(
        &self,
        key: &str,
        item: &game::Equipment,
        worn: &std::collections::BTreeMap<String, String>,
        element: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let slot = self.slot;
        let current = worn.get(slot).map(String::as_str) == Some(key);
        let unavailable = self.equip_issue(key, item, element);
        let icon = self.catalog_art(item.art.0, &item.art.1);
        let (rarity, tone) = RARITIES
            .iter()
            .find(|(raw, _, _)| *raw == item.rarity)
            .map_or(("Unknown", MUTED), |(_, label, tone)| (*label, *tone));
        let inspect_key = key.to_owned();
        let keyboard_key = inspect_key.clone();
        let mode = self.equipment_filters.mode;
        let stats = if mode == Some(game::EquipmentMode::Records) {
            item.stats.records.as_ref().unwrap_or(&item.stats.battle)
        } else {
            &item.stats.battle
        };
        let details = stats
            .iter()
            .chain(item.stats.effects.iter())
            .take(2)
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ");
        let tags = [
            Some(rarity),
            item.weapon_type.map(|t| t.label()),
            item.modes.campaign_restriction(),
            (!item.removable).then_some("Locked"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let inspect = self.inspecting.as_deref() == Some(key);
        panel()
            .id(SharedString::from(format!("equipment-{key}")))
            .tab_index(0)
            .focus(|c| c.border_color(rgb(GOLD)))
            .on_key_down(cx.listener(move |s, event: &gpui::KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    s.inspecting = Some(keyboard_key.clone());
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .h(ui_length(86.))
            .flex_shrink_0()
            .overflow_hidden()
            .min_w_0()
            .px_2()
            .py_1()
            .gap_1()
            .cursor_pointer()
            .hover(|c| c.bg(rgb(LIFT)))
            .when(current || inspect, |c| {
                c.border_color(rgb(if inspect { JADE } else { GOLD }))
            })
            .on_click(cx.listener(move |s, _, _, cx| {
                s.inspecting = Some(inspect_key.clone());
                cx.notify();
            }))
            .tooltip({
                // The item in full, as on the sheet's equipment badges.
                let card = equipment_picker::EquipmentTooltip::new(
                    cx.weak_entity(),
                    key.to_owned(),
                    std::rc::Rc::new(worn.clone()),
                );
                move |_, cx| cx.new(|_| card.clone()).into()
            })
            .child(
                // The item's art in its own column; every line of text lines up beside it.
                row_ui()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .gap_2()
                    .child(div().size(ui_length(56.)).flex_shrink_0().child(picture(
                        icon,
                        "◇",
                        ObjectFit::Contain,
                    )))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                body(item.title.clone())
                                    .truncate()
                                    .text_color(rgb(PAPER))
                                    .font_weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .child(caption(tags).truncate().text_color(rgb(tone)))
                            .child(
                                // A personal item's owner leads its brief stats, in gold.
                                row_ui()
                                    .min_w_0()
                                    .when_some(item.owner.clone(), |line, owner| {
                                        line.child(
                                            caption(format!("{owner} · "))
                                                .flex_shrink_0()
                                                .text_color(rgb(GOLD)),
                                        )
                                    })
                                    .child(
                                        caption(unavailable.map(str::to_owned).unwrap_or(details))
                                            .min_w_0()
                                            .truncate(),
                                    ),
                            )
                            .when_some(item.sets.first(), |text, set| {
                                text.child(
                                    caption(set.title.clone()).truncate().text_color(rgb(JADE)),
                                )
                            }),
                    ),
            )
    }

    fn equipment_placeholder(&self, key: &str) -> Stateful<Div> {
        panel()
            .id(SharedString::from(format!("equipment-{key}")))
            .min_w_0()
            .p_0()
            .flex_shrink_0()
            .h(ui_length(86.))
    }

    fn set_results_page(&mut self, index: usize) {
        self.portrait_window = 0..PORTRAIT_WINDOW;
        self.career_cards.reset();
        self.equipment_cards.reset();
        self.trait_cards.reset();
        self.skill_cards.reset();
        self.historical_cards.reset();
        self.results_page = index;
        self.results_scroll.set_offset(point(px(0.), px(0.)));
        self.career_scroll.set_offset(point(px(0.), px(0.)));
    }

    fn set_character_tab(&mut self, tab: CharacterTab) {
        if let Some(editor) = self.officer_editor.as_mut() {
            editor.tab = tab;
        }
    }

    /// Opens a catalog (careers or portraits) in a popup. The page behind shows Personal
    /// details, so the popup's search box and list have no twin on the page.
    fn open_popup(&mut self, kind: Popup, window: &mut Window, cx: &mut Context<Self>) {
        // Every popup edits the character; the Roster's view has none.
        if self.character_read_only() {
            return;
        }
        let back = match self.popup {
            Some((_, tab)) => tab,
            None => self.character_tab(),
        };
        self.popup = Some((kind, back));
        // Every popup opens as large as the window allows.
        self.popup_size = None;
        self.skill_popup_size = None;
        self.popup_history = vec![(self.popup_state(), self.config.clone())];
        self.skill_node = None;
        self.skill_template_preview = None;
        self.skill_candidate = None;
        self.career_candidate = None;
        self.unit_candidate = None;
        self.retinue_gaps.clear();
        self.trait_candidate = None;
        self.set_character_tab(CharacterTab::Identity);
        self.set_results_page(0);
        self.clear_search(window, cx);
        // The list scrolls to the current choice once it is laid out.
        self.reveal_passes = lazy_cards::REVEAL_PASSES;
        self.popup_focus.focus(window);
        cx.notify();
    }

    /// Whether anything changed since the popup opened.
    fn popup_changed(&self) -> bool {
        self.popup_history
            .first()
            .is_some_and(|(opened, _)| *opened != self.popup_state())
    }

    /// Done, Escape or a click outside the popup. With changes since it opened, first asks
    /// whether to keep them (Save), put them back (Don't save) or stay (Cancel), as leaving
    /// the character screen does.
    fn request_close_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((kind, _)) = self.popup else {
            return;
        };
        if !self.popup_changed() {
            self.close_popup(window, cx);
            return;
        }
        let title = match kind {
            Popup::Equipment(slot) => equipment_picker::slot_title(slot).to_lowercase(),
            Popup::Career => "career".into(),
            Popup::Portrait => "portrait".into(),
            Popup::Traits => "traits".into(),
            Popup::Details => "personal details".into(),
            Popup::Skills => "skill tree".into(),
            Popup::Military => "military".into(),
        };
        let question =
            format!("Save the {title} changes before closing? Don't save discards them.");
        let editor = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let save = editor.clone();
            let skip = editor.clone();
            dialog
                .title("Save changes?")
                .child(body(question.clone()))
                .overlay_closable(false)
                .button_props(dialog_buttons(cx).ok_text("Save").cancel_text("Cancel"))
                .footer(move |ok, cancel, window, cx| {
                    let skip = skip.clone();
                    vec![
                        cancel(window, cx),
                        action_button("popup-dont-save", cx)
                            .label("Don't save")
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = skip.update(cx, |this, cx| this.cancel_popup(window, cx));
                            })
                            .into_any_element(),
                        ok(window, cx),
                    ]
                })
                .on_ok(move |_, window, cx| {
                    let _ = save.update(cx, |this, cx| this.close_popup(window, cx));
                    true
                })
        });
    }

    /// Don't save: puts the project back as it was when the popup opened, then closes it.
    fn cancel_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Popups without Undo keep only the opening state, so check for changes rather
        // than for recorded steps.
        if self.popup_changed() {
            // Undo straight back to the opening state in one step.
            self.popup_history.truncate(1);
            self.popup_history
                .push((self.popup_state(), self.config.clone()));
            self.undo_popup_change(window, cx);
        }
        self.close_popup(window, cx);
    }

    fn close_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, tab)) = self.popup.take() {
            self.set_character_tab(tab);
        }
        self.popup_drag = None;
        self.popup_history.clear();
        self.reveal_passes = 0;
        self.clear_search(window, cx);
        cx.notify();
    }

    /// Popups whose changes Undo can step back through.
    fn popup_undoable(&self) -> bool {
        matches!(
            self.popup,
            Some((
                Popup::Career
                    | Popup::Equipment(_)
                    | Popup::Skills
                    | Popup::Military
                    | Popup::Portrait
                    | Popup::Traits,
                _
            ))
        )
    }

    fn popup_state(&self) -> String {
        serde_json::to_string(&self.config).unwrap_or_default()
    }

    /// Steps back to the project before the popup's last change. The name changes a
    /// portrait brings arrive just after it, so they are undone together with it.
    fn undo_popup_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.popup_history.len() < 2 {
            return;
        }
        let Some((_, undone)) = self.popup_history.pop() else {
            return;
        };
        let seat = self.seat();
        let build = |config: &Config| match seat {
            Seat::Founder => Some(config.founder.character.clone()),
            Seat::Court(index) => config.officers.get(index).map(|o| o.character.clone()),
        };
        let undone = build(&undone);
        while self.popup_history.len() > 1
            && self
                .popup_history
                .last()
                .is_some_and(|(_, config)| build(config) == undone)
        {
            self.popup_history.pop();
        }
        let Some((_, previous)) = self.popup_history.last().cloned() else {
            return;
        };
        self.config = previous;
        self.skill_candidate = None;
        self.career_candidate = None;
        self.unit_candidate = None;
        self.retinue_gaps.clear();
        self.trait_candidate = None;
        self.skill_template_preview = None;
        self.inspecting = None;
        // Name boxes hold their own text; show the restored names. The founder's portrait
        // can also have retitled the faction.
        if let Some(editor) = &self.officer_editor {
            let officer = self.config.member(editor.seat);
            for (input, name) in editor
                .names
                .iter()
                .zip([officer.surname.clone(), officer.forename.clone()])
            {
                input.update(cx, |input, cx| input.set_value(name, window, cx));
            }
        }
        if self.seat() == Seat::Founder {
            self.show_faction_name(self.config.sect_name.clone(), window, cx);
        }
        if matches!(self.popup, Some((Popup::Portrait, _))) {
            self.restore_portrait_source(cx);
        }
        // The restored project is the history's newest entry; record nothing new for it.
        let state = self.popup_state();
        if let Some(last) = self.popup_history.last_mut() {
            last.0 = state;
        }
        self.edited(cx);
    }

    /// The popup's size: what the user dragged it to, or as large as the window allows.
    fn popup_size(&self, window: &Window) -> gpui::Size<Pixels> {
        let viewport = window.viewport_size();
        let limit = |wanted: gpui::Size<Pixels>| {
            size(
                wanted
                    .width
                    .clamp(px(560.), (viewport.width - px(24.)).max(px(560.))),
                wanted
                    .height
                    .clamp(px(360.), (viewport.height - px(24.)).max(px(360.))),
            )
        };
        if self.skill_popup() {
            return limit(self.skill_popup_size.unwrap_or(viewport));
        }
        limit(self.popup_size.unwrap_or(viewport))
    }

    fn skill_popup(&self) -> bool {
        matches!(self.popup, Some((Popup::Skills, _)))
    }

    fn popup_view(
        &self,
        kind: Popup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let popup = self.popup_size(window);
        let dragging = self.popup_drag.is_some();
        let (title, content) = match kind {
            Popup::Career => ("Career", self.career_picker(window, cx)),
            Popup::Portrait => ("Portrait", self.portraits(window, cx)),
            Popup::Traits => ("Traits", self.traits(window, cx)),
            Popup::Skills => ("Skill tree", self.skill_editor(window, cx)),
            Popup::Military => ("Military", self.military_picker(window, cx)),
            Popup::Details => (
                "Personal details",
                div()
                    .id("details-popup-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(
                        self.officer_editor
                            .as_ref()
                            .map(|editor| self.officer_details(editor, window, cx)),
                    )
                    .into_any_element(),
            ),
            Popup::Equipment(slot) => (
                equipment_picker::slot_title(slot),
                self.equipment(window, cx),
            ),
        };
        div()
            .id("career-popup")
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(SCRIM))
            .flex()
            .items_center()
            .justify_center()
            .when(dragging, |backdrop| backdrop.cursor_nwse_resize())
            // The panel stays centred, so it grows on both sides: twice the pointer's travel.
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some((start, from)) = this.popup_drag {
                    let delta = event.position - start;
                    let resized = Some(size(from.width + delta.x * 2., from.height + delta.y * 2.));
                    if this.skill_popup() {
                        this.skill_popup_size = resized;
                    } else {
                        this.popup_size = resized;
                    }
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.popup_drag.take().is_some() {
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.popup_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            // The resize grip stops its mouse-down, so a resize never counts as a click here.
            .on_click(cx.listener(|this, _, window, cx| this.request_close_popup(window, cx)))
            .child(
                col()
                    .id("career-popup-panel")
                    .track_focus(&self.popup_focus)
                    // Escape closes the popup like Done, asking first about any changes.
                    // Open dropdowns take Escape first through their own key bindings.
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            cx.stop_propagation();
                            this.request_close_popup(window, cx);
                        }
                    }))
                    .relative()
                    .w(popup.width)
                    .h(popup.height)
                    .p_3()
                    .gap_2()
                    .bg(rgb(INK))
                    .border_1()
                    .border_color(rgb(LINE))
                    .rounded(px(PANEL_RADIUS))
                    .shadow_lg()
                    // Clicks inside the panel don't reach the backdrop, which closes it.
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        row_ui()
                            .justify_between()
                            .items_center()
                            .child(
                                row_ui()
                                    .gap_3()
                                    .items_baseline()
                                    .min_w_0()
                                    .child(self.heading(title, SECTION_TITLE_SIZE))
                                    .when(kind == Popup::Military, |title| {
                                        title.child(caption(
                                            "Stats may differ in game because of buffs and \
                                             debuffs from skills, traits, research, \
                                             commanders and other sources.",
                                        ))
                                    }),
                            )
                            .child(
                                row_ui()
                                    .gap_2()
                                    .items_center()
                                    .when(self.popup_undoable(), |buttons| {
                                        let can_undo = self.popup_history.len() > 1;
                                        buttons.child(
                                            control("career-popup-undo", false)
                                                .child("Undo")
                                                .when(!can_undo, |button| {
                                                    button.opacity(0.4).cursor_default()
                                                })
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    this.undo_popup_change(window, cx);
                                                })),
                                        )
                                    })
                                    .child(
                                        control("career-popup-done", true).child("Done").on_click(
                                            cx.listener(|this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.request_close_popup(window, cx);
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .child(content)
                    .child(
                        // Drag the bottom-right corner to resize the popup.
                        div()
                            .id("career-popup-resize")
                            .absolute()
                            .right_0()
                            .bottom_0()
                            .size(px(18.))
                            .cursor_nwse_resize()
                            .flex()
                            .items_end()
                            .justify_end()
                            .pr_1()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child("◢")
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.popup_drag = Some((event.position, popup));
                                    cx.notify();
                                }),
                            ),
                    ),
            )
    }

    fn set_workshop_page(&mut self, index: usize) {
        self.workshop_page = index;
        self.workshop_scroll.set_offset(point(px(0.), px(0.)));
    }

    fn catalog_column(&self) -> Div {
        if self.text_size == TextSize::Standard {
            col().flex_1().min_h_0()
        } else {
            col().flex_grow().flex_shrink_0()
        }
    }

    fn catalog_results(&self, catalog: Catalog, contents: Div) -> Div {
        let scroll = if catalog == Catalog::Workshop {
            &self.workshop_scroll
        } else if catalog == Catalog::Careers {
            &self.career_scroll
        } else {
            &self.results_scroll
        };
        self.scroll_list(catalog.label(), scroll, contents)
    }

    /// A list that fills the space left to it and scrolls on its own.
    fn scroll_list(&self, id: &'static str, scroll: &ScrollHandle, contents: Div) -> Div {
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .when(self.text_size != TextSize::Standard, |results| {
                results.min_h(ui_length(144.))
            })
            .min_w_0()
            .overflow_hidden()
            .child(
                div()
                    .id(id)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .pr_3()
                    .child(contents.w_full().flex_shrink_0()),
            )
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::new(scroll)
                        .axis(ScrollbarAxis::Vertical)
                        .scrollbar_show(ScrollbarShow::Scrolling),
                ),
            )
    }

    fn catalog_page(&self, catalog: Catalog, length: usize) -> CatalogPage {
        let page = if catalog == Catalog::Workshop {
            self.workshop_page
        } else {
            self.results_page
        };
        CatalogPage::new(page, catalog.page_size(), length)
    }

    fn pagination(
        &self,
        catalog: Catalog,
        page: CatalogPage,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let activate = |index| {
            cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                if catalog == Catalog::Workshop {
                    this.set_workshop_page(index);
                } else {
                    this.set_results_page(index);
                }
                cx.notify();
            })
        };
        row_ui()
            .id(("pagination", catalog as usize))
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_2()
            .child(body(page.summary(catalog.label())))
            .when(page.pages > 1, |element| {
                element.child(
                    row_ui()
                        .items_center()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            Button::new("prev")
                                .outline()
                                .small()
                                .label("‹")
                                .tooltip("Previous page")
                                .disabled(page.index == 0)
                                .on_click(activate(page.index.saturating_sub(1))),
                        )
                        .children(page.buttons().into_iter().map(|button| {
                            match button {
                                Some(index) => Button::new(("page", index))
                                    .outline()
                                    .small()
                                    .min_w(px(28.))
                                    .compact()
                                    .label((index + 1).to_string())
                                    .selected(index == page.index)
                                    .tooltip(format!("Page {}", index + 1))
                                    .on_click(activate(index))
                                    .into_any_element(),
                                None => caption("…").px_1().into_any_element(),
                            }
                        }))
                        .child(
                            Button::new("next")
                                .outline()
                                .small()
                                .label("›")
                                .tooltip("Next page")
                                .disabled(page.index + 1 >= page.pages)
                                .on_click(activate(page.index + 1)),
                        ),
                )
            })
    }

    /// How much map labels and pins grow with zoom: with the map up to 250%, then they
    /// hold their size so close zooms stay readable.
    fn marker_scale(&self) -> f32 {
        self.zoom.min(2.5)
    }

    fn zoom_map(&mut self, zoom: f32, cursor: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(1., MAX_MAP_ZOOM);
        if zoom == self.zoom {
            return;
        }
        let bounds = self.map_scroll.bounds();
        let anchor = cursor.unwrap_or_else(|| bounds.center()) - bounds.origin;
        let old = map_layout(self.map_view_size, self.zoom);
        let new = map_layout(self.map_view_size, zoom);
        let offset = self.map_scroll.offset();
        let k = zoom / self.zoom;
        let anchored = |pos: Pixels,
                        scroll: Pixels,
                        old_margin: Pixels,
                        new_margin: Pixels,
                        extent: Pixels,
                        view: Pixels| {
            (pos - new_margin - (pos - scroll - old_margin) * k)
                .clamp(-(extent - view).max(px(0.)), px(0.))
        };
        self.map_scroll.set_offset(point(
            anchored(
                anchor.x,
                offset.x,
                old.1.x,
                new.1.x,
                new.0.width,
                bounds.size.width,
            ),
            anchored(
                anchor.y,
                offset.y,
                old.1.y,
                new.1.y,
                new.0.height,
                bounds.size.height,
            ),
        ));
        self.zoom = zoom;
        cx.notify();
    }

    /// Pans the map while the middle button is held, as in the game.
    fn drag_map(&mut self, event: &gpui::MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((start, offset, button)) = self.map_drag else {
            return;
        };
        if event.pressed_button != Some(button) {
            self.map_drag = None;
            cx.notify();
            return;
        }
        // A left press only pans once it moves a few pixels, so a click still selects.
        let moved = event.position - start;
        if !self.map_dragged {
            if button == gpui::MouseButton::Left
                && f32::from(moved.x).abs().max(f32::from(moved.y).abs()) < MAP_DRAG_THRESHOLD
            {
                return;
            }
            self.map_dragged = true;
        }
        let max = self.map_scroll.max_offset();
        let moved = offset + (event.position - start);
        self.map_scroll.set_offset(point(
            moved.x.clamp(-max.width, px(0.)),
            moved.y.clamp(-max.height, px(0.)),
        ));
        cx.notify();
    }

    /// Zooms the map with a mouse wheel, which scrolls by lines, and with a pinch, which
    /// arrives as a Control-scroll. A trackpad's two-finger scroll, which scrolls by pixels,
    /// is left to the viewport, which pans; a mouse pans by dragging.
    fn wheel_map(&mut self, event: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let wheel = matches!(event.delta, gpui::ScrollDelta::Lines(_));
        if !(wheel || event.modifiers.control || event.modifiers.platform) {
            return;
        }
        cx.stop_propagation();
        let scale = match event.delta {
            gpui::ScrollDelta::Pixels(delta) => (1. + f32::from(delta.y) / 100.).clamp(0.8, 1.25),
            gpui::ScrollDelta::Lines(delta) => 1.15_f32.powf(delta.y),
        };
        if scale != 1. {
            self.zoom_map(self.zoom * scale, Some(event.position), cx);
        }
    }

    fn settlement(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.query(cx);
        let mut county_counts = HashMap::<&str, usize>::new();
        for region in self.campaign_regions() {
            if region.key.contains("_resource_") {
                *county_counts
                    .entry(commandery_place(&region.key))
                    .or_default() += 1;
            }
        }
        let counties = |site: &Settlement| {
            county_counts
                .get(commandery_place(&site.key))
                .copied()
                .unwrap_or_default()
        };
        let sites: Vec<_> = self
            .starting_sites()
            .iter()
            .filter(|site| {
                let owner = match self.city_filter {
                    "Unoccupied" => site.owner_label() == "Unoccupied",
                    "Han Empire" => site.han,
                    "Rebel-held" => site.owner_label() == "Rebel-held",
                    _ => true,
                };
                // Cities and counties alike, by their commandery's county count.
                let size = self.size_filter == CITY_SIZES[0]
                    || match counties(site) {
                        0 | 1 => self.size_filter == CITY_SIZES[1],
                        2 => self.size_filter == CITY_SIZES[2],
                        _ => self.size_filter == CITY_SIZES[3],
                    };
                let kind = match self.kind_filter {
                    k if k == SITE_KINDS[1] => !site.county,
                    k if k == SITE_KINDS[2] => site.county,
                    _ => true,
                };
                owner
                    && size
                    && kind
                    && matches_text(
                        &query,
                        &[
                            &site.name,
                            &site.key,
                            site.owner_label(),
                            if site.county { "County" } else { "City" },
                        ],
                    )
            })
            .collect();
        let site = self.starting_site();
        let (extent, margin) = map_layout(self.map_view_size, self.zoom);
        let width = f32::from(extent.width);
        let height = f32::from(extent.height);
        let previous_size = self.map_view_size;
        let editor = cx.weak_entity();
        let mut map = div()
            .relative()
            .w(px(width))
            .h(px(height))
            .flex_shrink_0()
            .bg(rgb(CARD));
        if let Some(art) = self.campaign_map_art() {
            map = map.child(
                img(art)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Fill)
                    .opacity(0.78),
            );
        }
        let expanded = self
            .expanded_map
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .filter(|_| self.config.expanded_compat);
        if let Some(expanded) = expanded {
            for town in &expanded.map.unavailable {
                map = map.child(
                    self.map_pin(
                        f32::from(town.x) * width / 892.,
                        (1. - f32::from(town.y) / 702.5) * height,
                        7.,
                    )
                    .id(SharedString::from(format!("unavailable-{}", town.key)))
                    .group("occupied-site")
                    .child(
                        div()
                            .size_full()
                            .border(self.map_px(1.))
                            .border_color(rgb(MUTED))
                            .bg(rgb(INK)),
                    )
                    .tooltip({
                        let (key, name, owner) =
                            (town.key.clone(), town.name.clone(), town.owner.clone());
                        let reason = match town.reason {
                            "Unavailable" => "Not available as a start",
                            reason => reason,
                        };
                        hover_card::MapCard::lazy(cx.weak_entity(), move |editor| {
                            Some(editor.closed_region_card(&key, &name, Some(&owner), reason))
                        })
                    }),
                );
            }
        }
        if self.warlords {
            for warlord in self.map_pins().into_iter().flatten() {
                let (x, y) = warlord.position;
                let [primary, secondary] = warlord.colours;
                let face = warlord.image.as_ref();
                map = map.child(
                    self.map_pin(
                        x * width,
                        (1. - y) * height,
                        if expanded.is_some() { 20. } else { 24. },
                    )
                    .id(SharedString::from(format!("warlord-{}", warlord.key)))
                    .group("warlord")
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .overflow_hidden()
                            .border(self.map_px(1.))
                            .border_color(rgb(secondary))
                            .bg(rgb(primary))
                            .text_size(ui_length(TEXT_BASE * self.marker_scale()))
                            .child(match face {
                                Some(face) => img(face.clone())
                                    .size_full()
                                    .rounded_full()
                                    .into_any_element(),
                                None => div().child("♙").into_any_element(),
                            }),
                    )
                    .tooltip({
                        let key = warlord.key.clone();
                        hover_card::MapCard::lazy(cx.weak_entity(), move |editor| {
                            editor
                                .map_pins()
                                .into_iter()
                                .flatten()
                                .find(|pin| pin.key == key)
                                .map(|pin| editor.faction_card(pin))
                        })
                    }),
                );
            }
            if !self.config.expanded_compat {
                map = map.child(
                    self.map_pin(389. * width / 892., (702.5 - 193.) * height / 702.5, 8.)
                        .id("han-capital")
                        .rounded_full()
                        .bg(rgb(CINNABAR))
                        .tooltip(hover_card::MapCard::lazy(cx.weak_entity(), |editor| {
                            // The Han capital is the region nearest its marker.
                            let capital = editor
                                .campaign_regions()
                                .iter()
                                .filter(|region| !region.key.contains("_resource_"))
                                .filter_map(|region| {
                                    let (x, y) = region.position?;
                                    let d =
                                        (i32::from(x) - 389).pow(2) + (i32::from(y) - 193).pow(2);
                                    Some((d, region))
                                })
                                .min_by_key(|(d, _)| *d)?
                                .1;
                            Some(editor.closed_region_card(
                                &capital.key,
                                "Han capital",
                                None,
                                "Han capital · not available as a start",
                            ))
                        })),
                );
            }
        }
        // The chosen start's commandery: dashed lines from its city out to each county, and
        // a halo around every member but the start itself, which carries the flag.
        let network = site.and_then(|chosen| {
            let place = commandery_place(&chosen.key);
            let at = |(x, y): (u16, u16)| {
                (
                    f32::from(x) * width / 892.,
                    (702.5 - f32::from(y)) * height / 702.5,
                )
            };
            let members: Vec<_> = self
                .campaign_regions()
                .iter()
                .filter(|region| commandery_place(&region.key) == place)
                .collect();
            let hub = if chosen.county {
                members
                    .iter()
                    .find(|region| !region.key.contains("_resource_"))
                    .and_then(|city| city.position)
                    .map(at)?
            } else {
                at((chosen.x, chosen.y))
            };
            let counties: Vec<_> = members
                .iter()
                .filter(|region| region.key.contains("_resource_"))
                .filter_map(|region| region.position.map(at))
                .collect();
            let halos: Vec<_> = members
                .iter()
                .filter(|region| region.key != chosen.key)
                .filter_map(|region| region.position.map(at))
                .collect();
            Some((hub, counties, halos))
        });
        if let Some((from, counties, halos)) = network {
            let (line, dash, gap) = (self.map_px(1.5), self.map_px(4.), self.map_px(3.));
            let ends = counties;
            map = map.child(
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let at = |(x, y): (f32, f32)| bounds.origin + point(px(x), px(y));
                        for &end in &ends {
                            let mut path = gpui::PathBuilder::stroke(line).dash_array(&[dash, gap]);
                            path.move_to(at(from));
                            path.line_to(at(end));
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgba(0xece3cfc0));
                            }
                        }
                    },
                )
                .absolute()
                .inset_0(),
            );
            for (x, y) in halos {
                map = map.child(
                    self.map_pin(x, y, 17.)
                        .rounded_full()
                        .border(self.map_px(2.))
                        .border_color(rgb(PAPER))
                        .bg(rgba(0xece3cf40)),
                );
            }
        }
        for candidate in &sites {
            let current = candidate.key == self.config.start_region;
            if current {
                continue;
            }
            map = map.child(self.site_marker(
                candidate,
                width,
                height,
                false,
                counties(candidate),
                cx,
            ));
        }
        if let Some(site) = site {
            map = map.child(self.site_marker(site, width, height, true, counties(site), cx));
        }
        // The map and results share the space below the title row, which also
        // holds the map's filters and zoom to save height.
        col().flex_1().min_h_0()
            .gap_3()
            .child(
                row_ui()
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .child(self.page_heading(Page::Settlement, "Settlement"))
                    .child(
                        row_ui()
                            .gap_3()
                            .items_center()
                            .flex_wrap()
                            .justify_end()
                            .child({
                        let selected = self.city_filter;
                        let owners: Vec<_> = ["All", "Unoccupied", "Han Empire"]
                            .into_iter()
                            .chain(self.config.expanded_compat.then_some("Rebel-held"))
                            .collect();
                        let editor = cx.weak_entity();
                        action_button("city-owner", cx)
                            .small()
                            .label(if selected == "All" { "Any holder" } else { selected })
                            .dropdown_caret(true)
                            .dropdown_menu(move |mut menu, _, _| {
                                for &owner in &owners {
                                    let editor = editor.clone();
                                    menu = menu.item(
                                        gpui_component::menu::PopupMenuItem::new(
                                            if owner == "All" { "Any holder" } else { owner },
                                        )
                                        .checked(owner == selected)
                                        .on_click(move |_, _, cx| {
                                            let _ = editor.update(cx, |this, cx| {
                                                this.city_filter = owner;
                                                cx.notify();
                                            });
                                        }),
                                    );
                                }
                                menu
                            })
                    })
                    .child({
                        let selected = self.kind_filter;
                        let editor = cx.weak_entity();
                        action_button("site-kind", cx)
                            .small()
                            .label(selected)
                            .dropdown_caret(true)
                            .dropdown_menu(move |mut menu, _, _| {
                                for kind in SITE_KINDS {
                                    let editor = editor.clone();
                                    menu = menu.item(
                                        gpui_component::menu::PopupMenuItem::new(kind)
                                            .checked(kind == selected)
                                            .on_click(move |_, _, cx| {
                                                let _ = editor.update(cx, |this, cx| {
                                                    this.kind_filter = kind;
                                                    cx.notify();
                                                });
                                            }),
                                    );
                                }
                                menu
                            })
                    })
                    .child({
                        let selected = self.size_filter;
                        let editor = cx.weak_entity();
                        action_button("city-size", cx)
                            .small()
                            .label(selected)
                            .dropdown_caret(true)
                            .dropdown_menu(move |mut menu, _, _| {
                                for size in CITY_SIZES {
                                    let editor = editor.clone();
                                    menu = menu.item(
                                        gpui_component::menu::PopupMenuItem::new(size)
                                            .checked(size == selected)
                                            .on_click(move |_, _, cx| {
                                                let _ = editor.update(cx, |this, cx| {
                                                    this.size_filter = size;
                                                    cx.notify();
                                                });
                                            }),
                                    );
                                }
                                menu
                            })
                    })
                    .child(
                        row_ui()
                            .gap_2()
                            .child(
                                control("warlords", self.warlords)
                                    .child("Warlords")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.warlords = !this.warlords;
                                        cx.notify();
                                    })),
                            )
                            .child(control("zoom-out", false).child("−").on_click(cx.listener(
                                |this, _, _, cx| this.zoom_map(this.zoom - 0.25, None, cx),
                            )))
                            .child(
                                control("zoom-reset", false)
                                    .child(format!("{:.0}%", self.zoom * 100.))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.zoom_map(1., None, cx);
                                    })),
                            )
                            .child(control("zoom-in", false).child("+").on_click(cx.listener(
                                |this, _, _, cx| this.zoom_map(this.zoom + 0.25, None, cx),
                            ))),
                    ),
                    ),
            )
            .child(
                row_ui()
                    .gap_3().flex_1().min_h_0()

                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(
                                div()
                                    .on_children_prepainted(move |children, _, cx| {
                                        let Some(viewport) = children.first() else { return };
                                        let measured = viewport.size;
                                        if measured != previous_size {
                                            let editor = editor.clone();
                                            cx.defer(move |cx| { let _ = editor.update(cx, |s,cx| {
                                                if s.map_view_size != measured { s.map_view_size = measured; cx.notify(); }
                                            }); });
                                        }
                                    })
                                    .id("settlement-map")
                                    .relative().flex_1().min_h_0().overflow_hidden()
                                    .w_full()

                                    .occlude()
                                    .rounded(px(PANEL_RADIUS))
                                    .border_1()
                                    .border_color(rgb(LINE))
                                    .child(
                                        div()
                                            .id("map-viewport")
                                            .size_full()
                                            .overflow_scroll()
                                            .track_scroll(&self.map_scroll)
                                            .when(
                                                self.map_drag.is_some_and(|(.., button)| {
                                                    button == gpui::MouseButton::Middle
                                                }) || (self.map_drag.is_some() && self.map_dragged),
                                                |viewport| {
                                                viewport.cursor(gpui::CursorStyle::ClosedHand)
                                            })
                                            .on_mouse_move(cx.listener(Self::drag_map))
                                            .on_mouse_up(
                                                gpui::MouseButton::Middle,
                                                cx.listener(|this, _, _, cx| {
                                                    this.map_drag = None;
                                                    cx.notify();
                                                }),
                                            )
                                            .on_mouse_up_out(
                                                gpui::MouseButton::Middle,
                                                cx.listener(|this, _, _, cx| {
                                                    this.map_drag = None;
                                                    cx.notify();
                                                }),
                                            )
                                            .on_mouse_up(
                                                gpui::MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.map_drag = None;
                                                    cx.notify();
                                                }),
                                            )
                                            .on_mouse_up_out(
                                                gpui::MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.map_drag = None;
                                                    cx.notify();
                                                }),
                                            )
                                            .child(
                                                // Make the hitbox cover the map and any empty viewport space.
                                                div()
                                                    .w(px(width)).h(px(height)).relative()
                                                    .min_w(relative(1.))
                                                    .min_h(relative(1.))
                                                    .on_scroll_wheel(cx.listener(Self::wheel_map))
                                                    // Hold the middle or left button and drag to pan.
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Middle,
                                                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                                            this.map_drag = Some((
                                                                event.position,
                                                                this.map_scroll.offset(),
                                                                gpui::MouseButton::Middle,
                                                            ));
                                                            this.map_dragged = false;
                                                            cx.stop_propagation();
                                                            cx.notify();
                                                        }),
                                                    )
                                                    // Settlements still get left clicks.
                                                    .on_mouse_down(
                                                        gpui::MouseButton::Left,
                                                        cx.listener(|this, event: &gpui::MouseDownEvent, _, _| {
                                                            this.map_drag = Some((
                                                                event.position,
                                                                this.map_scroll.offset(),
                                                                gpui::MouseButton::Left,
                                                            ));
                                                            this.map_dragged = false;
                                                        }),
                                                    )
                                                    .child(map.absolute().left(margin.x).top(margin.y)),
                                            ),
                                    )
                                    .when(self.zoom > 1., |frame| frame.child(
                                        div().absolute().inset_0().child(
                                            Scrollbar::new(&self.map_scroll)
                                                .id("map-scrollbars")
                                                .axis(ScrollbarAxis::Both)
                                                .scrollbar_show(ScrollbarShow::Scrolling),
                                        ),
                                    ))
                                    // A tab on the map's right edge, beside the panel: › tucks the
                                    // panel away and ‹ brings it back.
                                    .child(
                                        div()
                                            .id("site-panel-tab")
                                            .occlude()
                                            .absolute()
                                            .right(px(0.))
                                            .top(px(8.))
                                            .w(ui_length(18.))
                                            .h(ui_length(36.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded_l(px(6.))
                                            .border_1()
                                            .border_r_0()
                                            .border_color(rgb(LINE))
                                            .bg(rgb(CARD))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(LIFT)).text_color(rgb(PAPER)))
                                            .text_color(rgb(MUTED))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .child(if self.site_panel { "›" } else { "‹" })
                                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                                // Keep the press from starting a map drag.
                                                cx.stop_propagation();
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.site_panel = !this.site_panel;
                                                cx.notify();
                                            }))
                                            .tooltip(|window, cx| {
                                                gpui_component::tooltip::Tooltip::new("Show or hide the settlement panel")
                                                    .build(window, cx)
                                            }),
                                    )
                                    // The legend and gestures, out of the map's way until asked for.
                                    .child({
                                        let expanded = self.config.expanded_compat;
                                        let start = colour(&self.config.primary_colour, 0x783d30);
                                        div()
                                            .id("map-help")
                                            .absolute()
                                            .left(px(8.))
                                            .bottom(px(8.))
                                            .size(ui_length(24.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded_full()
                                            .border_1()
                                            .border_color(rgb(LINE))
                                            .bg(rgb(CARD))
                                            .hover(|style| style.border_color(rgb(HOVER_LINE)))
                                            .text_color(rgb(MUTED))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .child("?")
                                            .tooltip(move |window, cx| {
                                                gpui_component::tooltip::Tooltip::element(move |_, _| {
                                                    col()
                                                        .gap_1()
                                                        .child(caption("MAP LEGEND"))
                                                        .child(map_legend(expanded, start))
                                                        .child(hover_card::divider().my_1())
                                                        .child(body("Pinch or turn the mouse wheel to zoom"))
                                                        .child(body("Scroll with two fingers or drag to pan"))
                                                        .child(body("Click a settlement to start there"))
                                                        .child(body("Hover any marker for its details"))
                                                })
                                                .build(window, cx)
                                            })
                                    }),
                            )
                    )
                    .when(self.site_panel, |row| row.child(
                        col()
                            .w(relative(0.19)).min_w(ui_length(140.)).max_w(ui_length(200.)).min_h_0()
                            .flex_shrink_0()
                            .gap_2()
                            .child(self.search_box())
                            .child(
                                panel()
                                    .gap_2()
                                    .child(caption("SELECTED SETTLEMENT"))
                                    .when_some(site, |panel, site| {
                                        panel.child(
                                            body(self.commandery_name(&site.key))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(rgb(PAPER)),
                                        )
                                    })
                                    .child(self.heading_in(
                                        site.map_or("Choose a start", |site| &site.name).to_owned(),
                                        SECTION_TITLE_SIZE,
                                        if site.is_some() { GOLD } else { PAPER },
                                    ))
                                    .when_some(site, |panel, site| {
                                        panel.child(self.settlement_card(site, true).details(false, true))
                                    }),
                            )
                            .child(caption(format!("{} available", sites.len())))
                            .child(
                                col()
                                    .id("settlement-results")
                                    .flex_1().min_h_0()
                                    .overflow_y_scroll()
                                    .occlude()
                                    .gap_1()
                                    .children(sites.iter().map(|site| {
                                        let key = site.key.clone();
                                        control(
                                            format!("settlement-{key}"),
                                            key == self.config.start_region,
                                        )
                                        .w_full()
                                        .h(ui_length(48.))
                                        .flex_shrink_0()
                                        .justify_start()
                                        .gap_2()
                                        .child(dot(site_colour(site), 7.))
                                        .child(
                                            col()
                                                .flex_1()
                                                .min_w_0()
                                                .items_start()
                                                .gap_0()
                                                .child(site.name.clone())
                                                .child(
                                                    div()
                                                        .text_size(ui_length(TEXT_CAPTION))
                                                        .text_color(rgb(MUTED))
                                                        .child(site.owner_label()),
                                                ),
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.choose_site(&key, true, cx);
                                            }),
                                        )
                                    })),
                            ),
                    )),
            )
            .into_any_element()
    }

    /// The current campaign's expanded map, when 190 Expanded is the campaign.
    fn active_expanded(&self) -> Option<&ExpandedMap> {
        self.expanded_map
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .filter(|_| self.config.expanded_compat)
    }

    /// Commandery, region or building text for the settlement cards: 190 Expanded's own
    /// when it is the campaign, then the base game's.
    fn settlement_text(&self, key: &str) -> Option<&str> {
        let expanded = self
            .active_expanded()
            .map(|expanded| &expanded.settlement_text);
        let base = self
            .library
            .as_ref()
            .map(|library| &library.settlement_text);
        [expanded, base]
            .into_iter()
            .flatten()
            .find_map(|text| text.get(key))
            .map(|text| text.trim())
            .filter(|text| !text.is_empty())
    }

    /// The other factions' pins on the current campaign's map.
    fn map_pins(&self) -> Option<&Vec<map_portraits::WarlordPin>> {
        if self.config.expanded_compat {
            self.active_expanded().map(|expanded| &expanded.pins)
        } else {
            self.library.as_ref().map(|library| &library.map_portraits)
        }
    }

    /// Every region of the current campaign as its start sets it up.
    fn campaign_regions(&self) -> &[crate::startpos::RegionStart] {
        match self.active_expanded() {
            Some(expanded) => &expanded.regions,
            None => self
                .library
                .as_ref()
                .map_or(&[], |library| &library.regions),
        }
    }

    fn settlement_card(&self, site: &Settlement, current: bool) -> hover_card::MapCard {
        // An abandoned settlement is rebuilt to its first level for the new faction.
        let rebuilt = site.buildings.as_ref().map(|(_, new, _)| new.as_str());
        self.region_card(
            &site.key,
            &site.name,
            rebuilt,
            site.owner_label().to_owned(),
            if current {
                ("Your starting settlement".into(), true)
            } else {
                ("Click to start here".into(), false)
            },
        )
    }

    /// The faction holding a region at the start, by its in-game name.
    fn holder_name(&self, owner: Option<&str>) -> String {
        match owner {
            None | Some("rebels") => "Unoccupied".into(),
            Some(expanded::REBELS) => "Rebel-held".into(),
            Some(key) => self
                .settlement_text(&format!("factions_screen_name_{key}"))
                .map(str::to_owned)
                .or_else(|| {
                    self.map_pins()
                        .into_iter()
                        .flatten()
                        .find(|pin| pin.key == key)
                        .map(|pin| pin.faction_name.clone())
                })
                .unwrap_or_else(|| "Occupied".into()),
        }
    }

    /// A card for a settlement that cannot be chosen, giving `reason`. `owner` overrides the
    /// start file's holder.
    fn closed_region_card(
        &self,
        key: &str,
        name: &str,
        owner: Option<&str>,
        reason: &str,
    ) -> hover_card::MapCard {
        let owner = owner.or_else(|| {
            self.campaign_regions()
                .iter()
                .find(|region| region.key == key)
                .and_then(|region| region.owner.as_deref())
        });
        let name = self
            .settlement_text(&format!("regions_onscreen_{key}"))
            .unwrap_or(name)
            .to_owned();
        self.region_card(
            key,
            &name,
            None,
            self.holder_name(owner),
            (reason.to_owned(), false),
        )
    }

    /// A settlement's card: its commandery, kind, level, its commandery's size and members,
    /// who holds it, and a closing line. `rebuilt` overrides the start file's building.
    fn region_card(
        &self,
        key: &str,
        name: &str,
        rebuilt: Option<&str>,
        holder: String,
        footer: (String, bool),
    ) -> hover_card::MapCard {
        let place = commandery_place(key);
        let county = key.contains("_resource_");
        let commandery = province_keys(key)
            .iter()
            .find_map(|key| self.settlement_text(&format!("provinces_onscreen_{key}")));
        let regions = self.campaign_regions();
        let building = rebuilt.or_else(|| {
            regions
                .iter()
                .find(|region| region.key == key)
                .and_then(|region| region.building.as_deref())
        });
        let members: Vec<_> = regions
            .iter()
            .filter(|region| commandery_place(&region.key) == place)
            .collect();
        let counties = members
            .iter()
            .filter(|region| region.key.contains("_resource_"))
            .count();
        let neighbours: Vec<_> = members
            .iter()
            .filter(|region| region.key != key)
            .map(|region| {
                self.settlement_text(&format!("regions_onscreen_{}", region.key))
                    .map_or_else(|| region.key.clone(), str::to_owned)
            })
            .collect();
        let mut lines = Vec::new();
        lines.push((
            "Type",
            if county {
                "County"
            } else {
                "City · commandery seat"
            }
            .to_owned(),
        ));
        if let Some(building) = building {
            let name = self.settlement_text(&format!("building_culture_variants_name_{building}"));
            let level = building_level(building);
            lines.push((
                "Settlement",
                match (level, name) {
                    (Some(level), Some(name)) => format!("Level {level} · {name}"),
                    (Some(level), None) => format!("Level {level}"),
                    (None, Some(name)) => name.to_owned(),
                    (None, None) => building.to_owned(),
                },
            ));
        }
        if !members.is_empty() {
            lines.push((
                "Commandery size",
                format!(
                    "{}{counties} {}",
                    if members.len() > counties {
                        "1 city, "
                    } else {
                        ""
                    },
                    if counties == 1 { "county" } else { "counties" }
                ),
            ));
        }
        lines.push(("Held by", holder));
        hover_card::MapCard {
            kicker: Some(self.commandery_name(key)),
            title: name.to_owned(),
            lines,
            note: (!neighbours.is_empty()).then(|| {
                format!(
                    "Also in {}: {}",
                    commandery.unwrap_or("this commandery"),
                    neighbours.join(", ")
                )
            }),
            footer: Some(footer),
        }
    }

    /// A commandery's name, or its place in the region key when the game has none.
    fn commandery_name(&self, region: &str) -> String {
        province_keys(region)
            .iter()
            .find_map(|key| self.settlement_text(&format!("provinces_onscreen_{key}")))
            .map_or_else(
                || crate::portraits::words(commandery_place(region)),
                str::to_owned,
            )
    }

    fn faction_card(&self, pin: &map_portraits::WarlordPin) -> hover_card::MapCard {
        let held: Vec<_> = self
            .campaign_regions()
            .iter()
            .filter(|region| region.owner.as_deref() == Some(pin.key.as_str()))
            .collect();
        let counties = held
            .iter()
            .filter(|region| region.key.contains("_resource_"))
            .count();
        let cities = held.len() - counties;
        let mut commanderies: Vec<_> = held
            .iter()
            .map(|region| self.commandery_name(&region.key))
            .collect();
        commanderies.sort();
        commanderies.dedup();
        let title = self
            .settlement_text(&format!("factions_screen_name_{}", pin.key))
            .map_or_else(|| pin.faction_name.clone(), str::to_owned);
        let plural =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let mut lines = Vec::new();
        if pin.label != title {
            lines.push(("Leader", pin.label.clone()));
        }
        if let Some(family) = pin.family {
            lines.push(("Faction type", family.to_owned()));
        }
        if let Some(focus) = &pin.focus {
            lines.push(("Focus", focus.clone()));
        }
        if !held.is_empty() {
            lines.push((
                "Territory",
                format!(
                    "{}, {}",
                    plural(cities, "city", "cities"),
                    plural(counties, "county", "counties")
                ),
            ));
        }
        let lands =
            (!commanderies.is_empty()).then(|| format!("Holds {}", commanderies.join(", ")));
        hover_card::MapCard {
            title,
            lines,
            note: match (&pin.description, lands) {
                (Some(text), Some(lands)) => Some(format!("{text}\n\n{lands}")),
                (text, lands) => text.clone().or(lands),
            },
            footer: None,
            kicker: None,
        }
    }

    fn map_px(&self, at_fit: f32) -> Pixels {
        px(at_fit * self.marker_scale())
    }

    fn map_pin(&self, center_x: f32, center_y: f32, diameter_at_fit: f32) -> Div {
        let diameter = self.map_px(diameter_at_fit);
        div()
            .absolute()
            .left(px(center_x) - diameter * 0.5)
            .top(px(center_y) - diameter * 0.5)
            .size(diameter)
    }

    fn map_label(&self, padding_at_fit: f32, x_fraction: f32) -> Div {
        let label = div().absolute();
        let label = if x_fraction > 0.7 {
            label.right(relative(1.))
        } else {
            label.left(relative(1.))
        };
        label
            .whitespace_nowrap()
            .bg(rgb(INK))
            .px(self.map_px(padding_at_fit))
            .text_size(ui_length(TEXT_CAPTION * self.marker_scale()))
            .line_height(relative(1.35))
    }

    fn site_marker(
        &self,
        site: &Settlement,
        width: f32,
        height: f32,
        current: bool,
        counties: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let key = site.key.clone();
        let expanded = self.config.expanded_compat;
        // The chosen start carries the faction's flag, pinned like the other factions' seats.
        // A city that can be chosen shows a city gate rather than a county's dot.
        let city = !current && !site.county;
        // A city whose commandery has two or three counties is a big one: it wears a ring.
        let ring = match counties {
            _ if !city => None,
            2 => Some(LARGE_CITY),
            n if n >= 3 => Some(GREAT_CITY),
            _ => None,
        };
        let diameter = match (current, expanded) {
            (false, _) if ring.is_some() => 21.,
            (false, _) if city => 15.,
            (false, _) => 11.,
            (true, true) => 20.,
            (true, false) => 24.,
        };
        let primary = colour(&self.config.primary_colour, 0x783d30);
        let secondary = colour(&self.config.secondary_colour, GOLD);
        self.map_pin(
            f32::from(site.x) * width / 892.,
            (702.5 - f32::from(site.y)) * height / 702.5,
            diameter,
        )
        .id(SharedString::from(format!("marker-{key}")))
        .group("site-marker")
        .cursor_pointer()
        .child(if current {
            div()
                .size_full()
                .rounded_full()
                .overflow_hidden()
                // Ringed in the faction's primary colour.
                .border(self.map_px(2.))
                .border_color(rgb(primary))
                .bg(rgb(INK))
                .child(
                    icon_banner(primary, secondary, &initials(&self.config.sect_name)).size_full(),
                )
        } else if city {
            let tone = site_colour(site);
            let tile = div()
                .size(relative(if ring.is_some() { 0.66 } else { 1. }))
                .flex()
                .items_center()
                .justify_center()
                .rounded(self.map_px(3.))
                .border(self.map_px(1.))
                .border_color(rgb(tone))
                .bg(rgb(INK))
                .shadow_sm()
                .group_hover("site-marker", |style| {
                    style.bg(rgb(tone)).border_color(rgb(PAPER))
                })
                .child(
                    svg()
                        .path("icons/settlement.svg")
                        .size(relative(0.72))
                        .text_color(rgb(tone))
                        .group_hover("site-marker", |style| style.text_color(rgb(INK))),
                );
            match ring {
                Some(ring) => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border(self.map_px(if ring == GREAT_CITY { 2.5 } else { 2. }))
                    .border_color(rgb(ring))
                    .bg(rgb(INK))
                    .shadow_sm()
                    .child(tile),
                None => tile,
            }
        } else {
            // A county's hut sits on a faint round shadow, with no tile or border, so it stays
            // quieter than a city's gate.
            let tone = site_colour(site);
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(rgba(0x0d141aa0))
                .group_hover("site-marker", |style| style.bg(rgb(tone)))
                .child(
                    svg()
                        .path("icons/county.svg")
                        .size(relative(0.78))
                        .text_color(rgb(tone))
                        .group_hover("site-marker", |style| style.text_color(rgb(INK))),
                )
        })
        // The chosen start keeps its commandery and, smaller in gold, its name on the map;
        // every marker's card has the rest.
        .when(current, |marker| {
            marker.child(
                self.map_label(4., f32::from(site.x) / 892.)
                    .ml(self.map_px(2.))
                    .top(self.map_px(-3.))
                    .rounded(self.map_px(2.))
                    .py(self.map_px(1.))
                    .flex()
                    .flex_col()
                    .text_size(ui_length(TEXT_TINY * 0.85 * self.marker_scale()))
                    .line_height(relative(1.25))
                    .text_color(rgb(PAPER))
                    .child(self.commandery_name(&site.key))
                    .child(
                        div()
                            .text_size(ui_length(TEXT_TINY * 0.72 * self.marker_scale()))
                            .text_color(rgb(GOLD))
                            .child(site.name.clone()),
                    ),
            )
        })
        .tooltip({
            let key = site.key.clone();
            hover_card::MapCard::lazy(cx.weak_entity(), move |editor| {
                let current = editor.config.start_region == key;
                editor
                    .starting_sites()
                    .iter()
                    .find(|site| site.key == key)
                    .map(|site| editor.settlement_card(site, current))
            })
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            // Releasing a drag over a settlement isn't a click on it.
            if this.map_dragged {
                return;
            }
            // The marker is already in view where it was clicked.
            this.choose_site(&key, false, cx);
        }))
    }

    /// Makes a settlement the start and, with `centre`, centres the map on it as far as the
    /// map's edges allow.
    fn choose_site(&mut self, key: &str, centre: bool, cx: &mut Context<Self>) {
        self.config.start_region = key.to_owned();
        if let Some(site) = self.starting_site().filter(|_| centre) {
            let view = self.map_view_size;
            let (extent, margin) = map_layout(view, self.zoom);
            let at = margin
                + point(
                    extent.width * (f32::from(site.x) / 892.),
                    extent.height * ((702.5 - f32::from(site.y)) / 702.5),
                );
            let centred = |at: Pixels, view: Pixels, extent: Pixels| {
                (view / 2. - at).clamp(-(extent - view).max(px(0.)), px(0.))
            };
            self.map_scroll.set_offset(point(
                centred(at.x, view.width, extent.width),
                centred(at.y, view.height, extent.height),
            ));
        }
        self.edited(cx);
    }

    fn review(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let site = self.starting_site();
        let portrait_packs: std::collections::BTreeSet<_> = self
            .config
            .founder
            .portrait_pack
            .iter()
            .chain(
                self.config
                    .officers
                    .iter()
                    .filter_map(|o| o.portrait_pack.as_ref()),
            )
            .map(|path| filename(path))
            .collect();
        let class = CLASSES
            .iter()
            .find(|class| class.0 == self.config.founder.subtype)
            .unwrap_or(&CLASSES[0]);
        let stacked = window.viewport_size().width < px(850. * self.text_size.factor());
        col().gap_3()
            .child(self.page_heading(Page::Review, "Review & export"))
            .child(row_ui().gap_3().items_start().when(stacked, |row| row.flex_col())
                    .child(panel().flex_1().min_w_0().when(stacked, |p| p.flex_none().w_full()).gap_2()
                        .child(self.heading("Campaign", SECTION_TITLE_SIZE))
                        .child(col()
                        .child(summary_line("Campaign base", Campaign::of(&self.config).label().into()))
                        .child(summary_line("Faction", self.config.sect_name.clone()))
                        .child(summary_line("Founder", if self.config.founder_pending { "Empty seat".into() } else { format!("{} · {} · Age {}", self.config.founder.name(), class.1, self.config.founder_age()) }))
                        .child(summary_line("Settlement", site.map_or_else(|| "Choose a starting settlement".into(), |site| format!("{} · {}", site.name, site.owner_label()))))
                        .when_some(self.config.warlord(), |panel, entry| panel.child(summary_line("Playstyle", format!("{} · {}", entry.name, entry.focus))))
                        .child(summary_line("Victory", self.config.variant.objective().to_owned()))
                        .child(summary_line("Territory", if self.config.sect_mode { "One commandery" } else { "Unlimited" }.into()))))
                    .child(panel().flex_1().min_w_0().when(stacked, |p| p.flex_none().w_full()).gap_2()
                        .child(self.heading("Pack settings", SECTION_TITLE_SIZE))
                        .child(col().gap_2().child(caption("Output folder"))
                            .child(row_ui().gap_2().items_center()
                                .child(div().flex_1().min_w_0().text_size(ui_length(TEXT_SMALL)).text_color(rgb(MUTED)).child(self.output.display().to_string()))
                                .child(control("output-folder", false).flex_shrink_0().child("Change…")
                                    .on_click(cx.listener(|this, _, window, cx| this.pick_output_folder(window, cx))))))
                        .child(col()
                            .child(summary_line("Filename", self.config.filename()))
                            .children(portrait_packs.into_iter().map(|name| summary_line("Portrait dependency", name.to_owned()))))
                        .when(self.config.trom_compat, |element| element.child(body("Enable the exported pack above both TROM parts in your mod manager.")))
                        .when(self.config.expanded_compat, |element| element.child(body("Enable the exported pack above 190 Expanded’s Extra Regions and Factions & Characters.")))
                        .when_some(self.exported.as_ref(), |element, path| {
                            let path = path.clone();
                            element.child(control("reveal-export", true).justify_start().child("Show exported pack ↗")
                                .on_click(move |_, _, cx| cx.reveal_path(&path)))
                        })))
            .into_any_element()
    }

    fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    fn game_notice(&self, cx: &mut Context<Self>) -> AnyElement {
        let description = if self.loading {
            "Reading portraits, traits, and artwork from your installed game…"
        } else {
            "Choose the Three Kingdoms installation to use the game’s artwork and export a pack."
        };
        col()
            .gap_3()
            .child(notice(description, MUTED))
            .when_some(self.error.as_ref(), |element, error| {
                element.child(notice(error.clone(), CINNABAR))
            })
            .when(!self.loading, |element| {
                element.child(
                    control("connect", false)
                        .child("Choose game folder…")
                        .on_click(cx.listener(|this, _, _, cx| this.pick_game_folder(cx))),
                )
            })
            .into_any_element()
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let validation = self
            .config
            .clone()
            .validated()
            .and_then(|config| config.require_founder())
            .err()
            .map(|error| format!("{error:#}"))
            .or_else(|| {
                self.config
                    .trom_compat
                    .then(|| {
                        trom::packs(&self.workshop)
                            .err()
                            .map(|error| error.to_string())
                    })
                    .flatten()
            })
            .or_else(|| {
                if !self.config.expanded_compat {
                    None
                } else {
                    match &self.expanded_map {
                        Some(Err(err)) => Some(err.clone()),
                        None => Some("Reading the 190 Expanded campaign…".into()),
                        Some(Ok(_)) if self.starting_site().is_none() => {
                            Some("Choose an eligible 190 Expanded settlement.".into())
                        }
                        _ => None,
                    }
                }
            });
        let message = self
            .export_status
            .clone()
            .or_else(|| self.error.clone())
            .or_else(|| validation.clone())
            .unwrap_or_else(|| {
                if self.loading {
                    "Indexing your game files…".into()
                } else if self.page == Page::Review {
                    "Enable the exported pack before starting a new campaign.".into()
                } else {
                    format!(
                        "{}  ·  {}",
                        self.config.variant.label(),
                        self.starting_site()
                            .map_or("Choose a settlement", |site| &site.name)
                    )
                }
            });
        let (message, tone) = self
            .officer_notice
            .as_ref()
            .filter(|_| matches!(self.page, Page::Officers | Page::Library))
            .map_or(
                (message, if self.exported.is_some() { JADE } else { MUTED }),
                |(message, tone)| (message.clone(), *tone),
            );
        let can_export = validation.is_none()
            && self.library.is_some()
            && self.error.is_none()
            && !self.loading
            && !self.exporting;
        row_ui()
            .flex_shrink_0()
            .min_h(ui_length(48.))
            .px(px(PAGE_PAD))
            .py_2()
            .bg(rgb(RAIL))
            .border_t_1()
            .border_color(rgb(LINE))
            .items_center()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(ui_length(TEXT_SMALL))
                    .text_color(rgb(tone))
                    .child(message),
            )
            .child(
                control_style(
                    "footer-primary",
                    false,
                    self.page != Page::Review || can_export,
                )
                .h(ui_length(39.))
                .flex_shrink_0()
                .px_4()
                .bg(rgb(if self.page != Page::Review || can_export {
                    GOLD
                } else {
                    LINE
                }))
                .border_color(rgb(if self.page != Page::Review || can_export {
                    GOLD
                } else {
                    LINE
                }))
                .text_color(rgb(if self.page != Page::Review || can_export {
                    INK
                } else {
                    MUTED
                }))
                .child(match self.page {
                    Page::Identity => "Court →",
                    Page::Officers | Page::Library if self.previewing_historical() => {
                        "Back to list"
                    }
                    Page::Officers if self.founder_draft.is_some() => "Choose founder",
                    Page::Officers if self.court_view.founder_origin().is_some() => "Cancel",
                    Page::Officers if self.character_read_only() => "Back to court",
                    Page::Officers if self.roster_edit => "Save officer",
                    Page::Officers if self.officer_editor.is_some() => "Done editing officer",
                    Page::Officers | Page::Library
                        if self.officer_editor.is_none()
                            && self.court_view == CourtView::HistoricalTemplate =>
                    {
                        "Back to library"
                    }
                    Page::Officers if self.court_view != CourtView::Roster => "Back to court",
                    Page::Officers => "Set relationships →",
                    Page::Relationships => "Choose settlement →",
                    Page::Settlement => "Review pack →",
                    Page::Review if self.exporting => "Building pack…",
                    Page::Review => "Export mod pack ↗",
                    Page::Library if self.officer_editor.is_some() => "Done editing officer",
                    Page::Library => "Court →",
                })
                .on_click(cx.listener(
                    move |this, _, window, cx| match this.page {
                        Page::Identity => this.change_page(Page::Officers, window, cx),
                        Page::Officers | Page::Library if this.previewing_historical() => {
                            this.return_to_officers(window, cx)
                        }
                        Page::Officers if this.founder_draft.is_some() => {
                            this.finish_founder_draft(true, Leave::Back, window, cx);
                        }
                        Page::Officers if this.court_view.founder_origin().is_some() => {
                            this.cancel_founder_picker(window, cx);
                        }
                        Page::Officers if this.officer_editor.is_some() => {
                            this.leave_character(Leave::Back, window, cx)
                        }
                        Page::Officers | Page::Library
                            if this.officer_editor.is_none()
                                && this.court_view == CourtView::HistoricalTemplate =>
                        {
                            this.open_officer_library(window, cx)
                        }
                        Page::Officers if this.court_view != CourtView::Roster => {
                            this.return_to_officers(window, cx)
                        }
                        Page::Officers => this.change_page(Page::Relationships, window, cx),
                        Page::Relationships => this.change_page(Page::Settlement, window, cx),
                        Page::Settlement => this.change_page(Page::Review, window, cx),
                        Page::Review if can_export => this.export(cx),
                        Page::Review => {}
                        Page::Library if this.officer_editor.is_some() => {
                            this.leave_character(Leave::Back, window, cx)
                        }
                        Page::Library => this.change_page(Page::Officers, window, cx),
                    },
                )),
            )
    }
}

fn equipment_set_lines(
    set: &game::EquipmentSet,
    worn: &std::collections::BTreeMap<String, String>,
) -> Div {
    let mut selected = 0;
    let members = set
        .members
        .iter()
        .map(|(key, name)| {
            if worn.values().any(|k| k == key) {
                selected += 1;
                format!("✓ {name}")
            } else {
                name.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" · ");
    col()
        .gap_1()
        .mt_1()
        .items_start()
        .child(caption(set.title.clone()).text_color(rgb(GOLD)))
        .child(body(members))
        .children(set.bonuses.iter().map(|bonus| {
            let effects = if bonus.effects.is_empty() {
                "No listed modifiers".to_owned()
            } else {
                bonus.effects.join(" · ")
            };
            let units = if bonus.pieces == 1 { "piece" } else { "pieces" };
            let active = selected >= bonus.pieces;
            let marker = if active { "✓ " } else { "" };
            caption(format!("{marker}{} {units} · {effects}", bonus.pieces))
                .text_color(rgb(if active { JADE } else { PAPER }))
        }))
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _subscriptions = &self.subscriptions;
        self.scale_factor = window.scale_factor();
        // Prefilter the logo at the display size to preserve its thin border under downscaling.
        let icon_pixels =
            (APP_ICON_SIZE * self.text_size.factor() * self.scale_factor).ceil() as u32;
        if self
            .app_icon
            .as_ref()
            .is_none_or(|icon| u32::from(icon.size(0).width) != icon_pixels)
        {
            self.app_icon = render_app_icon(icon_pixels);
        }
        let content = match self.page {
            Page::Identity => self.identity(window, cx),
            Page::Officers if self.officer_editor.is_some() => self.character_editor(window, cx),
            Page::Officers => self.officers(cx),
            Page::Relationships => self.relationships(cx),
            Page::Settlement => self.settlement(cx),
            Page::Review => self.review(window, cx),
            Page::Library if self.officer_editor.is_some() => self.character_editor(window, cx),
            // The historical picker behind the library's "Create from historical".
            Page::Library if self.court_view == CourtView::HistoricalTemplate => self.officers(cx),
            Page::Library => self.officer_library(cx),
        };
        let popup = self
            .popup
            .filter(|_| self.in_character_editor())
            .map(|(kind, _)| self.popup_view(kind, window, cx));
        let busy = self.busy_overlay(cx);
        // Closing the portrait picker releases its images.
        if !self.portrait_images_drawn.replace(false) {
            self.portrait_images.get_mut().take();
        }
        row_ui()
            .tab_group()
            .relative()
            .size_full()
            .bg(rgb(INK))
            .text_color(rgb(PAPER))
            .font_family("DM Sans")
            .text_size(ui_length(TEXT_BASE))
            .child(self.rail(cx))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        row_ui()
                            .h(ui_length(44.))
                            .flex_shrink_0()
                            .px(px(PAGE_PAD))
                            .bg(rgb(RAIL))
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(rgb(LINE))
                            .child(
                                row_ui()
                                    .items_center()
                                    .gap_3()
                                    .child(caption(format!(
                                        "190 CE · {}",
                                        Campaign::of(self.project_config()).label()
                                    )))
                                    .when_some(self.background_activity(), |row, activity| {
                                        row.child(
                                            gpui_component::spinner::Spinner::new()
                                                .small()
                                                .color(rgb(GOLD).into()),
                                        )
                                        .child(caption(activity))
                                    }),
                            )
                            .child(
                                row_ui()
                                    .gap_2()
                                    .child(
                                        control("open-project", false)
                                            .child("Open project…")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_project(window, cx)
                                            })),
                                    )
                                    .child(
                                        control("save-project", false)
                                            .child("Save project…")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.save_project(window, cx)
                                            })),
                                    ),
                            ),
                    )
                    .child(if self.page == Page::Settlement {
                        col()
                            .flex_1()
                            .min_h_0()
                            .px(px(PAGE_PAD))
                            .py_3()
                            .child(content)
                            .into_any_element()
                    } else if self.in_character_catalog() {
                        // The outer scroll is only needed when the enlarged filters and results
                        // cannot fit together. Results keep their own scroll position.
                        col()
                            .id("catalog-workspace")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(
                                self.catalog_column()
                                    .min_h_full()
                                    .px(px(PAGE_PAD))
                                    .py_3()
                                    .child(content),
                            )
                            .into_any_element()
                    } else {
                        col()
                            .id(("workspace", self.motion))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.workspace_scroll)
                            .px(px(PAGE_PAD))
                            .py_3()
                            .child(div().w_full().child(content).with_animation(
                                ("page-fade", self.motion),
                                Animation::new(Duration::from_millis(170)).with_easing(ease_in_out),
                                |element, progress| element.opacity(0.78 + 0.22 * progress),
                            ))
                            .into_any_element()
                    })
                    .child(self.footer(cx)),
            )
            .children(popup)
            .children(busy)
            // Confirmation dialogs, such as the one shown before changing class.
            .children(Root::render_dialog_layer(window, cx))
    }
}

/// The main window's last size and place, saved in the TW3K Faction Creator data folder.
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedWindow {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    #[serde(default)]
    maximized: bool,
    /// The display the window was on. On macOS the position is measured from that
    /// display's top-left corner, so the window reopens on the same display.
    #[serde(default)]
    display: Option<String>,
}

const WINDOW_FILE: &str = "window.json";
const DEFAULT_WINDOW: (f32, f32) = (1260., 840.);
const MIN_WINDOW: (f32, f32) = (1000., 690.);

fn save_window_bounds(window: &Window, cx: &App) {
    let (bounds, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(bounds) => (bounds, false),
        // Keep the size to restore to, and reopen maximized.
        WindowBounds::Maximized(bounds) => (bounds, true),
        // Full screen is left for the user to choose again.
        WindowBounds::Fullscreen(bounds) => (bounds, false),
    };
    // Windows reopen by their content size, so leave out the title bar and borders.
    let frame = window.bounds().size;
    let content = window.viewport_size();
    let chrome_width = f32::from(frame.width - content.width).max(0.);
    let chrome_height = f32::from(frame.height - content.height).max(0.);
    let saved = SavedWindow {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        width: f32::from(bounds.size.width) - chrome_width,
        height: f32::from(bounds.size.height) - chrome_height,
        maximized,
        display: window
            .display(cx)
            .and_then(|display| display.uuid().ok())
            .map(|uuid| uuid.to_string()),
    };
    let folder = crate::config::app_dir();
    if std::fs::create_dir_all(&folder).is_ok() {
        let _ = folders::write_json(&folder.join(WINDOW_FILE), &saved);
    }
}

/// The saved window size and place, kept on a connected display; otherwise the saved
/// size (or the default) centred. Also names the display to open on, since macOS
/// measures the position from that display's corner.
fn restored_window_bounds(cx: &App) -> (WindowBounds, Option<gpui::DisplayId>) {
    let saved = std::fs::read(crate::config::app_dir().join(WINDOW_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<SavedWindow>(&bytes).ok())
        .filter(|saved| {
            [saved.x, saved.y, saved.width, saved.height]
                .iter()
                .all(|value| value.is_finite())
        });
    let Some(saved) = saved else {
        return (
            WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(DEFAULT_WINDOW.0), px(DEFAULT_WINDOW.1)),
                cx,
            )),
            None,
        );
    };
    let wanted = size(
        px(saved.width.max(MIN_WINDOW.0)),
        px(saved.height.max(MIN_WINDOW.1)),
    );
    let bounds = Bounds::new(point(px(saved.x), px(saved.y)), wanted);
    // The strip along the top of the window, which must be reachable to drag it.
    let title_strip = Bounds::new(bounds.origin, size(wanted.width, px(32.)));
    let reachable = |display: &Bounds<Pixels>| {
        let overlap = display.intersect(&title_strip);
        overlap.size.width >= px(100.) && overlap.size.height >= px(8.)
    };
    let displays = cx.displays();
    let saved_display = saved.display.as_deref().and_then(|wanted_id| {
        displays.iter().find(|display| {
            display
                .uuid()
                .is_ok_and(|uuid| uuid.to_string() == wanted_id)
        })
    });
    let (bounds, display_id) = if cfg!(target_os = "macos") {
        // macOS places the window relative to the display it opens on, which is the
        // primary display unless another is named.
        match saved_display {
            Some(display) if reachable(&display.bounds()) => (bounds, Some(display.id())),
            Some(display) => (
                Bounds::centered(Some(display.id()), wanted, cx),
                Some(display.id()),
            ),
            None if saved.display.is_none()
                && cx
                    .primary_display()
                    .is_some_and(|display| reachable(&display.bounds())) =>
            {
                (bounds, None)
            }
            None => (Bounds::centered(None, wanted, cx), None),
        }
    } else if displays.iter().any(|display| reachable(&display.bounds())) {
        (bounds, None)
    } else {
        (Bounds::centered(None, wanted, cx), None)
    };
    let bounds = if saved.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    (bounds, display_id)
}

/// How far, in pixels, a left press moves before it pans the map instead of clicking.
const MAP_DRAG_THRESHOLD: f32 = 4.;

/// The settlement map's closest zoom.
const MAX_MAP_ZOOM: f32 = 5.;

/// The app icon's colours, for the founder's banner backdrop. The banner cloth takes
/// the faction's own colours.
const ICON_TILE: u32 = 0x1b2e3b;
const ICON_BRONZE: u32 = 0xc49a5c;
const ICON_FINIAL: u32 = 0xe0c07c;

/// The app icon's hanging banner: a bronze pole with round finials and a banner that
/// ends in a point, drawn to fill its bounds. The cloth is the faction's `primary`
/// colour, edged with a band of its `secondary` colour, with the faction's `name` down
/// the cloth in the secondary colour, one word to a line.
fn icon_banner(primary: u32, secondary: u32, name: &str) -> gpui::Canvas<()> {
    let words: Vec<SharedString> = name
        .split_whitespace()
        .map(|word| SharedString::from(word.to_owned()))
        .collect();
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, app| {
            let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let at = |x: f32, y: f32| point(px(x0 + x), px(y0 + y));
            let cx = w / 2.;
            let half = (w * 0.31).min(h * 0.3);
            let top = h * 0.075;
            let pole = (h * 0.012).max(3.);
            let pole_half = half + h * 0.09;
            let finial = pole * 2.4;
            let shoulder = h * 0.8;
            let tip = h * 0.93;
            // The banner, inset by `d` along every edge.
            let banner = |d: f32| {
                let (left, right) = (cx - half + d, cx + half - d);
                let (dx, dy) = (half, tip - shoulder);
                let lift = d * (dx * dx + dy * dy).sqrt() / dx;
                let corner = shoulder + d * dy / dx - lift;
                let mut path = gpui::PathBuilder::fill();
                path.add_polygon(
                    &[
                        at(left, top + d),
                        at(right, top + d),
                        at(right, corner),
                        at(cx, tip - lift),
                        at(left, corner),
                    ],
                    true,
                );
                path.build().ok()
            };
            let rim = half * 0.07;
            for (inset, fill) in [(0., primary), (rim, secondary), (rim * 1.7, primary)] {
                if let Some(path) = banner(inset) {
                    window.paint_path(path, rgb(fill));
                }
            }
            if !words.is_empty() {
                let inner = rim * 1.7;
                let width = (half - inner) * 2. * 0.84;
                let height = (shoulder - top - inner * 2.) * 0.9;
                let font = gpui::font("DM Sans").bold();
                let text_system = window.text_system().clone();
                let shape = |word: &SharedString, font_size: f32| {
                    let run = gpui::TextRun {
                        len: word.len(),
                        font: font.clone(),
                        color: Hsla::from(rgb(secondary)),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    text_system.shape_line(word.clone(), px(font_size), &[run], None)
                };
                const REFERENCE: f32 = 100.;
                const LEADING: f32 = 1.1;
                let widest = words
                    .iter()
                    .map(|word| f32::from(shape(word, REFERENCE).width))
                    .fold(1., f32::max);
                // Each word takes an equal share of the cloth's height, centred in it, so
                // a short name spreads down the flag rather than bunching at the top.
                let slot = height / words.len() as f32;
                let font_size = (width / widest * REFERENCE).min(slot / LEADING);
                let line_height = font_size * LEADING;
                let first = top + inner + (shoulder - top - inner * 2. - height) / 2.;
                for (index, word) in words.iter().enumerate() {
                    let line = shape(word, font_size);
                    let x = cx - f32::from(line.width) / 2.;
                    let y = first + slot * (index as f32 + 0.5) - line_height / 2.;
                    line.paint(at(x, y), px(line_height), window, app).ok();
                }
            }
            window.paint_quad(
                gpui::fill(
                    Bounds::new(
                        at(cx - pole_half, top - pole / 2.),
                        size(px(pole_half * 2.), px(pole)),
                    ),
                    rgb(ICON_BRONZE),
                )
                .corner_radii(px(pole / 2.)),
            );
            for x in [cx - pole_half, cx + pole_half] {
                window.paint_quad(
                    gpui::fill(
                        Bounds::new(
                            at(x - finial, top - finial),
                            size(px(finial * 2.), px(finial * 2.)),
                        ),
                        rgb(ICON_FINIAL),
                    )
                    .corner_radii(px(finial)),
                );
            }
        },
    )
}

fn render_app_icon(side: u32) -> Option<Arc<RenderImage>> {
    use image::{Frame, ImageFormat, RgbaImage, imageops};

    let icon = image::load_from_memory_with_format(
        include_bytes!("data/tw3k-faction-creator.png"),
        ImageFormat::Png,
    )
    .ok()?
    .into_rgba8();
    let [_, red, green, blue] = RAIL.to_be_bytes();
    // Blend the transparent edge into the sidebar before filtering to keep it free of fringes.
    let mut tile = RgbaImage::from_pixel(
        icon.width(),
        icon.height(),
        image::Rgba([red, green, blue, 255]),
    );
    imageops::overlay(&mut tile, &icon, 0, 0);
    let mut pixels = imageops::resize(&tile, side, side, imageops::FilterType::Lanczos3);
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2); // GPUI takes BGRA.
    }
    Some(Arc::new(RenderImage::new([Frame::new(pixels)])))
}

fn asset(id: usize, path: &str) -> String {
    format!("forge-art/{id}/{path}")
}

/// Appended to an artwork key to shape a unit card like the game's standard cards.
const CARD_SUFFIX: &str = "?card";
/// Asks for an image without its transparent margins.
pub(super) const TRIM_SUFFIX: &str = "?trim";

/// The game's standard unit card, 55 × 98: width over height.
pub(super) const CARD_ASPECT: f32 = 55. / 98.;

/// Crops a unit card's transparent margins, such as the empty space above a captain's
/// card, then trims it to the standard card shape. A taller card loses rows from the
/// bottom, keeping the figure's head; a wider one loses columns from both sides. Anything
/// that can't be decoded is returned unchanged.
#[cfg(test)]
fn unit_card_image(bytes: Vec<u8>) -> Vec<u8> {
    trimmed_image(bytes, Some(CARD_ASPECT))
}

/// An image without its transparent margins, cut to `aspect` (width over height) when
/// given: a taller image loses its bottom, a wider one its sides.
/// Asks for an image scaled down to fit a square of the given pixels: `?fit=384`.
const FIT_SUFFIX: &str = "?fit=";
/// Device pixels for a portrait tile: its art is at most 170 points tall on a 2x display.
const TILE_PIXELS: u32 = 384;
/// Device pixels for a portrait's hover card, at most 320 points tall.
const HOVER_PIXELS: u32 = 640;

fn fitted(uri: String, pixels: u32) -> String {
    format!("{uri}{FIT_SUFFIX}{pixels}")
}

/// A smaller copy of an image for a thumbnail. gpui keeps each image at its full size.
fn fitted_image(bytes: Vec<u8>, size: u32) -> Vec<u8> {
    let Ok(image) = image::load_from_memory(&bytes) else {
        return bytes;
    };
    if image.width().max(image.height()) <= size {
        return bytes;
    }
    let mut output = std::io::Cursor::new(Vec::new());
    match image
        .resize(size, size, image::imageops::FilterType::Triangle)
        .write_to(&mut output, image::ImageFormat::Png)
    {
        Ok(()) => output.into_inner(),
        Err(_) => bytes,
    }
}

fn trimmed_image(bytes: Vec<u8>, aspect: Option<f32>) -> Vec<u8> {
    let Ok(image) = image::load_from_memory(&bytes) else {
        return bytes;
    };
    let image = image.to_rgba8();
    let (width, height) = image.dimensions();
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel[3] > 8 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
    }
    if left > right {
        return bytes;
    }
    let (mut w, mut h) = (right - left + 1, bottom - top + 1);
    if let Some(aspect) = aspect {
        let standard_height = (w as f32 / aspect).round() as u32;
        if h > standard_height + 1 {
            h = standard_height;
        } else if h + 1 < standard_height {
            let standard_width = (h as f32 * aspect).round() as u32;
            left += (w - standard_width) / 2;
            w = standard_width;
        }
    }
    if (left, top, w, h) == (0, 0, width, height) {
        return bytes;
    }
    let cropped = image::imageops::crop_imm(&image, left, top, w, h).to_image();
    let mut out = std::io::Cursor::new(Vec::new());
    match cropped.write_to(&mut out, image::ImageFormat::Png) {
        Ok(()) => out.into_inner(),
        Err(_) => bytes,
    }
}

/// What the export did to the latest campaign save, for the export status.
fn save_update_note(
    result: &Result<crate::save_repair::LatestSave, String>,
) -> String {
    use crate::save_repair::LatestSave;
    let title = |path: &Path| {
        let name = filename(path);
        name.split_once('.').map_or(name, |(title, _)| title).to_owned()
    };
    match result {
        Ok(LatestSave::Updated { save, report, .. }) => {
            let swapped: u32 = report.iter().map(|c| c.swapped).sum();
            let restored: u32 = report.iter().map(|c| c.restored).sum();
            let mut changes = Vec::new();
            if swapped > 0 {
                changes.push(format!(
                    "kept {swapped} swapped skill{} learned",
                    if swapped == 1 { "" } else { "s" }
                ));
            }
            if restored > 0 {
                changes.push(format!(
                    "restored {restored} skill point{}",
                    if restored == 1 { "" } else { "s" }
                ));
            }
            if changes.is_empty() {
                changes.push("brought its skill trees in step".into());
            }
            format!(
                " Updated your latest save “{}”: {}. Its original is in the app's save-backups folder.",
                title(save),
                changes.join(" and ")
            )
        }
        Ok(LatestSave::InStep(save)) => {
            format!(" Your latest save “{}” already matches it.", title(save))
        }
        Ok(LatestSave::NotFound) => String::new(),
        Ok(LatestSave::PackNotActive) => {
            " Saves were left as they are: the game's mod list does not turn this pack on.".into()
        }
        Err(error) => format!(" Your latest save was left as it was: {error}"),
    }
}

fn choose_path(
    cx: &App,
    title: &'static str,
    directories: bool,
) -> impl Future<Output = Result<Option<PathBuf>>> + use<> {
    let selection = cx.prompt_for_paths(PathPromptOptions {
        files: !directories,
        directories,
        multiple: false,
        prompt: Some(title.into()),
    });
    async move { Ok(selection.await??.and_then(|paths| paths.into_iter().next())) }
}
fn filename(path: &Path) -> &str {
    path.file_name()
        .and_then(|part| part.to_str())
        .unwrap_or_default()
}
fn colour(value: &str, fallback: u32) -> u32 {
    u32::from_str_radix(value.trim().trim_start_matches('#'), 16)
        .ok()
        .filter(|n| *n <= 0xffffff)
        .unwrap_or(fallback)
}
fn site_colour(site: &Settlement) -> u32 {
    if site.owner_label() == "Rebel-held" {
        return CINNABAR;
    }
    if site.han {
        GOLD
    } else if site.key == HEPU {
        CINNABAR
    } else {
        JADE
    }
}
fn matches_text(query: &str, fields: &[&str]) -> bool {
    query.split_whitespace().all(|word| {
        fields
            .iter()
            .any(|field| field.to_lowercase().contains(word))
    })
}
fn row_ui() -> Div {
    div().flex()
}
fn col() -> Div {
    row_ui().flex_col()
}
/// Contain the whole native map at 100%, centring any unused space on each axis.
fn map_layout(view: gpui::Size<Pixels>, zoom: f32) -> (gpui::Size<Pixels>, Point<Pixels>) {
    let aspect = 892. / 702.5;
    let width = view.width.min(view.height * aspect) * zoom;
    let extent = size(width, width / aspect);
    let margin = point(
        ((view.width - extent.width) / 2.).max(px(0.)),
        ((view.height - extent.height) / 2.).max(px(0.)),
    );
    (extent, margin)
}
#[cfg(test)]
mod map_layout_tests {
    use super::*;
    #[test]
    fn fit_keeps_all_edges_inside_wide_and_tall_viewports() {
        for viewport in [size(px(960.), px(380.)), size(px(420.), px(680.))] {
            let (extent, margin) = map_layout(viewport, 1.);
            assert!(margin.x >= px(0.) && margin.y >= px(0.));
            assert!((extent.width + margin.x * 2. - viewport.width).abs() < px(0.01));
            assert!((extent.height + margin.y * 2. - viewport.height).abs() < px(0.01));
            assert!(margin.x == px(0.) || margin.y == px(0.));
            let (zoomed, _) = map_layout(viewport, 1.5);
            assert!((zoomed.width - extent.width * 1.5).abs() < px(0.01));
            assert!((zoomed.height - extent.height * 1.5).abs() < px(0.01));
        }
    }
}
/// The corner radius of every surface: panels, popups, tooltips and the map frame.
/// Controls and tiles use 5px and badges 4px.
const PANEL_RADIUS: f32 = 7.;

/// A card-coloured panel. Every panel keeps this `p_3` padding and puts `gap_2` between
/// its title and content; a title and the caption under it sit together with `gap_1`.
/// Panels on a page sit `gap_3` apart. Tiles with their own layout use `p_0`.
fn panel() -> Div {
    col()
        .p_3()
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgb(LINE))
        .rounded(px(PANEL_RADIUS))
}
fn body(text: impl Into<SharedString>) -> Div {
    div()
        .font_weight(gpui::FontWeight::NORMAL)
        .text_size(ui_length(TEXT_BODY))
        .text_color(rgb(MUTED))
        .child(text.into())
}
fn caption(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(ui_length(TEXT_CAPTION))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(MUTED))
        .child(text.into())
}
fn notice(text: impl Into<SharedString>, tone: u32) -> Div {
    panel()
        .text_size(ui_length(TEXT_BODY))
        .text_color(rgb(tone))
        .child(text.into())
}
/// A sliding on/off switch.
fn switch(on: bool) -> Div {
    row_ui()
        .w(px(33.))
        .h(px(19.))
        .px(px(3.))
        .items_center()
        .when(on, |element| element.justify_end())
        .bg(rgb(if on { SWITCH_ON } else { LINE }))
        .rounded_full()
        .child(dot(if on { PAPER } else { MUTED }, 13.))
}

/// The settlement map's legend, one entry to a line: who holds what, the player's start
/// in its `start` colour, and the city and county markers. `expanded` swaps the base
/// game's Han capital for 190 Expanded's rebels and unavailable towns.
fn map_legend(expanded: bool, start: u32) -> Div {
    let icon = |path: &'static str, size: f32, label: &'static str| {
        row_ui()
            .items_center()
            .gap_2()
            .child(svg().path(path).size(px(size)).text_color(rgb(MUTED)))
            .child(caption(label))
    };
    col()
        .gap_1()
        .child(legend(JADE, "Unoccupied"))
        .child(legend(GOLD, "Han Empire"))
        .when(expanded, |list| {
            list.child(legend(CINNABAR, "Rebel-held")).child(
                row_ui()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(px(7.))
                            .border_1()
                            .border_color(rgb(MUTED))
                            .bg(rgb(INK)),
                    )
                    .child(caption("Unavailable")),
            )
        })
        .when(!expanded, |list| {
            list.child(legend(CINNABAR, "Guangxin · Han capital"))
        })
        .child(legend(start, "Your start"))
        .child(icon("icons/settlement.svg", 11., "City"))
        .child(icon("icons/county.svg", 9., "County"))
        .child(ring_legend(LARGE_CITY, "City · 2 counties"))
        .child(ring_legend(GREAT_CITY, "City · 3+ counties"))
}

/// A legend entry for a big city's ring.
fn ring_legend(tone: u32, label: &'static str) -> Div {
    row_ui()
        .items_center()
        .gap_2()
        .child(
            div()
                .size(px(9.))
                .flex_shrink_0()
                .rounded_full()
                .border_2()
                .border_color(rgb(tone)),
        )
        .child(caption(label))
}

fn dot(tone: u32, size: f32) -> Div {
    div()
        .size(px(size))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(tone))
}
/// The place a region key names, which its commandery shares: `xihe` for
/// `3k_main_xihe_capital`, `3k_main_xihe_resource_1` and DLC regions such as
/// `3k_dlc06_xihe_resource_2`, and `lelang` for 190 Expanded's `ironic_region_lelang_capital`.
fn commandery_place(key: &str) -> &str {
    let stem = key
        .rsplit_once("_capital")
        .or_else(|| key.rsplit_once("_resource_"))
        .map_or(key, |(stem, _)| stem);
    stem.splitn(3, '_').nth(2).unwrap_or(stem)
}

/// Province keys a region's commandery may have, most specific first: `3k_main_xihe_capital`
/// is in `3k_main_province_xihe`; a DLC region can belong to the main game's province, and
/// 190 Expanded names its provinces `ironic_province_`.
fn province_keys(region: &str) -> Vec<String> {
    let place = commandery_place(region);
    let mut keys = Vec::new();
    if let Some((source, rest)) = region.split_once('_')
        && let Some((game, _)) = rest.split_once('_')
    {
        if game == "region" {
            keys.push(format!("{source}_province_{place}"));
        } else {
            keys.push(format!("{source}_{game}_province_{place}"));
        }
    }
    keys.push(format!("3k_main_province_{place}"));
    keys
}

/// A settlement building's level: 3 for `3k_city_3`.
fn building_level(building: &str) -> Option<u32> {
    building.rsplit_once('_')?.1.parse().ok()
}

/// A faction name shortened to fit a map pin's flag: the first letter of each word, up
/// to three, space-separated so `icon_banner` stacks them down the cloth one to a line
/// ("Jade Crane Society" → "J C S").
fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().next())
        .flat_map(char::to_uppercase)
        .take(3)
        .map(String::from)
        .collect::<Vec<_>>()
        .join(" ")
}

fn legend(tone: u32, label: &'static str) -> Div {
    row_ui()
        .items_center()
        .gap_2()
        .child(dot(tone, 7.))
        .child(caption(label))
}
fn summary_line(label: &'static str, value: String) -> Div {
    row_ui()
        .py_1()
        .border_b_1()
        .border_color(rgb(LINE))
        .items_start()
        .gap_4()
        .child(
            div()
                .w(ui_length(91.))
                .flex_shrink_0()
                .child(caption(label)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(ui_length(TEXT_BODY))
                .child(value),
        )
}
fn control(id: impl Into<SharedString>, selected: bool) -> Stateful<Div> {
    control_style(id, selected, false)
}

/// Gold, like the footer: the one action that commits a choice or starts the flow.
fn primary_button(cx: &App) -> ButtonCustomVariant {
    ButtonCustomVariant::new(cx)
        .color(rgb(GOLD).into())
        .border(rgb(GOLD).into())
        .foreground(rgb(INK).into())
        .hover(rgb(GOLD_HOVER).into())
        .active(rgb(GOLD).into())
}

/// Page actions beside a heading or under a form; the footer keeps the gold.
///
/// Buttons take one of three roles, so every button in the app reads the same way:
/// - Primary (`.primary()` or [`primary_button`]): gold, the one action that commits a
///   choice, such as "Use …", "Equip", "Add …" or a dialog's OK.
/// - Secondary ([`action_button`], this variant): every other action, in the card colours
///   and border of the app's own [`control`] buttons. Dialog Cancel uses it too, through
///   [`dialog_buttons`].
/// - Ghost: an inline link-like reset such as "Reset filters".
///
/// `.outline()` is kept for selectable tiles and the page buttons, which show a selected state.
fn secondary_button(cx: &App) -> ButtonCustomVariant {
    ButtonCustomVariant::new(cx)
        .color(rgb(CARD).into())
        .border(rgb(LINE).into())
        .foreground(rgb(PAPER).into())
        .hover(rgb(LIFT).into())
        .active(rgb(INK).into())
}

/// A secondary action button; see [`secondary_button`].
fn action_button(id: impl Into<gpui::ElementId>, cx: &App) -> Button {
    Button::new(id).custom(secondary_button(cx))
}

/// Dialog buttons whose Cancel matches the app's secondary buttons.
fn dialog_buttons(cx: &App) -> gpui_component::dialog::DialogButtonProps {
    gpui_component::dialog::DialogButtonProps::default().cancel_variant(
        gpui_component::button::ButtonVariant::Custom(secondary_button(cx)),
    )
}

fn control_style(id: impl Into<SharedString>, selected: bool, primary: bool) -> Stateful<Div> {
    div()
        .id(id.into())
        .tab_index(0)
        .flex()
        .items_center()
        .justify_center()
        .h(ui_length(31.))
        .px_3()
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(if selected { SELECTED_LINE } else { LINE }))
        .bg(rgb(if selected { SELECTED_FILL } else { CARD }))
        .text_color(rgb(if selected { GOLD } else { PAPER }))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_size(ui_length(TEXT_BODY))
        .cursor_pointer()
        .hover(move |style| {
            if primary {
                style.bg(rgb(GOLD_HOVER)).border_color(rgb(PAPER))
            } else {
                style.bg(rgb(LIFT)).border_color(rgb(HOVER_LINE))
            }
        })
        .focus(|style| style.border_color(rgb(GOLD)))
        .active(|style| style.opacity(0.75))
}
fn picture(path: Option<String>, fallback: &'static str, fit: ObjectFit) -> AnyElement {
    match path {
        Some(path) => img(path).size_full().object_fit(fit).into_any_element(),
        None => row_ui()
            .size_full()
            .items_center()
            .justify_center()
            .text_color(rgb(MUTED))
            .child(fallback)
            .into_any_element(),
    }
}

pub fn run(game_path: Option<PathBuf>) -> Result<()> {
    let game_path = game_path.or_else(game::discover_game);
    let heading_font = game_path.as_deref().and_then(GameHeadingFont::load);
    let artwork = Artwork::default();
    let app = Application::new().with_assets(artwork.clone());
    // Reactivate an existing window when reopening from the Dock.
    app.on_reopen(|cx| cx.activate(true));
    app.run(move |cx: &mut App| {
        gpui_component::init(cx);
        if let Err(error) = cx
            .text_system()
            .add_fonts(vec![Cow::Borrowed(include_bytes!("data/fonts/DMSans.ttf"))])
        {
            eprintln!("Load TW3K Faction Creator fonts: {error:#}");
        }
        Theme::change(ThemeMode::Dark, None, cx);
        let theme = Theme::global_mut(cx);
        let text_size = TextSize::load(&crate::config::app_dir());
        text_size.apply(theme);
        theme.font_family = "DM Sans".into();
        theme.background = Hsla::from(rgb(INK));
        theme.foreground = Hsla::from(rgb(PAPER));
        theme.border = Hsla::from(rgb(LINE));
        theme.input = Hsla::from(rgb(LINE));
        theme.ring = Hsla::from(rgb(GOLD));
        // Dialog OK buttons and any primary button share the footer's gold.
        theme.primary = Hsla::from(rgb(GOLD));
        theme.primary_hover = Hsla::from(rgb(GOLD_HOVER));
        theme.primary_active = Hsla::from(rgb(GOLD));
        theme.primary_foreground = Hsla::from(rgb(INK));
        // Default buttons, such as dialog Cancel, use the app's card colours.
        theme.secondary = Hsla::from(rgb(LIFT));
        theme.secondary_hover = Hsla::from(rgb(LINE));
        theme.secondary_active = Hsla::from(rgb(CARD));
        theme.secondary_foreground = Hsla::from(rgb(PAPER));
        let (window_bounds, display_id) = restored_window_bounds(cx);
        let options = WindowOptions {
            window_bounds: Some(window_bounds),
            display_id,
            window_min_size: Some(size(px(MIN_WINDOW.0), px(MIN_WINDOW.1))),
            titlebar: Some(TitlebarOptions {
                title: Some("TW3K Faction Creator".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        match cx.open_window(options, move |window, cx| {
            let editor =
                cx.new(|cx| Editor::new(window, cx, artwork, game_path, heading_font, text_size));
            let closing_editor = editor.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                closing_editor
                    .update(cx, |editor, cx| editor.should_close(window, cx))
                    .unwrap_or(true)
            });
            cx.new(|cx| Root::new(editor, window, cx))
        }) {
            Ok(_) => cx.activate(true),
            Err(error) => {
                eprintln!("Open TW3K Faction Creator window: {error:#}");
                cx.quit();
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    #[test]
    fn settlements_find_their_commandery_and_flag_initials() {
        use super::{building_level, commandery_place, initials, province_keys};
        assert_eq!(commandery_place("3k_main_xihe_capital"), "xihe");
        assert_eq!(commandery_place("3k_main_xihe_resource_1"), "xihe");
        assert_eq!(commandery_place("3k_dlc06_hedong_resource_2"), "hedong");
        assert_eq!(
            commandery_place("3k_main_yizhou_island_capital"),
            "yizhou_island"
        );
        assert_eq!(commandery_place("ironic_region_lelang_capital"), "lelang");
        assert_eq!(
            province_keys("3k_main_xihe_capital")[0],
            "3k_main_province_xihe"
        );
        assert!(
            province_keys("3k_dlc06_hedong_resource_2")
                .contains(&"3k_main_province_hedong".to_owned())
        );
        assert_eq!(
            province_keys("ironic_region_lelang_capital")[0],
            "ironic_province_lelang"
        );
        assert_eq!(building_level("3k_city_10"), Some(10));
        assert_eq!(building_level("3k_resource_wood_fish_1"), Some(1));
        assert_eq!(initials("Jade Crane  society"), "J C S");
        assert_eq!(initials("White Lotus Sect Order"), "W L S");
        assert_eq!(initials(" "), "");
    }

    fn png(image: &RgbaImage) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn unit_cards_take_the_standard_shape() {
        let shape = |bytes: Vec<u8>| {
            let image = image::load_from_memory(&super::unit_card_image(bytes)).unwrap();
            (image.width(), image.height())
        };
        // A captain card: empty space above a taller figure, as in the game's files.
        let mut captain = RgbaImage::new(79, 262);
        for y in 68..262 {
            for x in 0..79 {
                captain.put_pixel(x, y, Rgba([200, 180, 150, 255]));
            }
        }
        assert_eq!(shape(png(&captain)), (79, 141));
        let standard = RgbaImage::from_pixel(55, 98, Rgba([1, 2, 3, 255]));
        let bytes = png(&standard);
        assert_eq!(super::unit_card_image(bytes.clone()), bytes);
        let wide = RgbaImage::from_pixel(80, 98, Rgba([1, 2, 3, 255]));
        assert_eq!(shape(png(&wide)), (55, 98));
        assert_eq!(super::unit_card_image(b"not a png".to_vec()), b"not a png");
    }
}
