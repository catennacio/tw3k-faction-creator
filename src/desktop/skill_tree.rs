//! The skill tree drawn on the character sheet, laid out like the game's: three rows of
//! five round skills joined by arrows, with a game-style card on hover.

use gpui::{
    AnyElement, Context, Div, FontWeight, ObjectFit, SharedString, Stateful, WeakEntity, Window,
    div, prelude::*, px, rgb,
};

use super::{
    CLASSES, Editor, GOLD, INK, LINE, PAPER, Popup, caption, col, picture, row_ui, ui_length,
};
use crate::{
    config::SkillTree,
    game::{
        field,
        skills::{Node, Preset, SkillCatalog},
    },
};

/// Node size and the gaps between columns and rows, at the default text size.
const NODE: f32 = 58.;
const ROW_GAP: f32 = 24.;
const IDLE_LINK: u32 = 0x516471;
use super::{FLAVOUR as DESCRIPTION, GAIN, LOSS};

/// The tabs under the attributes on the character sheet.
/// Where a skill tree is drawn: on the character sheet, in the skill picker (showing the
/// previewed template if there is one), or in the picker showing the character's saved tree
/// for comparison with a previewed template.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TreeView {
    Sheet,
    Picker,
    Saved,
}

impl TreeView {
    fn id(self) -> &'static str {
        match self {
            TreeView::Sheet => "sheet",
            TreeView::Picker => "picker",
            TreeView::Saved => "saved",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SheetTab {
    #[default]
    Skills,
    Military,
}

impl Editor {
    /// The skill tree the edited character uses in the current campaign mode, and any
    /// skills swapped into it.
    pub(super) fn current_skill_tree(
        &self,
        picker: bool,
    ) -> Option<(&SkillCatalog, &Preset, Option<&SkillTree>)> {
        let catalog = self.skill_catalog().ok()?;
        let build = self.character();
        let mode = self.attribute_mode;
        let saved = build.skill_trees.get(&mode);
        if let Some(key) = self.skill_template_preview.as_ref().filter(|_| picker) {
            let preset = if key.is_empty() {
                catalog.default_preset(&build.subtype, mode)
            } else {
                catalog.preset(key, mode)
            }?;
            return Some((catalog, preset, None));
        }
        let preset = match saved {
            Some(project) => catalog.preset(&project.preset, mode),
            None => catalog.default_preset(&build.subtype, mode),
        }?;
        Some((catalog, preset, saved))
    }

    /// The level each skill node on the character sheet is learned at: what the character
    /// holds once the campaign starts, as the export sets it up for their starting rank,
    /// or with At lv10 on, every skill the tree can reach by rank 10 at its highest level.
    /// The skill picker always shows the starting points saved in the tree.
    pub(super) fn learned_levels<'a>(
        &self,
        catalog: &'a SkillCatalog,
        preset: &'a Preset,
        saved: Option<&'a SkillTree>,
        picker: bool,
    ) -> std::collections::BTreeMap<&'a str, i64> {
        let mode = self.attribute_mode;
        let saved_points = || {
            preset
                .nodes(mode)
                .map(|node| (node.key(), node.starting_points(saved)))
                .filter(|(_, points)| *points > 0)
                .collect()
        };
        if picker {
            return saved_points();
        }
        if self.attributes_at_lv10 {
            return catalog
                .fully_learned(preset, saved, mode, self.character_starting_rank())
                .into_iter()
                .map(|(node, _, level)| (node.key(), level))
                .collect();
        }
        let unsaved;
        let project = match saved {
            Some(tree) => tree,
            None => {
                unsaved = SkillTree {
                    preset: preset.key().into(),
                    replacements: Default::default(),
                    starting_points: Default::default(),
                };
                &unsaved
            }
        };
        crate::export::skill_trees::held_at_start(
            catalog,
            preset,
            project,
            mode,
            self.character_starting_rank(),
            self.seat() != super::Seat::Founder,
        )
        .map(|held| held.into_iter().filter(|(_, points)| *points > 0).collect())
        .unwrap_or_else(|_| saved_points())
    }

    /// The Skills and Military tabs on the character sheet, each half the sheet's width.
    /// There is no Edit button: clicking a skill or a unit slot opens its picker.
    fn sheet_tabs(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let read_only = self.character_read_only();
        let tab = |kind: SheetTab, title: &'static str, cx: &mut Context<Self>| {
            let active = self.sheet_tab == kind;
            row_ui()
                .id(SharedString::from(format!("sheet-tab-{title}")))
                .when(read_only, |header| {
                    header.tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(
                            "To change, click the Edit button to enter Edit mode",
                        )
                        .build(window, cx)
                    })
                })
                .flex_1()
                .min_w_0()
                .h(ui_length(34.))
                .gap_2()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .rounded_t(px(4.))
                .border_b_2()
                .map(|header| {
                    if active {
                        header.bg(rgb(super::LIFT)).border_color(rgb(GOLD))
                    } else {
                        header
                            .border_color(rgb(LINE))
                            .hover(|style| style.bg(rgb(super::CARD)))
                    }
                })
                .child(
                    div()
                        .text_size(ui_length(super::TEXT_BODY))
                        .font_weight(FontWeight::EXTRA_BOLD)
                        .text_color(rgb(if active { GOLD } else { super::MUTED }))
                        .child(title.to_uppercase()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.sheet_tab = kind;
                    cx.notify();
                }))
        };
        row_ui()
            .w(px(width))
            .max_w_full()
            .gap(px(20. * self.text_size.factor()))
            .items_end()
            .child(tab(SheetTab::Skills, "Skills", cx))
            .child(tab(SheetTab::Military, "Military", cx))
    }

    /// The tabbed panel under the attributes: the skill tree or the retinue. Both keep at
    /// least the tree's height so switching tabs doesn't move the sheet.
    pub(super) fn skill_tree_panel(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let factor = self.text_size.factor();
        let sheet_width = width.clamp(1., super::attribute_preview::SHEET_DETAILS_WIDTH * factor);
        let tree_height = (3. * NODE + 2. * ROW_GAP) * factor;
        let content = match self.sheet_tab {
            SheetTab::Skills => self.skill_board(width, TreeView::Sheet, cx),
            SheetTab::Military => self.retinue_overview(sheet_width, cx).into_any_element(),
        };
        col()
            .pt_2()
            .gap_3()
            .child(self.sheet_tabs(sheet_width, cx))
            .child(div().min_h(px(tree_height)).child(content))
    }

    pub(super) fn picker_node<'a>(
        &self,
        preset: &'a Preset,
        saved: Option<&SkillTree>,
    ) -> Option<&'a Node> {
        let nodes = || preset.nodes(self.attribute_mode).filter(|n| n.visible());
        nodes()
            .find(|n| Some(n.key()) == self.skill_node.as_deref())
            .or_else(|| nodes().find(|n| n.starting_points(saved) > 0))
            .or_else(|| nodes().next())
    }

    pub(super) fn skill_board(
        &self,
        available_width: f32,
        view: TreeView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let picker = view != TreeView::Sheet;
        let Some((catalog, preset, saved)) = self.current_skill_tree(view == TreeView::Picker)
        else {
            return col()
                .pt_2()
                .gap_2()
                .child(caption("No skill tree in the selected campaign mode."))
                .into_any_element();
        };
        let mode = self.attribute_mode;
        let learned = self.learned_levels(catalog, preset, saved, picker);
        let nodes: Vec<&Node> = preset.nodes(mode).filter(|node| node.visible()).collect();
        let mut columns: Vec<f64> = nodes.iter().map(|node| node.position().1).collect();
        columns.sort_by(f64::total_cmp);
        columns.dedup();
        let mut rows: Vec<f64> = nodes.iter().map(|node| node.position().0).collect();
        rows.sort_by(f64::total_cmp);
        rows.dedup();
        let factor = self.text_size.factor();
        let count = columns.len().max(1) as f32;
        let (size, column_gap) = if picker {
            let min_gap = 10. * factor;
            // Keep rare wide trees scrollable instead of shrinking nodes below a usable target.
            let node_size =
                ((available_width - (count - 1.) * min_gap) / count).clamp(44., 80. * factor);
            // Spread the columns so the tree spans the panel's width.
            let gap = ((available_width - count * node_size) / (count - 1.).max(1.)).max(min_gap);
            (node_size, gap)
        } else {
            let node_size = NODE * factor;
            let width = available_width.min(super::attribute_preview::SHEET_DETAILS_WIDTH * factor);
            let gap = ((width - count * node_size) / (count - 1.).max(1.)).max(8. * factor);
            (node_size, gap)
        };
        let row_gap = if picker { 28. } else { ROW_GAP } * factor;
        let cell = |node: &Node| {
            let (tier, indent) = node.position();
            let column = columns
                .iter()
                .position(|c| *c == indent)
                .unwrap_or_default();
            let row = rows.iter().position(|r| *r == tier).unwrap_or_default();
            (
                column as f32 * (size + column_gap),
                row as f32 * (size + row_gap),
            )
        };
        let tone = CLASSES
            .iter()
            .find(|class| class.0 == self.character().subtype)
            .map_or(GOLD, |class| class.3);
        let mut board = div()
            .relative()
            .flex_shrink_0()
            .w(px(
                columns.len().max(1) as f32 * (size + column_gap) - column_gap
            ))
            .h(px(rows.len().max(1) as f32 * (size + row_gap) - row_gap));
        // Links first, so the skills draw over them.
        for link in preset.links(mode) {
            let (Some(parent), Some(child)) = (
                nodes.iter().find(|n| n.key() == field(link, "parent_key")),
                nodes.iter().find(|n| n.key() == field(link, "child_key")),
            ) else {
                continue;
            };
            let (from, to) = (cell(parent), cell(child));
            let colour = if learned.contains_key(parent.key()) && learned.contains_key(child.key())
            {
                tone
            } else {
                IDLE_LINK
            };
            board = board.child(connector(from, to, size, colour));
        }
        let editor = cx.weak_entity();
        let selected = (view == TreeView::Picker)
            .then(|| self.picker_node(preset, saved))
            .flatten()
            .map(Node::key);
        for node in &nodes {
            let (x, y) = cell(node);
            board = board.child(
                self.skill_node(
                    catalog,
                    node,
                    saved,
                    learned.contains_key(node.key()),
                    tone,
                    size,
                    view,
                    selected == Some(node.key()),
                    editor.clone(),
                    cx,
                )
                .absolute()
                .left(px(x))
                .top(px(y)),
            );
        }
        div()
            .id(SharedString::from(format!("{}-tree-board", view.id())))
            .w_full()
            .min_w_0()
            .overflow_x_scroll()
            .child(board)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn skill_node(
        &self,
        catalog: &SkillCatalog,
        node: &Node,
        project: Option<&SkillTree>,
        starting: bool,
        tone: u32,
        size: f32,
        view: TreeView,
        selected: bool,
        editor: WeakEntity<Editor>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let current = node.chosen(project);
        let icon = catalog
            .skills
            .get(current)
            .and_then(|skill| skill.icon.as_ref())
            .and_then(|(index, path)| self.catalog_art(*index, path));
        let swapped = node.skill() != current;
        let key = node.key().to_owned();
        div()
            .id(gpui::SharedString::from(format!(
                "{}-skill-{key}",
                view.id()
            )))
            .size(px(size))
            .rounded_full()
            .border_2()
            .border_color(rgb(if swapped {
                GOLD
            } else if starting {
                tone
            } else {
                LINE
            }))
            .when(selected, |n| n.border(px(3.)).border_color(rgb(PAPER)))
            .bg(rgb(INK))
            .overflow_hidden()
            .when(
                view != TreeView::Saved && !self.character_read_only(),
                |circle| circle.cursor_pointer(),
            )
            .child(
                div()
                    .size_full()
                    .flex()
                    .when(!starting, |art| art.opacity(0.45))
                    .child(picture(icon, "◇", ObjectFit::Contain)),
            )
            .when(!starting, |circle| {
                circle.child(
                    div()
                        .absolute()
                        .right_0()
                        .bottom_0()
                        .text_size(px(size * 0.26))
                        .child("🔒"),
                )
            })
            .tooltip(
                SkillCard {
                    editor,
                    node: key.clone(),
                    view,
                    candidate: None,
                }
                .builder(),
            )
            .when(
                view != TreeView::Saved && !self.character_read_only(),
                |button| {
                    let activate =
                        move |this: &mut Editor, window: &mut Window, cx: &mut Context<Editor>| {
                            if view == TreeView::Sheet {
                                this.open_popup(Popup::Skills, window, cx);
                            }
                            this.skill_node = Some(key.clone());
                            this.skill_candidate = None;
                            this.set_results_page(0);
                            this.reveal_passes = super::lazy_cards::REVEAL_PASSES;
                            cx.notify();
                        };
                    let click = activate.clone();
                    button
                        .tab_index(0)
                        .focus(|s| s.border_color(rgb(PAPER)))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            cx.stop_propagation();
                            click(s, w, cx);
                        }))
                        .on_key_down(cx.listener(move |s, event: &gpui::KeyDownEvent, w, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                cx.stop_propagation();
                                activate(s, w, cx);
                            }
                        }))
                },
            )
    }
}

/// A line between two skills with an arrow at the child's end. Links in the game's trees
/// join neighbours in the same row or column.
fn connector(from: (f32, f32), to: (f32, f32), size: f32, colour: u32) -> Div {
    let half = size / 2.;
    let arrow = |glyph: &'static str| {
        div()
            .absolute()
            .text_size(px(10.))
            .line_height(px(10.))
            .text_color(rgb(colour))
            .child(glyph)
    };
    if (from.1 - to.1).abs() < 0.5 {
        // Same row.
        let (left, right) = (from.0.min(to.0) + size, from.0.max(to.0));
        let y = from.1 + half;
        let toward_left = to.0 < from.0;
        div()
            .absolute()
            .left(px(left))
            .top(px(y - 1.))
            .w(px((right - left).max(0.)))
            .h(px(2.))
            .bg(rgb(colour))
            .child(if toward_left {
                arrow("◀").left(px(-1.)).top(px(-4.))
            } else {
                arrow("▶").right(px(-1.)).top(px(-4.))
            })
    } else {
        // Same column.
        let (top, bottom) = (from.1.min(to.1) + size, from.1.max(to.1));
        let x = from.0 + half;
        let toward_top = to.1 < from.1;
        div()
            .absolute()
            .left(px(x - 1.))
            .top(px(top))
            .w(px(2.))
            .h(px((bottom - top).max(0.)))
            .bg(rgb(colour))
            .child(if toward_top {
                arrow("▲").left(px(-4.)).top(px(-2.))
            } else {
                arrow("▼").left(px(-4.)).bottom(px(-2.))
            })
    }
}

/// The game-style card for a skill: its icon and name, each effect with its icon, and the
/// skill's description.
#[derive(Clone)]
pub(super) struct SkillCard {
    editor: WeakEntity<Editor>,
    node: String,
    view: TreeView,
    /// A skill other than the slot's own, as previewed from the picker.
    candidate: Option<String>,
}

impl SkillCard {
    /// The card for `skill` placed in the picker's slot `node`.
    pub(super) fn candidate(editor: WeakEntity<Editor>, node: &str, skill: &str) -> Self {
        Self {
            editor,
            node: node.to_owned(),
            view: TreeView::Picker,
            candidate: Some(skill.to_owned()),
        }
    }

    /// Shows the slot's chosen skill as it stands, not as a replacement preview.
    pub(super) fn current(mut self) -> Self {
        self.candidate = None;
        self
    }

    pub(super) fn builder(self) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView {
        move |_, cx| cx.new(|_| self.clone()).into()
    }
}

impl Render for SkillCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(editor) = self.editor.upgrade() else {
            return col();
        };
        // The window's width in the default pixels card widths are given in.
        let room = f32::from(window.viewport_size().width) / f32::from(window.rem_size()) * 16.;
        skill_details(
            editor.read(cx),
            &self.node,
            self.candidate.as_deref(),
            self.view,
            false,
            Some(room),
        )
    }
}

/// The skill in a tree slot as the game shows it: the skill's card, then a card for each
/// battle ability it grants. `wide` fills the container instead of a hover card's width.
/// `room` is the window's width in default pixels, for a hover card: an ability that
/// changes over time widens its card, and the cards sit side by side when they fit.
pub(super) fn skill_details(
    editor: &Editor,
    node_key: &str,
    candidate: Option<&str>,
    view: TreeView,
    wide: bool,
    room: Option<f32>,
) -> Div {
    let cards = col().gap_2();
    let card = super::hover_card::frame().gap_3();
    let card = if wide {
        card.w_full()
    } else {
        card.w(ui_length(380.))
    };
    {
        let Some((catalog, preset, saved)) = editor.current_skill_tree(view == TreeView::Picker)
        else {
            return cards;
        };
        let Some(node) = preset
            .nodes(editor.attribute_mode)
            .find(|node| node.key() == node_key)
        else {
            return cards;
        };
        let current = candidate.unwrap_or_else(|| node.chosen(saved));
        let Some(skill) = catalog.skills.get(current) else {
            return cards;
        };
        let at_lv10 = editor.attributes_at_lv10 && view == TreeView::Sheet;
        let starting_points = if view == TreeView::Sheet {
            editor
                .learned_levels(catalog, preset, saved, false)
                .get(node.key())
                .copied()
                .unwrap_or_default()
        } else {
            node.starting_points(saved)
        };
        let effects = catalog.effects_at(current, starting_points);
        let abilities: Vec<_> = effects
            .iter()
            .filter_map(|effect| catalog.abilities.get(effect.ability.as_ref()?))
            .collect();
        let icon = skill
            .icon
            .as_ref()
            .and_then(|(index, path)| editor.catalog_art(*index, path));
        let mode = editor.attribute_mode;
        let parent_names = |keys: &std::collections::BTreeSet<&str>| {
            preset
                .nodes(mode)
                .filter(|n| keys.contains(n.key()))
                .map(|n| {
                    let key = n.chosen(saved);
                    catalog
                        .skills
                        .get(key)
                        .map_or_else(|| key.to_owned(), |skill| skill.title.clone())
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut requirements = Vec::new();
        if at_lv10 && starting_points > 0 {
            requirements.push("Learned by rank 10".to_owned());
        } else if starting_points > 0 {
            requirements.push(format!(
                "Learned at starting rank {}",
                editor.character_starting_rank()
            ));
        } else if let Some(rule) = preset.prerequisites(mode).get(node.key()) {
            if !rule.required.is_empty() {
                requirements.push(format!("Learn all of {}", parent_names(&rule.required)));
            }
            if rule.minimum > 0 {
                requirements.push(format!(
                    "Learn {} of these linked skills · {}",
                    rule.minimum,
                    parent_names(&rule.alternatives)
                ));
            }
        }
        if skill.rank > 0 {
            requirements.push(format!("Requires rank {}", skill.rank + 1));
        }
        let card = card
            .child(
                row_ui()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .size(ui_length(52.))
                            .flex_shrink_0()
                            .rounded_full()
                            .border_2()
                            .border_color(rgb(PAPER))
                            .bg(rgb(INK))
                            .overflow_hidden()
                            .child(picture(icon, "◇", ObjectFit::Contain)),
                    )
                    .child(
                        col()
                            .gap_1()
                            .child(
                                super::body(skill.title.to_uppercase())
                                    .text_size(ui_length(super::TEXT_NAME))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(PAPER)),
                            )
                            .when_some(skill.unique_to.as_deref(), |title, officer| {
                                title.child(
                                    caption(format!("Unique to {officer}")).text_color(rgb(GOLD)),
                                )
                            }),
                    ),
            )
            .children(requirements.into_iter().map(caption))
            .children(effects.iter().map(|effect| {
                super::hover_card::effect_row(
                    editor,
                    effect.icon.as_ref(),
                    &effect.label,
                    effect.scope.as_deref(),
                )
            }))
            .when(!skill.description.trim().is_empty(), |card| {
                card.child(
                    div().pt_2().border_t_1().border_color(rgb(LINE)).child(
                        super::hover_card::description(&skill.description)
                            .italic()
                            .text_color(rgb(DESCRIPTION)),
                    ),
                )
            });
        // Phases of an ability that changes over time sit two to a row in a hover card,
        // so a long one stays on screen.
        let stage_columns = if !wide && abilities.iter().any(|a| a.stages.len() > 1) {
            2
        } else {
            1
        };
        let side_by_side = stage_columns > 1
            && room.is_some_and(|room| room >= 380. + ability_card_width(stage_columns) + 48.);
        let cards = if side_by_side {
            row_ui().gap_2().items_start()
        } else {
            cards
        };
        cards.child(card).children(
            abilities.into_iter().map(|ability| {
                ability_card(editor, ability, &skill.description, wide, stage_columns)
            }),
        )
    }
}

/// The game's ability card: icon, name and type, when it can be used, its stat changes,
/// and its duration and cooldown.
/// `skill_description` is the granting skill's own text, which the card leaves out when the
/// ability says the same. Phases of an ability that changes over time lay out in
/// `stage_columns` columns, and a hover card widens to hold them.
/// A hover ability card's width in default pixels: wider for each extra column of phases.
fn ability_card_width(stage_columns: u16) -> f32 {
    380. + 320. * f32::from(stage_columns.max(1) - 1)
}

pub(super) fn ability_card(
    editor: &Editor,
    ability: &crate::game::skills::Ability,
    skill_description: &str,
    wide: bool,
    stage_columns: u16,
) -> Div {
    let icon = ability
        .icon
        .as_ref()
        .and_then(|(index, path)| editor.catalog_art(*index, path));
    let divider = || div().h(px(1.)).bg(rgb(LINE));
    // A figure's value sits right-aligned in its own column, as on the game's card.
    let figure = |value: String, label: String, tone: u32| {
        row_ui()
            .gap_3()
            .child(
                row_ui()
                    .w(ui_length(64.))
                    .flex_shrink_0()
                    .justify_end()
                    .child(
                        super::body(value)
                            .text_color(rgb(tone))
                            .font_weight(gpui::FontWeight::BOLD),
                    ),
            )
            .child(super::body(label).text_color(rgb(PAPER)))
    };
    // A stat change: gains green, losses red, plain figures such as damage left white.
    let stat = |(value, label): &(String, String)| {
        let tone = if value.starts_with('-') {
            LOSS
        } else if value.starts_with('+') {
            GAIN
        } else {
            PAPER
        };
        figure(value.clone(), label.clone(), tone)
    };
    // An effect beyond stat changes, such as "Unbreakable", in green under the stat names.
    let behaviour = |line: &String| {
        row_ui()
            .gap_3()
            .child(div().w(ui_length(64.)).flex_shrink_0())
            .child(super::body(line.clone()).text_color(rgb(GAIN)))
    };
    let heading_owned = |text: String| {
        super::body(text)
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(rgb(PAPER))
    };
    let heading = |text: &'static str| heading_owned(text.to_owned());
    let metres = |value: f64| format!("{}m", (value * 10.).round() / 10.);
    let mut reach = Vec::new();
    if let Some(range) = ability.cast_range {
        reach.push((metres(range), "Target range".to_owned()));
    }
    if let Some(range) = ability.effect_range {
        reach.push((metres(range), "Effect range".to_owned()));
    } else if ability.affects == ["Self"] {
        reach.push(("Self".to_owned(), "Effect range".to_owned()));
    }
    let count = |units: i64| {
        if units < 0 {
            "All".to_owned()
        } else {
            units.to_string()
        }
    };
    if let Some(units) = ability.affected.0 {
        reach.push((count(units), "Allied units affected".to_owned()));
    }
    if let Some(units) = ability.affected.1 {
        reach.push((count(units), "Enemy units affected".to_owned()));
    }
    let mut aims = Vec::new();
    if !ability.targets.is_empty() {
        aims.push(format!("Targets: {}", ability.targets.join(", ")));
    }
    if !ability.affects.is_empty() {
        aims.push(format!("Affects: {}", ability.affects.join(", ")));
    }
    if let Some(rule) = ability.target_rule() {
        aims.push(format!("Works on: {rule}"));
    }
    if !ability.target_conditions.is_empty() {
        aims.push(format!(
            "Targets must be: {}",
            ability.target_conditions.join(", ")
        ));
    }
    let mut timing = Vec::new();
    if let Some(duration) = ability.duration {
        timing.push((format!("{duration}s"), "Duration".to_owned()));
    }
    if let Some(cooldown) = ability.cooldown {
        timing.push((format!("{cooldown}s"), "Cooldown".to_owned()));
    }
    if let Some(uses) = ability.uses {
        timing.push((uses.to_string(), "Uses per battle".to_owned()));
    }
    // A passive ability with limited uses or a trigger turns on by itself when its
    // moment comes; any other passive ability is on for the whole battle.
    let activation = ability.passive.then(|| {
        if ability.uses.is_some() || !ability.active_while.is_empty() {
            "Activates automatically"
        } else {
            "Always active"
        }
    });
    let frame = super::hover_card::frame();
    if wide {
        frame.w_full()
    } else {
        frame.w(ui_length(ability_card_width(stage_columns)))
    }
    .gap_3()
    .child(
        row_ui()
            .gap_3()
            .items_center()
            .child(
                div()
                    .size(ui_length(52.))
                    .flex_shrink_0()
                    .rounded_full()
                    .overflow_hidden()
                    .child(picture(icon, "◇", ObjectFit::Contain)),
            )
            .child(
                col()
                    .gap_1()
                    .child(
                        super::body(ability.title.to_uppercase())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(PAPER)),
                    )
                    .when(!ability.kind.is_empty(), |title| {
                        title.child(super::body(ability.kind.clone()).text_color(rgb(PAPER)))
                    })
                    .when_some(activation, |title, activation| {
                        title.child(caption(activation))
                    }),
            ),
    )
    .when_some(
        ability
            .description
            .as_deref()
            .filter(|text| !text.trim().is_empty() && text.trim() != skill_description.trim()),
        |card, text| {
            card.child(
                super::hover_card::description(text)
                    .italic()
                    .text_color(rgb(DESCRIPTION)),
            )
        },
    )
    .when(!ability.conditions.is_empty(), |card| {
        card.child(
            col().gap_1().child(heading("Can target if:")).children(
                ability
                    .conditions
                    .iter()
                    .map(|condition| super::body(condition.clone()).text_color(rgb(PAPER))),
            ),
        )
    })
    .when(!ability.active_while.is_empty(), |card| {
        card.child(
            col().gap_1().child(heading("Enabled if:")).children(
                ability
                    .active_while
                    .iter()
                    .map(|condition| super::body(condition.clone()).text_color(rgb(PAPER))),
            ),
        )
    })
    .when(
        !ability.stats.is_empty() || !ability.behaviours.is_empty(),
        |card| {
            card.child(divider()).child(
                col()
                    .gap_1()
                    .children(ability.stats.iter().map(stat))
                    .children(ability.behaviours.iter().map(behaviour)),
            )
        },
    )
    .when(!reach.is_empty() || !aims.is_empty(), |card| {
        card.child(divider()).child(
            col()
                .gap_1()
                .children(
                    aims.into_iter()
                        .map(|line| super::body(line).text_color(rgb(PAPER))),
                )
                .children(
                    reach
                        .into_iter()
                        .map(|(value, label)| figure(value, label, PAPER)),
                ),
        )
    })
    .when(!ability.stages.is_empty(), |card| {
        // Each phase replaces the one before; the game heads each with its length, and
        // the last, which lasts until the ability ends, with ∞.
        let seconds = |t: f64| format!("{}s", (t * 10.).round() / 10.);
        let stages = ability.stages.iter().enumerate().map(|(index, stage)| {
            let length = stage.duration.map_or_else(|| "∞".to_owned(), seconds);
            col()
                .gap_1()
                .child(heading_owned(format!("Phase {} ({length})", index + 1)))
                .children(stage.stats.iter().map(stat))
                .children(stage.behaviours.iter().map(behaviour))
        });
        card.child(divider()).child(
            div()
                .grid()
                .grid_cols(stage_columns)
                .gap_x_4()
                .gap_y_2()
                .items_start()
                .children(stages),
        )
    })
    .when_some(ability.damage_scaled_for, |card, size| {
        card.child(caption(format!(
            "Damage at {size} unit size, as set in the game's options"
        )))
    })
    .when(!timing.is_empty(), |card| {
        card.child(divider()).child(
            col().gap_1().children(
                timing
                    .into_iter()
                    .map(|(value, label)| figure(value, label, super::MUTED)),
            ),
        )
    })
}
