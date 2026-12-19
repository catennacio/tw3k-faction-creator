//! The Military popup: up to six units an officer brings when appointed to lead an army,
//! chosen from the selected campaign's land units.

use std::collections::BTreeSet;

use gpui::{
    AnyElement, Context, Div, ObjectFit, SharedString, Stateful, Window, div, prelude::*, px, rgb,
};
use gpui_component::{
    Disableable, Selectable, Sizable,
    button::{Button, ButtonVariants as _},
};

use super::{
    Catalog, Editor, GOLD, JADE, LINE, MUTED, PAPER, body, caption, catalog::filter_menu, col,
    control, matches_text, notice, picture, row_ui, ui_length, unit_tooltip::UnitTooltip,
};
use crate::{
    config::CLASSES,
    game::units::{ELEMENTS, RETINUE_SLOTS, Unit, UnitCatalog, caste_label},
};

const CASTES: [&str; 5] = [
    "melee_infantry",
    "missile_infantry",
    "melee_cavalry",
    "missile_cavalry",
    "warmachine",
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ElementFilter {
    #[default]
    All,
    Current,
    Only(&'static str),
    None,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum UnitSort {
    #[default]
    Name,
    TierHigh,
    TierLow,
    CostHigh,
    CostLow,
    Upkeep,
    /// Highest first; units without the stat follow.
    Stat(UnitStat),
}

/// Battle stats the Military popup can sort by.
#[derive(Clone, Copy, PartialEq, Eq)]
enum UnitStat {
    /// Melee attacks a second, from the weapon's attack interval.
    MeleeRate,
    MeleeDefence,
    Charge,
    Morale,
    /// A stat from the unit tooltip, by the game's name.
    Tooltip(&'static str),
}

impl UnitStat {
    fn value(self, unit: &Unit) -> Option<f64> {
        match self {
            UnitStat::MeleeRate => unit.melee_interval.map(|interval| 1. / interval),
            UnitStat::MeleeDefence => Some(unit.melee_defence as f64),
            UnitStat::Charge => Some(unit.charge as f64),
            UnitStat::Morale => Some(unit.morale as f64),
            UnitStat::Tooltip(name) => unit.stat(name),
        }
    }
}

/// In the order the unit tooltip lists the stats, named as the game names them.
const STAT_SORTS: [(UnitStat, &str); 20] = [
    (UnitStat::Morale, "Highest morale"),
    (UnitStat::Tooltip("stat_unit_health"), "Most hit points"),
    (UnitStat::Charge, "Highest melee charge bonus"),
    (UnitStat::MeleeRate, "Fastest melee attack rate"),
    (
        UnitStat::Tooltip("stat_melee_damage_base"),
        "Highest melee damage - base",
    ),
    (
        UnitStat::Tooltip("stat_melee_damage_ap"),
        "Highest melee damage - armour-piercing",
    ),
    (
        UnitStat::Tooltip("stat_bonus_vs_infantry"),
        "Highest bonus vs. infantry",
    ),
    (
        UnitStat::Tooltip("stat_bonus_vs_cavalry"),
        "Highest bonus vs. cavalry",
    ),
    (UnitStat::MeleeDefence, "Highest melee evasion - base"),
    (
        UnitStat::Tooltip("stat_shield_defence"),
        "Highest melee evasion - shield",
    ),
    (UnitStat::Tooltip("stat_armour_base"), "Highest armour"),
    (
        UnitStat::Tooltip("stat_shield_armour"),
        "Highest shield armour",
    ),
    (
        UnitStat::Tooltip("stat_missile_block_chance"),
        "Highest ranged block chance",
    ),
    (
        UnitStat::Tooltip("scalar_missile_damage_base"),
        "Highest ranged damage - base",
    ),
    (
        UnitStat::Tooltip("scalar_missile_damage_ap"),
        "Highest ranged damage - armour-piercing",
    ),
    (
        UnitStat::Tooltip("scalar_missile_explosion_damage_base"),
        "Highest ranged explosion - base",
    ),
    (
        UnitStat::Tooltip("scalar_missile_explosion_damage_ap"),
        "Highest ranged explosion - armour-piercing",
    ),
    (UnitStat::Tooltip("scalar_missile_range"), "Longest range"),
    (UnitStat::Tooltip("stat_ammo"), "Most ammunition"),
    (UnitStat::Tooltip("scalar_speed"), "Fastest"),
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct UnitFilters {
    /// The unit type, and within it, when the type holds several classes, one class by
    /// its name's hash.
    caste: Option<(&'static str, Option<u64>)>,
    element: ElementFilter,
    tier: Option<i64>,
    sort: UnitSort,
}

impl UnitFilters {
    fn matches(&self, unit: &Unit, element: &str) -> bool {
        let element_matches = match self.element {
            ElementFilter::All => true,
            ElementFilter::Current => unit.element == Some(element),
            ElementFilter::Only(wanted) => unit.element == Some(wanted),
            ElementFilter::None => unit.element.is_none(),
        };
        element_matches
            && self.caste.is_none_or(|(caste, class)| {
                unit.caste == caste
                    && class.is_none_or(|class| class_hash(&unit_class(unit)) == class)
            })
            && self.tier.is_none_or(|tier| unit.tier == tier)
    }
}

fn element_name(element: &str) -> &'static str {
    CLASSES
        .iter()
        .find(|class| class.0.trim_start_matches("3k_general_") == element)
        .map_or("", |class| class.1)
}

pub(super) fn element_tone(element: Option<&str>) -> u32 {
    element
        .and_then(|element| {
            CLASSES
                .iter()
                .find(|class| class.0.trim_start_matches("3k_general_") == element)
        })
        .map_or(MUTED, |class| class.3)
}

impl Editor {
    pub(super) fn unit_catalog(&self) -> Result<&UnitCatalog, &str> {
        self.character_catalog()?
            .units
            .as_ref()
            .map_err(String::as_str)
    }

    /// The Military tab on the character sheet: the retinue's six unit slots, or the
    /// class's default retinue when none is chosen. Clicking a slot opens the Military
    /// popup.
    pub(super) fn retinue_overview(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let chosen = &self.character().retinue;
        let catalog = self.unit_catalog().ok();
        let default = chosen.is_empty();
        let retinue: &[String] = if default {
            catalog.map_or(&[], |catalog| {
                catalog.default_retinue(self.character().element(), self.attribute_mode)
            })
        } else {
            chosen
        };
        let factor = self.text_size.factor();
        let gap = 8. * factor;
        let slot_width =
            ((width - gap * (RETINUE_SLOTS - 1) as f32) / RETINUE_SLOTS as f32).max(46. * factor);
        let read_only = self.character_read_only();
        // The view-only sheet shows only the units; empty slots are an invitation to edit.
        let shown = if read_only {
            retinue.len().min(RETINUE_SLOTS)
        } else {
            RETINUE_SLOTS
        };
        let slots = (0..shown).map(|slot| {
            let key = retinue.get(slot);
            let unit = key.and_then(|key| catalog.and_then(|catalog| catalog.get(key)));
            let art = unit.and_then(|unit| {
                unit.card
                    .as_ref()
                    .and_then(|card| self.catalog_art(unit.card_source, card))
                    .map(|art| format!("{art}{}", super::CARD_SUFFIX))
            });
            let label: SharedString = match (key, unit) {
                (_, Some(unit)) => unit.title.clone().into(),
                (Some(key), None) => key.clone().into(),
                (None, _) => "Empty".into(),
            };
            let tooltip = unit.map(|unit| UnitTooltip::new(cx.weak_entity(), unit.key.clone()));
            col()
                .id(("sheet-retinue-slot", slot))
                .when_some(tooltip, |card, tooltip| card.tooltip(tooltip.builder()))
                .w(px(slot_width))
                .flex_shrink_0()
                .gap_1()
                .items_center()
                .p_1()
                .rounded(px(5.))
                .border_1()
                // Default units keep a plain border; chosen ones are gold.
                .border_color(rgb(if key.is_some() && !default {
                    super::SELECTED_LINE
                } else {
                    LINE
                }))
                .when(!read_only, |card| {
                    card.cursor_pointer()
                        .hover(|style| style.border_color(rgb(GOLD)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_popup(super::Popup::Military, window, cx)
                        }))
                })
                .child(
                    div()
                        .w_full()
                        .h(px((slot_width - 10.) / super::CARD_ASPECT))
                        .overflow_hidden()
                        .child(picture(
                            art,
                            if key.is_some() { "⚔" } else { "+" },
                            ObjectFit::Contain,
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_size(ui_length(super::TEXT_CAPTION))
                        // Room for two lines on every card, so long names don't make
                        // their card taller.
                        .line_height(ui_length(14.))
                        .h(ui_length(28.))
                        .line_clamp(2)
                        .text_color(rgb(if unit.is_some() {
                            PAPER
                        } else if key.is_some() {
                            super::CINNABAR
                        } else {
                            MUTED
                        }))
                        .child(label),
                )
        });
        col()
            .w(px(width))
            .flex_shrink_0()
            .gap_2()
            .child(caption(if default {
                format!(
                    "Class default retinue · {} of {RETINUE_SLOTS} units · Edit to choose your own",
                    retinue.len()
                )
            } else {
                format!("Retinue · {} of {RETINUE_SLOTS} units", retinue.len())
            }))
            .child(
                row_ui()
                    .flex_wrap()
                    .gap(px(gap))
                    .items_start()
                    .children(slots),
            )
    }

    pub(super) fn military_picker(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.library.is_none() {
            return self.game_notice(cx);
        }
        let catalog = match self.unit_catalog() {
            Ok(catalog) => catalog,
            Err(error) => return notice(error.to_owned(), GOLD).into_any_element(),
        };
        let query = self.query(cx);
        let element = self.character().element();
        let filters = self.unit_filters;
        let mut entries: Vec<&Unit> = catalog
            .units
            .values()
            .filter(|unit| {
                filters.matches(unit, element)
                    && matches_text(
                        &query,
                        &[
                            &unit.title,
                            &unit.key,
                            &unit.class,
                            unit.caste_label(),
                            unit.element.map_or("", element_name),
                            &unit.description,
                        ],
                    )
            })
            .collect();
        entries.sort_by(|a, b| {
            let order = match filters.sort {
                UnitSort::Name => std::cmp::Ordering::Equal,
                UnitSort::TierHigh => b.tier.cmp(&a.tier),
                UnitSort::TierLow => a.tier.cmp(&b.tier),
                UnitSort::CostHigh => b.cost.cmp(&a.cost),
                UnitSort::CostLow => a.cost.cmp(&b.cost),
                UnitSort::Upkeep => a.upkeep.cmp(&b.upkeep),
                UnitSort::Stat(stat) => match (stat.value(a), stat.value(b)) {
                    (Some(a), Some(b)) => b.total_cmp(&a),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                },
            };
            order.then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        // The side panel takes about a third of the width, as in the Skill picker.
        let columns = self.choice_columns(window);
        let candidate = self
            .unit_candidate
            .as_deref()
            .and_then(|key| catalog.get(key));
        let results = col()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .gap_1()
            .child(self.search_box())
            .child(self.unit_filter_bar(catalog, cx))
            .child(
                self.catalog_results(
                    Catalog::Units,
                    col()
                        .gap_2()
                        .when(columns > 1, |grid| {
                            grid.grid().grid_cols(columns).items_start()
                        })
                        .children(entries.iter().map(|unit| self.unit_card(unit, cx)))
                        .when(entries.is_empty(), |list| {
                            list.child(notice("No units match the current filters.", MUTED))
                        }),
                ),
            );
        let (retinue, retinue_detail) = self.retinue_bar(catalog, cx);
        // As in the Skill picker: the retinue on top, like the tree, and the clicked unit
        // below it, like the selected skill.
        let side = col()
            .gap_3()
            .child(retinue)
            .child(self.unit_preview(candidate, cx));
        self.catalog_column()
            .gap_2()
            .child(
                row_ui().flex_1().min_h_0().gap_2().child(results).child(
                    super::skill_editor::selection_panel(
                        "military-side",
                        "RETINUE",
                        Some(retinue_detail),
                        side,
                    )
                    .when(!self.character().retinue.is_empty(), |panel| {
                        panel.action(
                            control("clear-retinue", false)
                                .h(ui_length(24.))
                                .px_2()
                                .flex_shrink_0()
                                .text_size(ui_length(super::TEXT_CAPTION))
                                .child("Use class default")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.character_mut().retinue.clear();
                                    this.retinue_gaps.clear();
                                    this.edited(cx);
                                })),
                        )
                    })
                    .build(),
                ),
            )
            .into_any_element()
    }

    /// The unit clicked in the list, boxed as its tooltip shows it under its type, class and
    /// tier, with the button that adds it to the retinue above the box.
    fn unit_preview(&self, unit: Option<&Unit>, cx: &mut Context<Self>) -> Div {
        let frame = col().min_w_0().gap_2();
        let Some(unit) = unit else {
            return frame.child(body(
                "Click a unit in the list to see it here. Hover a unit for its full stats.",
            ));
        };
        let retinue = &self.character().retinue;
        let chosen = retinue.iter().filter(|key| **key == unit.key).count();
        let full = retinue.len() >= RETINUE_SLOTS;
        let key = unit.key.clone();
        let tone = element_tone(unit.element);
        frame
            .child(
                row_ui()
                    .gap_3()
                    .items_center()
                    .flex_wrap()
                    .child(
                        Button::new("add-unit-to-retinue")
                            .primary()
                            .small()
                            .disabled(full)
                            .label(if full {
                                "Retinue full"
                            } else {
                                "Add to retinue"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                // Into the first empty slot.
                                if let Some(slot) =
                                    this.retinue_slots().iter().position(Option::is_none)
                                {
                                    this.fill_retinue_slot(slot, key.clone(), cx);
                                }
                            })),
                    )
                    .when(chosen > 0, |row| {
                        row.child(caption(format!("In retinue × {chosen}")).text_color(rgb(JADE)))
                    }),
            )
            // Boxed as the Skill picker boxes the selected skill.
            .child(super::unit_tooltip::unit_details(
                self,
                unit,
                super::hover_card::frame().w_full().gap_3().child(
                    row_ui()
                        .gap_2()
                        .flex_wrap()
                        .child(caption(unit.caste_label()))
                        .when(!unit.class.is_empty(), |line| {
                            line.child(caption(unit.class.clone()))
                        })
                        .when_some(unit.element, |line, element| {
                            line.child(caption(element_name(element)).text_color(rgb(tone)))
                        })
                        .child(caption(format!("Tier {}", unit.tier))),
                ),
            ))
    }

    /// The chosen retinue as the popup lays it out: the units in order, skipping the slots
    /// left empty by removing a unit.
    fn retinue_slots(&self) -> Vec<Option<String>> {
        let mut units = self.character().retinue.iter();
        (0..RETINUE_SLOTS)
            .map(|slot| {
                if self.retinue_gaps.contains(&slot) {
                    None
                } else {
                    units.next().cloned()
                }
            })
            .collect()
    }

    /// Saves `slots` as the retinue, remembering the empty slots between units.
    fn set_retinue_slots(&mut self, slots: Vec<Option<String>>, cx: &mut Context<Self>) {
        let last = slots.iter().rposition(Option::is_some).unwrap_or(0);
        self.retinue_gaps = (0..last).filter(|slot| slots[*slot].is_none()).collect();
        self.character_mut().retinue = slots.into_iter().flatten().collect();
        self.edited(cx);
    }

    /// Puts the unit with `key` into the empty retinue slot `slot`. With no units chosen,
    /// the unit replaces the class default retinue.
    fn fill_retinue_slot(&mut self, slot: usize, key: String, cx: &mut Context<Self>) {
        let mut slots = self.retinue_slots();
        if slots[slot].is_none() {
            slots[slot] = Some(key);
            self.set_retinue_slots(slots, cx);
        }
    }

    fn empty_retinue_slot(&mut self, slot: usize, cx: &mut Context<Self>) {
        let mut slots = self.retinue_slots();
        slots[slot] = None;
        self.set_retinue_slots(slots, cx);
    }

    /// The chosen units in slot order, each removable, in a grid of three columns filled
    /// top to bottom, and the line under the panel's heading. With none chosen, the class's
    /// default retinue, which the first added unit replaces.
    fn retinue_bar(&self, catalog: &UnitCatalog, cx: &mut Context<Self>) -> (Div, String) {
        let chosen = &self.character().retinue;
        let default = chosen.is_empty();
        let retinue: &[String] = if default {
            catalog.default_retinue(self.character().element(), self.attribute_mode)
        } else {
            chosen
        };
        let laid_out = self.retinue_slots();
        let addable = self
            .unit_candidate
            .clone()
            .filter(|key| catalog.get(key).is_some());
        let slot = |slot: usize| {
            let unit_key = if default {
                retinue.get(slot)
            } else {
                laid_out[slot].as_ref()
            };
            let unit = unit_key.and_then(|key| catalog.get(key));
            let card = unit.and_then(|unit| {
                unit.card
                    .as_ref()
                    .and_then(|card| self.catalog_art(unit.card_source, card))
                    .map(|art| format!("{art}{}", super::CARD_SUFFIX))
            });
            let label: SharedString = match (unit_key, unit) {
                (_, Some(unit)) => unit.title.clone().into(),
                (Some(key), None) => format!("{key} (not in this campaign)").into(),
                (None, None) => "Empty".into(),
            };
            let tooltip = unit.map(|unit| UnitTooltip::new(cx.weak_entity(), unit.key.clone()));
            let inspected =
                unit.is_some_and(|unit| self.unit_candidate.as_ref() == Some(&unit.key));
            col()
                .id(("retinue-slot", slot))
                .when_some(tooltip, |card, tooltip| card.tooltip(tooltip.builder()))
                // Clicking a unit shows it in the box below, as clicking its card does.
                .when_some(unit.map(|unit| unit.key.clone()), |card, key| {
                    card.cursor_pointer()
                        .hover(|style| style.border_color(rgb(GOLD)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.unit_candidate = Some(key.clone());
                            cx.notify();
                        }))
                })
                // Clicking an empty slot adds the unit shown in the box below.
                .when_some(
                    addable.clone().filter(|_| unit_key.is_none()),
                    |card, key| {
                        card.cursor_pointer()
                            .hover(|style| style.border_color(rgb(GOLD)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.fill_retinue_slot(slot, key.clone(), cx);
                            }))
                    },
                )
                .relative()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .gap_1()
                .items_center()
                .p_1()
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(if inspected {
                    GOLD
                } else if unit_key.is_some() && !default {
                    super::SELECTED_LINE
                } else {
                    LINE
                }))
                .child(
                    div()
                        .w(ui_length(60.))
                        .h(ui_length(60. / super::CARD_ASPECT))
                        .overflow_hidden()
                        .child(picture(card, "+", ObjectFit::Contain)),
                )
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_size(ui_length(super::TEXT_CAPTION))
                        .line_height(ui_length(14.))
                        .h(ui_length(28.))
                        .line_clamp(2)
                        .text_color(rgb(if unit.is_some() {
                            PAPER
                        } else if unit_key.is_some() {
                            super::CINNABAR
                        } else {
                            MUTED
                        }))
                        .child(label),
                )
                // Chosen units have a × at the top right that removes them.
                .when(unit_key.is_some() && !default, |card| {
                    card.child(
                        div()
                            .id(("remove-retinue-unit", slot))
                            .absolute()
                            .top(px(0.))
                            .right(px(2.))
                            .px_1()
                            // An icon glyph, not text, so it sits outside the text scale.
                            .text_size(ui_length(18.))
                            .line_height(ui_length(20.))
                            .text_color(rgb(MUTED))
                            .cursor_pointer()
                            .hover(|cross| cross.text_color(rgb(super::CINNABAR)))
                            .child("×")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.empty_retinue_slot(slot, cx);
                            })),
                    )
                })
        };
        let detail = if default {
            format!("Class default · {} of {RETINUE_SLOTS} units", retinue.len())
        } else {
            format!("{} of {RETINUE_SLOTS} units", retinue.len())
        };
        // Slots 1 and 2 in the first column, 3 and 4 in the second, 5 and 6 in the third.
        let grid = row_ui()
            .gap_2()
            .items_start()
            .children((0..RETINUE_SLOTS.div_ceil(2)).map(|column| {
                col()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .children((column * 2..(column * 2 + 2).min(RETINUE_SLOTS)).map(slot))
            }));
        let contents = col()
            .gap_2()
            .when(default && !retinue.is_empty(), |list| {
                list.child(caption("Adding a unit replaces the default retinue."))
            })
            .child(grid);
        (contents, detail)
    }

    fn unit_filter_bar(&self, catalog: &UnitCatalog, cx: &mut Context<Self>) -> Div {
        let filters = self.unit_filters;
        // Each type, then its classes when it holds more than one, such as Melee Cavalry
        // and Shock Cavalry among melee cavalry.
        let mut castes = vec![(None, "All types".to_owned())];
        for caste in CASTES {
            // A few mod units give a class that names another type, such as melee
            // cavalry marked Melee Infantry; those stay under their type only.
            let classes: BTreeSet<String> = catalog
                .units
                .values()
                .filter(|unit| unit.caste == caste)
                .map(unit_class)
                .filter(|class| {
                    CASTES.iter().all(|other| {
                        *other == caste || !caste_label(other).eq_ignore_ascii_case(class)
                    })
                })
                .collect();
            if classes.len() > 1 {
                // "All melee cavalry", so it doesn't read like its Melee Cavalry class.
                castes.push((
                    Some((caste, None)),
                    format!("All {}", caste_label(caste).to_lowercase()),
                ));
                castes.extend(
                    classes
                        .into_iter()
                        .map(|class| (Some((caste, Some(class_hash(&class)))), class)),
                );
            } else {
                castes.push((Some((caste, None)), caste_label(caste).to_owned()));
            }
        }
        let mut elements = vec![
            (ElementFilter::All, "All elements"),
            (ElementFilter::Current, "This character's element"),
        ];
        elements
            .extend(ELEMENTS.map(|element| (ElementFilter::Only(element), element_name(element))));
        elements.push((ElementFilter::None, "No element"));
        let mut tiers: BTreeSet<i64> = catalog.units.values().map(|unit| unit.tier).collect();
        tiers.extend(filters.tier);
        let mut tier_choices = vec![(None, "All tiers".to_owned())];
        tier_choices.extend(
            tiers
                .into_iter()
                .map(|tier| (Some(tier), format!("Tier {tier}"))),
        );
        row_ui()
            .gap_3()
            .items_end()
            .flex_wrap()
            .child(filter_menu(
                "Type",
                castes,
                filters.caste,
                |this, v| this.unit_filters.caste = v,
                cx,
            ))
            .child(filter_menu(
                "Element",
                elements,
                filters.element,
                |this, v| this.unit_filters.element = v,
                cx,
            ))
            .child(filter_menu(
                "Tier",
                tier_choices,
                filters.tier,
                |this, v| this.unit_filters.tier = v,
                cx,
            ))
            .child(filter_menu(
                "Sort by",
                [
                    (UnitSort::Name, "Name"),
                    (UnitSort::TierHigh, "Highest tier"),
                    (UnitSort::TierLow, "Lowest tier"),
                    (UnitSort::CostHigh, "Highest cost"),
                    (UnitSort::CostLow, "Lowest cost"),
                    (UnitSort::Upkeep, "Lowest upkeep"),
                ]
                .into_iter()
                .chain(STAT_SORTS.map(|(stat, label)| (UnitSort::Stat(stat), label)))
                .collect(),
                filters.sort,
                |this, v| this.unit_filters.sort = v,
                cx,
            ))
    }

    /// Compact unit summary, the size of a career card. Hovering shows the full unit;
    /// clicking shows it above the list, where it can be added to the retinue.
    fn unit_card(&self, unit: &Unit, cx: &mut Context<Self>) -> Stateful<Div> {
        let chosen = self
            .character()
            .retinue
            .iter()
            .filter(|key| **key == unit.key)
            .count();
        let inspected = self.unit_candidate.as_deref() == Some(unit.key.as_str());
        let card = unit
            .card
            .as_ref()
            .and_then(|card| self.catalog_art(unit.card_source, card))
            .map(|art| format!("{art}{}", super::CARD_SUFFIX));
        let key = unit.key.clone();
        let tone = unit.element.map(|element| element_tone(Some(element)));
        let lead = if chosen > 0 {
            format!("In retinue × {chosen} · ")
        } else {
            String::new()
        };
        let tags = match unit.element {
            Some(element) => format!("{} · Tier {}", element_name(element), unit.tier),
            None => format!("Tier {}", unit.tier),
        };
        let button = Button::new(SharedString::from(format!("unit-{}", unit.key)))
            .outline()
            .w_full()
            .h(ui_length(72.))
            .justify_start()
            .px_2()
            .overflow_hidden()
            .selected(inspected)
            .child(
                row_ui()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .w(ui_length(56. * super::CARD_ASPECT))
                            .h(ui_length(56.))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .child(picture(card, "⚔", ObjectFit::Contain)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .items_start()
                            .child(
                                body(unit.title.clone())
                                    .w_full()
                                    .truncate()
                                    .text_color(rgb(PAPER)),
                            )
                            .child(
                                row_ui()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1()
                                    .when(chosen > 0, |line| {
                                        line.child(
                                            caption(lead).flex_shrink_0().text_color(rgb(JADE)),
                                        )
                                    })
                                    .when_some(tone, |line, tone| line.child(super::dot(tone, 7.)))
                                    .child(caption(tags).flex_1().min_w_0().truncate()),
                            )
                            .child(
                                caption(format!(
                                    "{} · Cost {} · Upkeep {}",
                                    unit_class(unit),
                                    unit.cost,
                                    unit.upkeep
                                ))
                                .w_full()
                                .truncate(),
                            ),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.unit_candidate = Some(key.clone());
                cx.notify();
            }));
        div()
            .id(SharedString::from(format!("unit-hover-{}", unit.key)))
            .w_full()
            .min_w_0()
            .child(button)
            .tooltip(UnitTooltip::new(cx.weak_entity(), unit.key.clone()).builder())
    }
}

fn class_hash(class: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    class.hash(&mut hasher);
    hasher.finish()
}

/// The unit's class, or its type when the campaign gives none.
fn unit_class(unit: &Unit) -> String {
    if unit.class.is_empty() {
        unit.caste_label().to_owned()
    } else {
        unit.class.clone()
    }
}
