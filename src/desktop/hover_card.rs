//! Hover cards with the full details of a selected career or trait.

use gpui::{Context, Div, ObjectFit, WeakEntity, Window, div, prelude::*, px, rgb};

use super::{CARD, Editor, GOLD, LINE, PAPER, body, caption, col, picture, row_ui, ui_length};

pub(super) use super::FLAVOUR;

pub(super) fn divider() -> Div {
    div().h(px(1.)).w_full().bg(rgb(LINE))
}

/// Effect lines as the game's tooltips draw them: each effect's icon, its text, and the
/// condition it applies under on a second line.
pub(super) fn game_effect_lines<'a>(
    editor: &Editor,
    lines: impl IntoIterator<Item = &'a crate::game::EffectLine>,
) -> Div {
    col().gap_2().children(lines.into_iter().map(|line| {
        effect_row(
            editor,
            line.icon.as_ref(),
            &line.label,
            line.scope.as_deref(),
        )
    }))
}

/// One effect: its icon, its text, and its scope underneath.
pub(super) fn effect_row(
    editor: &Editor,
    icon: Option<&(usize, String)>,
    label: &str,
    scope: Option<&str>,
) -> Div {
    row_ui()
        .gap_3()
        .items_center()
        .child(div().size(ui_length(30.)).flex_shrink_0().child(picture(
            icon.and_then(|(index, path)| editor.catalog_art(*index, path)),
            "•",
            ObjectFit::Contain,
        )))
        .child(
            col()
                .flex_1()
                .min_w_0()
                .child(description(label).text_color(rgb(PAPER)))
                .when_some(scope, |text, scope| {
                    text.child(description(scope).text_color(rgb(super::MUTED)))
                }),
        )
}

/// The frame shared by every hover card. Tooltips are laid out at their minimum content
/// size, so the card needs a definite width for long text to wrap to a consistent height.
pub(super) fn frame() -> Div {
    col()
        .w(ui_length(360.))
        .p_3()
        .gap_2()
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgb(LINE))
        .rounded(px(super::PANEL_RADIUS))
        .shadow_lg()
}

pub(super) fn description(text: &str) -> Div {
    body(text.to_owned()).w_full().flex_shrink_0()
}

#[derive(Clone)]
pub(super) enum Subject {
    Career(String),
    /// A class and what it excels at, headed by legendary standing when it applies.
    Class(String),
    Trait(String),
}

#[derive(Clone)]
pub(super) struct HoverCard {
    editor: WeakEntity<Editor>,
    subject: Subject,
}

impl HoverCard {
    pub(super) fn new(editor: WeakEntity<Editor>, subject: Subject) -> Self {
        Self { editor, subject }
    }

    /// A tooltip builder for `StatefulInteractiveElement::tooltip`.
    pub(super) fn builder(self) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView {
        move |_, cx| cx.new(|_| self.clone()).into()
    }
}

impl Render for HoverCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(editor) = self.editor.upgrade() else {
            return frame();
        };
        subject_details(editor.read(cx), &self.subject, false)
    }
}

/// A career or trait as the game's card shows it. `wide` fills the container instead of a
/// hover card's width.
pub(super) fn subject_details(editor: &Editor, subject: &Subject, wide: bool) -> Div {
    let card = frame();
    let width = |card: Div, hover: f32| {
        if wide {
            card.w_full()
        } else {
            card.w(ui_length(hover))
        }
    };
    let heading = |text: String| {
        body(text)
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(rgb(PAPER))
    };
    {
        match subject {
            Subject::Career(key) => {
                let Some(career) = editor
                    .available_careers()
                    .and_then(|careers| careers.as_ref().ok())
                    .and_then(|careers| careers.iter().find(|career| &career.key == key))
                else {
                    return card;
                };
                // As in the game's character card: the career with each effect, then its
                // description. The class and legendary standing hover on the class instead.
                width(card, 430.)
                    .gap_3()
                    .child(
                        col()
                            .gap_2()
                            .child(
                                col()
                                    .child(heading(career.title.to_uppercase()))
                                    // A historical career names its character, as its card does.
                                    .when_some(
                                        key.split_once("_career_historical_")
                                            .map(|(_, name)| crate::portraits::words(name)),
                                        |title, name| {
                                            title.child(
                                                row_ui()
                                                    .items_center()
                                                    .gap_1()
                                                    .child(caption(name))
                                                    .when_some(
                                                        editor.career_class(key),
                                                        |line, class| {
                                                            line.child(super::dot(class.3, 7.))
                                                        },
                                                    ),
                                            )
                                        },
                                    ),
                            )
                            .child(game_effect_lines(editor, &career.lines)),
                    )
                    .when(!career.description.is_empty(), |card| {
                        card.child(divider()).child(
                            description(&career.description)
                                .italic()
                                .text_color(rgb(FLAVOUR)),
                        )
                    })
            }
            Subject::Class(subtype) => {
                let class = super::CLASSES
                    .iter()
                    .find(|class| class.0 == subtype)
                    .map_or("", |class| class.1);
                let class_text = editor
                    .library
                    .as_ref()
                    .and_then(|library| library.class_text.get(subtype.as_str()));
                // The class and what it excels at, as the game's character card has them.
                width(card, 420.)
                    .gap_1()
                    .when(!class.is_empty(), |card| {
                        card.child(heading(class.to_uppercase()))
                    })
                    .when_some(class_text, |card, text| {
                        card.child(description(text).text_color(rgb(PAPER)))
                    })
            }
            Subject::Trait(key) => {
                let Some(item) = editor
                    .character_catalog()
                    .ok()
                    .and_then(|catalog| catalog.traits.as_ref().ok())
                    .and_then(|traits| traits.iter().find(|item| &item.key == key))
                else {
                    return card;
                };
                let icon = item
                    .icon
                    .as_deref()
                    .and_then(|path| editor.catalog_art(item.icon_source, path));
                // As in the game: icon and name, each effect with its icon and scope, the
                // opinions the trait brings, then the description.
                width(card, 400.)
                    .gap_3()
                    .child(
                        row_ui()
                            .gap_3()
                            .items_center()
                            .child(div().flex_shrink_0().size(ui_length(48.)).child(picture(
                                icon,
                                "◇",
                                ObjectFit::Contain,
                            )))
                            .child(
                                body(item.title.to_uppercase())
                                    .text_size(ui_length(super::TEXT_NAME))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(PAPER)),
                            ),
                    )
                    .child(game_effect_lines(editor, &item.lines))
                    .when(!item.opinions.is_empty(), |card| {
                        card.child(divider()).child(col().gap_1().children(
                            item.opinions.iter().map(|(title, liked)| {
                                row_ui()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div()
                                            .w(ui_length(18.))
                                            .flex_shrink_0()
                                            .text_color(rgb(if *liked {
                                                super::GAIN
                                            } else {
                                                super::LOSS
                                            }))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .child(if *liked { "✓" } else { "✗" }),
                                    )
                                    .child(body(title.clone()).text_color(rgb(PAPER)))
                            }),
                        ))
                    })
                    .when(!item.description.is_empty(), |card| {
                        card.child(divider()).child(
                            description(&item.description)
                                .italic()
                                .text_color(rgb(FLAVOUR)),
                        )
                    })
            }
        }
    }
}

/// A titled list of labelled values, such as where an attribute's points come from.
#[derive(Clone)]
pub(super) struct Breakdown {
    title: String,
    lines: Vec<(String, String)>,
    total: String,
    /// What the total does in the campaign.
    effects: Option<CampaignEffects>,
}

/// An attribute's campaign effects, laid out like the game's attribute tooltip.
#[derive(Clone)]
pub(super) struct CampaignEffects {
    pub(super) heading: String,
    pub(super) rows: Vec<AttributeEffectRow>,
    /// The game's description of the attribute, in gold italics at the bottom.
    pub(super) description: Option<String>,
}

#[derive(Clone)]
pub(super) struct AttributeEffectRow {
    pub(super) icon: Option<String>,
    pub(super) label: String,
    pub(super) scope: Option<String>,
    /// Whether the value helps: a green badge, otherwise red.
    pub(super) good: bool,
}

/// The game's green and red effect badges, and their pale rim.
const GOOD_BADGE: u32 = 0x2f9a2c;
const BAD_BADGE: u32 = 0xb0322a;
const BADGE_RIM: u32 = 0xe6e4d8;

impl AttributeEffectRow {
    fn render(&self) -> Div {
        // The game sets the value, such as "+5" or "-8%", in bold.
        let value_end = self
            .label
            .split_once(' ')
            .filter(|(value, _)| {
                value.starts_with(['+', '-']) || value.starts_with(char::is_numeric)
            })
            .map_or(0, |(value, _)| value.len());
        let label = gpui::StyledText::new(self.label.clone()).with_highlights([(
            0..value_end,
            gpui::HighlightStyle {
                font_weight: Some(gpui::FontWeight::BOLD),
                ..Default::default()
            },
        )]);
        row_ui()
            .w_full()
            .gap_2()
            .items_start()
            .child(
                div()
                    .size(ui_length(28.))
                    .flex_shrink_0()
                    .rounded_full()
                    .border(px(1.5))
                    .border_color(rgb(BADGE_RIM))
                    .bg(rgb(if self.good { GOOD_BADGE } else { BAD_BADGE }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(ui_length(22.)).child(picture(
                        self.icon.clone(),
                        "•",
                        ObjectFit::Contain,
                    ))),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .pt(px(4.))
                    .child(
                        div()
                            .w_full()
                            .text_size(ui_length(super::TEXT_BODY))
                            .text_color(rgb(PAPER))
                            .child(label),
                    )
                    .when_some(self.scope.as_deref(), |text, scope| {
                        text.children(
                            scope
                                .lines()
                                .map(|line| description(line).text_color(rgb(super::MUTED))),
                        )
                    }),
            )
    }
}

impl Breakdown {
    pub(super) fn new(title: String, lines: Vec<(String, String)>, total: String) -> Self {
        Self {
            title,
            lines,
            total,
            effects: None,
        }
    }

    pub(super) fn effects(mut self, effects: CampaignEffects) -> Self {
        self.effects = Some(effects);
        self
    }

    pub(super) fn builder(self) -> TooltipBuilder {
        Box::new(move |_, cx| cx.new(|_| self.clone()).into())
    }
}

/// A tooltip builder whose concrete closure type is hidden, so different cards can share
/// one `tooltip` call.
pub(super) type TooltipBuilder = Box<dyn Fn(&mut Window, &mut gpui::App) -> gpui::AnyView>;

/// Builds a card from the editor's current state, or nothing when it has none.
type CardFromEditor = dyn Fn(&Editor) -> Option<Breakdown>;

/// A `Breakdown` rebuilt from the editor each time it draws, so an open card follows
/// edits made while it shows, such as an attribute's steppers.
pub(super) struct LiveBreakdown {
    editor: WeakEntity<Editor>,
    card: std::rc::Rc<CardFromEditor>,
}

impl LiveBreakdown {
    pub(super) fn new(
        editor: WeakEntity<Editor>,
        card: impl Fn(&Editor) -> Option<Breakdown> + 'static,
    ) -> Self {
        Self {
            editor,
            card: std::rc::Rc::new(card),
        }
    }

    pub(super) fn builder(self) -> TooltipBuilder {
        Box::new(move |_, cx| {
            let (editor, card) = (self.editor.clone(), self.card.clone());
            cx.new(|cx| {
                // Redraw when the editor changes, even if nothing else on screen does.
                if let Some(entity) = editor.upgrade() {
                    cx.observe(&entity, |_, _, cx| cx.notify()).detach();
                }
                Self { editor, card }
            })
            .into()
        })
    }
}

impl Render for LiveBreakdown {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = self
            .editor
            .upgrade()
            .and_then(|editor| (self.card)(editor.read(cx)));
        card.map_or_else(frame, |card| card.view())
    }
}

impl Render for Breakdown {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.view()
    }
}

impl Breakdown {
    fn view(&self) -> Div {
        let line = |label: String, value: String| {
            row_ui()
                .w_full()
                .justify_between()
                .gap_3()
                .child(caption(label))
                .child(body(value).text_color(rgb(PAPER)))
        };
        frame()
            .w(ui_length(if self.effects.is_some() { 320. } else { 220. }))
            .gap_1()
            .child(
                body(self.title.clone())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(PAPER)),
            )
            .children(
                self.lines
                    .iter()
                    .map(|(label, value)| line(label.clone(), value.clone())),
            )
            .child(
                row_ui()
                    .w_full()
                    .justify_between()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(caption("Total"))
                    .child(body(self.total.clone()).text_color(rgb(GOLD))),
            )
            .when_some(self.effects.as_ref(), |card, effects| {
                card.child(
                    col()
                        .pt_2()
                        .mt_1()
                        .gap_2()
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .child(caption(effects.heading.clone()))
                        .when(effects.rows.is_empty(), |list| {
                            list.child(caption("No campaign effects"))
                        })
                        .children(effects.rows.iter().map(AttributeEffectRow::render)),
                )
                .when_some(effects.description.as_ref(), |card, text| {
                    card.child(
                        description(text)
                            .mt_1()
                            .pt_2()
                            .border_t_1()
                            .border_color(rgb(LINE))
                            .italic()
                            .text_color(rgb(FLAVOUR)),
                    )
                })
            })
    }
}

/// A short wrapped explanation, such as what a setting does.
#[derive(Clone)]
pub(super) struct Note {
    text: String,
}

impl Note {
    pub(super) fn new(text: String) -> Self {
        Self { text }
    }

    pub(super) fn builder(self) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView {
        move |_, cx| cx.new(|_| self.clone()).into()
    }
}

impl Render for Note {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        frame()
            .w(ui_length(280.))
            .child(description(&self.text).text_color(rgb(PAPER)))
    }
}

/// A settlement or faction on the start map: its details, a wrapped note under them, and
/// an optional closing line, gold when it marks the player's own choice.
#[derive(Clone)]
pub(super) struct MapCard {
    /// A line above the title: a settlement's commandery, with the name under it.
    pub kicker: Option<String>,
    pub title: String,
    pub lines: Vec<(&'static str, String)>,
    pub note: Option<String>,
    pub footer: Option<(String, bool)>,
}

impl MapCard {
    /// A tooltip builder that makes the card from the editor only when the tooltip opens,
    /// so the map's many markers don't each build one on every redraw.
    pub(super) fn lazy(
        editor: WeakEntity<Editor>,
        card: impl Fn(&Editor) -> Option<Self> + 'static,
    ) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView {
        move |_, cx| {
            let card = editor.upgrade().and_then(|editor| card(editor.read(cx)));
            match card {
                Some(card) => cx.new(|_| card).into(),
                None => cx.new(|_| Empty).into(),
            }
        }
    }
}

/// A tooltip with nothing to show, for a marker whose details have gone.
struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl MapCard {
    /// The card below its title: the detail lines, the note and the closing line. The right
    /// panel shows these under the chosen settlement's name; `footer` leaves the closing
    /// line out where the panel already says it, and `stacked` puts each label above its
    /// value for the panel's narrow width.
    pub(super) fn details(&self, footer: bool, stacked: bool) -> Div {
        col()
            .w_full()
            .gap_1()
            .children(self.lines.iter().map(|(label, value)| {
                let value = body(value.clone()).text_color(rgb(PAPER));
                if stacked {
                    // The narrow panel puts each label above its value, so neither wraps
                    // mid-word.
                    col().w_full().child(caption(*label)).child(value)
                } else {
                    // A long value wraps onto more lines rather than running past the edge.
                    row_ui()
                        .w_full()
                        .justify_between()
                        .items_start()
                        .gap_3()
                        .child(caption(*label).flex_shrink_0())
                        .child(value.flex_1().min_w_0().text_right())
                }
            }))
            .when_some(self.note.as_ref(), |card, text| {
                card.child(
                    col()
                        .mt_1()
                        .pt_2()
                        .gap_2()
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .children(
                            text.split("\n\n")
                                .map(|part| description(part).text_color(rgb(super::MUTED))),
                        ),
                )
            })
            .when_some(
                self.footer.clone().filter(|_| footer),
                |card, (text, own)| {
                    card.child(
                        caption(text)
                            .mt_1()
                            .pt_1()
                            .border_t_1()
                            .border_color(rgb(LINE))
                            .text_color(rgb(if own { GOLD } else { super::MUTED })),
                    )
                },
            )
    }
}

impl Render for MapCard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        frame()
            .w(ui_length(280.))
            .gap_1()
            .when_some(self.kicker.clone(), |card, kicker| {
                card.child(
                    body(kicker)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(PAPER)),
                )
            })
            .child(
                // Names stand out in gold, like the player's own start; under a commandery,
                // a settlement's name is smaller.
                if self.kicker.is_some() {
                    caption(self.title.clone()).mt(gpui::px(-2.))
                } else {
                    body(self.title.clone())
                }
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(GOLD)),
            )
            .child(self.details(true, false))
    }
}
