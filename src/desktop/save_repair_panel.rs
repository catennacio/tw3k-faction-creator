//! Repair save: restores the skill points a campaign save lost, into a new save beside it.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, rgb,
};
use gpui_component::{
    Disableable, Sizable, WindowExt,
    button::{Button, ButtonVariants},
};

use super::{
    CINNABAR, JADE, LINE, PAPER, action_button, body, caption, choose_path, col, control,
    dialog_buttons, filename, row_ui,
};
use crate::{
    game::{self, Game},
    save_repair::{self, Character, Trees},
};

/// How many of the newest saves the list offers.
const LISTED: usize = 12;

enum Check {
    Idle,
    Checking,
    /// The repaired save and what it restores, for the selected save.
    Ready(Arc<Vec<u8>>, Vec<Character>),
    Failed(String),
}

pub(super) struct SaveRepairPanel {
    game: Arc<Game>,
    saves: Vec<PathBuf>,
    selected: Option<PathBuf>,
    /// The installed faction packs' trees, read once.
    trees: Option<Trees>,
    check: Check,
    /// Ignores a check that finishes after another save was chosen.
    request: u64,
    /// The new save once written, or why it could not be.
    written: Option<Result<PathBuf, String>>,
    writing: bool,
    /// Character names by exported character key, such as `..._officer_8`.
    names: BTreeMap<String, String>,
}

impl SaveRepairPanel {
    pub(super) fn new(
        game: Arc<Game>,
        names: BTreeMap<String, String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let saves: Vec<PathBuf> = game::campaign_saves().into_iter().take(LISTED).collect();
        let mut panel = Self {
            game,
            selected: None,
            saves,
            trees: None,
            check: Check::Idle,
            request: 0,
            written: None,
            writing: false,
            names,
        };
        if let Some(latest) = panel.saves.first().cloned() {
            panel.select(latest, cx);
        }
        panel
    }

    fn select(&mut self, save: PathBuf, cx: &mut Context<Self>) {
        if !self.saves.contains(&save) {
            self.saves.insert(0, save.clone());
        }
        self.selected = Some(save.clone());
        self.written = None;
        self.check = Check::Checking;
        self.request += 1;
        let request = self.request;
        let game = self.game.clone();
        let trees = self.trees.clone();
        let work = cx.background_executor().spawn(async move {
            let trees = match trees {
                Some(trees) => trees,
                None => Trees::installed(&game, None)?,
            };
            let bytes = std::fs::read(&save)?;
            let (repaired, report) = save_repair::repair(&bytes, &trees)?;
            anyhow::Ok((trees, repaired, report))
        });
        cx.spawn(async move |panel, cx| {
            let result = work.await;
            panel
                .update(cx, |panel, cx| {
                    if panel.request != request {
                        return;
                    }
                    panel.check = match result {
                        Ok((trees, repaired, report)) => {
                            panel.trees = Some(trees);
                            Check::Ready(Arc::new(repaired), report)
                        }
                        Err(error) => Check::Failed(format!("{error:#}")),
                    };
                    cx.notify();
                })
                .ok();
        })
        .detach();
        cx.notify();
    }

    fn choose_other(&mut self, cx: &mut Context<Self>) {
        let choice = choose_path(cx, "Choose a Three Kingdoms save", false);
        cx.spawn(async move |panel, cx| {
            let result = choice.await;
            panel
                .update(cx, |panel, cx| match result {
                    Ok(Some(path)) => panel.select(path, cx),
                    Ok(None) => {}
                    Err(error) => {
                        panel.check = Check::Failed(format!("{error:#}"));
                        cx.notify();
                    }
                })
                .ok();
        })
        .detach();
    }

    fn restore(&mut self, cx: &mut Context<Self>) {
        let (Some(save), Check::Ready(repaired, _)) = (&self.selected, &self.check) else {
            return;
        };
        let path = save_repair::output_path(save);
        let repaired = repaired.clone();
        self.writing = true;
        let work = cx.background_executor().spawn(async move {
            anyhow::ensure!(
                !path.exists(),
                "{} already exists. Load it, or delete it and try again.",
                filename(&path)
            );
            std::fs::write(&path, repaired.as_slice())?;
            anyhow::Ok(path)
        });
        cx.spawn(async move |panel, cx| {
            let result = work.await;
            panel
                .update(cx, |panel, cx| {
                    panel.writing = false;
                    panel.written = Some(result.map_err(|error| format!("{error:#}")));
                    cx.notify();
                })
                .ok();
        })
        .detach();
        cx.notify();
    }

    /// The character's name for an exported tree such as `..._officer_8_skills_romance`.
    fn name(&self, tree: &str) -> String {
        let character = tree
            .rsplit_once("_skills_")
            .map_or(tree, |(character, _)| character);
        self.names
            .get(character)
            .cloned()
            .unwrap_or_else(|| character.to_owned())
    }

    fn restorable(&self) -> u32 {
        match &self.check {
            Check::Ready(_, report) => report.iter().map(|c| c.restored).sum(),
            _ => 0,
        }
    }

    /// Learned slots the repair moves to their swapped skill.
    fn swapped(&self) -> u32 {
        match &self.check {
            Check::Ready(_, report) => report.iter().map(|c| c.swapped).sum(),
            _ => 0,
        }
    }

    fn changes(&self) -> bool {
        matches!(&self.check, Check::Ready(_, report) if report.iter().any(Character::changed))
    }

    fn save_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = col().gap_1();
        for (index, save) in self.saves.iter().enumerate() {
            let selected = self.selected.as_ref() == Some(save);
            let when = std::fs::metadata(save)
                .and_then(|m| m.modified())
                .ok()
                .map(age)
                .unwrap_or_default();
            let title = filename(save)
                .split_once('.')
                .map_or(filename(save), |(title, _)| title)
                .to_owned();
            let save = save.clone();
            list = list.child(
                control(SharedString::from(format!("repair-save-{index}")), selected)
                    .justify_between()
                    .gap_3()
                    .child(div().min_w_0().truncate().child(title))
                    .child(caption(when))
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        if panel.selected.as_ref() != Some(&save) {
                            panel.select(save.clone(), cx);
                        }
                    })),
            );
        }
        list
    }

    fn report(&self) -> impl IntoElement {
        match &self.check {
            Check::Idle => body("No campaign saves found. Choose one with Other save…")
                .into_any_element(),
            Check::Checking => body("Checking the save…").into_any_element(),
            Check::Failed(error) => div()
                .text_color(rgb(CINNABAR))
                .child(body(error.clone()).text_color(rgb(CINNABAR)))
                .into_any_element(),
            Check::Ready(_, report) => {
                let mut table = col().gap_1().child(
                    row_ui()
                        .gap_3()
                        .child(caption("Character").flex_1())
                        .child(caption("Rank").w(px(44.)))
                        .child(caption("Has").w(px(44.)))
                        .child(caption("Should have").w(px(84.)))
                        .child(caption("Swapped").w(px(60.)))
                        .child(caption("Restore").w(px(60.))),
                );
                for c in report {
                    table = table.child(
                        row_ui()
                            .gap_3()
                            .text_color(rgb(PAPER))
                            .child(div().flex_1().min_w_0().truncate().child(self.name(&c.tree)))
                            .child(div().w(px(44.)).child(c.rank.to_string()))
                            .child(div().w(px(44.)).child((c.learned + c.unspent).to_string()))
                            .child(div().w(px(84.)).child(c.expected.to_string()))
                            .child(
                                div()
                                    .w(px(60.))
                                    .when(c.swapped > 0, |cell| cell.text_color(rgb(JADE)))
                                    .child(if c.swapped > 0 {
                                        format!("{} kept", c.swapped)
                                    } else {
                                        "—".into()
                                    }),
                            )
                            .child(
                                div()
                                    .w(px(60.))
                                    .when(c.restored > 0, |cell| cell.text_color(rgb(JADE)))
                                    .child(if c.restored > 0 {
                                        format!("+{}", c.restored)
                                    } else {
                                        "—".into()
                                    }),
                            ),
                    );
                }
                table.into_any_element()
            }
        }
    }
}

impl Render for SaveRepairPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let restorable = self.restorable();
        let swapped = self.swapped();
        let changes = self.changes();
        let written = self.written.is_some_and_ok();
        let status = match (&self.written, &self.check) {
            (Some(Ok(path)), _) => Some(body(format!(
                "Repaired into “{}”. Load it from the game's Load menu; your original save is unchanged.",
                filename(path).split_once('.').map_or(filename(path), |(t, _)| t)
            ))
            .text_color(rgb(JADE))),
            (Some(Err(error)), _) => Some(body(error.clone()).text_color(rgb(CINNABAR))),
            (None, Check::Ready(..)) if !changes => Some(body(
                "This save already matches your faction pack: no skill points are missing.",
            )),
            _ => None,
        };
        let action = match (restorable, swapped) {
            (0, 0) => "Repair save".to_owned(),
            (points, 0) => format!("Restore {points} skill points"),
            (0, slots) => format!("Keep {slots} swapped skills"),
            (points, slots) => format!("Keep {slots} swapped skills, restore {points} points"),
        };
        col()
            .gap_3()
            .child(body(
                "Brings your faction's characters in step with the exported pack: a skill swapped \
                 in a slot they learned stays learned, and the skill points the save lost come back \
                 as unspent points. The repaired save is written beside the original. Exporting \
                 does this to your latest save by itself.",
            ))
            .child(
                col()
                    .gap_1()
                    .child(caption("Save"))
                    .child(
                        div()
                            .id("repair-save-list")
                            .max_h(px(220.))
                            .overflow_y_scroll()
                            .child(self.save_list(cx)),
                    )
                    .child(
                        row_ui().child(
                            action_button("repair-other-save", cx)
                                .small()
                                .label("Other save…")
                                .on_click(cx.listener(|panel, _, _, cx| panel.choose_other(cx))),
                        ),
                    ),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .pt_3()
                    .child(self.report()),
            )
            .children(status)
            .child(
                row_ui().justify_end().child(
                    Button::new("restore-skill-points")
                        .primary()
                        .disabled(!changes || self.writing || written)
                        .label(if self.writing {
                            "Writing…".to_owned()
                        } else {
                            action
                        })
                        .on_click(cx.listener(|panel, _, _, cx| panel.restore(cx))),
                ),
            )
    }
}

/// How long ago a save was written, such as "12 min ago".
fn age(time: std::time::SystemTime) -> String {
    let minutes = time.elapsed().map_or(0, |age| age.as_secs() / 60);
    match minutes {
        0 => "just now".into(),
        1..=59 => format!("{minutes} min ago"),
        60..=1439 => format!("{} h ago", minutes / 60),
        _ => format!("{} d ago", minutes / 1440),
    }
}

trait WrittenOk {
    fn is_some_and_ok(&self) -> bool;
}

impl WrittenOk for Option<Result<PathBuf, String>> {
    fn is_some_and_ok(&self) -> bool {
        matches!(self, Some(Ok(_)))
    }
}

/// Opens the Repair save dialog over `window`.
pub(super) fn open(
    game: Arc<Game>,
    names: BTreeMap<String, String>,
    window: &mut Window,
    cx: &mut App,
) {
    let panel: Entity<SaveRepairPanel> = cx.new(|cx| SaveRepairPanel::new(game, names, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .title("Repair save")
            .w(px(640.))
            .child(panel.clone())
            .button_props(dialog_buttons(cx).cancel_text("Close"))
            .footer(|_, cancel, window, cx| vec![cancel(window, cx)])
    });
}
