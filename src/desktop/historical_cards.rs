//! Copy a historical officer's and Recruit historical officers' list: every historical
//! character as an Officer Library card, in one scrolling list. Hundreds of characters qualify, so each build is made once and kept,
//! its attributes are worked out once per loadout and level, and only cards near the
//! visible area render in full.

use std::{collections::BTreeMap, rc::Rc};

use gpui::AnyElement;
use gpui::prelude::*;
use gpui_component::{Disableable as _, Sizable as _};

use super::{
    Context, CourtView, Div, Editor, GOLD, Gender, SharedString, Stateful, body, caption, col,
    name_generator, officer_library::OfficerSort, panel, px, rgb, row_ui, ui_length,
};
use crate::{
    config::{MAX_OFFICERS, Officer, WarlordFamily},
    game::attributes::Points,
    startpos::Mode,
};

/// A card out of view that has not been measured yet.
const ESTIMATED_CARD_HEIGHT: f32 = 230.;

/// Historical officers built for the cards, with their attribute totals. Kept for one
/// campaign catalog and warlord family; another clears it.
#[derive(Default)]
pub(super) struct HistoricalCache {
    /// The builds' address and family the entries were made for.
    identity: Option<(usize, WarlordFamily)>,
    officers: BTreeMap<(String, Mode), Option<Rc<Officer>>>,
    totals: BTreeMap<(String, Mode, bool), Option<Points>>,
}

/// A list's sort, class filter and level 10 view.
#[derive(Clone, Copy, Default)]
pub(super) struct HistoricalFilters {
    pub sort: OfficerSort,
    pub class: Option<&'static str>,
    pub at_lv10: bool,
}

/// A row of the historical picker: template key, name, class, and the build source when
/// copying or where the character is when recruiting.
pub(super) type HistoricalEntry<'a> = (&'a String, &'a String, &'a str, String);

/// Gives a copy of `name`'s build a new name of the same gender, unlike any the
/// original's: the copy is a new officer, and the original keeps their place in the
/// campaign.
pub(super) fn rename_copy(officer: &mut Officer, name: &str) {
    let (family, given) = name.split_once(' ').unwrap_or((name, ""));
    officer.surname = name_generator::family_name(family).into();
    officer.forename = name_generator::given_name(
        if officer.female {
            Gender::Female
        } else {
            Gender::Male
        },
        given,
    )
    .into();
}

impl Editor {
    /// The open historical list's settings: copying's or recruiting's.
    pub(super) fn historical_filters(&self) -> HistoricalFilters {
        if self.court_view.copies_historical() {
            self.copy_filters
        } else {
            self.recruit_filters
        }
    }

    pub(super) fn historical_filters_mut(&mut self) -> &mut HistoricalFilters {
        if self.court_view.copies_historical() {
            &mut self.copy_filters
        } else {
            &mut self.recruit_filters
        }
    }

    /// Sets the open historical list's class filter; the active class again clears it.
    pub(super) fn set_historical_class(&mut self, class: Option<&'static str>) {
        let filters = self.historical_filters_mut();
        filters.class = if class.is_some() && filters.class == class {
            None
        } else {
            class
        };
    }

    /// `key`'s build in the chosen loadout, named `name`, as its card shows it.
    pub(super) fn historical_officer(&self, key: &str, name: &str) -> Option<Rc<Officer>> {
        let catalog = self.character_catalog().ok()?;
        let builds = catalog.historical.as_ref().ok()?;
        let family = self.config.character_family();
        let mode = self.attribute_mode;
        let mut cache = self.historical_cache.borrow_mut();
        let identity = Some((std::ptr::from_ref(builds) as usize, family));
        if cache.identity != identity {
            *cache = HistoricalCache {
                identity,
                ..HistoricalCache::default()
            };
        }
        cache
            .officers
            .entry((key.to_owned(), mode))
            .or_insert_with(|| {
                let (mut officer, _) = builds
                    .officer(
                        key,
                        mode,
                        catalog.attributes.as_ref().ok()?,
                        catalog.equipment.as_ref().ok()?,
                        catalog.traits.as_ref().ok()?,
                        family,
                    )
                    .ok()?;
                // The card shows the character as the campaign names them.
                let (family, given) = name.split_once(' ').unwrap_or((name, ""));
                officer.surname = family.into();
                officer.forename = given.into();
                Some(Rc::new(officer))
            })
            .clone()
    }

    /// The attribute totals `key`'s card shows, at level 10 when `at_lv10`.
    pub(super) fn historical_totals(&self, key: &str, name: &str, at_lv10: bool) -> Option<Points> {
        let officer = self.historical_officer(key, name)?;
        let slot = (key.to_owned(), self.attribute_mode, at_lv10);
        if let Some(totals) = self.historical_cache.borrow().totals.get(&slot) {
            return *totals;
        }
        let totals = self
            .officer_attributes(&officer, false, at_lv10)
            .ok()
            .map(|preview| preview.total);
        self.historical_cache
            .borrow_mut()
            .totals
            .insert(slot, totals);
        totals
    }

    /// Every entry as an Officer Library card. Cards away from the visible area stand in as
    /// empty panels of their measured height.
    pub(super) fn historical_card_list(
        &self,
        entries: &[HistoricalEntry<'_>],
        cx: &mut Context<Self>,
    ) -> Div {
        let keys: Vec<String> = entries.iter().map(|(key, ..)| (*key).clone()).collect();
        col()
            .gap_2()
            .children(
                entries
                    .iter()
                    .enumerate()
                    .map(|(index, (key, name, class, status))| {
                        if !self.historical_cards.shows(index) {
                            return self.historical_placeholder(key);
                        }
                        let buttons = vec![self.historical_action(key, name, cx)];
                        match self.historical_officer(key, name) {
                            Some(officer) => {
                                let mut shown = (*officer).clone();
                                shown.title.clone_from(status);
                                // Clicking the card opens the character, read-only.
                                let preview = Rc::clone(&officer);
                                self.roster_card(
                                    &format!("historical-{key}"),
                                    &shown,
                                    None,
                                    buttons,
                                    self.historical_filters().at_lv10,
                                    cx,
                                )
                                .cursor_pointer()
                                .hover(|card| card.border_color(rgb(GOLD)))
                                .on_click(cx.listener(
                                    move |s, _, window, cx| {
                                        s.preview_historical_officer(
                                            (*preview).clone(),
                                            window,
                                            cx,
                                        );
                                    },
                                ))
                            }
                            // A character the campaign has no build for.
                            None => panel()
                                .id(SharedString::from(format!("historical-{key}-card")))
                                .child(
                                    row_ui()
                                        .gap_3()
                                        .items_center()
                                        .child(
                                            col()
                                                .flex_1()
                                                .min_w_0()
                                                .child(caption((*name).clone()))
                                                .child(body(format!("{class} · {status}"))),
                                        )
                                        .child(col().w(ui_length(116.)).children(buttons)),
                                ),
                        }
                    }),
            )
            .on_children_prepainted(self.historical_cards.track(
                keys,
                |editor| &mut editor.historical_cards,
                cx,
            ))
            .when(entries.is_empty(), |list| {
                list.child(body("No matching historical characters."))
            })
    }

    /// The card's action: copy the build, or recruit the character to the court or remove
    /// them from it.
    fn historical_action(&self, key: &str, name: &str, cx: &mut Context<Self>) -> AnyElement {
        let (template, name) = (key.to_owned(), name.to_owned());
        let button = super::action_button(SharedString::from(format!("recruit-{key}")), cx)
            .small()
            .compact()
            .tooltip(key.to_owned());
        if self.court_view.copies_historical() {
            let for_founder = matches!(self.court_view, CourtView::CopyFounder(_));
            return button
                .label(if for_founder {
                    "Preview as founder"
                } else {
                    "Use as template"
                })
                .on_click(cx.listener(move |s, _, window, cx| {
                    cx.stop_propagation();
                    s.copy_historical_officer(&template, &name, window, cx);
                }))
                .into_any_element();
        }
        let selected = self.config.historical_officers.contains(key);
        button
            .label(if selected { "Remove" } else { "Recruit" })
            .disabled(!selected && self.config.officer_count() >= MAX_OFFICERS)
            .on_click(cx.listener(move |s, _, _, cx| {
                cx.stop_propagation();
                if selected {
                    s.remove_historical_officer(&template);
                } else if s.config.officer_count() < MAX_OFFICERS {
                    s.config.historical_officers.insert(template.clone());
                }
                s.edited(cx);
            }))
            .into_any_element()
    }

    fn historical_placeholder(&self, key: &str) -> Stateful<Div> {
        let placeholder = panel()
            .id(SharedString::from(format!("historical-{key}-card")))
            .p_0()
            .flex_shrink_0();
        match self.historical_cards.height(key) {
            Some(height) => placeholder.h(px(height)),
            None => placeholder.h(ui_length(ESTIMATED_CARD_HEIGHT)),
        }
    }
}
