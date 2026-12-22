use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::{config::SkillTree, game::skills::SkillCatalog, startpos::Mode};

use super::catalog::{Choice, choose};
use super::skill_tree::TreeView;

fn skill_variant(key: &str) -> String {
    let label = key.split('_').find_map(|part| match part {
        "wood" => Some("Champion"),
        "fire" => Some("Vanguard"),
        "earth" => Some("Commander"),
        "metal" => Some("Sentinel"),
        "water" => Some("Strategist"),
        "resolve" => Some("Resolve"),
        "instinct" => Some("Instinct"),
        "authority" => Some("Authority"),
        "expertise" => Some("Expertise"),
        "cunning" => Some("Cunning"),
        _ => None,
    });
    match (label, key.rsplit_once("_alt_")) {
        (Some(label), Some((_, variant))) => format!("{label} · Variant {variant}"),
        (Some(label), None) => label.into(),
        _ => key.trim_start_matches("3k_main_skill_").into(),
    }
}

impl Editor {
    pub(super) fn character_starting_rank(&self) -> u8 {
        self.member().starting_rank.unwrap_or(1)
    }

    /// The animation table the character's starting weapon gives them in `mode`, if it
    /// sets one; battle abilities with a wind-up need a weapon that animates it.
    fn weapon_animation(&self, mode: Mode) -> Option<String> {
        let weapon = self.worn_equipment().remove("weapon")?;
        let items = self.equipment_catalog().ok()?;
        items.get(&weapon)?.animation(mode).map(str::to_owned)
    }

    pub(super) fn skill_catalog(&self) -> Result<&SkillCatalog, &str> {
        self.character_catalog()?
            .skills
            .as_ref()
            .map_err(String::as_str)
    }

    pub(super) fn skill_editor(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let catalog = match self.skill_catalog() {
            Ok(catalog) => catalog,
            Err(error) => return notice(error.to_owned(), MUTED).into_any_element(),
        };
        let build = self.character();
        let mode = self.attribute_mode;
        let starting_rank = self.character_starting_rank();
        let saved = build.skill_trees.get(&mode);
        let displayed = self.current_skill_tree(true);
        let saved_key = saved.map_or("", |tree| tree.preset.as_str());
        let shown_key = self.skill_template_preview.as_deref().unwrap_or(saved_key);
        let editor_id = match self.seat() {
            crate::config::Seat::Founder => "founder".to_owned(),
            crate::config::Seat::Court(index) => format!("officer-{index}"),
        };
        let picker_id = format!("{editor_id}-{:p}-{}-{}", catalog, mode.key(), build.subtype);
        let mut presets = vec![Choice {
            key: String::new(),
            label: "Class default".into(),
            search: String::new(),
        }];
        presets.extend(catalog.presets(mode).map(|p| Choice {
            key: p.key().to_owned(),
            label: format!("{} · {}", p.title, p.class),
            search: p.key().to_owned(),
        }));
        let picker = choose(
            window,
            cx,
            format!("{picker_id}-preset-{shown_key}"),
            presets,
            shown_key,
            "Choose a base tree",
            move |this, key, cx| {
                let current = this
                    .character()
                    .skill_trees
                    .get(&mode)
                    .map_or("", |t| t.preset.as_str());
                this.skill_template_preview = (key != current).then(|| key.into());
                this.skill_node = None;
                this.skill_candidate = None;
                this.set_results_page(0);
                cx.notify();
            },
        );
        let modes = row_ui()
            .gap_1()
            .children(Mode::ALL.into_iter().rev().map(|candidate| {
                control(
                    format!("skills-mode-{}", candidate.key()),
                    mode == candidate,
                )
                .child(candidate.label())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.attribute_mode = candidate;
                    this.skill_template_preview = None;
                    this.skill_candidate = None;
                    this.skill_node = None;
                    this.set_results_page(0);
                    cx.notify();
                }))
            }));
        let mut view = self.catalog_column().gap_3().child(
            row_ui()
                .flex_shrink_0()
                .flex_wrap()
                .gap_3()
                .items_end()
                .child(col().gap_1().child(caption("Campaign mode")).child(modes))
                .child(
                    col()
                        .min_w(ui_length(220.))
                        .flex_1()
                        .gap_1()
                        .child(caption("Tree template"))
                        .child(picker),
                )
                .when(
                    self.skill_template_preview.is_none()
                        && saved.is_some_and(|tree| !tree.replacements.is_empty()),
                    |row| {
                        row.child(
                            control("reset-skill-swaps", false)
                                .child("Reset swaps")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(tree) =
                                        this.character_mut().skill_trees.get_mut(&mode)
                                    {
                                        tree.replacements.clear();
                                    }
                                    this.skill_node = None;
                                    this.skill_candidate = None;
                                    this.edited(cx);
                                })),
                        )
                    },
                ),
        );
        let Some((_, preset, saved)) = displayed else {
            return view
                .child(notice(
                    "Choose a tree available in this campaign.",
                    CINNABAR,
                ))
                .into_any_element();
        };
        let factor = self.text_size.factor();
        let content_width = f32::from(self.popup_size(window).width) - 24. * factor - 2.;
        let inspector_width = (content_width * 0.37).min(440. * factor);
        let board_panel_width = if self.skill_template_preview.is_some() {
            (content_width - 12. * factor) / 2.
        } else {
            inspector_width
        };
        let board_width = board_panel_width - 24. * factor - 2.;
        let board = self.skill_board(board_width, TreeView::Picker, cx);
        if self.skill_template_preview.is_some() {
            let existing = build.skill_trees.get(&mode);
            let mut resets = Vec::new();
            if existing.is_some_and(|tree| !tree.replacements.is_empty()) {
                resets.push("skill swaps");
            }
            if existing.is_some_and(|tree| !tree.starting_points.is_empty()) {
                resets.push("custom starting skills");
            }
            let current_title = self
                .current_skill_tree(false)
                .map(|(_, preset, _)| preset.title.clone());
            let original = self.skill_board(board_width, TreeView::Saved, cx);
            // Both trees fill their box's width; the buttons sit centred under them, level
            // with each other, and the boxes take only the height they need.
            let tree_panel = |title: String, caption_text: String, board: AnyElement, button| {
                panel()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        col()
                            .gap_1()
                            .child(self.heading(title, super::SECTION_TITLE_SIZE))
                            .child(caption(caption_text)),
                    )
                    .child(board)
                    .child(row_ui().w_full().justify_center().child(button))
            };
            let visible = |preset: &crate::game::skills::Preset| {
                preset.nodes(mode).filter(|n| n.visible()).count()
            };
            let current_count = self
                .current_skill_tree(false)
                .map_or(0, |(_, preset, _)| visible(preset));
            let keep = super::action_button("keep-template", cx)
                .label("Keep current tree")
                .on_click(cx.listener(|s, _, _, cx| {
                    s.skill_template_preview = None;
                    s.skill_node = None;
                    s.skill_candidate = None;
                    cx.notify();
                }));
            let apply = Button::new("use-template")
                .primary()
                .label("Use this tree")
                .on_click(cx.listener(move |s, _, _, cx| {
                    let Some(key) = s.skill_template_preview.take() else {
                        return;
                    };
                    let trees = &mut s.character_mut().skill_trees;
                    if key.is_empty() {
                        trees.remove(&mode);
                    } else {
                        trees.insert(
                            mode,
                            SkillTree {
                                preset: key,
                                replacements: BTreeMap::new(),
                                starting_points: BTreeMap::new(),
                            },
                        );
                    }
                    s.skill_node = None;
                    s.skill_candidate = None;
                    s.set_results_page(0);
                    s.edited(cx);
                }));
            return view
                .child(
                    row_ui()
                        .flex_shrink_0()
                        .gap_3()
                        .when_some(current_title, |row, title| {
                            row.child(tree_panel(
                                title,
                                format!(
                                    "Current tree · {} · {current_count} visible skills",
                                    mode.label()
                                ),
                                original,
                                keep,
                            ))
                        })
                        .child(
                            tree_panel(
                                preset.title.clone(),
                                format!(
                                    "Selected template · {} · {} visible skills",
                                    mode.label(),
                                    visible(preset)
                                ),
                                board,
                                apply,
                            )
                            .when(!resets.is_empty(), |p| {
                                p.child(
                                    body(format!(
                                        "Applying this tree resets {} for {}.",
                                        resets.join(" and "),
                                        mode.label()
                                    ))
                                    .w_full()
                                    .text_center(),
                                )
                            }),
                        ),
                )
                .into_any_element();
        }
        if let Some(error) = saved.and_then(|tree| catalog.resolve(tree, mode, starting_rank).err())
        {
            view = view.child(notice(format!("{error:#}"), CINNABAR));
        }
        let Some(node) = self.picker_node(preset, saved) else {
            return view
                .child(board)
                .child(body("This tree has no visible skills in this mode."))
                .into_any_element();
        };
        let current = node.chosen(saved);
        let query = self.query(cx);
        let filters = self.skill_filters.clone();
        let conditions = condition_choices(catalog);
        let subtype = build.subtype.as_str();
        let weapon = self.weapon_animation(mode);
        let mut entries: Vec<(&str, &crate::game::skills::Skill)> = catalog
            .choices(preset, node, saved, mode, starting_rank)
            .chain(
                [current, node.skill()]
                    .into_iter()
                    .filter_map(|key| Some((key, catalog.skills.get(key)?))),
            )
            .filter(|(key, skill)| {
                let ability = skill_ability(catalog, key);
                filters.matches(key, skill, ability)
                    && (!filters.usable || catalog.usable_by(key, subtype, mode, weapon.as_deref()))
                    && catalog.hurts_self(key).is_some() == filters.self_damaging
                    && filters
                        .scope
                        .is_none_or(|scope| skill_scopes(catalog, key).contains(&scope))
                    && filters.enabled_if.is_none_or(|index| {
                        ability.is_some_and(|ability| {
                            enabling_conditions(ability).any(|condition| {
                                Some(condition) == conditions.get(index).map(String::as_str)
                            })
                        })
                    })
                    && skill_matches(&query, catalog, key, skill)
            })
            .collect();
        // The current skill keeps its place by name; opening the popup scrolls to it. Ties
        // sort by key so dedup sees each skill's copies side by side.
        entries.sort_by_cached_key(|(key, skill)| (skill.title.to_lowercase(), *key));
        entries.dedup_by_key(|(key, _)| *key);
        // The effects the choices' abilities change, for the sort menu, before sorting
        // so the menu lists only what can be sorted on here.
        let stat_labels = stat_labels(catalog);
        let sortable: BTreeSet<usize> = entries
            .iter()
            .filter_map(|(key, _)| skill_ability(catalog, key))
            .flat_map(ability_stats)
            .filter_map(|(_, label)| stat_labels.binary_search(&label.trim()).ok())
            .collect();
        let sort = self.skill_sort;
        if sort != SkillSort::Name {
            // Highest first; skills without the figure keep their order by name, after.
            entries.sort_by_cached_key(|(key, _)| {
                let value = skill_ability(catalog, key)
                    .and_then(|ability| sort.value(ability, &stat_labels));
                std::cmp::Reverse(value.map(Ordered))
            });
        }
        let page = self.catalog_page(Catalog::Skills, entries.len());
        let current_index = entries[page.range()]
            .iter()
            .position(|(key, _)| *key == current);
        // The selected skill panel takes about a third of the width.
        let columns_count = self.choice_columns(window);
        let target = SkillTarget {
            preset: preset.key().to_owned(),
            node: node.key().to_owned(),
            original: node.skill().to_owned(),
            current: current.to_owned(),
            mode,
        };
        let grid = col()
            .gap_2()
            .when(columns_count > 1, |grid| {
                grid.grid().grid_cols(columns_count).items_start()
            })
            .children(
                entries[page.range()]
                    .iter()
                    .enumerate()
                    .map(|(index, (key, skill))| {
                        if self.skill_cards.shows(index) {
                            self.skill_card(catalog, key, skill, &target, cx)
                        } else {
                            self.skill_placeholder(key)
                        }
                    }),
            )
            .on_children_prepainted(
                self.skill_cards.track_revealing(
                    entries[page.range()]
                        .iter()
                        .map(|(key, _)| (*key).to_owned())
                        .collect(),
                    |editor| &mut editor.skill_cards,
                    current_index,
                    &self.results_scroll,
                    self.reveal_passes,
                    cx,
                ),
            )
            .when(entries.is_empty(), |grid| {
                grid.child(body("No skills match this search and these filters."))
            });
        let preview = self
            .skill_candidate
            .as_deref()
            .filter(|key| *key != current && catalog.skills.contains_key(*key));
        let current_name = catalog
            .skills
            .get(current)
            .map_or(current, |skill| skill.title.as_str());
        let mut detail = col()
            .gap_2()
            .child(caption(format!("{} · {}", preset.title, mode.label())).text_color(rgb(GOLD)))
            .child(board)
            .child(caption(format!("Current skill · {current_name}")));
        if let Some(key) = preview {
            let target = target.clone();
            let key = key.to_owned();
            detail = detail.child(
                Button::new("apply-skill")
                    .primary()
                    .label(format!("Use {}", catalog.skills[&key].title))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let mut tree = s
                            .character()
                            .skill_trees
                            .get(&target.mode)
                            .cloned()
                            .unwrap_or_else(|| SkillTree {
                                preset: target.preset.clone(),
                                replacements: BTreeMap::new(),
                                starting_points: BTreeMap::new(),
                            });
                        if key == target.original {
                            tree.replacements.remove(&target.node);
                        } else {
                            tree.replacements.insert(target.node.clone(), key.clone());
                        }
                        if s.skill_catalog().is_ok_and(|c| {
                            c.resolve(&tree, target.mode, s.character_starting_rank())
                                .is_ok()
                        }) {
                            s.character_mut().skill_trees.insert(target.mode, tree);
                            s.skill_candidate = None;
                            s.edited(cx);
                        }
                    })),
            );
        } else if current != node.skill() {
            let original = catalog
                .skills
                .get(node.skill())
                .map_or(node.skill(), |skill| skill.title.as_str());
            let key = node.skill().to_owned();
            detail = detail.child(
                super::action_button("compare-original", cx)
                    .small()
                    .label(format!("Compare original · {original}"))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.skill_candidate = Some(key.clone());
                        cx.notify();
                    })),
            );
        }
        detail = detail.child(super::skill_tree::skill_details(
            self,
            node.key(),
            preview,
            TreeView::Picker,
            true,
            None,
        ));
        let inspector = selection_panel("selected-skill", "Choose a node", None, detail)
            .build()
            .w(px(inspector_width))
            .min_w_0();
        let results = col()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .gap_1()
            .child(self.search_box())
            .child(self.skill_filter_bar(catalog, &stat_labels, &sortable, cx))
            .child(self.pagination(Catalog::Skills, page, cx))
            .child(self.catalog_results(Catalog::Skills, grid));
        view.child(
            row_ui()
                .flex_1()
                .min_h_0()
                .gap_2()
                .child(results)
                .child(inspector),
        )
        .into_any_element()
    }

    /// Kind, ability type and element filters, like the career filters.
    fn skill_filter_bar(
        &self,
        catalog: &SkillCatalog,
        stat_labels: &[&str],
        sortable: &BTreeSet<usize>,
        cx: &mut Context<Self>,
    ) -> Div {
        let filters = &self.skill_filters;
        let mut sort_choices: Vec<(SkillSort, SharedString)> = vec![
            (SkillSort::Name, "Name".into()),
            (SkillSort::AttackPower, "Attack power".into()),
            (SkillSort::SplashPower, "Splash attack power".into()),
        ];
        sort_choices.extend(sortable.iter().map(|index| {
            (
                SkillSort::Stat(*index),
                stat_labels[*index].to_owned().into(),
            )
        }));
        // A sort on an effect none of these choices has still shows its name.
        if let SkillSort::Stat(index) = self.skill_sort
            && !sortable.contains(&index)
            && let Some(label) = stat_labels.get(index)
        {
            sort_choices.push((self.skill_sort, (*label).to_owned().into()));
        }
        let mut group_choices: Vec<(Option<&'static str>, SharedString)> =
            vec![(None, "Any ability type".into())];
        group_choices.extend(
            ability_groups(catalog)
                .into_iter()
                .map(|group| (Some(group), group.into())),
        );
        let mut scope_choices: Vec<(Option<&'static str>, SharedString)> =
            vec![(None, "Any scope".into())];
        scope_choices.extend(
            scope_groups(catalog)
                .into_iter()
                .map(|scope| (Some(scope), scope.into())),
        );
        let mut condition_menu: Vec<(Option<usize>, SharedString)> =
            vec![(None, "Any condition".into())];
        condition_menu.extend(
            condition_choices(catalog)
                .into_iter()
                .enumerate()
                .map(|(index, condition)| (Some(index), condition.into())),
        );
        row_ui()
            .gap_3()
            .items_end()
            .flex_wrap()
            .child(super::catalog::filter_menu(
                "Can use",
                vec![
                    (false, "Any class".to_owned()),
                    (
                        true,
                        format!("{} can use", class_name(&self.character().subtype)),
                    ),
                ],
                filters.usable,
                |this, usable| this.skill_filters.usable = usable,
                cx,
            ))
            .child(super::catalog::filter_menu(
                "Self-damaging",
                vec![(false, "No"), (true, "Yes")],
                filters.self_damaging,
                |this, self_damaging| this.skill_filters.self_damaging = self_damaging,
                cx,
            ))
            .child(super::catalog::filter_menu(
                "Works on",
                vec![
                    (None, "Anyone"),
                    (Some(true), "Generals only"),
                    (Some(false), "Units only"),
                ],
                filters.generals,
                |this, generals| this.skill_filters.generals = generals,
                cx,
            ))
            .child(super::catalog::filter_menu(
                "Kind",
                vec![
                    (None, "All skills"),
                    (Some(SkillKind::Active), "Active abilities"),
                    (Some(SkillKind::Passive), "Passive abilities"),
                    (Some(SkillKind::Effects), "Effects only"),
                ],
                filters.kind,
                |this, kind| this.skill_filters.kind = kind,
                cx,
            ))
            .child(super::catalog::filter_menu(
                "Ability type",
                group_choices,
                filters.ability_group,
                |this, group| this.skill_filters.ability_group = group,
                cx,
            ))
            .child(super::catalog::filter_menu(
                "Enabled if",
                condition_menu,
                filters.enabled_if,
                |this, condition| this.skill_filters.enabled_if = condition,
                cx,
            ))
            .child(super::catalog::filter_menu(
                "Scope",
                scope_choices,
                filters.scope,
                |this, scope| this.skill_filters.scope = scope,
                cx,
            ))
            .child(super::catalog::filter_menu(
                "Element",
                vec![
                    (None, "All elements"),
                    (Some("wood"), "Wood"),
                    (Some("fire"), "Fire"),
                    (Some("earth"), "Earth"),
                    (Some("metal"), "Metal"),
                    (Some("water"), "Water"),
                ],
                filters.element,
                |this, element| this.skill_filters.element = element,
                cx,
            ))
            .child(super::catalog::filter_menu(
                "Officer",
                vec![
                    (None, "All skills"),
                    (Some(true), "Unique skills"),
                    (Some(false), "Generic skills"),
                ],
                filters.unique,
                |this, unique| this.skill_filters.unique = unique,
                cx,
            ))
            .child(super::catalog::filter_menu(
                "Sort by",
                sort_choices,
                self.skill_sort,
                |this, sort| this.skill_sort = sort,
                cx,
            ))
            .when(*filters != SkillFilters::default(), |row| {
                row.child(
                    Button::new("clear-skill-filters")
                        .ghost()
                        .small()
                        .label("Reset filters")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.skill_filters = SkillFilters::default();
                            this.set_results_page(0);
                            cx.notify();
                        })),
                )
            })
    }

    /// Compact candidate summary. Selecting it opens the complete effects in the inspector.
    fn skill_card(
        &self,
        catalog: &SkillCatalog,
        key: &str,
        skill: &crate::game::skills::Skill,
        target: &SkillTarget,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon = skill
            .icon
            .as_ref()
            .and_then(|(index, path)| self.catalog_art(*index, path));
        let ability = skill_ability(catalog, key);
        let chosen = target.current == key;
        let tags = match ability {
            Some(ability) => {
                let kind = if ability.passive {
                    "Passive ability"
                } else {
                    "Active ability"
                };
                let tags = if ability.kind.is_empty() {
                    kind.to_owned()
                } else {
                    format!("{kind} · {}", ability.kind)
                };
                match ability.target_rule() {
                    Some(rule) => format!("{tags} · {rule}"),
                    None => tags,
                }
            }
            None => "Effects".to_owned(),
        };
        // Several skills share a name; the class or attribute and variant tell them apart.
        let tags = format!("{tags} · {}", skill_variant(key));
        let build = self.character();
        let mode = self.attribute_mode;
        let weapon = self.weapon_animation(mode);
        let tags = if let Some(damage) = catalog.hurts_self(key) {
            format!("Hurts its user, {damage} · {tags}")
        } else if catalog.usable_by(key, &build.subtype, mode, weapon.as_deref()) {
            tags
        } else {
            format!("{} can't use · {tags}", class_name(&build.subtype))
        };
        let key_owned = key.to_owned();
        let summary = catalog
            .effects_at(key, 1)
            .first()
            .map(|e| e.label.as_str())
            .unwrap_or(&skill.description);
        let inspected = self.skill_candidate.as_deref() == Some(key);
        // Hovering shows the full card; clicking still shows it in the side panel.
        let hover = super::skill_tree::SkillCard::candidate(cx.weak_entity(), &target.node, key);
        let hover = if chosen { hover.current() } else { hover };
        let button = Button::new(SharedString::from(format!("skill-choice-{key}")))
            .outline()
            .w_full()
            .h(ui_length(72.))
            .justify_start()
            .px_2()
            .overflow_hidden()
            .selected(inspected || (self.skill_candidate.is_none() && chosen))
            .child(
                row_ui()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_2()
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
                                body(skill.title.clone())
                                    .w_full()
                                    .truncate()
                                    .text_color(rgb(PAPER)),
                            )
                            .child(
                                caption(if chosen {
                                    format!("Current · {tags}")
                                } else {
                                    tags
                                })
                                .w_full()
                                .truncate(),
                            )
                            .child(caption(summary.to_owned()).w_full().truncate()),
                    ),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                s.skill_candidate = Some(key_owned.clone());
                cx.notify();
            }));
        div()
            .id(SharedString::from(format!("skill-choice-hover-{key}")))
            .w_full()
            .min_w_0()
            .child(button)
            .tooltip(hover.builder())
            .into_any_element()
    }

    fn skill_placeholder(&self, key: &str) -> AnyElement {
        panel()
            .id(SharedString::from(format!("skill-choice-{key}")))
            .min_w_0()
            .p_0()
            .h(ui_length(72.))
            .into_any_element()
    }
}

/// The panel beside a popup's cards with the current choice shown in full, as the portrait
/// popup shows the selected portrait. It scrolls within the room the cards take, so a long
/// card never stretches the popup, at any text size.
pub(super) struct SelectionPanel {
    id: &'static str,
    heading: &'static str,
    detail: Option<String>,
    contents: AnyElement,
    /// A control at the top right, beside the heading.
    action: Option<AnyElement>,
}

pub(super) fn selection_panel(
    id: &'static str,
    heading: &'static str,
    detail: Option<String>,
    contents: impl IntoElement,
) -> SelectionPanel {
    SelectionPanel {
        id,
        heading,
        detail,
        contents: contents.into_any_element(),
        action: None,
    }
}

impl SelectionPanel {
    pub(super) fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }

    pub(super) fn when(self, condition: bool, then: impl FnOnce(Self) -> Self) -> Self {
        if condition { then(self) } else { self }
    }

    pub(super) fn build(self) -> Div {
        panel()
            .w(relative(0.32))
            .min_w(ui_length(170.))
            .max_w(ui_length(440.))
            .flex_shrink_0()
            .p_0()
            .relative()
            .overflow_hidden()
            .child(
                col()
                    .id(self.id)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .overflow_y_scroll()
                    .p_3()
                    .gap_3()
                    .child(
                        row_ui()
                            .justify_between()
                            .items_start()
                            .gap_2()
                            .child(
                                col()
                                    .min_w_0()
                                    .gap_1()
                                    .child(caption(self.heading).text_color(rgb(GOLD)))
                                    .when_some(self.detail, |title, detail| {
                                        title.child(caption(detail))
                                    }),
                            )
                            .children(self.action),
                    )
                    .child(self.contents),
            )
    }
}

/// Broad ability categories, in menu order. The game has dozens of ability types, many
/// near-duplicates ("Passive Melee Buff (Self)", "Conditional Offence Buff (Self)") and most
/// never granted by a skill, so the filter groups them.
const ABILITY_GROUPS: &[&str] = &[
    "Melee attack",
    "Missile attack",
    "Area attack",
    "Active buff",
    "Active debuff",
    "Passive buff",
    "Passive debuff",
    HEAL,
    "Formation",
    "Other",
];

/// Abilities that restore health, whatever their type: a choice beside the types, since
/// healers come as active and passive buffs alike.
const HEAL: &str = "Heal";

/// Whether `ability` restores its user's health or revives fallen soldiers, at any phase.
fn heals(ability: &crate::game::skills::Ability) -> bool {
    ability
        .behaviours
        .iter()
        .chain(ability.stages.iter().flat_map(|stage| &stage.behaviours))
        .any(|line| line.starts_with("Heals ") || line.starts_with("Revives fallen soldiers"))
}

/// The category an ability type belongs to, such as "Missile attack" for
/// "Missile Attack (Targeted)".
fn ability_group(kind: &str) -> Option<&'static str> {
    let kind = kind.trim().to_lowercase();
    if kind.is_empty() {
        return None;
    }
    let passive = kind.starts_with("passive") || kind.starts_with("conditional");
    Some(if kind.contains("formation") {
        "Formation"
    } else if kind.starts_with("melee attack") {
        "Melee attack"
    } else if kind.starts_with("missile attack") {
        "Missile attack"
    } else if kind.starts_with("area attack")
        || kind.starts_with("aoe attack")
        || kind.starts_with("splash attack")
    {
        "Area attack"
    } else if kind.contains("debuff") {
        if passive {
            "Passive debuff"
        } else {
            "Active debuff"
        }
    } else if kind.contains("buff") || kind.contains("restoration") || kind == "active ability" {
        if passive {
            "Passive buff"
        } else {
            "Active buff"
        }
    } else {
        "Other"
    })
}

/// The categories at least one skill's ability falls into, so no choice comes up empty.
fn ability_groups(catalog: &SkillCatalog) -> Vec<&'static str> {
    let found: std::collections::BTreeSet<&str> = catalog
        .skills
        .keys()
        .filter_map(|key| skill_ability(catalog, key))
        .flat_map(|ability| {
            let heal = heals(ability).then_some(HEAL);
            ability_group(&ability.kind).into_iter().chain(heal)
        })
        .collect();
    ABILITY_GROUPS
        .iter()
        .copied()
        .filter(|group| found.contains(group))
        .collect()
}

/// Where skill effects apply, in menu order. The game words each effect's scope its own
/// way ("(own army)", "(this army)"), so the filter groups them.
const SCOPE_GROUPS: &[&str] = &[
    "Self",
    "Own retinue",
    "Own army",
    "When commanding",
    "When present",
    "Administered commandery",
    "Local commandery",
    "Faction-wide",
    "Minister",
    "Enemies",
];

/// The group an effect's scope line belongs to; an effect with no scope applies to the
/// character themself.
fn scope_group(line: &str) -> Option<&'static str> {
    let line = line
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .to_lowercase();
    Some(if line.is_empty() {
        "Self"
    } else if line.starts_with("enemy") {
        "Enemies"
    } else if line.contains("prime minister") {
        "Minister"
    } else if line.contains("faction-wide") || line.contains("all commanderies") {
        "Faction-wide"
    } else if line.contains("administered") {
        "Administered commandery"
    } else if line.starts_with("local") {
        "Local commandery"
    } else if line.contains("retinue") {
        "Own retinue"
    } else if line.contains("army") {
        "Own army"
    } else if line.contains("commanding") {
        "When commanding"
    } else if line.contains("present") {
        "When present"
    } else {
        return None;
    })
}

/// Every scope group the skill's effects, at any level, apply in.
fn skill_scopes(catalog: &SkillCatalog, key: &str) -> std::collections::BTreeSet<&'static str> {
    catalog
        .effects
        .range((key.to_owned(), i64::MIN)..=(key.to_owned(), i64::MAX))
        .flat_map(|(_, lines)| lines)
        .flat_map(|line| {
            let scope = line.scope.as_deref().unwrap_or_default();
            let mut lines: Vec<&str> = scope.lines().collect();
            if lines.is_empty() {
                lines.push("");
            }
            lines
                .into_iter()
                .filter_map(scope_group)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The scope groups at least one skill's effects fall into, so no choice comes up empty.
fn scope_groups(catalog: &SkillCatalog) -> Vec<&'static str> {
    let found: std::collections::BTreeSet<&str> = catalog
        .skills
        .keys()
        .flat_map(|key| skill_scopes(catalog, key))
        .collect();
    SCOPE_GROUPS
        .iter()
        .copied()
        .filter(|group| found.contains(group))
        .collect()
}

/// Where a chosen skill goes.
#[derive(Clone)]
struct SkillTarget {
    preset: String,
    node: String,
    original: String,
    current: String,
    mode: Mode,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SkillKind {
    Active,
    Passive,
    Effects,
}

/// The skill popup's filters.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct SkillFilters {
    kind: Option<SkillKind>,
    ability_group: Option<&'static str>,
    element: Option<&'static str>,
    /// `Some(true)` for skills unique to one historical officer, `Some(false)` for the rest.
    unique: Option<bool>,
    /// Where at least one of the skill's effects applies, from `SCOPE_GROUPS`.
    scope: Option<&'static str>,
    /// What the skill's ability needs to be usable or switched on: an index into
    /// `condition_choices`.
    enabled_if: Option<usize>,
    /// Only skills whose abilities the edited character's class can use in battle.
    usable: bool,
    /// Only skills whose abilities hurt the character using them, rather than only those
    /// whose abilities do not.
    self_damaging: bool,
    /// `Some(true)` for abilities that work on generals only, `Some(false)` for those
    /// that work only on the units that are not generals.
    generals: Option<bool>,
}

impl Default for SkillFilters {
    /// Every skill the edited character can use without hurting themselves.
    fn default() -> Self {
        Self {
            kind: None,
            ability_group: None,
            element: None,
            unique: None,
            scope: None,
            enabled_if: None,
            usable: true,
            self_damaging: false,
            generals: None,
        }
    }
}

impl SkillFilters {
    fn matches(
        &self,
        key: &str,
        skill: &crate::game::skills::Skill,
        ability: Option<&crate::game::skills::Ability>,
    ) -> bool {
        let kind = match ability {
            Some(ability) if ability.passive => SkillKind::Passive,
            Some(_) => SkillKind::Active,
            None => SkillKind::Effects,
        };
        self.kind.is_none_or(|wanted| wanted == kind)
            && self.ability_group.is_none_or(|wanted| {
                ability.is_some_and(|a| {
                    if wanted == HEAL {
                        heals(a)
                    } else {
                        ability_group(&a.kind) == Some(wanted)
                    }
                })
            })
            && self
                .element
                .is_none_or(|element| key.split('_').any(|part| part == element))
            && self
                .unique
                .is_none_or(|unique| unique == skill.unique_to.is_some())
            && self
                .generals
                .is_none_or(|generals| ability.is_some_and(|a| a.generals == Some(generals)))
    }
}

/// How the skill popup orders its choices: by name, or by a figure on the skill's
/// ability card, highest first.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SkillSort {
    #[default]
    Name,
    /// Everything the ability's blows, projectiles and areas deal together.
    AttackPower,
    /// The splash attack's blow, or the splash area's damage.
    SplashPower,
    /// Another effect on the ability card, by its index in `stat_labels`.
    Stat(usize),
}

impl SkillSort {
    /// The figure this sort orders `ability` by, if it has one.
    fn value(self, ability: &crate::game::skills::Ability, labels: &[&str]) -> Option<f64> {
        let stats = ability_stats(ability);
        let sum = |wanted: &dyn Fn(&str) -> bool| {
            stats
                .iter()
                .filter(|(_, label)| wanted(label))
                .filter_map(|(value, _)| figure(value))
                .reduce(|a, b| a + b)
        };
        match self {
            Self::Name => None,
            Self::AttackPower => sum(&is_attack),
            Self::SplashPower => {
                sum(&|label| label == "Splash attack power" || label.starts_with("Splash Damage"))
            }
            Self::Stat(index) => {
                let wanted = *labels.get(index)?;
                stats
                    .iter()
                    .filter(|(_, label)| label.trim() == wanted)
                    .filter_map(|(value, _)| figure(value))
                    .reduce(f64::max)
            }
        }
    }
}

/// Every stat line on an ability card, its phases' included.
fn ability_stats(ability: &crate::game::skills::Ability) -> Vec<&(String, String)> {
    ability
        .stats
        .iter()
        .chain(ability.stages.iter().flat_map(|stage| &stage.stats))
        .collect()
}

/// The effects abilities change, other than their attack power, sorted, so a sort can
/// name one by index.
fn stat_labels(catalog: &SkillCatalog) -> Vec<&str> {
    let labels: BTreeSet<&str> = catalog
        .abilities
        .values()
        .flat_map(ability_stats)
        .map(|(_, label)| label.trim())
        .filter(|label| !is_attack(label))
        .collect();
    labels.into_iter().collect()
}

/// Whether a stat line is damage the ability itself deals: a blow, projectile, explosion
/// or area. Buffs such as "Melee Damage - Base" change the hero's own attacks instead.
fn is_attack(label: &str) -> bool {
    label == "Splash attack power"
        || [
            "Projectile damage",
            "Explosion Damage",
            "Area Damage",
            "Splash Damage",
        ]
        .iter()
        .any(|name| label.starts_with(name))
}

/// The number a stat line shows, as "+10%", "-5" or "120 × 3" (counted three times).
fn figure(value: &str) -> Option<f64> {
    let (amount, times) = value.split_once('×').unwrap_or((value, "1"));
    let amount: f64 = amount.trim().trim_end_matches('%').parse().ok()?;
    let times: f64 = times.trim().parse().unwrap_or(1.);
    Some(amount * times)
}

/// An `f64` that sorts, for figures that are never NaN.
#[derive(PartialEq, PartialOrd)]
struct Ordered(f64);

impl Eq for Ordered {}

impl Ord for Ordered {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// What an ability needs before it can be used or switches on: "Always" when nothing.
fn enabling_conditions(ability: &crate::game::skills::Ability) -> impl Iterator<Item = &str> {
    let mut conditions = ability
        .conditions
        .iter()
        .chain(&ability.active_while)
        .map(String::as_str)
        .peekable();
    let always = conditions.peek().is_none().then_some("Always");
    always.into_iter().chain(conditions)
}

/// The class's name, such as "Sentinel".
fn class_name(subtype: &str) -> &str {
    crate::config::CLASSES
        .iter()
        .find(|class| class.0 == subtype)
        .map_or(subtype, |class| class.1)
}

/// The "Enabled if" menu's choices: "Always" first, then every condition some skill's
/// ability has, by name.
fn condition_choices(catalog: &SkillCatalog) -> Vec<String> {
    let found: std::collections::BTreeSet<&str> = catalog
        .skills
        .keys()
        .filter_map(|key| skill_ability(catalog, key))
        .flat_map(enabling_conditions)
        .collect();
    let always = found.contains("Always").then(|| "Always".to_owned());
    always
        .into_iter()
        .chain(
            found
                .into_iter()
                .filter(|condition| *condition != "Always")
                .map(str::to_owned),
        )
        .collect()
}

/// The battle ability a skill grants, if any.
fn skill_ability<'a>(
    catalog: &'a SkillCatalog,
    key: &str,
) -> Option<&'a crate::game::skills::Ability> {
    catalog
        .effects_at(key, 1)
        .iter()
        .find_map(|effect| catalog.abilities.get(effect.ability.as_ref()?))
}

/// Related words, so "heal", "healer" and "mending" all find healing skills, and
/// "splash damage" finds splash attacks. Stems match the start of words.
const SYNONYMS: &[&[&str]] = &[
    &[
        "heal",
        "mend",
        "restor",
        "recover",
        "replenish",
        "regenerat",
        "cure",
        "hit point",
        "health",
    ],
    &["damage", "attack", "power", "strike", "hit"],
    &["splash", "area", "cleave", "sweep"],
    &["speed", "movement", "fast", "quick", "haste", "march"],
    &[
        "morale",
        "rally",
        "inspir",
        "leadership",
        "fear",
        "scare",
        "terror",
    ],
    &[
        "defen", "armour", "armor", "block", "evasion", "protect", "shield", "parry",
    ],
    &[
        "ranged",
        "missile",
        "archer",
        "bow",
        "arrow",
        "projectile",
        "reload",
    ],
    &["charge", "impact"],
    &["fire", "burn", "flame", "ignit"],
    &["cooldown", "recharge"],
];
const STOP_WORDS: &[&str] = &[
    "a", "an", "the", "that", "does", "do", "with", "for", "skill", "skills", "and", "of",
];

/// Whether every word of the search finds the skill: in its name, description,
/// effects or ability details, directly or through a related word.
fn skill_matches(
    query: &str,
    catalog: &SkillCatalog,
    key: &str,
    skill: &crate::game::skills::Skill,
) -> bool {
    let words: Vec<String> = query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.len() > 1 && !STOP_WORDS.contains(word))
        .map(str::to_owned)
        .collect();
    if words.is_empty() {
        return true;
    }
    let mut text = format!(
        "{} {} {}",
        skill.title,
        skill.description,
        key.replace('_', " ")
    );
    for effect in catalog.effects_at(key, 1) {
        text.push(' ');
        text.push_str(&effect.label);
        if let Some(scope) = &effect.scope {
            text.push(' ');
            text.push_str(scope);
        }
    }
    if let Some(ability) = skill_ability(catalog, key) {
        text.push(' ');
        text.push_str(&ability.title);
        text.push(' ');
        text.push_str(&ability.kind);
        if let Some(description) = &ability.description {
            text.push(' ');
            text.push_str(description);
        }
        for condition in ability.conditions.iter().chain(&ability.active_while) {
            text.push(' ');
            text.push_str(condition);
        }
        let stages = ability.stages.iter().flat_map(|stage| &stage.stats);
        for (_, label) in ability.stats.iter().chain(stages) {
            text.push(' ');
            text.push_str(label);
        }
    }
    let text = text.to_lowercase();
    words.iter().all(|word| {
        let related = SYNONYMS.iter().find(|group| {
            group.iter().any(|stem| {
                (word.len() >= 3 && stem.starts_with(word.as_str())) || word.starts_with(stem)
            })
        });
        match related {
            Some(group) => {
                group.iter().any(|stem| text.contains(stem)) || text.contains(word.as_str())
            }
            None => text.contains(word.as_str()),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{ABILITY_GROUPS, ability_group, figure, is_attack, scope_group};

    #[test]
    fn attack_power_counts_only_damage_the_ability_deals() {
        assert!(is_attack("Splash attack power"));
        assert!(is_attack("Area Damage (1687 armour-piercing)"));
        assert!(is_attack("Projectile damage (0 armour-piercing)"));
        assert!(!is_attack("Melee Damage - Base"));
        assert!(!is_attack("Damage Resistance"));
    }

    #[test]
    fn stat_figures_read_as_numbers() {
        assert_eq!(figure("+10%"), Some(10.));
        assert_eq!(figure("-5"), Some(-5.));
        assert_eq!(figure("120 × 3"), Some(360.));
        assert_eq!(figure("Unbreakable"), None);
    }

    #[test]
    fn effect_scopes_fold_into_broad_groups() {
        for (scope, group) in [
            ("", Some("Self")),
            ("(own retinue)", Some("Own retinue")),
            ("(this army)", Some("Own army")),
            ("(own army)", Some("Own army")),
            ("(when commanding)", Some("When commanding")),
            ("(administered commandery)", Some("Administered commandery")),
            ("(local county)", Some("Local commandery")),
            ("(all commanderies)", Some("Faction-wide")),
            (
                "(only if this character is prime minister, heir or faction leader)",
                Some("Minister"),
            ),
            ("(enemy armies in local commandery)", Some("Enemies")),
        ] {
            assert_eq!(scope_group(scope), group, "{scope}");
        }
    }

    #[test]
    fn ability_types_fold_into_broad_groups() {
        for (kind, group) in [
            ("Melee Attack", "Melee attack"),
            ("Missile Attack (Targeted)", "Missile attack"),
            ("Area Attack (Cone)", "Area attack"),
            ("Splash Attack", "Area attack"),
            ("Active Buff (Single Target)", "Active buff"),
            ("Active Ability", "Active buff"),
            ("Instant HP Restoration (Self)", "Active buff"),
            ("Melee Debuff", "Active debuff"),
            ("Passive Melee Buff (Self)", "Passive buff"),
            ("Conditional Offence Buff (Self)", "Passive buff"),
            ("Conditional Enemy HP Debuff (Area)", "Passive debuff"),
            ("Mobile Cavalry Formation", "Formation"),
            ("Relationship Effect", "Other"),
        ] {
            assert_eq!(ability_group(kind), Some(group), "{kind}");
            assert!(ABILITY_GROUPS.contains(&group));
        }
        assert_eq!(ability_group(""), None);
    }
}
