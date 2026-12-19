use super::catalog::{Choice, choose, filter_menu};
use super::historical_cards::HistoricalEntry;
use super::officer_card::CardOpens;
use super::officer_library::SortKey;
use super::ui_length;
use super::{
    Attribute, Button, CINNABAR, CLASSES, Career, Catalog, CharacterTab, Context, Div, Editor,
    Entity, GOLD, Gender, Input, InputEvent, InputState, PAPER, SharedString, Stateful, Window,
    body, caption, col, control, name_generator, notice, panel, px, rgb, row_ui,
};
use super::{CourtView, Page};
use crate::game::career_search::{self, CareerMatch, Direction, Scope, Sort};
use crate::{
    config::{
        DEFAULT_OFFICER_AGE, MAX_ATTRIBUTE, MAX_FOUNDER_AGE, MAX_FOUNDER_TITLE, MAX_OFFICERS,
        MIN_ATTRIBUTE, MIN_FOUNDER_AGE, Officer, Seat,
    },
    portraits::words,
    startpos::Mode,
};
use gpui::prelude::*;
use gpui_component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_component::{Disableable, Selectable, Sizable, button::ButtonVariants};

/// A new custom officer with a random name and default build, as the library's Create new
/// officer starts them.
pub(super) fn new_officer(library_id: Option<uuid::Uuid>) -> Officer {
    Officer {
        starting_rank: None,
        voice: None,
        surname: name_generator::family_name("").into(),
        forename: name_generator::given_name(Gender::Male, "").into(),
        title: String::new(),
        female: false,
        age: Some(DEFAULT_OFFICER_AGE),
        attributes: Default::default(),
        legendary: false,
        character: crate::config::CharacterBuild {
            library_id,
            ..Default::default()
        },
    }
}

/// The officer on the character screen, founder or court alike, with the text boxes of
/// their personal details.
pub(super) struct OfficerEditor {
    pub(super) seat: Seat,
    pub(super) tab: CharacterTab,
    pub(super) names: [Entity<InputState>; 2],
    title: Entity<InputState>,
    age: Entity<InputState>,
    attributes: [Entity<InputState>; 5],
    _subscriptions: Vec<gpui::Subscription>,
}
impl Editor {
    pub(super) fn attribute_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
        subscriptions: &mut Vec<gpui::Subscription>,
        seat: Seat,
        officer: &Officer,
    ) -> [Entity<InputState>; 5] {
        Attribute::ALL.map(|attribute| {
            let value = officer
                .attributes
                .get(&attribute)
                .map_or_else(String::new, u16::to_string);
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(value)
                    .placeholder("Auto")
                    .validate(|value, _| {
                        value.is_empty()
                            || value.bytes().all(|byte| byte.is_ascii_digit())
                                && value
                                    .parse::<u16>()
                                    .is_ok_and(|value| value <= MAX_ATTRIBUTE)
                    })
            });
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |editor, input, event: &InputEvent, window, cx| {
                    if !editor.editing(seat) {
                        return;
                    }
                    let attributes = &mut editor.config.member_mut(seat).attributes;
                    let value = input.read(cx).value();
                    let parsed = value
                        .parse::<u16>()
                        .ok()
                        .filter(|value| *value >= MIN_ATTRIBUTE);
                    match event {
                        InputEvent::Change if value.is_empty() => {
                            attributes.remove(&attribute);
                            editor.edited(cx);
                        }
                        InputEvent::Change if parsed.is_some() => {
                            attributes.insert(attribute, parsed.unwrap());
                            editor.edited(cx);
                        }
                        InputEvent::Blur | InputEvent::PressEnter { .. }
                            if !value.is_empty() && parsed.is_none() =>
                        {
                            let previous = attributes
                                .get(&attribute)
                                .map_or_else(String::new, u16::to_string);
                            input.update(cx, |input, cx| input.set_value(previous, window, cx));
                        }
                        _ => {}
                    }
                    // Leaving a header value field returns it to showing the total.
                    if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
                        && editor
                            .editing_attribute
                            .is_some_and(|i| Attribute::ALL[i] == attribute)
                    {
                        editor.editing_attribute = None;
                        cx.notify();
                    }
                },
            ));
            input
        })
    }

    /// Whether the character screen shows the officer in `seat`.
    pub(super) fn editing(&self, seat: Seat) -> bool {
        self.officer_editor
            .as_ref()
            .is_some_and(|editor| editor.seat == seat)
    }

    /// The base attribute fields of the character being edited.
    pub(super) fn active_attribute_inputs(&self) -> Option<&[Entity<InputState>; 5]> {
        self.officer_editor
            .as_ref()
            .map(|editor| &editor.attributes)
    }

    /// Class default base attributes for the character being edited.
    pub(super) fn default_attributes(&self) -> Option<[i64; 5]> {
        let officer = self.member();
        let gender = (self.seat() != Seat::Founder).then_some(officer.female);
        let legendary = officer.legendary;
        self.character_catalog()
            .ok()?
            .attributes
            .as_ref()
            .ok()?
            .class_defaults(
                self.character().element(),
                gender,
                legendary,
                self.attribute_mode,
            )
            .ok()
    }

    pub(super) fn available_careers(&self) -> Option<&Result<Vec<Career>, String>> {
        self.careers_for(super::Campaign::of(&self.config))
    }

    pub(super) fn career_picker(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let selected = self.character().starting_career.as_deref();
        let careers = match self.available_careers() {
            Some(Ok(items)) => items,
            Some(Err(error)) => return notice(error.clone(), CINNABAR).into_any_element(),
            None => {
                return body("Waiting for the selected campaign’s character data.")
                    .into_any_element();
            }
        };
        let chosen = selected.and_then(|key| careers.iter().find(|career| career.key == key));
        let (current, tone) = match (chosen, selected) {
            (Some(career), _) => (career.title.as_str(), GOLD),
            (_, Some(_)) => ("Unavailable in this campaign", CINNABAR),
            (_, None) => ("Class default", PAPER),
        };
        let query = self.query(cx);
        let editor = cx.weak_entity();
        let effect_picker = window.use_keyed_state(
            ("career-effect", careers.as_ptr() as usize),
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
                SelectState::new(
                    SearchableVec::new(career_search::topics(careers)),
                    None,
                    window,
                    cx,
                )
                .searchable(true)
            },
        );
        let topic = effect_picker.read(cx).selected_value().map(String::as_str);
        let filters = self.career_filters;
        let filtered = topic.is_some() || filters != Default::default();
        // The chosen career keeps its place; opening the popup scrolls to it.
        let mut entries = filters.results(careers, &query, topic);
        // Careers without point data follow, in name order, either way.
        match filters.sort {
            Sort::LowestPoints => entries.sort_by_cached_key(|entry| {
                self.attribute_points(&entry.career.key)
                    .map_or((1, 0), |p| (0, p))
            }),
            Sort::HighestPoints => entries.sort_by_cached_key(|entry| {
                self.attribute_points(&entry.career.key)
                    .map_or((1, 0), |p| (0, -p))
            }),
            _ => {}
        }
        let page = self.catalog_page(Catalog::Careers, entries.len());
        let chosen_index = entries[page.range()]
            .iter()
            .position(|entry| Some(entry.career.key.as_str()) == selected);
        // The selected career panel takes about a third of the width.
        let columns = self.choice_columns(window);
        // A clicked card shows in full on the right until it is chosen or another is clicked.
        let candidate = self
            .career_candidate
            .as_deref()
            .filter(|key| Some(*key) != selected)
            .and_then(|key| careers.iter().find(|career| career.key == key));
        let grid = col()
            .gap_2()
            .when(columns > 1, |grid| {
                grid.grid().grid_cols(columns).items_start()
            })
            .children(
                entries[page.range()]
                    .iter()
                    .enumerate()
                    .map(|(index, career)| {
                        if self.career_cards.shows(index) {
                            self.career_entry(career, cx)
                        } else {
                            self.career_placeholder(&career.career.key)
                        }
                    }),
            )
            .on_children_prepainted(
                self.career_cards.track_revealing(
                    entries[page.range()]
                        .iter()
                        .map(|entry| entry.career.key.clone())
                        .collect(),
                    |editor| &mut editor.career_cards,
                    chosen_index,
                    &self.career_scroll,
                    self.reveal_passes,
                    cx,
                ),
            )
            .when(entries.is_empty(), |grid| {
                grid.child(body("No careers match this search and these filters."))
            });
        let filter_bar = row_ui()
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
            .child(filter_menu(
                "Scope",
                vec![
                    (Scope::Any, "Any scope"),
                    (Scope::Personal, "Character"),
                    (Scope::Army, "Own army or retinue"),
                    (Scope::Commandery, "Administered commandery"),
                    (Scope::Faction, "Faction-wide"),
                    (Scope::Minister, "As minister"),
                ],
                filters.scope,
                |this, v| this.career_filters.scope = v,
                cx,
            ))
            .child(filter_menu(
                "Modifier",
                vec![
                    (Direction::Any, "Any modifier"),
                    (Direction::Decrease, "Decrease"),
                    (Direction::Increase, "Increase"),
                ],
                filters.direction,
                |this, v| this.career_filters.direction = v,
                cx,
            ))
            .child(filter_menu(
                "Sort by",
                vec![
                    (Sort::Name, "Career name"),
                    (Sort::Lowest, "Lowest matching value"),
                    (Sort::Highest, "Highest matching value"),
                    (Sort::HighestPoints, "Highest total points"),
                    (Sort::LowestPoints, "Lowest total points"),
                ],
                filters.sort,
                |this, v| this.career_filters.sort = v,
                cx,
            ))
            .when(filtered, |row| {
                row.child(
                    Button::new("clear-career-filters")
                        .ghost()
                        .small()
                        .label("Reset filters")
                        .on_click(cx.listener(move |editor, _, window, cx| {
                            effect_picker.update(cx, |picker, cx| {
                                picker.set_selected_index(None, window, cx)
                            });
                            editor.career_filters = Default::default();
                            editor.set_results_page(0);
                            cx.notify();
                        })),
                )
            });
        let shown = candidate.or(chosen);
        let mut detail = col().gap_2();
        if let Some(career) = candidate {
            let key = career.key.clone();
            detail = detail.child(caption(format!("Current · {current}"))).child(
                Button::new("apply-career")
                    .primary()
                    .label(format!("Use {}", career.title))
                    .on_click(cx.listener(move |editor, _, _, cx| {
                        editor.character_mut().starting_career = Some(key.clone());
                        editor.career_candidate = None;
                        editor.edited(cx);
                    })),
            );
        }
        detail = detail.child(match shown {
            Some(career) => super::hover_card::subject_details(
                self,
                &super::hover_card::Subject::Career(career.key.clone()),
                true,
            )
            .into_any_element(),
            None => body(current.to_owned())
                .text_color(rgb(tone))
                .into_any_element(),
        });
        let results = col()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .gap_1()
            .child(self.search_box())
            .child(filter_bar)
            .child(self.pagination(Catalog::Careers, page, cx))
            .child(self.catalog_results(Catalog::Careers, grid));
        self.catalog_column()
            .gap_2()
            .child(
                row_ui()
                    .items_center()
                    .gap_2()
                    .min_h(ui_length(26.))
                    .flex_wrap()
                    .child(caption("In-game background"))
                    .child(
                        gpui::div()
                            .id("current-career")
                            .child(body(current.to_owned()).text_color(rgb(tone)))
                            // Clicking the current career puts it back in the side panel.
                            .when(candidate.is_some(), |text| {
                                text.cursor_pointer()
                                    .on_click(cx.listener(|editor, _, _, cx| {
                                        editor.career_candidate = None;
                                        cx.notify();
                                    }))
                            })
                            .when_some(
                                selected.filter(|key| careers.iter().any(|c| c.key == *key)),
                                |text, key| {
                                    text.tooltip(
                                        super::hover_card::HoverCard::new(
                                            cx.weak_entity(),
                                            super::hover_card::Subject::Career(key.to_owned()),
                                        )
                                        .builder(),
                                    )
                                },
                            ),
                    )
                    .when(selected.is_some(), |row| {
                        row.child(
                            Button::new("default-career")
                                .ghost()
                                .small()
                                .compact()
                                .label("Use class default")
                                .on_click(cx.listener(|editor, _, _, cx| {
                                    editor.character_mut().starting_career = None;
                                    editor.edited(cx);
                                })),
                        )
                    }),
            )
            .child(
                // As in the skill popup: the careers on the left, the inspected one on the right.
                row_ui().flex_1().min_h_0().gap_2().child(results).child(
                    super::skill_editor::selection_panel(
                        "selected-career",
                        if candidate.is_some() {
                            "PREVIEW CAREER"
                        } else {
                            "SELECTED CAREER"
                        },
                        None,
                        detail,
                    )
                    .build(),
                ),
            )
            .into_any_element()
    }

    /// The class of the historical character a career belongs to, from the campaign's
    /// character templates.
    pub(super) fn career_class(
        &self,
        key: &str,
    ) -> Option<&'static (&'static str, &'static str, &'static str, u32)> {
        let subtype = self
            .character_catalog()
            .ok()?
            .historical
            .as_ref()
            .ok()?
            .career_class(key)?;
        CLASSES.iter().find(|class| class.0 == subtype)
    }

    /// The attribute points a career or trait adds in the current campaign mode, summed.
    pub(super) fn attribute_points(&self, key: &str) -> Option<i64> {
        self.character_catalog()
            .ok()
            .and_then(|catalog| catalog.attributes.as_ref().ok())
            .and_then(|attributes| attributes.ceo_points(key, self.attribute_mode))
            .map(|points| points.iter().sum::<f64>().round() as i64)
    }

    /// An empty card the size of a career card out of view.
    fn career_placeholder(&self, key: &str) -> Stateful<Div> {
        panel()
            .id(SharedString::from(format!("career-choice-{key}")))
            .min_w_0()
            .p_0()
            .h(ui_length(72.))
    }

    /// Compact career summary, the size of a skill card. Hovering shows the full career;
    /// clicking shows it in the side panel. A summary effect that matches the current
    /// search or effect filter is highlighted.
    fn career_entry(&self, entry: &CareerMatch, cx: &mut Context<Self>) -> Stateful<Div> {
        let career = entry.career;
        let key = &career.key;
        let chosen = self.character().starting_career.as_ref() == Some(key);
        let inspected = self.career_candidate.as_ref() == Some(key);
        let narrowed = entry.effects.len() < career.effects.len();
        let historical = key
            .split_once("_career_historical_")
            .map(|(_, name)| words(name));
        let effects = match career.effects.len() {
            0 => "No listed modifiers".to_owned(),
            1 => "1 effect".to_owned(),
            n => format!("{n} effects"),
        };
        // The attribute points the career adds in the current campaign mode.
        let points = self.attribute_points(key);
        let effects = match points {
            Some(points) => format!("{effects} · {points} points"),
            None => effects,
        };
        let tone = historical
            .as_ref()
            .and_then(|_| self.career_class(key))
            .map(|class| class.3);
        let current = if chosen { "Current · " } else { "" };
        // The historical character's name, then their class dot, then the effects.
        let (lead, tags) = match historical {
            Some(name) => (Some(format!("{current}{name}")), format!("· {effects}")),
            None => (None, format!("{current}{effects}")),
        };
        let (summary, matched) = match entry.effects.first() {
            Some(effect) if narrowed => (effect.label.as_str(), true),
            _ => match career.effects.first() {
                Some(effect) => (effect.label.as_str(), false),
                None => (career.description.as_str(), false),
            },
        };
        let select_key = key.clone();
        let button = Button::new(SharedString::from(format!("career-choice-{key}")))
            .outline()
            .w_full()
            .h(ui_length(72.))
            .justify_start()
            .px_2()
            .overflow_hidden()
            .selected(inspected || (self.career_candidate.is_none() && chosen))
            .child(
                col()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .child(
                        body(career.title.clone())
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
                            .when_some(lead, |line, lead| line.child(caption(lead).flex_shrink_0()))
                            .when_some(tone, |line, tone| line.child(super::dot(tone, 7.)))
                            .child(caption(tags).flex_1().min_w_0().truncate()),
                    )
                    .child(
                        caption(summary.to_owned())
                            .w_full()
                            .truncate()
                            .when(matched, |text| text.text_color(rgb(GOLD))),
                    ),
            )
            .on_click(cx.listener(move |editor, _, _, cx| {
                editor.career_candidate = Some(select_key.clone());
                cx.notify();
            }));
        gpui::div()
            .id(SharedString::from(format!("career-choice-hover-{key}")))
            .w_full()
            .min_w_0()
            .child(button)
            .tooltip(
                super::hover_card::HoverCard::new(
                    cx.weak_entity(),
                    super::hover_card::Subject::Career(key.clone()),
                )
                .builder(),
            )
    }

    /// Opens the officer in `seat` on the character screen. The founder and the court use
    /// the same screen.
    pub(super) fn edit_officer(&mut self, seat: Seat, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_attribute = None;
        let o = self.config.member(seat).clone();
        let mut subscriptions = Vec::new();
        let names = [&o.surname, &o.forename].map(|name| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(name.clone())
                    .validate(|s, _| s.chars().count() <= 64)
            })
        });
        for (n, input) in names.iter().enumerate() {
            subscriptions.push(cx.subscribe(
                input,
                move |editor, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) && editor.editing(seat) {
                        let officer = editor.config.member_mut(seat);
                        let name = if n == 0 {
                            &mut officer.surname
                        } else {
                            &mut officer.forename
                        };
                        *name = input.read(cx).value().to_string();
                        editor.edited(cx);
                    }
                },
            ));
        }
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(o.title.clone())
                .placeholder("e.g. Magistrate")
                .validate(|value, _| value.chars().count() <= MAX_FOUNDER_TITLE)
        });
        subscriptions.push(
            cx.subscribe(&title, move |editor, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) && editor.editing(seat) {
                    editor.config.member_mut(seat).title = input.read(cx).value().to_string();
                    editor.edited(cx);
                }
            }),
        );
        // A court officer's age may be left to the game; the founder's is always set.
        let random_age = seat != Seat::Founder;
        let age = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(if random_age { "Random" } else { "" })
                .default_value(o.age.map_or_else(String::new, |a| a.to_string()))
                .validate(|s, _| s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit()))
        });
        subscriptions.push(cx.subscribe_in(
            &age,
            window,
            move |editor, input, event: &InputEvent, window, cx| {
                if !editor.editing(seat) {
                    return;
                }
                let value = input.read(cx).value();
                let age = value
                    .parse::<u8>()
                    .ok()
                    .filter(|a| (MIN_FOUNDER_AGE..=MAX_FOUNDER_AGE).contains(a));
                let accepted = age.is_some() || (random_age && value.is_empty());
                match event {
                    InputEvent::Change if accepted => {
                        editor.config.member_mut(seat).age = age;
                        editor.edited(cx);
                    }
                    InputEvent::Blur | InputEvent::PressEnter { .. } if !accepted => {
                        let previous = editor
                            .config
                            .member(seat)
                            .age
                            .map_or_else(String::new, |a| a.to_string());
                        input.update(cx, |input, cx| input.set_value(previous, window, cx));
                    }
                    _ => {}
                }
            },
        ));
        let attributes = Self::attribute_inputs(window, cx, &mut subscriptions, seat, &o);
        self.officer_editor = Some(OfficerEditor {
            seat,
            tab: CharacterTab::Identity,
            names,
            title,
            age,
            attributes,
            _subscriptions: subscriptions,
        });
        self.mark_character_unchanged();
        self.restore_portrait_source(cx);
        self.clear_search(window, cx);
        self.motion += 1;
        cx.notify();
    }

    /// The in-game voice, from the campaign's voices of the character's gender.
    fn voice_picker(&self, seat: Seat, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let o = self.config.member(seat);
        let male = !o.female;
        let picker = match self
            .catalog_for(super::Campaign::of(&self.config))
            .map(|catalog| catalog.voices.as_ref())
        {
            Ok(Ok(voices)) => {
                let options: Vec<_> = std::iter::once(Choice {
                    key: String::new(),
                    label: "Automatic (element and gender)".into(),
                    search: String::new(),
                })
                .chain(
                    voices
                        .iter()
                        .filter(|voice| voice.male == male)
                        .map(|voice| Choice {
                            key: voice.key.clone(),
                            label: voice.label.clone(),
                            search: voice.key.clone(),
                        }),
                )
                .collect();
                let current = o.voice.as_deref().unwrap_or_default();
                let unknown = !options.iter().any(|choice| choice.key == current);
                gpui::div()
                    .w(ui_length(320.))
                    .child(choose(
                        window,
                        cx,
                        format!("officer-voice-{seat:?}-{male}-{}", options.len()),
                        options,
                        current,
                        "Automatic (element and gender)",
                        move |this, key, cx| {
                            let voice = (!key.is_empty()).then(|| key.to_owned());
                            let o = this.config.member_mut(seat);
                            if o.voice != voice {
                                o.voice = voice;
                                this.edited(cx);
                            }
                            this.play_voice(seat, cx);
                        },
                    ))
                    .when(unknown, |picker| {
                        picker.child(notice(
                            "This voice is unavailable in the selected campaign.",
                            CINNABAR,
                        ))
                    })
                    .into_any_element()
            }
            Ok(Err(error)) => notice(error.clone(), CINNABAR).into_any_element(),
            Err(message) => body(message.to_owned()).into_any_element(),
        };
        let problem = self.voice_problem.clone();
        col()
            .gap_1()
            .child(
                row_ui()
                    .gap_3()
                    .items_center()
                    .child(caption("Voice"))
                    .child(picker)
                    .child(
                        super::action_button("play-voice", cx)
                            .small()
                            .label("▶ Play")
                            .tooltip("Play a line in this voice")
                            .on_click(cx.listener(move |s, _, _, cx| s.play_voice(seat, cx))),
                    ),
            )
            .children(problem.map(|problem| notice(problem, CINNABAR)))
    }

    /// Plays a random line in the character's voice, or the automatic one.
    pub(super) fn play_voice(&mut self, seat: Seat, cx: &mut Context<Self>) {
        let o = self.config.member(seat);
        let voice = o
            .voice
            .clone()
            .unwrap_or_else(|| crate::config::default_voice(o.female, o.element()));
        let Some(pack) = self
            .library
            .as_ref()
            .map(|library| library.game.pack.clone())
        else {
            return;
        };
        let played = self
            .voice_player
            .get_or_insert_with(|| super::voice_player::VoicePlayer::new(pack))
            .play(&voice);
        self.voice_problem = None;
        cx.spawn(async move |editor, cx| {
            let result = played
                .recv()
                .await
                .unwrap_or_else(|_| Err("The voice player has stopped.".into()));
            editor
                .update(cx, |editor, cx| {
                    editor.voice_problem = result.err();
                    cx.notify();
                })
                .ok();
        })
        .detach();
        cx.notify();
    }

    /// Personal details, the same for the founder and the court: name, title, age, gender
    /// and, for court officers, starting rank.
    pub(super) fn officer_details(
        &self,
        editor: &OfficerEditor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let seat = editor.seat;
        let o = self.config.member(seat);
        let voice = self.voice_picker(seat, window, cx);
        let age_label = if seat == Seat::Founder {
            format!("Starting age · {MIN_FOUNDER_AGE}–{MAX_FOUNDER_AGE}")
        } else {
            format!("Starting age · {MIN_FOUNDER_AGE}–{MAX_FOUNDER_AGE}, blank for random")
        };
        panel()
            .gap_2()
            .child(
                row_ui().gap_3().children(
                    editor
                        .names
                        .iter()
                        .zip(["Family name", "Given name"])
                        .enumerate()
                        .map(|(n, (input, label))| {
                            col().flex_1().gap_1().child(caption(label)).child(
                                row_ui()
                                    .gap_2()
                                    .child(gpui::div().flex_1().child(Input::new(input)))
                                    .child(
                                        control(format!("roll-officer-name-{n}"), false)
                                            .child("Roll")
                                            .on_click(cx.listener(move |s, _, window, cx| {
                                                let Some(editor) = &s.officer_editor else {
                                                    return;
                                                };
                                                let o = s.config.member(editor.seat);
                                                let name = if n == 0 {
                                                    name_generator::family_name(&o.surname)
                                                } else {
                                                    name_generator::given_name(
                                                        if o.female {
                                                            Gender::Female
                                                        } else {
                                                            Gender::Male
                                                        },
                                                        &o.forename,
                                                    )
                                                };
                                                editor.names[n].update(cx, |input, cx| {
                                                    input.set_value(name, window, cx)
                                                });
                                            })),
                                    ),
                            )
                        }),
                ),
            )
            .child(
                col()
                    .gap_1()
                    .child(caption("Character title"))
                    .child(Input::new(&editor.title).w_full())
                    .child(body(
                        "As founder, shown on campaign selection and loading screens.",
                    )),
            )
            .child(
                row_ui()
                    .gap_3()
                    .items_center()
                    .child(caption(age_label))
                    .child(gpui::div().w(px(90.)).child(Input::new(&editor.age)))
                    .children([(false, "Male"), (true, "Female")].map(|(female, label)| {
                        control(label, o.female == female)
                            .child(label)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                let o = s.config.member_mut(seat);
                                if o.female != female {
                                    o.female = female;
                                    // Voices belong to one gender.
                                    o.voice = None;
                                    o.art_set.clear();
                                    o.portrait_pack = None;
                                    o.portrait_model = None;
                                    s.restore_portrait_source(cx);
                                    s.edited(cx);
                                }
                            }))
                    })),
            )
            .child(voice)
            // Every character has a starting rank: the founder always starts at 1, and an
            // officer without one saved starts at 1 as well, which the export applies.
            .child({
                let rank = if seat == Seat::Founder {
                    1
                } else {
                    o.starting_rank.unwrap_or(1)
                };
                row_ui()
                    .items_center()
                    .gap_2()
                    .child(caption(format!("Starting rank · {rank}")))
                    .when(seat != Seat::Founder, |row| {
                        row.children(
                            [("officer-rank-down", -1, "−"), ("officer-rank-up", 1, "+")].map(
                                |(id, step, label)| {
                                    super::action_button(id, cx)
                                        .small()
                                        .label(label)
                                        .disabled(!(1..=10).contains(&(i16::from(rank) + step)))
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            let rank = &mut s.config.member_mut(seat).starting_rank;
                                            *rank = Some(
                                                (i16::from(rank.unwrap_or(1)) + step).clamp(1, 10)
                                                    as u8,
                                            );
                                            s.edited(cx);
                                        }))
                                },
                            ),
                        )
                    })
            })
    }

    pub(super) fn officers(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if matches!(
            self.court_view,
            CourtView::Library | CourtView::PickFounder(_)
        ) {
            return self.officer_library(cx);
        }
        let base = (self.config.trom_compat, self.config.expanded_compat);
        let catalog = self
            .relationship_editor
            .rosters
            .get(&base)
            .and_then(Option::as_ref);
        let copying = self.court_view.copies_historical();
        let for_founder = matches!(self.court_view, CourtView::CopyFounder(_));
        if copying || self.court_view == CourtView::Historical {
            let mut picker = self.catalog_column().gap_2().child(
                row_ui()
                    .gap_3()
                    .items_center()
                    .flex_wrap()
                    .child(
                        control("back-to-roster", false)
                            .child(if for_founder {
                                "Cancel"
                            } else if copying {
                                "← Officer Library"
                            } else {
                                "← Court"
                            })
                            .on_click(cx.listener(move |s, _, window, cx| {
                                if for_founder {
                                    s.cancel_founder_picker(window, cx);
                                } else if copying {
                                    s.open_officer_library(window, cx);
                                } else {
                                    s.return_to_officers(window, cx);
                                }
                            })),
                    )
                    .child(
                        self.heading(
                            if for_founder {
                                "Copy a historical founder"
                            } else if copying {
                                "Copy a historical officer"
                            } else {
                                "Recruit historical officers"
                            },
                            super::PAGE_TITLE_SIZE,
                        )
                        .flex_1(),
                    )
                    // The library is unlimited; only recruiting fills court places.
                    .when(!copying, |row| {
                        row.child(caption(format!(
                            "{} / {MAX_OFFICERS} places filled",
                            self.config.officer_count()
                        )))
                    }),
            );
            let builds = if copying {
                picker = picker
                    .child(body(if for_founder {
                        "Choose a build to open in the founder editor. The original character keeps their place in the campaign."
                    } else {
                        "Create a new officer in the library from a historical build. The original character keeps their place in the campaign."
                    }))
                    .child(row_ui().items_center().gap_2().child(caption("Copy loadout from"))
                        .children(Mode::ALL.into_iter().rev().map(|mode| {
                            control(format!("historical-copy-{}", mode.key()), self.attribute_mode == mode)
                                .child(mode.label())
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.attribute_mode = mode;
                                    s.set_results_page(0);
                                    cx.notify();
                                }))
                        })));
                match self
                    .character_catalog()
                    .and_then(|c| c.historical.as_ref().map_err(String::as_str))
                {
                    Ok(builds) => Some(builds),
                    Err(error) => {
                        return picker
                            .child(notice(error.to_owned(), CINNABAR))
                            .into_any_element();
                    }
                }
            } else {
                picker = picker
                    .child(body("Serving officers transfer to your court. Absent and deceased characters are summoned as adults."))
                    .child(self.toggle(
                    "adult-historical-recruits",
                    "Start underage recruits as adults",
                    "Selected historical children start at age 18 and can serve on turn one.",
                    self.config.adult_historical_recruits,
                    |s, _| s.config.adult_historical_recruits = !s.config.adult_historical_recruits,
                    cx,
                    ));
                None
            };
            if self.library.is_none() {
                return picker.child(self.game_notice(cx)).into_any_element();
            }
            let roster = match catalog {
                Some(Ok(r)) => r,
                Some(Err(error)) => {
                    return picker
                        .child(notice(error.clone(), CINNABAR))
                        .into_any_element();
                }
                None => {
                    return picker
                        .child(body(
                            "Reading historical characters from the selected campaign…",
                        ))
                        .into_any_element();
                }
            };
            let query = self.query(cx);
            let filters = self.historical_filters();
            let mut entries = roster
                .recruits
                .iter()
                .filter_map(|(key, candidate)| {
                    let class = CLASSES
                        .iter()
                        .find(|c| c.0 == candidate.subtype)
                        .map(|c| c.1)
                        .unwrap_or(candidate.subtype.trim_start_matches("3k_general_"));
                    let status = match builds {
                        Some(builds) => builds.source(key, self.attribute_mode)?.to_owned(),
                        None => roster.recruit_status(key, self.config.adult_historical_recruits),
                    };
                    if filters
                        .class
                        .is_some_and(|class| candidate.subtype != class)
                    {
                        return None;
                    }
                    super::matches_text(&query, &[&candidate.name, key, &status, class])
                        .then_some((key, &candidate.name, class, status))
                })
                .collect::<Vec<_>>();
            entries.sort_by(|a, b| a.1.cmp(b.1).then(a.0.cmp(b.0)));
            let entries = self.sort_historical(entries);
            // Every character as a card in one lazily rendered list.
            return picker
                .child(self.search_box())
                .child(self.class_filter(
                    "historical",
                    filters.class,
                    Editor::set_historical_class,
                    filters.at_lv10,
                    |s| {
                        let filters = s.historical_filters_mut();
                        filters.at_lv10 = !filters.at_lv10;
                    },
                    cx,
                ))
                .child(self.officer_sort_buttons(
                    "historical",
                    filters.sort,
                    |s, sort| s.historical_filters_mut().sort = sort,
                    cx,
                ))
                .child(body(match entries.len() {
                    1 => "1 historical character".to_owned(),
                    count => format!("{count} historical characters"),
                }))
                .child(
                    self.catalog_results(
                        Catalog::Characters,
                        self.historical_card_list(&entries, cx),
                    ),
                )
                .into_any_element();
        }
        let query = self.court_search.read(cx).value().trim().to_lowercase();
        let matches = |o: &Officer| {
            let class = CLASSES
                .iter()
                .find(|c| c.0 == o.subtype)
                .map_or("", |c| c.1);
            super::matches_text(&query, &[&o.name(), class, &o.title])
        };
        let court_officers = {
            let court: Vec<(usize, &Officer)> = self
                .config
                .officers
                .iter()
                .enumerate()
                .filter(|(_, o)| matches(o))
                .filter(|(_, o)| self.court_class.is_none_or(|class| o.subtype == class))
                .collect();
            self.sort_officers(court, |entry| entry.1, self.court_sort, self.court_at_lv10)
                .into_iter()
                .map(|(index, o)| {
                    let buttons = vec![
                        super::action_button(
                            SharedString::from(format!("promote-officer-{index}")),
                            cx,
                        )
                        .small()
                        .compact()
                        .label("Make founder")
                        .on_click(cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(officer) = s.config.officers.get(index).cloned() {
                                s.promote_officer(officer, Some(index), cx);
                            }
                        }))
                        .into_any_element(),
                        super::action_button(
                            SharedString::from(format!("remove-officer-{index}")),
                            cx,
                        )
                        .small()
                        .compact()
                        .label("Remove")
                        .on_click(cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            s.config.officers.remove(index);
                            crate::relationships::remove_officer(
                                &mut s.config.relationships,
                                index,
                            );
                            s.relationship_editor.clear_selection();
                            s.edited(cx);
                        }))
                        .into_any_element(),
                    ];
                    self.roster_card(
                        &format!("officer-{index}"),
                        o,
                        Some(CardOpens::Project(Seat::Court(index))),
                        buttons,
                        self.court_at_lv10,
                        cx,
                    )
                })
                .collect::<Vec<_>>()
        };
        let historical = self
            .config
            .historical_officers
            .iter()
            .filter_map(|key| {
                let roster = catalog.and_then(|r| r.as_ref().ok());
                let person = roster.and_then(|r| r.recruits.get(key));
                let name = person
                    .map(|r| r.name.clone())
                    .unwrap_or_else(|| crate::relationships::display_key(key));
                if !super::matches_text(&query, &[&name, key]) {
                    return None;
                }
                // A class filter hides recruits whose class the campaign can't tell.
                if self
                    .court_class
                    .is_some_and(|class| person.is_none_or(|r| r.subtype != class))
                {
                    return None;
                }
                let status = match (roster, person) {
                    (Some(r), Some(_)) => {
                        r.recruit_status(key, self.config.adult_historical_recruits)
                    }
                    (Some(_), None) => "Unavailable in the selected campaign".into(),
                    _ => "Historical officer".into(),
                };
                let key = key.clone();
                Some(
                    panel().child(
                        row_ui()
                            .gap_3()
                            .items_center()
                            .child(col().flex_1().child(caption(name)).child(body(status)))
                            .child(
                                control(format!("remove-historical-{key}"), false)
                                    .child("Remove")
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.remove_historical_officer(&key);
                                        s.edited(cx);
                                    })),
                            ),
                    ),
                )
            })
            .collect::<Vec<_>>();
        let has_members = !self.config.founder_pending || self.config.officer_count() > 0;
        let no_matches = has_members
            && court_officers.is_empty()
            && historical.is_empty()
            && (!query.is_empty() || self.court_class.is_some());
        // The court: the faction leader fixed on top of the list, then the officers.
        let list = col()
            .gap_2()
            .when(self.config.founder_pending, |list| {
                list.child(panel().child(self.empty_founder_seat(cx)))
            })
            .when(!self.config.founder_pending, |list| {
                list.child(caption("FACTION LEADER"))
                    .child(self.roster_card(
                        "founder",
                        &self.config.founder,
                        Some(CardOpens::Project(Seat::Founder)),
                        vec![super::officer_card::founder_badge()],
                        self.court_at_lv10,
                        cx,
                    ))
            })
            .when(self.config.officer_count() > 0, |list| {
                list.child(caption("OFFICERS").pt_2())
            })
            .children(historical)
            .children(court_officers)
            .when(no_matches, |list| {
                list.child(body("No court officers match your search or class."))
            });
        let court = col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap_2()
            .child(
                row_ui()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    // With the column's gap_2, the title sits gap_3 above the content.
                    .mb_1()
                    .child(self.page_heading(Page::Officers, "Court").flex_1())
                    .child(caption(format!(
                        "{} / {MAX_OFFICERS} places filled",
                        self.config.officer_count()
                    )))
                    .child(
                        super::action_button("browse-officer-library", cx)
                            .small()
                            .label("Officer Library")
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.leave_character(
                                    super::Leave::To(super::Page::Library),
                                    window,
                                    cx,
                                )
                            })),
                    )
                    .child(
                        super::action_button("add-historical-officer", cx)
                            .small()
                            .label("Recruit historical")
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.court_view = CourtView::Historical;
                                s.officer_notice = None;
                                s.refresh_galleries(cx);
                                s.clear_search(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                gpui_component::input::Input::new(&self.court_search)
                    .prefix(gpui::div().text_color(rgb(super::GOLD)).child("⌕"))
                    .w_full(),
            )
            .child(self.class_filter(
                "court",
                self.court_class,
                Editor::set_court_class,
                self.court_at_lv10,
                |s| s.court_at_lv10 = !s.court_at_lv10,
                cx,
            ))
            .child(self.officer_sort_buttons(
                "court",
                self.court_sort,
                |s, sort| s.court_sort = sort,
                cx,
            ))
            .child(self.scroll_list("court-list", &self.court_scroll, list));
        court.into_any_element()
    }

    /// Orders the historical picker's entries, already by name, by its sort. Attribute
    /// sorts rank each character's build in the chosen loadout.
    fn sort_historical<'a>(
        &self,
        mut entries: Vec<HistoricalEntry<'a>>,
    ) -> Vec<HistoricalEntry<'a>> {
        let filters = self.historical_filters();
        let Some((key, ascending)) = filters.sort else {
            return entries;
        };
        let stat = match key {
            SortKey::Name => {
                if !ascending {
                    entries.reverse();
                }
                return entries;
            }
            SortKey::Total => None,
            SortKey::Stat(attribute) => Attribute::ALL.iter().position(|a| *a == attribute),
        };
        Self::sort_by_value(
            entries,
            |(key, name, ..)| {
                let totals = self.historical_totals(key, name, filters.at_lv10)?;
                Some(stat.map_or_else(|| totals.iter().sum(), |index| totals[index]))
            },
            ascending,
        )
    }

    pub(super) fn copy_historical_officer(
        &mut self,
        key: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = (|| {
            let error = |e: &String| anyhow::anyhow!("{e}");
            let catalog = self
                .character_catalog()
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let (mut officer, omitted) = catalog.historical.as_ref().map_err(error)?.officer(
                key,
                self.attribute_mode,
                catalog.attributes.as_ref().map_err(error)?,
                catalog.equipment.as_ref().map_err(error)?,
                catalog.traits.as_ref().map_err(error)?,
                self.config.character_family(),
            )?;
            super::historical_cards::rename_copy(&mut officer, name);
            officer.validate()?;
            let mut message = format!("{} · Based on {name}.", officer.name());
            if !omitted.is_empty() {
                message.push_str(&format!(
                    " Unavailable for this build: {}.",
                    omitted.join(", ")
                ));
            }
            if let CourtView::CopyFounder(origin) = self.court_view {
                self.begin_founder_draft(origin, officer, None, window, cx)?;
            } else {
                // A new library character, as from "Create new officer"; the court is untouched.
                let id = uuid::Uuid::new_v4();
                officer.library_id = Some(id);
                self.court_view = CourtView::Library;
                self.edit_library_officer(id, officer, window, cx);
                self.sync_library();
            }
            Ok(message)
        })();
        self.report_officer_action(result, cx);
    }

    pub(super) fn remove_historical_officer(&mut self, key: &str) {
        self.config.historical_officers.remove(key);
        let base = (self.config.trom_compat, self.config.expanded_compat);
        let only_available_as_summon = self
            .relationship_editor
            .rosters
            .get(&base)
            .and_then(Option::as_ref)
            .and_then(|r| r.as_ref().ok())
            .is_some_and(|r| !r.people.contains_key(key));
        if only_available_as_summon {
            let person = crate::relationships::Person::Historical(key.to_owned());
            self.config
                .relationships
                .retain(|r| r.first != person && r.second != person);
            self.relationship_editor.clear_selection();
        }
    }
}
