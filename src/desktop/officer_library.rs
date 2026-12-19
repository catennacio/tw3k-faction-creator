use std::{collections::BTreeMap, fs, io::ErrorKind, path::Path, time::UNIX_EPOCH};

use anyhow::{Context as _, Result, ensure};
use gpui::{AnyElement, Context, Div, SharedString, Window, prelude::*};
use gpui_component::{Disableable, Sizable, WindowExt as _};
use uuid::Uuid;

use super::{
    CINNABAR, CLASSES, Catalog, Editor, JADE, Page, body, caption, col, control, folders,
    matches_text, row_ui,
};
use crate::config::{Attribute, DEFAULT_OFFICER_AGE, MAX_OFFICERS, Officer, Seat, app_dir};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CourtView {
    Roster,
    Historical,
    HistoricalTemplate,
    Library,
    PickFounder(Page),
    CopyFounder(Page),
}

impl CourtView {
    pub(super) fn founder_origin(self) -> Option<Page> {
        match self {
            Self::PickFounder(page) | Self::CopyFounder(page) => Some(page),
            _ => None,
        }
    }

    pub(super) fn copies_historical(self) -> bool {
        matches!(self, Self::HistoricalTemplate | Self::CopyFounder(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Attribute, Config};

    #[test]
    fn replaces_a_linked_build_after_project_reopens() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let directory = temp.path().join("officers");
        let mut officer = Config::default().founder;
        officer.title = "Jade Seal".into();
        officer.age = Some(68);
        officer.legendary = true;
        officer.attributes.insert(Attribute::Authority, 103);
        officer.portrait_pack = Some("Workshop art.pack".into());
        officer.starting_career = Some("career".into());
        officer.starting_traits = vec!["loyal".into()];
        officer
            .starting_ancillaries
            .insert("weapon".into(), "sword".into());
        assert!(SavedOfficers::read(&directory)?.entries.is_empty());
        let (id, changed) = SavedOfficers::save(&directory, officer.clone())?;
        assert!(changed);
        officer.library_id = Some(id);
        assert_eq!(
            SavedOfficers::save(&directory, officer.clone())?,
            (id, false)
        );

        let mut project = Config::default();
        project.officers.push(officer);
        let project_path = temp.path().join("project.json");
        folders::write_project(&project_path, project)?;
        let mut reopened_project = folders::read_project(&project_path)?;
        let officer = &mut reopened_project.officers[0];
        officer.forename = "Yanyu".into();
        officer.age = Some(69);
        officer
            .starting_ancillaries
            .insert("weapon".into(), "spear".into());
        assert_eq!(
            SavedOfficers::save(&directory, officer.clone())?,
            (id, true)
        );
        let reopened = SavedOfficers::read(&directory)?;
        assert_eq!(reopened.entries.len(), 1);
        assert_eq!(reopened.get(id), Some(&*officer));
        Ok(())
    }

    #[test]
    fn opening_projects_preserves_library_builds_across_seats() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut saved = SavedOfficers::default();
        let id = Uuid::new_v4();
        let mut officer = Config::default().founder;
        officer.library_id = Some(id);
        officer.starting_rank = Some(6);
        officer.age = None;
        officer.art_set.clear();
        saved.put(temp.path(), officer.clone())?;

        let mut project = Config::default();
        project.founder.library_id = Some(id);
        project.founder.title = "Old title".into();
        saved.link_project(temp.path(), &mut project)?;
        assert_eq!(project.founder.title, officer.title);
        assert_eq!(project.founder.starting_rank, None);
        assert_eq!(project.founder.age, Some(DEFAULT_OFFICER_AGE));
        assert_eq!(
            saved.library_build_for_founder(project.founder.clone()),
            officer
        );
        assert_eq!(SavedOfficers::read(temp.path())?.get(id), Some(&officer));

        let mut second = Config {
            founder_pending: true,
            ..Config::default()
        };
        second.officers.push(project.founder);
        saved.link_project(temp.path(), &mut second)?;
        assert_eq!(second.officers[0], officer);
        Ok(())
    }

    #[test]
    fn legacy_snapshots_keep_the_newest_build_and_archive_the_originals() -> Result<()> {
        use std::{fs::OpenOptions, time::Duration};

        let temp = tempfile::tempdir()?;
        let directory = temp.path();
        let mut original = Config::default().founder;
        original.age = Some(25);
        let mut latest = original.clone();
        latest.age = Some(32);
        let old_name = format!("{}.json", "a".repeat(64));
        let latest_name = format!("{}.json", "b".repeat(64));
        for (name, officer, modified) in [
            (&old_name, &original, 1_000),
            (&latest_name, &latest, 2_000),
        ] {
            let path = directory.join(name);
            folders::write_json(&path, officer)?;
            OpenOptions::new()
                .write(true)
                .open(path)?
                .set_modified(UNIX_EPOCH + Duration::from_secs(modified))?;
        }

        let migrated = SavedOfficers::read(directory)?;
        let id = legacy_id(&latest);
        latest.library_id = Some(id);
        assert_eq!(migrated.entries.len(), 1);
        assert_eq!(migrated.get(id), Some(&latest));
        for name in [&old_name, &latest_name] {
            assert!(!directory.join(name).exists());
            assert!(directory.join("archive").join(name).is_file());
        }
        assert!(matches_saved_officer(&original, id));

        original.age = Some(35);
        assert_eq!(
            SavedOfficers::save(directory, original.clone())?,
            (id, true)
        );
        original.library_id = Some(id);
        let reopened = SavedOfficers::read(directory)?;
        assert_eq!(reopened.entries.len(), 1);
        assert_eq!(reopened.get(id), Some(&original));
        Ok(())
    }

    #[test]
    fn clones_number_their_given_name() {
        let named = |forename: &str| {
            let mut officer = super::super::founder_options::new_officer(None);
            officer.surname = "Liu".into();
            officer.forename = forename.into();
            (Uuid::new_v4(), officer)
        };
        let entries = vec![named("Bei"), named("Bei (1)"), named("Bei (3)")];
        assert_eq!(clone_forename("Bei", "Liu", &entries), "Bei (2)");
        assert_eq!(clone_forename("Bei (3)", "Liu", &entries), "Bei (2)");
        assert_eq!(clone_forename("Bei", "Cao", &entries), "Bei (1)");
        assert_eq!(clone_forename("Bei (x)", "Liu", &entries), "Bei (x) (1)");
    }

    #[test]
    fn independent_new_officers_can_share_a_name() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut officer = Config::default().founder;
        let (first, _) = SavedOfficers::save(temp.path(), officer.clone())?;
        officer.age = Some(40);
        let (second, _) = SavedOfficers::save(temp.path(), officer.clone())?;
        officer.library_id = Some(second);
        let reopened = SavedOfficers::read(temp.path())?;
        assert_eq!(reopened.entries.len(), 2);
        assert_ne!(first, second);
        assert_eq!(reopened.get(second), Some(&officer));
        Ok(())
    }
}

/// What an officer list sorts by.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SortKey {
    /// Family name, then given name.
    Name,
    /// The sum of the attributes.
    Total,
    Stat(Attribute),
}

/// The sort buttons in order, with their labels. Name comes last so each button sits under
/// its match in the class row: All over Total, each class over its primary attribute.
const SORT_KEYS: [(&str, SortKey); 7] = [
    ("Total", SortKey::Total),
    ("Expertise", SortKey::Stat(Attribute::Expertise)),
    ("Resolve", SortKey::Stat(Attribute::Resolve)),
    ("Cunning", SortKey::Stat(Attribute::Cunning)),
    ("Instinct", SortKey::Stat(Attribute::Instinct)),
    ("Authority", SortKey::Stat(Attribute::Authority)),
    ("Name", SortKey::Name),
];

/// On the Officer Library page the sort and class buttons share one width, and their
/// row captions another.
const FILTER_BUTTON_WIDTH: f32 = 104.;
const FILTER_CAPTION_WIDTH: f32 = 44.;

/// The end of the Class and Sort rows, kept for the Lv10 view toggle on the Class row
/// and left empty on the Sort row, so both rows leave their buttons the same room.
const ROW_END_WIDTH: f32 = 64.;

/// A Class or Sort row: its wrapping buttons, then the row's end, with `end` (the Lv10
/// toggle) pushed to the right.
fn filter_row(buttons: Div, end: Option<gpui::AnyElement>) -> Div {
    row_ui()
        .w_full()
        .gap_2()
        .items_start()
        .child(buttons.flex_1().min_w_0())
        .child(
            row_ui()
                .w(super::ui_length(ROW_END_WIDTH))
                .flex_shrink_0()
                .justify_end()
                .children(end),
        )
}

/// An officer list's sort, the key and whether ascending, or the list's own order.
pub(super) type OfficerSort = Option<(SortKey, bool)>;

#[derive(Default)]
pub(super) struct SavedOfficers {
    entries: Vec<(Uuid, Officer)>,
}

impl SavedOfficers {
    /// Every saved officer with its library id.
    pub(super) fn entries(&self) -> impl Iterator<Item = &(Uuid, Officer)> {
        self.entries.iter()
    }

    fn read(directory: &Path) -> Result<Self> {
        let paths = match fs::read_dir(directory) {
            Ok(paths) => paths,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let mut entries = Vec::new();
        let mut legacy = BTreeMap::<_, Vec<_>>::new();
        for entry in paths {
            let entry = entry?;
            let path = entry.path();
            let Some(stem) = path.file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let id = Uuid::try_parse(stem)
                .ok()
                .filter(|id| id.to_string() == stem);
            if id.is_none() && !(stem.len() == 64 && stem.bytes().all(|b| b.is_ascii_hexdigit())) {
                continue;
            }
            let mut officer: Officer = serde_json::from_slice(&fs::read(&path)?)
                .with_context(|| format!("Read {}", path.display()))?;
            // Saves from the Windows build store C:\ paths; point them at this machine.
            officer.character.resolve_pack_paths();
            officer
                .validate()
                .with_context(|| format!("Read {}", path.display()))?;
            if let Some(id) = id {
                officer.library_id = Some(id);
                entries.push((id, officer));
            } else {
                let modified = entry.metadata()?.modified().unwrap_or(UNIX_EPOCH);
                legacy.entry(legacy_id(&officer)).or_default().push((
                    modified,
                    entry.file_name(),
                    officer,
                ));
            }
        }
        for (id, snapshots) in legacy {
            if !entries.iter().any(|(key, _)| *key == id)
                && let Some((_, _, latest)) = snapshots
                    .iter()
                    .max_by_key(|(modified, name, _)| (*modified, name))
            {
                let mut officer = latest.clone();
                officer.library_id = Some(id);
                folders::write_json(&directory.join(format!("{id}.json")), &officer)?;
                entries.push((id, officer));
            }
            // Archive only after the current build has been saved. A retry keeps that build.
            let archive = directory.join("archive");
            fs::create_dir_all(&archive)?;
            for (_, name, _) in snapshots {
                fs::rename(directory.join(&name), archive.join(&name))
                    .with_context(|| format!("Archive {}", name.to_string_lossy()))?;
            }
        }
        entries.sort_by(|(a_id, a), (b_id, b)| {
            a.surname
                .cmp(&b.surname)
                .then(a.forename.cmp(&b.forename))
                .then(a_id.cmp(b_id))
        });
        Ok(Self { entries })
    }

    #[cfg(test)]
    fn save(directory: &Path, mut officer: Officer) -> Result<(Uuid, bool)> {
        officer.validate()?;
        let saved = Self::read(directory)?;
        let id = officer.library_id.unwrap_or_else(|| {
            let legacy_id = legacy_id(&officer);
            saved
                .get(legacy_id)
                .map_or_else(Uuid::new_v4, |_| legacy_id)
        });
        officer.library_id = Some(id);
        if saved.get(id) == Some(&officer) {
            return Ok((id, false));
        }
        fs::create_dir_all(directory)?;
        folders::write_json(&directory.join(format!("{id}.json")), &officer)?;
        Ok((id, true))
    }

    /// Stores `officer` under its library id, in memory and on disk. Returns whether it
    /// changed. A character that isn't valid yet, such as one with an empty name while it
    /// is typed, is left as last stored.
    fn put(&mut self, directory: &Path, mut officer: Officer) -> Result<bool> {
        let id = officer
            .library_id
            .context("The character has no library id.")?;
        officer.validate()?;
        if self.get(id) == Some(&officer) {
            return Ok(false);
        }
        fs::create_dir_all(directory)?;
        folders::write_json(&directory.join(format!("{id}.json")), &officer)?;
        match self.entries.iter_mut().find(|(key, _)| *key == id) {
            Some((_, entry)) => *entry = officer,
            None => self.entries.push((id, officer)),
        }
        Ok(true)
    }

    /// Resolve saved characters for a project. Seat-specific defaults belong to the project.
    fn link_project(
        &mut self,
        directory: &Path,
        project: &mut crate::config::Config,
    ) -> Result<()> {
        let mut used = std::collections::BTreeSet::new();
        let seats = (!project.founder_pending)
            .then_some(Seat::Founder)
            .into_iter()
            .chain((0..project.officers.len()).map(Seat::Court));
        for seat in seats {
            let officer = project.member_mut(seat);
            let id = officer.library_id.unwrap_or_else(|| {
                let legacy = legacy_id(officer);
                if self.get(legacy).is_some() {
                    legacy
                } else {
                    Uuid::new_v4()
                }
            });
            let id = if used.insert(id) {
                id
            } else {
                let fresh = Uuid::new_v4();
                used.insert(fresh);
                fresh
            };
            officer.library_id = Some(id);
            if let Some(saved) = self.get(id) {
                *officer = saved.clone();
            } else {
                self.put(directory, officer.clone())?;
            }
            if seat == Seat::Founder {
                *officer = officer.clone().with_founder_defaults();
                officer.starting_rank = None;
            }
        }
        Ok(())
    }

    /// Keep a library officer's court rank and optional defaults when saving from a founder seat.
    fn library_build_for_founder(&self, mut officer: Officer) -> Officer {
        if let Some(saved) = officer.library_id.and_then(|id| self.get(id)) {
            let seated = saved.clone().with_founder_defaults();
            officer.starting_rank = saved.starting_rank;
            if officer.age == seated.age {
                officer.age = saved.age;
            }
            if officer.art_set == seated.art_set {
                officer.art_set.clone_from(&saved.art_set);
            }
        }
        officer
    }

    pub(super) fn get(&self, id: Uuid) -> Option<&Officer> {
        self.entries
            .iter()
            .find_map(|(key, officer)| (*key == id).then_some(officer))
    }
}

fn legacy_id(officer: &Officer) -> Uuid {
    let key = format!(
        "sect-forge-officer\0{}\0{}\0{}",
        officer.surname.trim().to_lowercase(),
        officer.forename.trim().to_lowercase(),
        officer.female,
    );
    Uuid::new_v5(&Uuid::NAMESPACE_OID, key.as_bytes())
}

fn matches_saved_officer(officer: &Officer, id: Uuid) -> bool {
    officer.library_id.unwrap_or_else(|| legacy_id(officer)) == id
}

/// A clone's given name: the original's, without any clone number, then the first
/// " (n)" no library officer of that family name has yet. Kept within 64 characters.
fn clone_forename(forename: &str, surname: &str, entries: &[(Uuid, Officer)]) -> String {
    let base = forename
        .trim()
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once(" ("))
        .filter(|(_, number)| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .map_or(forename.trim(), |(base, _)| base);
    (1..)
        .map(|n| {
            let suffix = format!(" ({n})");
            let room = 64 - suffix.chars().count();
            format!(
                "{}{suffix}",
                base.chars().take(room).collect::<String>().trim_end()
            )
        })
        .find(|name| {
            !entries.iter().any(|(_, officer)| {
                officer.surname.eq_ignore_ascii_case(surname)
                    && officer.forename.eq_ignore_ascii_case(name)
            })
        })
        .expect("some clone number is free")
}

/// Where the officer library keeps its characters, one file each.
fn library_dir() -> std::path::PathBuf {
    app_dir().join("officers")
}

impl Editor {
    /// Loads the officer library, the one store of characters every project uses.
    pub(super) fn load_library(&mut self) {
        match SavedOfficers::read(&library_dir()) {
            Ok(saved) => self.saved_officers = saved,
            Err(error) => eprintln!("Could not read the officer library: {error:#}"),
        }
    }

    /// Writes this project's characters to the library, so an edit shows in every project
    /// that uses the character.
    pub(super) fn sync_library(&mut self) {
        // A founder draft reaches the library only once it is chosen.
        if self.founder_draft.is_some() {
            return;
        }
        // A Roster officer opened with Edit reaches the library only when saved.
        if self.roster_edit {
            return;
        }
        let directory = library_dir();
        let mut characters: Vec<Officer> = self.config.officers.clone();
        // A library edit borrows the project's founder; only its one officer is edited.
        if self.library_edit.is_none() && !self.config.founder_pending {
            characters.push(
                self.saved_officers
                    .library_build_for_founder(self.config.founder.clone()),
            );
        }
        for officer in characters {
            if officer.library_id.is_none() {
                continue;
            }
            if let Err(error) = self.saved_officers.put(&directory, officer) {
                // Usually a character mid-edit, such as an empty name; the next edit retries.
                eprintln!("Officer library: {error:#}");
            }
        }
    }

    pub(super) fn link_project_to_library(&mut self) {
        if let Err(error) = self
            .saved_officers
            .link_project(&library_dir(), &mut self.config)
        {
            self.officer_notice = Some((
                format!("Could not link project officers: {error:#}"),
                CINNABAR,
            ));
        }
    }

    pub(super) fn open_officer_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.browse_officer_library(CourtView::Library, window, cx);
    }

    pub(super) fn browse_officer_library(
        &mut self,
        view: CourtView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.court_view = view;
        self.officer_notice = None;
        match SavedOfficers::read(&library_dir()) {
            Ok(saved) => self.saved_officers = saved,
            Err(error) => {
                self.report_officer_action(
                    Err(error.context("Could not open the officer library")),
                    cx,
                );
            }
        }
        self.clear_search(window, cx);
        // Load the saved officers' portraits.
        self.refresh_galleries(cx);
        cx.notify();
    }

    pub(super) fn promote_officer(
        &mut self,
        officer: Officer,
        index: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let result = (|| -> Result<String> {
            let founder = (!self.config.founder_pending).then(|| self.config.founder.clone());
            let name = officer.name();
            let random_age = officer.age.is_none();
            let default_portrait = officer.art_set.is_empty();
            self.config.make_founder(officer, index)?;
            self.relationship_editor.clear_selection();
            // Stay on this page: the Faction leader card shows the new founder at once.
            self.restore_portrait_source(cx);
            self.edited(cx);
            let mut message = match founder {
                Some(founder) => {
                    format!(
                        "{name} is now founder. {} joined the court.",
                        founder.name()
                    )
                }
                None => format!("{name} is now founder."),
            };
            if random_age {
                message.push_str(&format!(" Starting age set to {DEFAULT_OFFICER_AGE}."));
            }
            if default_portrait {
                message.push_str(" A default portrait was assigned.");
            }
            Ok(message)
        })();
        self.report_officer_action(result, cx);
    }

    pub(super) fn report_officer_action(&mut self, result: Result<String>, cx: &mut Context<Self>) {
        self.officer_notice = Some(match result {
            Ok(message) => (message, JADE),
            Err(error) => (format!("{error:#}"), CINNABAR),
        });
        cx.notify();
    }

    fn saved_officer_position(&self, id: Uuid) -> Option<usize> {
        self.config
            .officers
            .iter()
            .position(|officer| matches_saved_officer(officer, id))
    }

    fn founder_library_id(&self) -> Option<Uuid> {
        if self.config.founder_pending {
            return None;
        }
        let founder = &self.config.founder;
        Some(founder.library_id.unwrap_or_else(|| legacy_id(founder)))
    }

    fn add_saved_officer(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let result = (|| {
            let officer = self
                .saved_officers
                .get(id)
                .context("The saved officer is missing.")?;
            ensure!(
                self.config.officer_count() < MAX_OFFICERS,
                "Choose up to {MAX_OFFICERS} roster officers."
            );
            ensure!(
                self.saved_officer_position(id).is_none() && self.founder_library_id() != Some(id),
                "This officer is already in the project."
            );
            let name = officer.name();
            self.config.officers.push(officer.clone());
            self.edited(cx);
            Ok(format!("{name} joined the starting court."))
        })();
        self.report_officer_action(result, cx);
    }

    /// Copies a saved officer, with every detail, into a new library officer named
    /// "Given (n)", and opens it on the character screen.
    fn clone_saved_officer(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = self.saved_officers.get(id) else {
            return;
        };
        let mut officer = saved.clone();
        officer.forename = clone_forename(
            &officer.forename,
            &officer.surname,
            &self.saved_officers.entries,
        );
        let clone_id = Uuid::new_v4();
        self.remember_list_place(cx);
        self.edit_library_officer(clone_id, officer, window, cx);
        // In the library at once, like a new officer.
        self.sync_library();
    }

    fn confirm_delete_saved_officer(
        &mut self,
        id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_component::WindowExt as _;
        let name = self
            .saved_officers
            .get(id)
            .map_or_else(|| "this officer".to_owned(), Officer::name);
        // The Roster shares the library's characters, so one in use can't be deleted.
        let project = self.project_config();
        let founder = !project.founder_pending && project.founder.library_id == Some(id);
        if founder
            || project
                .officers
                .iter()
                .any(|officer| officer.library_id == Some(id))
        {
            let role = if founder {
                "the faction leader of"
            } else {
                "in the Roster of"
            };
            self.report_officer_action(
                Err(anyhow::anyhow!(
                    "{name} is {role} this project. Remove them from the Roster first."
                )),
                cx,
            );
            return;
        }
        let editor = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let editor = editor.clone();
            dialog
                .title("Delete saved officer?")
                .child(body(format!(
                    "Delete {name} from the officer library? This can't be undone. Another \
                     project that still has {name} adds them back when it opens."
                )))
                .confirm()
                .button_props(
                    super::dialog_buttons(cx)
                        .ok_text("Delete")
                        .ok_variant(gpui_component::button::ButtonVariant::Danger)
                        .cancel_text("Cancel"),
                )
                .on_ok(move |_, _, cx| {
                    let _ = editor.update(cx, |this, cx| this.delete_saved_officer(id, cx));
                    true
                })
        });
    }

    fn delete_saved_officer(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let result = (|| {
            let index = self
                .saved_officers
                .entries
                .iter()
                .position(|(key, _)| *key == id)
                .context("The saved officer is missing.")?;
            let path = library_dir().join(format!("{id}.json"));
            if let Err(error) = fs::remove_file(path)
                && error.kind() != ErrorKind::NotFound
            {
                return Err(error).context("Could not delete the saved copy");
            }
            let (_, officer) = self.saved_officers.entries.remove(index);
            Ok(format!(
                "Deleted {} from the officer library.",
                officer.name()
            ))
        })();
        self.report_officer_action(result, cx);
    }

    /// Filter officers by class. Selecting the active class clears the filter. A Lv10 chip
    /// apart at the row's end shows the list at rank 10; `toggle_lv10` switches it.
    pub(super) fn class_filter(
        &self,
        scope: &str,
        current: Option<&'static str>,
        set: fn(&mut Editor, Option<&'static str>),
        at_lv10: bool,
        toggle_lv10: fn(&mut Editor),
        cx: &mut Context<Self>,
    ) -> Div {
        let width = super::ui_length(FILTER_BUTTON_WIDTH);
        let classes = SORT_KEYS.iter().filter_map(|(_, key)| match key {
            SortKey::Stat(attribute) => CLASSES.iter().find(|class| {
                Attribute::primary(class.0.strip_prefix("3k_general_").unwrap_or(class.0))
                    == *attribute
            }),
            SortKey::Name | SortKey::Total => None,
        });
        let buttons = row_ui()
            .gap_1()
            .items_center()
            .flex_wrap()
            .child(
                caption("Class:")
                    .w(super::ui_length(FILTER_CAPTION_WIDTH))
                    .flex_shrink_0(),
            )
            .child(
                control(format!("{scope}-class-all"), current.is_none())
                    .w(width)
                    .h(super::ui_length(24.))
                    .px_1()
                    .child("All")
                    .on_click(cx.listener(move |s, _, _, cx| s.pick_class(set, None, cx))),
            )
            .children(classes.map(|class| {
                control(
                    format!("{scope}-class-{}", class.0),
                    current == Some(class.0),
                )
                .w(width)
                .h(super::ui_length(24.))
                .px_1()
                .gap_2()
                .child(super::dot(class.3, 9.))
                .child(gpui::div().truncate().child(class.1))
                .on_click(cx.listener(move |s, _, _, cx| s.pick_class(set, Some(class.0), cx)))
            }));
        // Not a filter: the view toggle sits apart, at the row's far end.
        filter_row(
            buttons,
            Some(
                control(format!("{scope}-at-lv10"), at_lv10)
                    .h(super::ui_length(24.))
                    .px_2()
                    .rounded_full()
                    .child("Lv10")
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(
                            "Show every officer at level 10, with every skill in their tree learned",
                        )
                        .build(window, cx)
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        toggle_lv10(s);
                        s.set_results_page(0);
                        cx.notify();
                    }))
                    .into_any_element(),
            ),
        )
    }

    /// Picks a list's class, or every class when the active one is clicked again.
    fn pick_class(
        &mut self,
        set: fn(&mut Editor, Option<&'static str>),
        class: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        set(self, class);
        self.set_results_page(0);
        cx.notify();
    }

    /// Sets the Officer Library's class filter.
    pub(super) fn set_library_class(&mut self, class: Option<&'static str>) {
        self.library_class = if class.is_some() && self.library_class == class {
            None
        } else {
            class
        };
    }

    /// Sets the Roster court list's class filter.
    pub(super) fn set_court_class(&mut self, class: Option<&'static str>) {
        self.court_class = if class.is_some() && self.court_class == class {
            None
        } else {
            class
        };
    }

    /// Sort buttons for an officer list, shared by the Officer Library and Starting
    /// officers. A first click sorts ascending; clicking the active button again flips the
    /// direction. `current` is the list's sort and `set` stores a new one.
    pub(super) fn officer_sort_buttons(
        &self,
        scope: &str,
        current: OfficerSort,
        set: fn(&mut Editor, OfficerSort),
        cx: &mut Context<Self>,
    ) -> Div {
        let buttons = row_ui()
            .gap_1()
            .items_center()
            .flex_wrap()
            .child(
                caption("Sort:")
                    .w(super::ui_length(FILTER_CAPTION_WIDTH))
                    .flex_shrink_0(),
            )
            .children(SORT_KEYS.into_iter().map(|(label, stat)| {
                let active = current.filter(|(key, _)| *key == stat);
                let text = match active {
                    Some((_, true)) => format!("{label} ▲"),
                    Some((_, false)) => format!("{label} ▼"),
                    None => label.to_owned(),
                };
                // Each button takes its attribute's colour, as on the attribute bars; Name
                // and the total are white.
                let attribute = match stat {
                    SortKey::Stat(attribute) => Some(attribute),
                    SortKey::Name | SortKey::Total => None,
                };
                let accent = attribute
                    .and_then(|attribute| Attribute::ALL.iter().position(|a| *a == attribute))
                    .map_or(0xf2efe6, |index| {
                        super::attribute_preview::BAR_COLOURS[index]
                    });
                control(format!("{scope}-sort-{label}"), active.is_some())
                    .w(super::ui_length(FILTER_BUTTON_WIDTH))
                    .h(super::ui_length(24.))
                    .px_1()
                    .border_color(gpui::rgb(accent))
                    .when(active.is_some(), |button| {
                        button
                            .bg(gpui::rgb(accent))
                            .text_color(gpui::rgb(if attribute.is_none() {
                                0x1a1a1a
                            } else {
                                0xffffff
                            }))
                    })
                    .child(text)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let next = match current {
                            Some((key, ascending)) if key == stat => Some((stat, !ascending)),
                            _ => Some((stat, true)),
                        };
                        set(s, next);
                        s.set_results_page(0);
                        cx.notify();
                    }))
            }));
        // The same empty end as the Class row's Lv10, so the two rows line up.
        filter_row(buttons, None)
    }

    /// Orders an officer list by `sort` (an attribute or the total, and direction), as the
    /// sort buttons choose. Equal values keep their order; officers without stats go last.
    pub(super) fn sort_officers<T>(
        &self,
        entries: Vec<T>,
        officer: impl Fn(&T) -> &Officer,
        sort: OfficerSort,
        at_lv10: bool,
    ) -> Vec<T> {
        let Some((stat, ascending)) = sort else {
            return entries;
        };
        let stat = match stat {
            SortKey::Name => {
                let mut entries = entries;
                let key = |o: &Officer| (o.surname.to_lowercase(), o.forename.to_lowercase());
                entries.sort_by(|a, b| {
                    let order = key(officer(a)).cmp(&key(officer(b)));
                    if ascending { order } else { order.reverse() }
                });
                return entries;
            }
            SortKey::Total => None,
            SortKey::Stat(attribute) => Some(attribute),
        };
        Self::sort_by_value(
            entries,
            |entry| self.stat_value(officer(entry), stat, at_lv10),
            ascending,
        )
    }

    /// `officer`'s total in `stat`, or the sum of their attributes when `stat` is `None`.
    pub(super) fn stat_value(
        &self,
        officer: &Officer,
        stat: Option<Attribute>,
        at_lv10: bool,
    ) -> Option<f64> {
        self.officer_attributes(officer, false, at_lv10)
            .ok()
            .map(|preview| match stat {
                Some(attribute) => {
                    let index = Attribute::ALL
                        .iter()
                        .position(|a| *a == attribute)
                        .unwrap_or(0);
                    preview.total[index]
                }
                None => preview.total.iter().sum(),
            })
    }

    /// Orders entries by a value; equal values keep their order, entries without one go last.
    pub(super) fn sort_by_value<T>(
        entries: Vec<T>,
        value: impl Fn(&T) -> Option<f64>,
        ascending: bool,
    ) -> Vec<T> {
        let mut keyed: Vec<_> = entries
            .into_iter()
            .map(|entry| (value(&entry), entry))
            .collect();
        keyed.sort_by(|(a, _), (b, _)| match (a, b) {
            (Some(a), Some(b)) if ascending => a.total_cmp(b),
            (Some(a), Some(b)) => b.total_cmp(a),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
        keyed.into_iter().map(|(_, entry)| entry).collect()
    }

    pub(super) fn officer_library(&self, cx: &mut Context<Self>) -> AnyElement {
        let origin = self.court_view.founder_origin();
        let query = self.query(cx);
        let entries = self
            .saved_officers
            .entries
            .iter()
            .filter(|(_, officer)| {
                self.library_class
                    .is_none_or(|class| officer.subtype == class)
            })
            .filter_map(|(id, officer)| {
                let class = CLASSES
                    .iter()
                    .find(|c| c.0 == officer.subtype)
                    .unwrap_or(&CLASSES[0]);
                let name = officer.name();
                matches_text(&query, &[&name, class.1, &officer.title])
                    .then_some((id, officer, class))
            })
            .collect::<Vec<_>>();
        let entries = self.sort_officers(
            entries,
            |entry| entry.1,
            self.library_sort,
            self.library_at_lv10,
        );
        let page = self.catalog_page(Catalog::Characters, entries.len());
        self.catalog_column()
            .gap_2()
            .child(
                row_ui()
                    .gap_3()
                    .items_center()
                    .flex_wrap()
                    // With the column's gap_2, the title sits gap_3 above the content.
                    .mb_1()
                    .when(origin.is_none(), |row| row.child(super::action_button("library-back-court", cx).small()
                        .label("← Court").on_click(cx.listener(|s,_,window,cx|s.leave_character(Leave::To(Page::Officers),window,cx)))))
                    .when(origin.is_some(), |row| {
                        row.child(super::action_button("cancel-founder-picker", cx).small().label("Cancel")
                            .on_click(cx.listener(|s, _, window, cx| s.cancel_founder_picker(window, cx))))
                    })
                    .child(self.heading(if origin.is_some() { "Choose your founder" } else { "Officer Library" }, super::PAGE_TITLE_SIZE).flex_1())
                    // The library is unlimited; only a project's court has a size limit.
                    .child(caption(match self.saved_officers.entries().count() {
                        1 => "1 saved officer".to_owned(),
                        count => format!("{count} saved officers"),
                    }))
                    .when(origin.is_none(), |row| {
                        row.child(
                        super::action_button("create-saved-officer", cx)
                            .small()
                            .label("Create officer")
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.create_saved_officer(window, cx)
                            })),
                    )
                    .child(
                        super::action_button("copy-historical-officer", cx)
                            .small()
                            .label("Copy historical")
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.court_view = CourtView::HistoricalTemplate;
                                s.officer_notice = None;
                                s.refresh_galleries(cx);
                                s.clear_search(window, cx);
                                cx.notify();
                            })),
                    )}),
            )
            .child(body(if origin.is_some() {
                "Choose a saved officer to preview as founder. Officers already in your court keep their relationships."
            } else {
                "Every character from every project. The Roster uses these same characters, so an edit shows wherever a character is used."
            }))
            .child(self.search_box())
            .child(self.class_filter(
                "library",
                self.library_class,
                Editor::set_library_class,
                self.library_at_lv10,
                |s| s.library_at_lv10 = !s.library_at_lv10,
                cx,
            ))
            .child(self.officer_sort_buttons(
                "library",
                self.library_sort,
                |s, sort| s.library_sort = sort,
                cx,
            ))
            .child(self.pagination(Catalog::Characters, page, cx))
            .child(self.catalog_results(
                Catalog::Characters,
                col()
                    .gap_2()
                    .when(entries.is_empty(), |c| {
                        c.child(body(if !self.saved_officers.entries.is_empty() {
                            "No saved officers match your search."
                        } else if origin.is_some() {
                            "Your Officer Library is empty. Return to the founder’s seat to create a founder or copy a historical character."
                        } else {
                            "Create a new officer to start the library."
                        }))
                    })
                    .children(entries[page.range()].iter().map(|&(id, officer, _)| {
                        if let Some(origin) = origin {
                            return self.founder_option(origin, *id, officer, cx);
                        }
                        self.saved_officer_row(*id, officer, self.founder_library_id() == Some(*id), cx)
                    })),
            ))
            .into_any_element()
    }

    fn founder_option(
        &self,
        origin: Page,
        id: Uuid,
        officer: &Officer,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let index = self.saved_officer_position(id);
        let mut candidate = officer.clone();
        candidate.library_id = Some(id);
        let choose = super::control(format!("choose-founder-{id}"), false)
            .child("Preview")
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new("Preview as founder").build(window, cx)
            })
            .on_click(cx.listener(move |s, _, window, cx| {
                if let Err(error) =
                    s.begin_founder_draft(origin, candidate.clone(), index, window, cx)
                {
                    s.report_officer_action(Err(error), cx);
                }
            }));
        self.roster_card(
            &format!("founder-option-{id}"),
            officer,
            None,
            vec![choose.into_any_element()],
            self.library_at_lv10,
            cx,
        )
    }

    fn saved_officer_row(
        &self,
        id: Uuid,
        officer: &Officer,
        is_founder: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let in_court = self.saved_officer_position(id).is_some();
        let full = self.config.officer_count() >= MAX_OFFICERS;
        let full_for_promotion = full && !in_court && !self.config.founder_pending;
        // The founder and court members wear a badge where their add or promote button was.
        let mut buttons = Vec::new();
        if is_founder {
            buttons.push(super::officer_card::founder_badge());
        } else if in_court {
            buttons.push(super::officer_card::in_court_badge());
        } else {
            buttons.push(
                super::action_button(SharedString::from(format!("add-saved-{id}")), cx)
                    .small()
                    .compact()
                    .label("Add to court")
                    .disabled(full)
                    .when(full, |button| {
                        button.tooltip(format!(
                            "This project's starting court is full ({MAX_OFFICERS} officers)."
                        ))
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        s.add_saved_officer(id, cx)
                    }))
                    .into_any_element(),
            );
        }
        if !is_founder {
            buttons.push(
                super::action_button(SharedString::from(format!("promote-saved-{id}")), cx)
                    .small()
                    .compact()
                    .label("Make founder")
                    .tooltip(if full_for_promotion {
                        "Free a court slot for the current founder first."
                    } else {
                        "The current founder moves to the starting court."
                    })
                    .disabled(full_for_promotion)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(saved) = s.saved_officers.get(id) {
                            let index = s.saved_officer_position(id);
                            let mut officer =
                                index.map_or(saved, |i| &s.config.officers[i]).clone();
                            officer.library_id = Some(id);
                            s.promote_officer(officer, index, cx);
                        }
                    }))
                    .into_any_element(),
            );
        }
        buttons.extend([
            super::action_button(SharedString::from(format!("clone-saved-{id}")), cx)
                .small()
                .compact()
                .label("Clone")
                .on_click(cx.listener(move |s, _, window, cx| {
                    cx.stop_propagation();
                    s.clone_saved_officer(id, window, cx)
                }))
                .into_any_element(),
            super::action_button(SharedString::from(format!("delete-saved-{id}")), cx)
                .small()
                .compact()
                .label("Delete")
                .on_click(cx.listener(move |s, _, window, cx| {
                    cx.stop_propagation();
                    s.confirm_delete_saved_officer(id, window, cx)
                }))
                .into_any_element(),
        ]);
        // The same card as the Court list, with the library's own buttons.
        self.roster_card(
            &format!("saved-{id}"),
            officer,
            Some(super::officer_card::CardOpens::Library(id)),
            buttons,
            self.library_at_lv10,
            cx,
        )
    }
}

/// Leaving the character screen. Edits go to the officer library as they are made, so
/// leaving with changes asks whether to keep them; Don't save puts the character back.
impl Editor {
    /// The edited character as the officer library stores it, for spotting changes.
    fn character_state(&self) -> Option<(Seat, String)> {
        let seat = self.officer_editor.as_ref()?.seat;
        if let Seat::Court(index) = seat
            && index >= self.config.officers.len()
        {
            return None;
        }
        let mut officer = self.config.member(seat).clone();
        officer.character.library_id = None;
        Some((seat, serde_json::to_string(&officer).ok()?))
    }

    /// Remembers the edited character as it is now, so leaving only asks after changes.
    pub(super) fn mark_character_unchanged(&mut self) {
        self.character_baseline = self.character_state();
        self.character_snapshot = Some(self.config.clone());
    }

    fn character_changed(&self) -> bool {
        match (&self.character_baseline, self.character_state()) {
            (Some(baseline), Some(now)) => *baseline != now,
            _ => false,
        }
    }

    /// Puts the character on the character screen back as it was at the baseline, in the
    /// library too.
    fn discard_character_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = self.character_snapshot.clone() else {
            return;
        };
        let Some(seat) = self.officer_editor.as_ref().map(|editor| editor.seat) else {
            return;
        };
        match seat {
            Seat::Court(index) => {
                if let (Some(officer), Some(previous)) = (
                    self.config.officers.get_mut(index),
                    saved.officers.get(index),
                ) {
                    *officer = previous.clone();
                }
            }
            Seat::Founder => {
                // The founder's portrait can also rename the faction, so that comes back too.
                self.config.founder = saved.founder.clone();
                self.config.sect_name = saved.sect_name.clone();
                self.show_faction_name(saved.sect_name.clone(), window, cx);
                self.config.faction_key = saved.faction_key.clone();
            }
        }
        self.restore_portrait_source(cx);
        self.mark_character_unchanged();
        self.edited(cx);
    }

    /// Reset: undoes every edit since the screen opened and stays on it.
    pub(super) fn reset_character(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.character_changed() {
            return;
        }
        self.discard_character_changes(window, cx);
        // The officer's text boxes hold their own text; rebuild them from the restored one.
        if let Some(seat) = self.officer_editor.as_ref().map(|editor| editor.seat) {
            self.edit_officer(seat, window, cx);
        }
    }

    /// Edit on a read-only Roster officer: opens the officer's library copy the way the
    /// Officer Library does, held back from the library until saved.
    pub(super) fn edit_roster_officer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(seat) = self.officer_editor.as_ref().map(|editor| editor.seat) else {
            return;
        };
        // The project's founder stays in the founder's seat, so the sheet keeps its role
        // line, attribute template and layout.
        let founder = self.library_edit.is_none() && seat == Seat::Founder;
        let (id, officer) = match &self.library_edit {
            Some((id, _)) => (*id, self.config.member(seat).clone()),
            None if founder => {
                let officer = self.config.founder.clone();
                (officer.library_id.unwrap_or_else(Uuid::new_v4), officer)
            }
            None => {
                let officer = self.config.member(seat).clone();
                let id = officer.library_id.unwrap_or_else(Uuid::new_v4);
                let officer = self.saved_officers.get(id).cloned().unwrap_or(officer);
                (id, officer)
            }
        };
        let tab = self.character_tab();
        self.edit_library_officer(id, officer.clone(), window, cx);
        self.roster_edit = true;
        if founder {
            let mut officer = officer;
            officer.library_id = Some(id);
            self.config.founder = officer;
            self.config.founder_pending = false;
            self.config.officers.clear();
            self.edit_officer(Seat::Founder, window, cx);
        }
        if let Some(editor) = self.officer_editor.as_mut() {
            editor.tab = tab;
        }
        cx.notify();
    }

    /// The officer a Roster edit is changing: in the founder's seat or the court's first.
    fn roster_officer(&self) -> Option<&Officer> {
        match self.officer_editor.as_ref()?.seat {
            Seat::Founder => Some(&self.config.founder),
            Seat::Court(index) => self.config.officers.get(index),
        }
    }

    /// Stores a Roster officer edited with Edit: over its library original, or as a new
    /// library officer, leaving the original as it was.
    fn save_roster_edit(&mut self, as_new: bool) -> Result<String> {
        let Some((id, _)) = self.library_edit.as_ref() else {
            anyhow::bail!("No officer is being edited.");
        };
        let mut officer = self
            .roster_officer()
            .cloned()
            .context("No officer is being edited.")?;
        if self.seat() == Seat::Founder {
            officer = self.saved_officers.library_build_for_founder(officer);
        }
        let id = if as_new {
            // The new officer keeps the edited name as it is; only Clone numbers names.
            Uuid::new_v4()
        } else {
            *id
        };
        officer.library_id = Some(id);
        let name = officer.name();
        self.saved_officers.put(&library_dir(), officer.clone())?;
        // The new officer takes the original's seat in the project, founder or court,
        // with its relationships; the original stays only in the library.
        let mut replaced = None;
        if as_new && let Some((original, project)) = self.library_edit.as_mut() {
            if !project.founder_pending && project.founder.library_id == Some(*original) {
                let mut founder = officer.with_founder_defaults();
                founder.starting_rank = None;
                let former = std::mem::replace(&mut project.founder, founder);
                replaced = Some(former.name());
            } else if let Some(seat) = project
                .officers
                .iter_mut()
                .find(|seat| seat.library_id == Some(*original))
            {
                let former = std::mem::replace(seat, officer);
                replaced = Some(former.name());
            }
        }
        Ok(if let Some(former) = replaced {
            format!("{name} was added to the Officer Library and replaced {former} in the roster.")
        } else if as_new {
            format!("{name} was added to the Officer Library.")
        } else {
            format!("Saved the changes to {name}.")
        })
    }

    /// Asks whether a Roster officer edited with Edit overwrites its library original or
    /// becomes a new library officer, then leaves.
    fn confirm_roster_save(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        let name = self
            .roster_officer()
            .map_or_else(|| "this officer".into(), Officer::name);
        // Wide enough for its four buttons at every text size.
        let width = gpui::px(600. * self.text_size.factor());
        let editor = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let overwrite = editor.clone();
            let as_new = editor.clone();
            let skip = editor.clone();
            dialog
                .title("Save officer?")
                .w(width)
                .child(body(format!(
                    "Overwrite {name} in the Officer Library, or save these changes as a new \
                     officer who takes {name}'s place in the roster? {name} stays in the \
                     library as it was."
                )))
                .overlay_closable(false)
                .button_props(
                    super::dialog_buttons(cx)
                        .ok_text("Overwrite")
                        .cancel_text("Cancel"),
                )
                .footer(move |ok, cancel, window, cx| {
                    let skip = skip.clone();
                    let as_new = as_new.clone();
                    vec![
                        cancel(window, cx),
                        super::action_button("roster-dont-save", cx)
                            .label("Don't save")
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = skip.update(cx, |this, cx| {
                                    this.discard_character_changes(window, cx);
                                    this.go(leave, window, cx);
                                });
                            })
                            .into_any_element(),
                        super::action_button("roster-save-new", cx)
                            .label("Save as new officer")
                            .on_click(move |_, window, cx| {
                                let _ = as_new.update(cx, |this, cx| {
                                    if this.finish_roster_save(true, leave, window, cx) {
                                        window.close_dialog(cx);
                                    }
                                });
                            })
                            .into_any_element(),
                        ok(window, cx),
                    ]
                })
                .on_ok(move |_, window, cx| {
                    overwrite
                        .update(cx, |this, cx| {
                            this.finish_roster_save(false, leave, window, cx)
                        })
                        .unwrap_or(true)
                })
        });
    }

    /// Saves a Roster edit and leaves; on failure reports why and stays. True when saved.
    fn finish_roster_save(
        &mut self,
        as_new: bool,
        leave: Leave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.save_roster_edit(as_new) {
            Ok(message) => {
                self.mark_character_unchanged();
                self.go(leave, window, cx);
                self.report_officer_action(Ok(message), cx);
                true
            }
            Err(error) => {
                self.report_officer_action(Err(error), cx);
                false
            }
        }
    }

    /// Leaves the character screen. With changes since it opened, first asks whether to
    /// save them (Save), discard them (Don't save) or stay (Cancel).
    pub(super) fn leave_character(
        &mut self,
        leave: Leave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The current page in the rail: from an officer, founder or not, that means its
        // list.
        let leave = match leave {
            Leave::To(Page::Officers) if self.founder_draft.is_some() => leave,
            Leave::To(Page::Officers) if self.court_view.founder_origin().is_some() => {
                self.return_to_officers(window, cx);
                return;
            }
            Leave::To(page) if page == self.page && self.officer_editor.is_some() => Leave::Back,
            Leave::To(page) if page == self.page => return,
            leave => leave,
        };
        if !self.in_character_editor() || !self.character_changed() {
            self.go(leave, window, cx);
            return;
        }
        if self.roster_edit {
            self.confirm_roster_save(leave, window, cx);
            return;
        }
        let name = match self.officer_editor.as_ref().map(|editor| editor.seat) {
            Some(Seat::Court(index)) if index >= self.config.officers.len() => {
                "This character".into()
            }
            Some(seat) => self.config.member(seat).name(),
            None => "This character".into(),
        };
        let draft = self.founder_draft.is_some();
        let question = if draft {
            format!("Choose {name} as your founder or discard this draft to leave the seat empty.")
        } else {
            format!("Save the changes to {name} before leaving? Don't save discards them.")
        };
        let editor = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let save = editor.clone();
            let skip = editor.clone();
            dialog
                .title(if draft {
                    "Choose this founder?"
                } else {
                    "Save changes?"
                })
                .child(body(question.clone()))
                .overlay_closable(false)
                .button_props(
                    super::dialog_buttons(cx)
                        .ok_text(if draft { "Choose founder" } else { "Save" })
                        .cancel_text("Cancel"),
                )
                .footer(move |ok, cancel, window, cx| {
                    let skip = skip.clone();
                    vec![
                        cancel(window, cx),
                        super::action_button("dont-save", cx)
                            .label(if draft { "Discard draft" } else { "Don't save" })
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let _ = skip.update(cx, |this, cx| {
                                    if !draft {
                                        this.discard_character_changes(window, cx);
                                    }
                                    this.go(leave, window, cx);
                                });
                            })
                            .into_any_element(),
                        ok(window, cx),
                    ]
                })
                .on_ok(move |_, window, cx| {
                    save.update(cx, |this, cx| {
                        if draft {
                            return this.finish_founder_draft(true, leave, window, cx);
                        }
                        let officer = this.member().clone();
                        if let Err(error) = this.saved_officers.put(&library_dir(), officer) {
                            window.push_notification(
                                format!("Could not save officer: {error:#}"),
                                cx,
                            );
                            return false;
                        }
                        this.mark_character_unchanged();
                        this.go(leave, window, cx);
                        true
                    })
                    .unwrap_or(true)
                })
        });
    }

    fn go(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        if self.founder_draft.is_some() {
            self.finish_founder_draft(false, leave, window, cx);
            return;
        }
        match leave {
            Leave::Back if self.officer_editor.is_some() => self.return_to_officers(window, cx),
            Leave::Back => self.change_page(Page::Officers, window, cx),
            Leave::To(page) => {
                // Another page starts at its top.
                self.list_place = None;
                self.change_page(page, window, cx);
                if page == Page::Library {
                    self.open_officer_library(window, cx);
                }
            }
        }
        cx.notify();
    }
}

/// Where leaving the character screen goes: back to its parent (the Roster or the Officer
/// Library), or to a page picked in the rail.
#[derive(Clone, Copy)]
pub(super) enum Leave {
    Back,
    To(Page),
}
