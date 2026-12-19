use super::*;
use crate::config::{MAX_ATTRIBUTE, MIN_ATTRIBUTE};
use crate::game::attributes::StartingAttributes;
use crate::portraits::words;
use crate::startpos::Mode;
use gpui::FontWeight;

/// The character sheet's portrait sits behind the equipment column, from `PORTRAIT_LEFT`,
/// `PORTRAIT_WIDTH` wide, as tall as the sheet. As in the game, the details start over
/// the portrait's right side, `PORTRAIT_REACH` of its width across. Sizes are at the
/// default text size.
const PORTRAIT_LEFT: f32 = 18.;
const PORTRAIT_WIDTH: f32 = 360.;
const PORTRAIT_REACH: f32 = 0.8;
const SLOT_COLUMN_WIDTH: f32 = 108.;
const SLOT_SIZE: f32 = 56.;
/// How much larger the character sheet's slots are than `SLOT_SIZE`.
const SHEET_SLOT_SCALE: f32 = 1.4;
/// The thick gold-rimmed ring around equipped items.
const SLOT_RING: f32 = 5.;
/// Item art is drawn this much larger than its ring, overlapping it as in the game.
const SLOT_ART: f32 = 1.4;

/// An item in its ring, as the game draws equipment: the art larger than the ring and
/// over it. The ring's thickness and the art's overhang scale with `size`, so the same
/// item looks alike on the sheet and in its card. With `hover_group`, the ring turns
/// gold while that group is hovered.
pub(super) fn item_badge(
    icon: Option<String>,
    size: f32,
    ring: u32,
    fill: u32,
    hover_group: Option<SharedString>,
) -> Div {
    let art = size * SLOT_ART;
    let mut circle = div()
        .absolute()
        .inset_0()
        .rounded_full()
        .border(px(size * SLOT_RING / SLOT_SIZE))
        .border_color(rgb(ring))
        .bg(rgb(fill));
    if let Some(group) = hover_group {
        circle = circle.group_hover(group, |circle| circle.border_color(rgb(GOLD)));
    }
    div()
        .relative()
        .flex_shrink_0()
        .size(px(size))
        .child(circle)
        .child(
            div()
                .absolute()
                .left(px((size - art) / 2.))
                .top(px((size - art) / 2.))
                .size(px(art))
                .child(picture(icon, "◇", ObjectFit::Contain)),
        )
}

/// The game's gold for legendary characters' names.

/// Height of the "ATTRIBUTES" and "TRAITS:" title rows, so they line up side by side.
const TITLE_HEIGHT: f32 = 24.;

/// Height of an attribute row and of an Officer Library equipment row, so the two columns'
/// five rows line up side by side.
const ROW_HEIGHT: f32 = 32.;

/// In-game attribute bar and badge colours, in `Attribute::ALL` order
/// (Authority, Expertise, Resolve, Instinct, Cunning).
pub(super) const BAR_COLOURS: [u32; 5] = [0x967524, 0x55557c, 0x56742d, 0x8a3124, 0x255885];
const BADGE_COLOURS: [u32; 5] = [0xa07a22, 0x33355f, 0x557024, 0x913526, 0x22558a];
/// The thick gold ring the game draws around an attribute's badge above 100.
const OVER_100_RING: u32 = 0xd8b24a;

/// Fixed widths of the attributes and traits beside each other; the skill tree spans
/// exactly both, so the traits end at the tree's right edge. At the default text size.
pub(super) const STATS_WIDTH: f32 = 330.;
pub(super) const TRAITS_WIDTH: f32 = 220.;
pub(super) const STATS_GAP: f32 = 12.;
pub(super) const SHEET_DETAILS_WIDTH: f32 = STATS_WIDTH + STATS_GAP + TRAITS_WIDTH;

fn next_base(current: Option<i64>, step: i64) -> Option<u16> {
    let next = u16::try_from(current? + step).ok()?;
    (MIN_ATTRIBUTE..=MAX_ATTRIBUTE)
        .contains(&next)
        .then_some(next)
}

impl Editor {
    fn current_attributes(&self) -> Result<StartingAttributes, String> {
        let officer = self.member();
        self.attributes_for(
            &officer.character,
            (self.seat() != super::Seat::Founder).then_some(officer.female),
            officer.legendary,
            &officer.attributes,
            officer.starting_rank.unwrap_or(1),
            self.attributes_at_lv10,
        )
    }

    /// An officer's starting attributes, as the editor previews them. The game starts the
    /// founder from the faction leader's template and court officers from a generic
    /// officer's, so the seat matters. With `at_lv10`, every skill the officer's tree can
    /// reach by rank 10 counts at its highest level.
    pub(super) fn officer_attributes(
        &self,
        officer: &crate::config::Officer,
        founder: bool,
        at_lv10: bool,
    ) -> Result<StartingAttributes, String> {
        self.attributes_for(
            &officer.character,
            (!founder).then_some(officer.female),
            officer.legendary,
            &officer.attributes,
            officer.starting_rank.unwrap_or(1),
            at_lv10,
        )
    }

    fn attributes_for(
        &self,
        character: &crate::config::CharacterBuild,
        gender: Option<bool>,
        legendary: bool,
        overrides: &std::collections::BTreeMap<Attribute, u16>,
        rank: u8,
        at_lv10: bool,
    ) -> Result<StartingAttributes, String> {
        let catalog = self.character_catalog()?;
        let stats = catalog.attributes.as_ref().map_err(String::as_str)?;
        let items = catalog.equipment.as_ref().map_err(String::as_str)?;
        stats
            .preview(
                character,
                gender,
                legendary,
                overrides,
                self.attribute_mode,
                items,
                catalog.skills.as_ref().ok().map(|skills| (skills, rank)),
                at_lv10,
            )
            .map_err(|e| format!("{e:#}"))
    }

    /// The header above the character tabs, laid out like the in-game character panel:
    /// portrait, class, name, career, attributes with bars, and traits.
    pub(super) fn character_sheet(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let officer = self.member();
        let (name, legendary) = (officer.name(), officer.legendary);
        let character = self.character();
        let class = CLASSES
            .iter()
            .find(|class| class.0 == character.subtype)
            .map_or("Unknown class", |class| class.1);
        let mut role = String::new();
        // In a project the founder is marked; a library officer has no seat to show.
        if self.seat() == super::Seat::Founder && (self.library_edit.is_none() || self.roster_edit)
        {
            role.push_str("Founder · ");
        }
        if legendary {
            role.push_str("Legendary ");
        }
        role.push_str(class);
        let found = character.starting_career.as_ref().and_then(|key| {
            self.available_careers()
                .and_then(|careers| careers.as_ref().ok())
                .and_then(|careers| careers.iter().find(|career| &career.key == key))
        });
        let career = character.starting_career.as_ref().map(|_| {
            found.map_or_else(
                || "Unavailable career".to_owned(),
                |career| career.title.clone(),
            )
        });
        let career_key = found.map(|career| career.key.clone());
        let read_only = self.character_read_only();
        // As in the game: a large portrait underneath, the equipment column overlapping its
        // left edge, and the character's details to its right. Traits sit beside the stats.
        let factor = self.text_size.factor();
        let available: f32 = window.viewport_size().width.into();
        let spare = available - (RAIL_WIDTH + SHEET_DETAILS_WIDTH + 32.) * factor - 2. * PAGE_PAD;
        let art_width = (spare / PORTRAIT_REACH).clamp(115. * factor, PORTRAIT_WIDTH * factor);
        let details_width = available
            - 2. * PAGE_PAD
            - (RAIL_WIDTH + PORTRAIT_LEFT + 32.) * factor
            - art_width * PORTRAIT_REACH;
        row_ui()
            .relative()
            .flex_shrink_0()
            .gap_4()
            .child(
                div()
                    .absolute()
                    .top_0()
                    // As tall as the sheet, down to the bottom of the skill tree.
                    .bottom_0()
                    .left(px(PORTRAIT_LEFT * factor))
                    .w(px(art_width))
                    .child(self.sheet_portrait(cx)),
            )
            .child(self.equipment_column(cx))
            // Room for the rest of the portrait beside the equipment column.
            .child(
                div()
                    .flex_shrink_0()
                    .w(px((PORTRAIT_LEFT + art_width / factor * PORTRAIT_REACH
                        - SLOT_COLUMN_WIDTH)
                        * factor)),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    // The portrait reaches under this column; clicks here belong to the
                    // details and skill tree, not the portrait behind them.
                    .block_mouse_except_scroll()
                    .child(
                        row_ui()
                            .gap_3()
                            .items_center()
                            .flex_wrap()
                            .child(
                                div()
                                    .id("sheet-class")
                                    .child(
                                        caption(role.to_uppercase())
                                            .text_size(ui_length(super::TEXT_SMALL))
                                            .text_color(rgb(PAPER)),
                                    )
                                    // Edit mode has the class buttons to hover instead.
                                    .when(read_only, |text| {
                                        text.tooltip(
                                            super::hover_card::HoverCard::new(
                                                cx.weak_entity(),
                                                super::hover_card::Subject::Class(
                                                    character.subtype.clone(),
                                                ),
                                            )
                                            .builder(),
                                        )
                                    }),
                            )
                            // The view-only sheet hides its switches but keeps their room, so
                            // Edit doesn't shift the layout.
                            .child(
                                self.legendary_radio(legendary, cx)
                                    .when(read_only, |radio| radio.invisible()),
                            )
                            .child(
                                self.class_picker(cx)
                                    .when(read_only, |picker| picker.invisible()),
                            )
                            // Breathing room between the class buttons and the name.
                            .pb_1(),
                    )
                    .child(
                        row_ui()
                            .gap_2()
                            .items_center()
                            // Legendary characters' names are gold, as in the game.
                            .child(self.heading_in(
                                name.to_uppercase(),
                                28.,
                                if legendary {
                                    super::LEGENDARY_GOLD
                                } else {
                                    PAPER
                                },
                            ))
                            .child(
                                control("edit-details", false)
                                    .h(ui_length(22.))
                                    .px_2()
                                    .text_size(ui_length(super::TEXT_CAPTION))
                                    .child("Info")
                                    .when(read_only, |button| button.invisible())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_popup(super::Popup::Details, window, cx)
                                    })),
                            ),
                    )
                    .child(
                        row_ui()
                            .gap_2()
                            .items_center()
                            .child(
                                // Hovering the career shows its details, as on the Career page.
                                div()
                                    .id("sheet-career")
                                    .child(
                                        body(career.map_or_else(
                                            || "CLASS DEFAULT BACKGROUND".to_owned(),
                                            |title| title.to_uppercase(),
                                        ))
                                        .text_size(ui_length(super::TEXT_BODY))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(PAPER)),
                                    )
                                    .when_some(career_key, |text, key| {
                                        text.tooltip(
                                            super::hover_card::HoverCard::new(
                                                cx.weak_entity(),
                                                super::hover_card::Subject::Career(key),
                                            )
                                            .builder(),
                                        )
                                    }),
                            )
                            .child(
                                control("edit-career", false)
                                    .h(ui_length(22.))
                                    .px_2()
                                    .text_size(ui_length(super::TEXT_CAPTION))
                                    .child("Edit")
                                    .when(read_only, |button| button.invisible())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_popup(super::Popup::Career, window, cx)
                                    })),
                            ),
                    )
                    .child(
                        row_ui()
                            .flex_wrap()
                            .gap(px(STATS_GAP * factor))
                            .items_start()
                            .child(
                                div()
                                    .w(px(STATS_WIDTH * factor))
                                    .flex_shrink_0()
                                    .child(self.attribute_bars(cx)),
                            )
                            .child(self.trait_column(cx)),
                    )
                    // Where the game shows its skill tree, below the attributes.
                    .child(self.skill_tree_panel(details_width, cx)),
            )
    }

    /// The large portrait behind the character sheet, without a frame. A single click opens
    /// the portrait popup; this is the only place that opens it.
    fn sheet_portrait(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let character = self.character();
        let armour = character
            .starting_ancillaries
            .get("armour")
            .map(String::as_str);
        let art = self
            .assigned_portrait(character)
            .and_then(|(portrait, gallery)| gallery.image(portrait, armour));
        let read_only = self.character_read_only();
        div()
            .id("sheet-portrait")
            .relative()
            .size_full()
            .when(!read_only, |portrait| portrait.cursor_pointer())
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .flex()
                    .when_some(art.clone(), |frame, art| {
                        // Fit the whole figure; portraits are trimmed to it, so they show at a
                        // similar size without cropping.
                        frame.child(picture(Some(art), "◇", ObjectFit::Contain))
                    })
                    .when(art.is_none(), |frame| {
                        frame
                            .items_center()
                            .justify_center()
                            .child(caption("Choose portrait"))
                    }),
            )
            .when(!read_only, |portrait| {
                portrait
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new("Change portrait").build(window, cx)
                    })
                    .on_click(cx.listener(|this, click: &gpui::ClickEvent, window, cx| {
                        // A double click on a list card opens this screen with its first
                        // click; its second lands here and must not open the picker.
                        if click.click_count() > 1 {
                            return;
                        }
                        this.open_popup(super::Popup::Portrait, window, cx);
                    }))
            })
    }

    /// A switch for legendary status. Hovering explains what it does.
    fn legendary_radio(&self, legendary: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let who = if self.officer_editor.is_some() {
            "this officer"
        } else {
            "the founder"
        };
        let description = format!(
            "Marks {who} as unique and boosts their default primary attribute. The game \
             grants the Legendary badge at a current attribute of 100 or more."
        );
        // The app's sliding switch, without the On/Off label.
        super::switch(legendary)
            .id("legendary-toggle")
            .flex_shrink_0()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                if this.character_read_only() {
                    return;
                }
                let officer = this.member_mut();
                officer.legendary = !officer.legendary;
                this.edited(cx);
            }))
            .tooltip(super::hover_card::Note::new(description).builder())
    }

    /// The character's equipment, one round button per slot in the game's order. Each shows
    /// the equipped item; hovering shows its details and clicking opens that slot's items
    /// for this character's class.
    fn equipment_column(&self, cx: &mut Context<Self>) -> Div {
        const ORDER: [&str; 5] = ["weapon", "armour", "mount", "follower", "accessory"];
        let factor = self.text_size.factor();
        let worn = std::rc::Rc::new(self.worn_equipment());
        let catalog = self.equipment_catalog().ok();
        let editor = cx.weak_entity();
        let read_only = self.character_read_only();
        // As in the game, the column sits low, ending level with the bottom of the portrait.
        col()
            .w(px(SLOT_COLUMN_WIDTH * factor))
            .flex_shrink_0()
            .justify_end()
            .gap_3()
            .items_center()
            .pt(px(24. * factor))
            .pb_1()
            .children(ORDER.map(|slot| {
                let key = worn.get(slot).cloned();
                let item = key
                    .as_ref()
                    .and_then(|key| catalog.and_then(|catalog| catalog.get(key)));
                let icon = item.and_then(|item| self.catalog_art(item.art.0, &item.art.1));
                let ring = item
                    .and_then(|item| RARITIES.iter().find(|(raw, ..)| *raw == item.rarity))
                    .map_or(LINE, |(_, _, tone)| *tone);
                let name = item.map_or_else(
                    || key.clone().unwrap_or_else(|| format!("{slot} default")),
                    |item| item.title.clone(),
                );
                col()
                    .id(SharedString::from(format!("sheet-slot-{slot}")))
                    .group(SharedString::from(format!("slot-{slot}")))
                    .w_full()
                    .items_center()
                    .when(!read_only, |button| button.cursor_pointer())
                    // The portrait lies underneath; keep its click and hover card from
                    // firing through the button.
                    .block_mouse_except_scroll()
                    .child(item_badge(
                        icon,
                        SLOT_SIZE * SHEET_SLOT_SCALE * factor,
                        ring,
                        INK,
                        Some(SharedString::from(format!("slot-{slot}"))),
                    ))
                    // The slot's type, then the item worn in it.
                    .child(
                        caption(super::equipment_picker::slot_title(slot).to_uppercase())
                            .pt_1()
                            .text_size(ui_length(super::TEXT_TINY))
                            .text_color(rgb(PAPER)),
                    )
                    .child(
                        caption(name)
                            .max_w_full()
                            .truncate()
                            .text_size(ui_length(super::TEXT_TINY)),
                    )
                    .when_some(key.filter(|_| item.is_some()), |button, key| {
                        let card = super::equipment_picker::EquipmentTooltip::new(
                            editor.clone(),
                            key,
                            worn.clone(),
                        );
                        button.tooltip(move |_, cx| cx.new(|_| card.clone()).into())
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        if this.character_read_only() {
                            return;
                        }
                        this.slot = slot;
                        this.equipment_filters.eligible_only();
                        this.open_popup(super::Popup::Equipment(slot), window, cx);
                    }))
            }))
    }

    /// Equipment on an Officer Library card follows the
    /// character sheet's order, the item's badge and name, read-only. Hovering an item
    /// shows its details.
    pub(super) fn equipment_list(
        &self,
        o: &crate::config::Officer,
        scope: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        const ORDER: [&str; 5] = ["weapon", "armour", "mount", "follower", "accessory"];
        let worn = self
            .character_catalog()
            .ok()
            .and_then(|c| c.attributes.as_ref().ok())
            .and_then(|attrs| {
                attrs
                    .starting_equipment(&o.character, Some(o.female), self.attribute_mode)
                    .ok()
            })
            .unwrap_or_else(|| o.starting_ancillaries.clone());
        let worn = std::rc::Rc::new(worn);
        let catalog = self.equipment_catalog().ok();
        let editor = cx.weak_entity();
        col()
            .w(ui_length(196.))
            .max_w_full()
            .pt_1()
            .gap_1()
            .child(
                row_ui().h(ui_length(TITLE_HEIGHT)).items_center().child(
                    caption("EQUIPMENT:")
                        .text_size(ui_length(super::TEXT_SMALL))
                        .text_color(rgb(PAPER)),
                ),
            )
            .children(ORDER.map(|slot| {
                let key = worn.get(slot).cloned();
                let item = key
                    .as_ref()
                    .and_then(|key| catalog.and_then(|catalog| catalog.get(key)));
                let icon = item.and_then(|item| self.catalog_art(item.art.0, &item.art.1));
                let ring = item
                    .and_then(|item| RARITIES.iter().find(|(raw, ..)| *raw == item.rarity))
                    .map_or(LINE, |(_, _, tone)| *tone);
                let name = item.map_or_else(
                    || key.clone().unwrap_or_else(|| format!("{slot} default")),
                    |item| item.title.clone(),
                );
                row_ui()
                    .id(SharedString::from(format!("{scope}-slot-{slot}")))
                    .h(ui_length(ROW_HEIGHT))
                    .gap_2()
                    .items_center()
                    // The same size as the attribute badges beside it.
                    .child(item_badge(
                        icon,
                        30. * self.text_size.factor(),
                        ring,
                        INK,
                        None,
                    ))
                    .child(
                        body(name.to_uppercase())
                            .min_w_0()
                            .text_size(ui_length(super::TEXT_SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(if item.is_some() { PAPER } else { MUTED }))
                            .truncate(),
                    )
                    .when_some(key.filter(|_| item.is_some()), |row, key| {
                        let card = super::equipment_picker::EquipmentTooltip::new(
                            editor.clone(),
                            key,
                            worn.clone(),
                        );
                        row.tooltip(move |_, cx| cx.new(|_| card.clone()).into())
                    })
            }))
    }

    /// Attribute rows in the game's order, each with its element badge, bar and value.
    /// Hovering a row lists where its points come from.
    fn attribute_bars(&self, cx: &mut Context<Self>) -> Div {
        self.attribute_block(self.current_attributes(), true, "sheet", cx)
    }

    /// Attribute rows as the character sheet draws them. With `editable`, the Romance and
    /// Records switch shows and clicking a value edits it; otherwise it only displays.
    /// `scope` keeps element ids apart when several blocks are on screen.
    pub(super) fn attribute_block(
        &self,
        preview: Result<StartingAttributes, String>,
        editable: bool,
        scope: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        // The game lists Expertise, Resolve, Cunning, Instinct, then Authority.
        const ORDER: [usize; 5] = [1, 2, 4, 3, 0];
        const GLYPHS: [&str; 5] = ["土", "金", "木", "火", "水"];
        let modes = row_ui().gap_1().children(
            [(Mode::Romance, "Romance"), (Mode::Historical, "Records")].map(|(mode, label)| {
                control(format!("attributes-{label}"), self.attribute_mode == mode)
                    .h(ui_length(22.))
                    .px_2()
                    .text_size(ui_length(super::TEXT_CAPTION))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.attribute_mode = mode;
                        cx.notify();
                    }))
            }),
        );
        // A chip beside the switch: attributes at rank 10, with every skill learned.
        let at_lv10 = self.attributes_at_lv10;
        let modes = modes.child(
            control("attributes-at-lv10", at_lv10)
                .h(ui_length(22.))
                .px_2()
                .ml_1()
                .rounded_full()
                .text_size(ui_length(super::TEXT_CAPTION))
                .child("Lv10")
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new(
                        "Show the attributes at level 10, with every skill in the tree learned",
                    )
                    .build(window, cx)
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.attributes_at_lv10 = !this.attributes_at_lv10;
                    cx.notify();
                })),
        );
        let block = col().pt_1().gap_1();
        // The view-only sheet keeps the editing rows' room, hidden, so Edit doesn't shift
        // the layout.
        let read_only = self.character_read_only();
        let can_edit = editable && self.active_attribute_inputs().is_some();
        let defaults = if can_edit {
            self.default_attributes()
        } else {
            None
        };
        let header = row_ui()
            .min_h(ui_length(TITLE_HEIGHT))
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(
                caption("ATTRIBUTES:")
                    .text_size(ui_length(super::TEXT_SMALL))
                    .text_color(rgb(PAPER)),
            )
            .when_some(preview.as_ref().ok(), |row, stats| {
                // Hovering the total lists where its points come from, as the rows do.
                let total = stats.total.iter().sum::<f64>();
                let tooltip = if editable {
                    // The sheet's values change under the open card; it follows them.
                    super::hover_card::LiveBreakdown::new(cx.weak_entity(), |editor| {
                        editor
                            .current_attributes()
                            .ok()
                            .map(|stats| Self::total_card(&stats))
                    })
                    .builder()
                } else {
                    Self::total_card(stats).builder()
                };
                row.child(
                    div()
                        .id(SharedString::from(format!("{scope}-attribute-total")))
                        .child(caption(format!("Total {total}")).text_color(rgb(GOLD)))
                        .tooltip(tooltip),
                )
            })
            .when(editable, |row| row.child(modes));
        let mut block = block.child(header);
        if let Err(why) = &preview {
            block = block.child(caption(format!("Final totals unavailable · {why}")));
            if !can_edit {
                return block;
            }
        }
        let stats = preview.as_ref().ok();
        // One custom override can change the template bases for the other four attributes.
        let bases = if can_edit && stats.is_none() && !self.member().attributes.is_empty() {
            let officer = self.member();
            self.character_catalog()
                .ok()
                .and_then(|c| c.attributes.as_ref().ok())
                .and_then(|data| {
                    data.base_values(
                        officer.element(),
                        (self.seat() != Seat::Founder).then_some(officer.female),
                        officer.legendary,
                        &officer.attributes,
                        self.attribute_mode,
                    )
                    .ok()
                })
        } else {
            defaults
        };
        let rows = ORDER.map(|i| {
            let attribute = Attribute::ALL[i];
            let points = stats.map(|s| s.total[i]);
            let value = points.unwrap_or_default();
            let label = words(attribute.db_key("romance")).to_uppercase();
            let card = stats.map(|stats| {
                if editable {
                    // The steppers change the value under the open card; it follows them.
                    super::hover_card::LiveBreakdown::new(cx.weak_entity(), move |editor| {
                        editor
                            .current_attributes()
                            .ok()
                            .map(|stats| editor.attribute_card(&stats, i))
                    })
                    .builder()
                } else {
                    self.attribute_card(stats, i).builder()
                }
            });
            // A thin bar shows up to 100. Points above 100 draw as a thicker bar on top,
            // from the left, as the game does.
            let base = (value.min(100.) / 100.).clamp(0., 1.) as f32;
            let extra = ((value - 100.) / 100.).clamp(0., 1.) as f32;
            let bar = BAR_COLOURS[i];
            // As in the game: the element badge spans the label and the bar beside it.
            row_ui()
                .id(SharedString::from(format!("{scope}-attribute-bar-{i}")))
                .min_h(ui_length(ROW_HEIGHT))
                .items_center()
                .gap_2()
                .child(
                    div()
                        .size(ui_length(30.))
                        .flex_shrink_0()
                        .rounded_full()
                        // As in the game: a thick gold ring only above 100.
                        .when(value > 100., |badge| {
                            badge.border(px(3.)).border_color(rgb(OVER_100_RING))
                        })
                        .bg(rgb(BADGE_COLOURS[i]))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(ui_length(super::TEXT_BASE))
                        .text_color(rgb(0xffffff))
                        .child(GLYPHS[i]),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            caption(label)
                                .text_size(ui_length(super::TEXT_CAPTION))
                                .line_height(ui_length(14.))
                                .text_color(rgb(PAPER)),
                        )
                        .when(points.is_some(), |column| {
                            column.child(
                                row_ui()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .relative()
                                            .flex_1()
                                            .h(px(8.))
                                            .child(
                                                div()
                                                    .absolute()
                                                    .left_0()
                                                    .right_0()
                                                    .top(px(2.5))
                                                    .h(px(3.))
                                                    .bg(rgb(0x6f7f84))
                                                    .child(
                                                        div()
                                                            .h_full()
                                                            .w(relative(base))
                                                            .bg(rgb(bar)),
                                                    ),
                                            )
                                            .when(extra > 0., |track| {
                                                track.child(
                                                    div()
                                                        .absolute()
                                                        .left_0()
                                                        .top_0()
                                                        .h_full()
                                                        .w(relative(extra))
                                                        .bg(rgb(bar)),
                                                )
                                            }),
                                    )
                                    .child(
                                        caption(format!("{value}"))
                                            .line_height(ui_length(16.))
                                            .text_color(rgb(if value > 100. {
                                                GOLD
                                            } else {
                                                PAPER
                                            }))
                                            .font_weight(FontWeight::BOLD),
                                    ),
                            )
                        })
                        .when(can_edit, |column| {
                            column.when_some(defaults.as_ref(), |column, d| {
                                column.child(
                                    caption(format!("Class default {}", d[i]))
                                        .text_size(ui_length(super::TEXT_TINY))
                                        .when(read_only, |text| text.invisible()),
                                )
                            })
                        }),
                )
                // Clicking the row's steppers keeps its card open, so it shows the new value.
                .when_some(card, |row, card| {
                    if editable {
                        row.tooltip_kept_on_click(card)
                    } else {
                        row.tooltip(card)
                    }
                })
                // The view-only sheet has no steppers, so its bars run the full width. The column of
                // label, bar and class default is taller than a stepper, so the row keeps its
                // height either way.
                .when(can_edit && !read_only, |row| {
                    let current = self
                        .member()
                        .attributes
                        .get(&attribute)
                        .copied()
                        .map(i64::from)
                        .or_else(|| stats.map(|s| s.base[i] as i64))
                        .or_else(|| bases.map(|b| b[i]));
                    row.child(self.base_stepper(i, current, cx))
                })
        });
        block.children(rows)
    }

    /// Where an attribute block's total comes from, source by source.
    fn total_card(stats: &StartingAttributes) -> super::hover_card::Breakdown {
        let total = stats.total.iter().sum::<f64>();
        let mut lines: Vec<(String, String)> = Vec::new();
        let mut added = 0.;
        for (source, values) in stats.sources() {
            let amount = values.iter().sum::<f64>();
            added += amount;
            if source == "Base" {
                lines.push((source.to_owned(), amount.to_string()));
            } else if amount != 0. {
                lines.push((source.to_owned(), format!("{amount:+}")));
            }
        }
        // Each attribute is held within the game's limits.
        if total != added {
            lines.push(("Capped".to_owned(), format!("{:+}", total - added)));
        }
        super::hover_card::Breakdown::new("Total".to_owned(), lines, total.to_string())
    }

    /// Where attribute `i`'s points come from, and what they do in the campaign.
    fn attribute_card(&self, stats: &StartingAttributes, i: usize) -> super::hover_card::Breakdown {
        let attribute = Attribute::ALL[i];
        let value = stats.total[i];
        // What each attribute does depends on the campaign's mods.
        let campaign = super::campaign_setup::Campaign::of(&self.config).label();
        let effects = self
            .character_catalog()
            .ok()
            .and_then(|c| c.attribute_effects.as_ref().ok());
        let lines = stats
            .sources()
            .iter()
            .filter(|(source, values)| *source == "Base" || values[i] != 0.)
            .map(|(source, values)| {
                let amount = values[i];
                let text = if *source == "Base" {
                    amount.to_string()
                } else {
                    format!("{amount:+}")
                };
                ((*source).to_owned(), text)
            })
            .collect();
        let card = super::hover_card::Breakdown::new(
            words(attribute.db_key("romance")),
            lines,
            value.to_string(),
        );
        match &effects {
            Some(effects) => card.effects(super::hover_card::CampaignEffects {
                heading: format!("IN {}", campaign.to_uppercase()),
                rows: effects
                    .at(attribute, self.attribute_mode, value)
                    .into_iter()
                    .map(|effect| super::hover_card::AttributeEffectRow {
                        icon: effect
                            .line
                            .icon
                            .as_ref()
                            .and_then(|(source, path)| self.catalog_art(*source, path)),
                        label: effect.line.label,
                        scope: effect.line.scope,
                        good: effect.good,
                    })
                    .collect(),
                description: effects
                    .description(attribute, self.attribute_mode)
                    .map(str::to_owned),
            }),
            None => card,
        }
    }

    fn base_stepper(&self, i: usize, current: Option<i64>, cx: &mut Context<Self>) -> Div {
        let value = self.attribute_value(i, current, cx);
        let step = |delta: i64, label: &'static str| {
            let next = next_base(current, delta);
            super::action_button(SharedString::from(format!("base-{i}-{delta}")), cx)
                .small()
                .w(ui_length(24.))
                .h(ui_length(24.))
                .p_0()
                .label(label)
                .disabled(next.is_none())
                .on_click(cx.listener(move |editor, _, window, cx| {
                    let Some(next) = next else { return };
                    let Some(input) = editor
                        .active_attribute_inputs()
                        .map(|inputs| inputs[i].clone())
                    else {
                        return;
                    };
                    editor.editing_attribute = None;
                    editor
                        .member_mut()
                        .attributes
                        .insert(Attribute::ALL[i], next);
                    input.update(cx, |input, cx| {
                        input.set_value(next.to_string(), window, cx)
                    });
                    editor.edited(cx);
                }))
        };
        row_ui()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .child(caption("Base"))
            .child(step(-1, "−"))
            .child(value)
            .child(step(1, "+"))
    }

    /// Closes the attribute box. With `revert` the value from before editing comes back;
    /// otherwise the typed value stays, or the old one if it isn't a valid attribute.
    fn finish_attribute_edit(
        &mut self,
        i: usize,
        revert: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing_attribute != Some(i) {
            return;
        }
        let Some(input) = self
            .active_attribute_inputs()
            .map(|inputs| inputs[i].clone())
        else {
            self.editing_attribute = None;
            return;
        };
        let parse = |value: &str| {
            value
                .parse::<u16>()
                .ok()
                .filter(|value| *value >= crate::config::MIN_ATTRIBUTE)
        };
        let value = input.read(cx).value().to_string();
        let attribute = Attribute::ALL[i];
        let original = self.attribute_edit_original.clone();
        let attributes = &mut self.member_mut().attributes;
        if revert {
            // Typing already stored each valid value, and setting the box's text sends no
            // change event, so put the original back in the character as well.
            match parse(&original) {
                Some(value) => {
                    attributes.insert(attribute, value);
                }
                None => {
                    attributes.remove(&attribute);
                }
            }
            input.update(cx, |input, cx| input.set_value(original, window, cx));
            self.editing_attribute = None;
            self.edited(cx);
            return;
        }
        if !value.is_empty() && parse(&value).is_none() {
            // Not a valid attribute: show the last valid value, which is the one stored.
            let stored = attributes
                .get(&attribute)
                .map_or_else(String::new, u16::to_string);
            input.update(cx, |input, cx| input.set_value(stored, window, cx));
        }
        self.editing_attribute = None;
        cx.notify();
    }

    /// Click the base value to type an override. Clearing it restores the class default.
    fn attribute_value(&self, i: usize, value: Option<i64>, cx: &mut Context<Self>) -> AnyElement {
        if self.editing_attribute == Some(i)
            && let Some(inputs) = self.active_attribute_inputs()
        {
            return div()
                .w(ui_length(56.))
                .flex_shrink_0()
                // Escape puts the old value back; a click anywhere else keeps the new one.
                .capture_key_down(cx.listener(
                    move |this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            cx.stop_propagation();
                            this.finish_attribute_edit(i, true, window, cx);
                        }
                    },
                ))
                .on_mouse_down_out(cx.listener(move |this, _, window, cx| {
                    this.finish_attribute_edit(i, false, window, cx);
                }))
                .child(Input::new(&inputs[i]).small())
                .into_any_element();
        }
        super::action_button(SharedString::from(format!("attribute-value-{i}")), cx)
            .small()
            .w(ui_length(40.))
            .h(ui_length(24.))
            .p_0()
            .label(value.map_or_else(|| "Auto".to_owned(), |v| v.to_string()))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                let Some(input) = this
                    .active_attribute_inputs()
                    .map(|inputs| inputs[i].clone())
                else {
                    return;
                };
                this.editing_attribute = Some(i);
                let hint = this
                    .default_attributes()
                    .map_or_else(|| "Auto".to_owned(), |defaults| defaults[i].to_string());
                this.attribute_edit_original = input.read(cx).value().to_string();
                input.update(cx, |input, cx| {
                    input.set_placeholder(hint, window, cx);
                    input.focus(window, cx);
                });
                cx.notify();
            }))
            .into_any_element()
    }

    /// The character's starting traits. Hovering one shows its details.
    fn trait_column(&self, cx: &mut Context<Self>) -> Div {
        let rolled = self
            .current_attributes()
            .is_ok_and(|stats| stats.rolled_traits);
        self.trait_list(
            &self.character().starting_traits,
            rolled,
            !self.character_read_only(),
            "sheet",
            cx,
        )
    }

    /// Traits as the character sheet lists them; hovering one shows its card. With
    /// `editable`, an Edit button opens the trait browser. `rolled` says the campaign rolls
    /// this character's traits, noted here rather than under the attributes so it doesn't
    /// add a line to the sheet.
    pub(super) fn trait_list(
        &self,
        picks: &[String],
        rolled: bool,
        editable: bool,
        scope: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let traits = self
            .character_catalog()
            .ok()
            .and_then(|catalog| catalog.traits.as_ref().ok());
        let editor = cx.weak_entity();
        // Same top padding and title height as the attributes block, so the titles line up.
        col()
            .w(px(TRAITS_WIDTH * self.text_size.factor()))
            .flex_shrink_0()
            .pt_1()
            .gap_1()
            .child(
                row_ui()
                    .h(ui_length(TITLE_HEIGHT))
                    .items_center()
                    .gap_2()
                    .child(
                        caption("TRAITS:")
                            .text_size(ui_length(super::TEXT_SMALL))
                            .text_color(rgb(PAPER)),
                    )
                    .when(editable, |title| {
                        title.child(
                            control("edit-traits", false)
                                .h(ui_length(22.))
                                .px_2()
                                .text_size(ui_length(super::TEXT_CAPTION))
                                .child("Edit")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_popup(super::Popup::Traits, window, cx)
                                })),
                        )
                    }),
            )
            .when(picks.is_empty(), |column| {
                column.child(caption(if rolled {
                    "Campaign rolls traits"
                } else {
                    "Campaign defaults"
                }))
            })
            .children(picks.iter().map(|key| {
                let item = traits.and_then(|traits| traits.iter().find(|item| &item.key == key));
                let icon =
                    item.and_then(|item| self.catalog_art(item.icon_source, item.icon.as_deref()?));
                let title = item.map_or_else(|| key.clone(), |item| item.title.clone());
                row_ui()
                    .id(SharedString::from(format!("{scope}-trait-{key}")))
                    .gap_3()
                    .items_center()
                    .child(div().size(ui_length(30.)).flex_shrink_0().child(picture(
                        icon,
                        "◇",
                        ObjectFit::Contain,
                    )))
                    .child(
                        body(title.to_uppercase())
                            .min_w_0()
                            .text_size(ui_length(super::TEXT_SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(PAPER))
                            .truncate(),
                    )
                    .when(item.is_some(), |row| {
                        row.tooltip(
                            super::hover_card::HoverCard::new(
                                editor.clone(),
                                super::hover_card::Subject::Trait(key.clone()),
                            )
                            .builder(),
                        )
                    })
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attribute_steps_respect_the_base_limits_and_require_a_known_value() {
        assert_eq!(next_base(Some(17), 1), Some(18));
        assert_eq!(next_base(Some(17), -1), Some(16));
        assert_eq!(next_base(Some(i64::from(MIN_ATTRIBUTE)), -1), None);
        assert_eq!(next_base(Some(i64::from(MAX_ATTRIBUTE)), 1), None);
        assert_eq!(next_base(None, 1), None);
    }

    #[test]
    #[ignore = "requires installed Three Kingdoms"]
    fn missing_workshop_gear_still_allows_founder_and_court_base_edits() -> Result<()> {
        let game = Game::open(&game::discover_game().context("Three Kingdoms installation")?)?;
        let catalog = CharacterCatalog::read(&game, None, &[])?;
        let stats = catalog.attributes.map_err(anyhow::Error::msg)?;
        let gear = catalog.equipment.map_err(anyhow::Error::msg)?;
        let mut officer = founder_options::new_officer(None);
        officer.subtype = "3k_general_fire".into();
        officer
            .starting_ancillaries
            .insert("weapon".into(), "3k_mtu_ancillary_weapon_hawk".into());
        for mode in crate::startpos::Mode::ALL {
            for gender in [None, Some(true)] {
                officer.attributes.clear();
                let defaults = stats.class_defaults(officer.element(), gender, true, mode)?;
                let edited = next_base(Some(defaults[1]), 1).unwrap();
                officer.attributes.insert(Attribute::Expertise, edited);
                assert!(
                    stats
                        .preview(
                            &officer,
                            gender,
                            true,
                            &officer.attributes,
                            mode,
                            &gear,
                            None,
                            false
                        )
                        .is_err()
                );
                let bases = stats.base_values(
                    officer.element(),
                    gender,
                    true,
                    &officer.attributes,
                    mode,
                )?;
                assert_eq!(bases[1], i64::from(edited));
                let saved: crate::config::Officer =
                    serde_json::from_slice(&serde_json::to_vec(&officer)?)?;
                assert_eq!(saved.attributes.get(&Attribute::Expertise), Some(&edited));
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires installed Three Kingdoms"]
    fn level_ten_learns_more_skills_than_the_start() -> Result<()> {
        let game = Game::open(&game::discover_game().context("Three Kingdoms installation")?)?;
        let catalog = CharacterCatalog::read(&game, None, &[])?;
        let stats = catalog.attributes.map_err(anyhow::Error::msg)?;
        let gear = catalog.equipment.map_err(anyhow::Error::msg)?;
        let skills = catalog.skills.map_err(anyhow::Error::msg)?;
        for (subtype, ..) in CLASSES {
            let mut officer = founder_options::new_officer(None);
            officer.subtype = (*subtype).into();
            for mode in crate::startpos::Mode::ALL {
                let preview = |max| {
                    stats.preview(
                        &officer,
                        Some(false),
                        false,
                        &officer.attributes,
                        mode,
                        &gear,
                        Some((&skills, 1)),
                        max,
                    )
                };
                let (start, top) = (preview(false)?, preview(true)?);
                let sum = |s: &StartingAttributes| s.skills.iter().sum::<f64>();
                println!("{subtype} {mode:?}: {} -> {}", sum(&start), sum(&top));
                assert!(sum(&top) > sum(&start), "{subtype} {mode:?}");
            }
        }
        Ok(())
    }
}
