// SPDX-License-Identifier: MPL-2.0
//! The global settings' Library page: the folders the library scans.
use egui::{Align, Key, Layout, RichText, TextEdit, Ui, accesskit::Live};

use top_i18n::t;

use super::{SettingsEdit, focus_ring};

/// The library folders as the shell last scanned them.
#[derive(Clone, Debug, Default)]
pub struct LibraryFolders {
    pub offline: bool,
    /// "Use database names" is off (ADR-0066 rule N5).
    pub own_titles: bool,
    pub pictures: LibraryPictures,
    pub folders: Vec<Folder>,
    /// A scan is running. Each folder's status is from the previous one.
    pub scanning: bool,
    /// The shell's answer to the last edit, such as a path it did not add
    /// and why. Shown under the heading and read by a screen reader.
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PictureCacheLimit {
    MiB256,
    #[default]
    MiB512,
    GiB1,
    GiB2,
}

impl PictureCacheLimit {
    const ALL: [Self; 4] = [Self::MiB256, Self::MiB512, Self::GiB1, Self::GiB2];

    #[must_use]
    pub const fn from_mib(value: Option<i64>) -> Self {
        match value {
            Some(256) => Self::MiB256,
            Some(1024) => Self::GiB1,
            Some(2048) => Self::GiB2,
            _ => Self::MiB512,
        }
    }

    #[must_use]
    pub const fn mib(self) -> u64 {
        match self {
            Self::MiB256 => 256,
            Self::MiB512 => 512,
            Self::GiB1 => 1024,
            Self::GiB2 => 2048,
        }
    }

    #[must_use]
    pub const fn bytes(self) -> u64 {
        self.mib() << 20
    }

    const fn label(self) -> &'static str {
        match self {
            Self::MiB256 => "256 MiB",
            Self::MiB512 => "512 MiB",
            Self::GiB1 => "1 GiB",
            Self::GiB2 => "2 GiB",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LibraryPictures {
    pub download: bool,
    pub limit: PictureCacheLimit,
    pub bytes: u64,
    pub full: bool,
}

impl Default for LibraryPictures {
    fn default() -> Self {
        Self {
            download: true,
            limit: PictureCacheLimit::default(),
            bytes: 0,
            full: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Folder {
    /// The path as the config stores it.
    pub path: String,
    /// What the last scan found there, in the shell's words: "12 games",
    /// "12 games, 3 files skipped", "Folder not found."
    pub status: String,
    /// The status is a problem, drawn in the warning colour.
    pub problem: bool,
}

/// What the page asks the shell to do. Indexes are into
/// [`LibraryFolders::folders`] as drawn on the pass that returned the
/// edit, so the shell resolves each one against that list, not against a
/// list an earlier edit of the same pass already changed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FolderEdit {
    OnlineDatabase(bool),
    DatabaseNames(bool),
    DownloadPictures(bool),
    PictureCacheLimit(PictureCacheLimit),
    ClearPictureCache,
    /// Show the system's folder picker and add what it returns.
    Browse,
    /// Add the path typed into the page's field, as typed but trimmed.
    Add(String),
    Remove(usize),
    Rescan,
}

#[derive(Default)]
pub(super) struct State {
    typed: String,
    /// A removed row took the focus with it. Give it to "Add folder…".
    refocus: bool,
}

impl State {
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        model: &LibraryFolders,
        edits: &mut Vec<SettingsEdit>,
    ) {
        let mut edit = |edit| edits.push(SettingsEdit::Folder(edit));
        ui.label(crate::design::text::title(t!("settings-page-library")));
        ui.label(RichText::new(t!("settings-library-help")).weak());
        if let Some(note) = &model.note {
            let label = ui.label(note);
            ui.ctx()
                .accesskit_node_builder(label.id, |node| node.set_live(Live::Polite));
        }
        ui.separator();

        if model.folders.is_empty() {
            ui.label(RichText::new(t!("settings-library-no-folders")).strong());
        }
        for (index, folder) in model.folders.iter().enumerate() {
            // Keyed by the path, not the position: when the list changes
            // under a focused Remove, the focus stays with its folder.
            let scope =
                egui::UiBuilder::new().scope_id(ui.make_persistent_id(("folder", &folder.path)));
            ui.scope_builder(scope, |ui| {
                ui.horizontal(|ui| {
                    let remove_width = 80.;
                    let text_width = (ui.available_width() - remove_width - 8.).max(0.);
                    ui.allocate_ui_with_layout(
                        egui::vec2(text_width, 0.),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(text_width);
                            ui.add(
                                egui::Label::new(RichText::new(&folder.path).strong()).truncate(),
                            );
                            let status = RichText::new(&folder.status);
                            ui.label(if folder.problem {
                                status.color(ui.visuals().warn_fg_color)
                            } else {
                                status.weak()
                            });
                        },
                    );
                    let remove = ui.button(t!("settings-library-remove"));
                    ui.ctx().accesskit_node_builder(remove.id, |node| {
                        node.set_label(t!(
                            "settings-library-remove-for",
                            path = folder.path.as_str()
                        ));
                    });
                    focus_ring(ui, &remove);
                    if remove.clicked() {
                        self.refocus = true;
                        edit(FolderEdit::Remove(index));
                    }
                });
            });
        }

        ui.add_space(6.);
        ui.horizontal(|ui| {
            let add = ui.next_auto_id();
            if std::mem::take(&mut self.refocus) {
                ui.memory_mut(|memory| memory.request_focus(add));
            }
            let browse = ui.button(t!("settings-library-add-folder"));
            focus_ring(ui, &browse);
            if browse.clicked() {
                edit(FolderEdit::Browse);
            }
            let rescan = ui.add_enabled(
                !model.scanning && !model.folders.is_empty(),
                egui::Button::new(if model.scanning {
                    t!("settings-library-scanning")
                } else {
                    t!("settings-library-rescan")
                }),
            );
            ui.ctx().accesskit_node_builder(rescan.id, |node| {
                node.set_label(if model.scanning {
                    t!("settings-library-rescan-scanning")
                } else {
                    t!("settings-library-rescan")
                });
            });
            focus_ring(ui, &rescan);
            if rescan.clicked() {
                edit(FolderEdit::Rescan);
            }
        });
        self.draw_typed(ui, edits);
        ui.separator();
        let mut online = !model.offline;
        let toggle = ui.checkbox(&mut online, t!("settings-library-online-database"));
        focus_ring(ui, &toggle);
        if toggle.changed() {
            edits.push(SettingsEdit::Folder(FolderEdit::OnlineDatabase(online)));
        }
        let mut names = !model.own_titles;
        let toggle = ui
            .checkbox(&mut names, t!("settings-library-database-names"))
            .on_hover_text(t!("settings-library-database-names-help"));
        focus_ring(ui, &toggle);
        if toggle.changed() {
            edits.push(SettingsEdit::Folder(FolderEdit::DatabaseNames(names)));
        }
        picture_settings(ui, &model.pictures, edits);
    }

    /// The fallback for a system without a folder picker, or a path at
    /// hand: type it, then Enter or Add.
    fn draw_typed(&mut self, ui: &mut Ui, edits: &mut Vec<SettingsEdit>) {
        ui.add_space(10.);
        let label = ui.label(t!("settings-library-typed"));
        ui.horizontal(|ui| {
            let id = ui.make_persistent_id("folder path");
            // Enter adds and keeps the focus here, ready for the next path.
            let enter = ui.memory(|memory| memory.has_focus(id))
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Enter));
            let mut field = TextEdit::singleline(&mut self.typed)
                .id(id)
                .desired_width((ui.available_width() - 70.).max(120.));
            // egui picks the hint before it applies input (F10a).
            if !ui.memory(|memory| memory.has_focus(id)) {
                field = field.hint_text(t!("settings-library-typed-hint"));
            }
            ui.add(field).labelled_by(label.id);
            let path = self.typed.trim().to_owned();
            let add = ui.add_enabled(
                !path.is_empty(),
                egui::Button::new(t!("settings-library-typed-add")),
            );
            ui.ctx().accesskit_node_builder(add.id, |node| {
                node.set_label(t!("settings-library-typed-add-name"));
            });
            focus_ring(ui, &add);
            if (add.clicked() || enter) && !path.is_empty() {
                edits.push(SettingsEdit::Folder(FolderEdit::Add(path)));
                self.typed.clear();
            }
        });
    }
}

fn picture_settings(ui: &mut Ui, current: &LibraryPictures, edits: &mut Vec<SettingsEdit>) {
    let mut download = current.download;
    ui.horizontal_wrapped(|ui| {
        ui.add_space(crate::design::space::LG);
        let download_toggle = ui.checkbox(&mut download, t!("settings-library-download-pictures"));
        focus_ring(ui, &download_toggle);
        if download_toggle.changed() {
            edits.push(SettingsEdit::Folder(FolderEdit::DownloadPictures(download)));
        }
    });
    let mut limit = current.limit;
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(t!("settings-library-cache-limit"));
        let salt = egui::IdSalt::new("picture cache limit");
        let cancel = egui::ComboBox::is_open(ui.ctx(), ui.make_persistent_id(salt))
            && ui.input(|input| input.key_pressed(Key::Escape));
        let choices = egui::ComboBox::from_id_salt("picture cache limit")
            .selected_text(limit.label())
            .show_ui(ui, |ui| {
                for choice in PictureCacheLimit::ALL {
                    let item = ui.selectable_label(limit == choice, choice.label());
                    focus_ring(ui, &item);
                    if item.clicked() {
                        limit = choice;
                        ui.close();
                        return true;
                    }
                }
                false
            });
        let choice = choices.response.labelled_by(label.id);
        if choices.inner == Some(true) || cancel {
            choice.request_focus();
        }
        focus_ring(ui, &choice);
        let clear = ui.button(t!("settings-library-cache-clear"));
        ui.ctx().accesskit_node_builder(clear.id, |node| {
            node.set_label(t!("settings-library-cache-clear-name"));
        });
        focus_ring(ui, &clear);
        if clear.clicked() {
            edits.push(SettingsEdit::Folder(FolderEdit::ClearPictureCache));
        }
    });
    if limit != current.limit {
        edits.push(SettingsEdit::Folder(FolderEdit::PictureCacheLimit(limit)));
    }
    let size = crate::game_list::format_size(current.bytes);
    let usage = if current.full {
        t!("settings-library-cache-full", size = size)
    } else {
        t!("settings-library-cache-used", size = size)
    };
    ui.label(crate::design::text::help(usage));
}
