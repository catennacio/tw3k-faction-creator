use super::*;
use crate::relationships::{Person, Relationship, Roster, Tie};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct RelationshipEditor {
    // The absence of a result means the background read is still running.
    pub(super) rosters: BTreeMap<(bool, bool), Option<Result<Roster, String>>>,
    pair: [Option<Person>; 2],
    side: usize,
    tie: Tie,
    error: Option<String>,
}
impl RelationshipEditor {
    pub(super) fn clear_selection(&mut self) {
        self.pair = [Some(Person::Founder), None];
        self.side = 1;
        self.error = None;
    }
}
impl Editor {
    pub(super) fn load_campaign_roster(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.page, Page::Officers | Page::Relationships) {
            return;
        }
        self.load_roster_for((self.config.trom_compat, self.config.expanded_compat), cx);
    }

    pub(super) fn load_roster_for(&mut self, base: (bool, bool), cx: &mut Context<Self>) {
        let Some(game) = self.library.as_ref().map(|l| l.game.clone()) else {
            return;
        };
        if self.relationship_editor.rosters.contains_key(&base) {
            return;
        }
        self.relationship_editor.rosters.insert(base, None);
        if self.relationship_editor.pair == [None, None] {
            self.relationship_editor.clear_selection();
        }
        let paths = if base.0 {
            trom::packs(&self.workshop).map(Vec::from)
        } else if base.1 {
            expanded::packs(&self.workshop).map(Vec::from)
        } else {
            Ok(Vec::new())
        };
        let source = game.clone();
        let work = cx.background_executor().spawn(async move {
            paths
                .and_then(|p| Roster::read(&source, &p))
                .map_err(|e| format!("{e:#}"))
        });
        cx.spawn(async move |entity, cx| {
            let result = work.await;
            entity
                .update(cx, |s, cx| {
                    if s.library
                        .as_ref()
                        .is_some_and(|l| Arc::ptr_eq(&l.game, &game))
                    {
                        s.relationship_editor.rosters.insert(base, Some(result));
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    fn person_name(&self, p: &Person, roster: &Roster) -> String {
        match p {
            Person::Founder => self.config.founder.name(),
            Person::Officer(i) => self
                .config
                .officers
                .get(*i)
                .map(|o| format!("{} {}", o.surname, o.forename))
                .unwrap_or_else(|| "Missing officer".into()),
            Person::Historical(k) => roster
                .people
                .get(k)
                .map(|h| h.name.clone())
                .or_else(|| roster.recruits.get(k).map(|r| r.name.clone()))
                .unwrap_or_else(|| format!("{k} (unavailable)")),
        }
    }

    pub(super) fn relationships(&self, cx: &mut Context<Self>) -> AnyElement {
        let page_view = self
            .catalog_column()
            .gap_3()
            .child(self.page_heading(Page::Relationships, "Relationships"));
        if self.library.is_none() {
            return page_view.child(self.game_notice(cx)).into_any_element();
        }
        let state = &self.relationship_editor;
        let base = (self.config.trom_compat, self.config.expanded_compat);
        let roster = match state.rosters.get(&base).and_then(Option::as_ref) {
            Some(Ok(r)) => r,
            Some(Err(e)) => {
                return page_view
                    .child(notice(e.clone(), CINNABAR))
                    .into_any_element();
            }
            None => {
                return page_view
                    .child(body("Reading characters from the selected 190 campaign…"))
                    .into_any_element();
            }
        };
        let query = self.query(cx);
        // A new faction has no founder until one is picked in the Roster.
        let mut people = Vec::new();
        if !self.config.founder_pending {
            people.push((
                Person::Founder,
                self.person_name(&Person::Founder, roster),
                "Founder".to_owned(),
            ));
        }
        for (i, _) in self.config.officers.iter().enumerate() {
            let p = Person::Officer(i);
            people.push((
                p.clone(),
                self.person_name(&p, roster),
                "Court officer".into(),
            ));
        }
        let start = people.len();
        for k in &self.config.historical_officers {
            if !roster.people.contains_key(k)
                && let Some(recruit) = roster.recruits.get(k)
            {
                people.push((
                    Person::Historical(k.clone()),
                    recruit.name.clone(),
                    "Historical roster officer".into(),
                ));
            }
        }
        for (key, h) in &roster.people {
            let age = h.age.map(|a| format!(" · age {a}")).unwrap_or_default();
            people.push((
                Person::Historical(key.clone()),
                h.name.clone(),
                if self.config.historical_officers.contains(key) {
                    format!("Historical roster officer · {}{age}", h.faction)
                } else {
                    format!("{}{age}", h.faction)
                },
            ));
        }
        people[start..].sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        people.retain(|(_, name, desc)| {
            query.is_empty()
                || name.to_lowercase().contains(&query)
                || desc.to_lowercase().contains(&query)
        });
        let page = self.catalog_page(Catalog::Characters, people.len());
        let mut editor = panel().gap_2().child(caption("NEW RELATIONSHIP")).child(
            row_ui().gap_2().flex_wrap().children(
                [
                    (Tie::Spouse, "Spouse"),
                    (Tie::Parent, "Parent → child"),
                    (Tie::Friend, "Friends"),
                    (Tie::Oathsworn, "Oathsworn"),
                    (Tie::Rival, "Rivals"),
                    (Tie::Nemesis, "Nemeses"),
                ]
                .map(|(tie, label)| {
                    control(label, state.tie == tie)
                        .child(label)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.relationship_editor.tie = tie;
                            s.relationship_editor.error = None;
                            cx.notify();
                        }))
                }),
            ),
        );
        let mut pair = row_ui().gap_2().items_start().flex_wrap();
        for i in 0..2 {
            let person = state.pair[i].as_ref();
            let title = if state.tie == Tie::Parent {
                ["Parent", "Child"][i]
            } else {
                ["First character", "Second character"][i]
            };
            let name = person
                .map(|p| self.person_name(p, roster))
                .unwrap_or_else(|| "Choose a character…".into());
            let family = person
                .and_then(|p| {
                    if let Person::Historical(k) = p {
                        Some(roster.family_info(k))
                    } else {
                        None
                    }
                })
                .unwrap_or_default();
            pair = pair.child(
                col()
                    .flex_1()
                    .flex_basis(ui_length(135.))
                    .min_w_0()
                    .gap_1()
                    .child(caption(title))
                    .child(
                        control(format!("relationship-side-{i}"), state.side == i)
                            .justify_start()
                            .child(div().min_w_0().truncate().child(name))
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.relationship_editor.side = i;
                                s.relationship_editor.error = None;
                                s.clear_search(window, cx);
                                cx.notify();
                            })),
                    )
                    .when(!family.is_empty(), |c| c.child(body(family))),
            );
        }
        editor = editor
            .when(state.tie.is_social(), |c| {
                c.child(body("This sets the pair’s relationship on turn one of a new campaign. Later events can change it."))
            })
            .child(pair)
            .child(
                Button::new("add-relationship")
                    .custom(super::secondary_button(cx))
                    .label("Add relationship")
                    .disabled(state.pair.iter().any(Option::is_none))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let [Some(first), Some(second)] = s.relationship_editor.pair.clone() else {
                            return;
                        };
                        let mut links = s.config.relationships.clone();
                        links.push(Relationship {
                            first,
                            second,
                            tie: s.relationship_editor.tie,
                        });
                        let Some(Some(Ok(roster))) = s.relationship_editor.rosters.get(&base)
                        else {
                            return;
                        };
                        let male = s.founder_gender() == Gender::Male;
                        match roster.validate(&s.config, male, &links) {
                            Ok(()) => {
                                s.config.relationships = links;
                                s.relationship_editor.pair[1] = None;
                                s.relationship_editor.side = 1;
                                s.relationship_editor.error = None;
                                s.edited(cx);
                            }
                            Err(e) => {
                                s.relationship_editor.error = Some(e.to_string());
                                cx.notify();
                            }
                        }
                    })),
            )
            .when_some(state.error.clone(), |c, e| c.child(notice(e, CINNABAR)));
        let mut view = col().gap_3().child(editor);
        if !self.config.relationships.is_empty() {
            view = view.child(
                panel()
                    .gap_2()
                    .child(caption(format!(
                        "Starting relationships · {}",
                        self.config.relationships.len()
                    )))
                    .children(self.config.relationships.iter().enumerate().map(|(i, r)| {
                        row_ui()
                            .gap_2()
                            .items_center()
                            .child(div().flex_1().child(body(format!(
                                "{} {} {}",
                                self.person_name(&r.first, roster),
                                r.tie.verb(),
                                self.person_name(&r.second, roster)
                            ))))
                            .child(
                                control(format!("remove-relationship-{i}"), false)
                                    .child("Remove")
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.config.relationships.remove(i);
                                        s.relationship_editor.error = None;
                                        s.edited(cx);
                                    })),
                            )
                    })),
            );
        }
        let columns = row_ui()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(
                div()
                    .id("relationship-settings")
                    .w(relative(0.38))
                    .min_w_0()
                    .overflow_y_scroll()
                    .child(view),
            )
            .child(
                panel()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .gap_2()
                    .child(caption(if state.side == 0 {
                        "Choose the first character"
                    } else {
                        "Choose the second character"
                    }))
                    .child(self.search_box())
                    .child(self.pagination(Catalog::Characters, page, cx))
                    .child(
                        self.catalog_results(
                            Catalog::Characters,
                            col()
                                .gap_1()
                                .children(people[page.range()].iter().enumerate().map(
                                    |(i, (p, name, desc))| {
                                        let p = p.clone();
                                        control(
                                            format!("link-candidate-{i}"),
                                            state.pair[state.side].as_ref() == Some(&p),
                                        )
                                        .justify_between()
                                        .child(name.clone())
                                        .child(body(desc.clone()))
                                        .on_click(
                                            cx.listener(move |s, _, window, cx| {
                                                let state = &mut s.relationship_editor;
                                                state.pair[state.side] = Some(p.clone());
                                                state.error = None;
                                                if state.side == 0 {
                                                    state.side = 1;
                                                    s.clear_search(window, cx);
                                                }
                                                cx.notify();
                                            }),
                                        )
                                    },
                                ))
                                .when(people.is_empty(), |list| {
                                    list.child(body("No characters match your search."))
                                }),
                        ),
                    ),
            );
        page_view.child(columns).into_any_element()
    }
}
