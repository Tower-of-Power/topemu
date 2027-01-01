// SPDX-License-Identifier: MPL-2.0
use std::{env, io, path::PathBuf};
use top_platform_sdl::{Window, choose_folders};
use top_runtime::input;
use top_ui::settings::{DataFolder, FolderEdit};

use super::{Desktop, Dialog, library_view};
use crate::library;

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn browse_folders(&self, window: &Window) {
        let sender = self.folder_chooser.clone();
        choose_folders(window, move |choice| {
            let _ = sender.send(choice);
        });
    }

    pub(super) fn add_folders(&mut self, folders: Vec<PathBuf>) {
        if folders.is_empty() {
            return;
        }
        let mut added = Vec::new();
        for folder in folders {
            if self.config.settings.add_content_path(folder.clone()) {
                added.push(folder);
            }
        }
        self.folder_note = Some(match added.as_slice() {
            [] => "Those folders are already in the list.".into(),
            [one] => format!("Added {}.", one.display()),
            many => format!("Added {} folders.", many.len()),
        });
        if !added.is_empty() {
            self.save_config();
            self.scan_folders(added);
        }
    }

    /// A path typed on the Game list page. `~` is the home folder.
    fn add_typed_folder(&mut self, typed: &str) {
        let path = match typed.strip_prefix("~/").or((typed == "~").then_some("")) {
            Some(rest) => env::var_os("HOME").map_or_else(
                || PathBuf::from(typed),
                |home| PathBuf::from(home).join(rest),
            ),
            None => PathBuf::from(typed),
        };
        if path.is_dir() {
            self.add_folders(vec![path]);
        } else {
            self.folder_note = Some(format!(
                "\u{201c}{typed}\u{201d} is not a folder that exists, so it was not added."
            ));
        }
    }

    /// One edit from the Game list page. `drawn` is the folder list the
    /// page drew, which its indexes point into. Returns whether the
    /// player asked for the folder picker.
    pub(super) fn folder_edit(&mut self, edit: FolderEdit, drawn: &[PathBuf]) -> bool {
        match edit {
            FolderEdit::OnlineDatabase(enabled) => {
                self.database_online
                    .store(enabled, std::sync::atomic::Ordering::Release);
                self.config
                    .settings
                    .library_view
                    .insert("online_database".into(), enabled.into());
                self.save_config();
                self.poll_library_media();
            }
            FolderEdit::DatabaseNames(enabled) => {
                super::names::set_enabled(&mut self.config.settings, enabled);
                self.save_config();
                self.publish_library();
            }
            FolderEdit::DownloadPictures(enabled) => {
                self.config
                    .settings
                    .library_view
                    .insert("download_pictures".into(), enabled.into());
                self.save_config();
                self.poll_library_media();
            }
            FolderEdit::PictureCacheLimit(limit) => {
                self.config.settings.library_view.insert(
                    "picture_cache_mib".into(),
                    i64::try_from(limit.mib()).unwrap_or(512).into(),
                );
                self.save_config();
                self.poll_library_media();
            }
            FolderEdit::ClearPictureCache => {
                let root = self
                    .folders
                    .path(DataFolder::Root, &self.config.settings)
                    .join("Cache/media");
                self.library_data.media.clear(root);
                self.poll_library_media();
            }
            FolderEdit::Browse => return true,
            FolderEdit::Add(typed) => self.add_typed_folder(&typed),
            FolderEdit::Remove(index) => {
                if let Some(path) = drawn
                    .get(index)
                    .filter(|path| self.config.settings.content_paths.contains(path))
                    .cloned()
                {
                    self.config.settings.remove_content_path(&path);
                    let remaining = &self.config.settings.content_paths;
                    self.library.forget(&path, remaining);
                    self.folder_note =
                        Some(match remaining.iter().find(|root| path.starts_with(root)) {
                            Some(holder) => format!(
                                "Removed {}. Its games stay listed: {} holds them.",
                                path.display(),
                                holder.display()
                            ),
                            None => format!(
                                "Removed {}. Its games are no longer listed.",
                                path.display()
                            ),
                        });
                    self.save_config();
                    self.update_library_systems();
                    self.invalidate_library_details();
                    self.publish_library();
                    self.refresh_xband_picker();
                }
            }
            FolderEdit::Rescan => self.refresh_library(),
        }
        false
    }
    pub(super) fn change_location(&mut self, location: DataFolder, path: Option<PathBuf>) {
        let previous = self.config.settings.content_paths.clone();
        match self.folders.remap(location, path, &mut self.config) {
            Ok(()) => {
                self.restart_load(
                    "data_folders_changed",
                    crate::load_error::Problem::data_folders_changed,
                );
                if matches!(location, DataFolder::Root | DataFolder::Config) {
                    let (hotkeys, mut warnings) =
                        library::load_hotkeys(&self.config.settings.hotkeys);
                    warnings.extend(super::profiles::warnings(&self.config));
                    self.refresh_shader();
                    self.shell.hotkeys = hotkeys;
                    // A launch-failure dialog raised by the restart above
                    // keeps its place; the warnings follow its lines.
                    if let Some(dialog) = &mut self.dialog {
                        dialog.lines.extend(warnings);
                    } else if !warnings.is_empty() {
                        self.dialog = Some(Dialog::plain("Configuration warnings", warnings));
                    }
                    self.saved_view = library_view::load(&self.config.settings);
                    self.shell.library.view = self.saved_view;
                    self.shell
                        .library
                        .set_backdrops(super::visual::backdrops(&self.config.settings));
                    self.audience = library_view::audience(&self.config.settings);
                    self.database_online.store(
                        self.config
                            .settings
                            .library_view
                            .get("online_database")
                            .and_then(toml::Value::as_bool)
                            .unwrap_or(true),
                        std::sync::atomic::Ordering::Release,
                    );
                    self.cartridge_page = None;
                }
                if matches!(
                    location,
                    DataFolder::Roms | DataFolder::Root | DataFolder::Config
                ) {
                    let current = &self.config.settings.content_paths;
                    for removed in previous.iter().filter(|path| !current.contains(path)) {
                        self.library.forget(removed, current);
                    }
                    let added = current
                        .iter()
                        .filter(|path| !previous.contains(path))
                        .cloned()
                        .collect();
                    if location == DataFolder::Root {
                        if self.library_waits.is_some() {
                            self.read_library();
                        } else {
                            self.library.relocate(self.library_cache_path());
                        }
                        if self.library_meta.is_waiting() {
                            self.read_favourites();
                        }
                    }
                    self.library_scan_finished();
                    self.invalidate_library_details();
                    self.publish_library();
                    self.scan_folders(added);
                }
                if location == DataFolder::Packs {
                    self.invalidate_library_details();
                }
                if matches!(location, DataFolder::Saves | DataFolder::States) {
                    self.library_data.check_saves();
                    self.invalidate_library_details();
                }
                if matches!(
                    location,
                    DataFolder::Bios | DataFolder::Root | DataFolder::Config
                ) {
                    let () = top_i18n::with_locale(self.bridge.locale(), || {
                        let (config, folder) = (&self.config.settings, self.folders.default_bios());
                        if location == DataFolder::Bios {
                            self.bios.check_again(config, folder);
                        } else {
                            self.bios.refresh(config, folder);
                        }
                    });
                }
                if matches!(location, DataFolder::Root | DataFolder::Config) {
                    self.rescan_libretro_cores();
                }
                self.sync_diagnostic_setting();
                self.notify("Folder updated.".into(), 3.);
            }
            Err(error) => self.report(error),
        }
    }
}

/// Where this machine keeps what the app can make again. No cloud service
/// synchronises it, unlike the data folder.
pub(super) fn cache_directory() -> io::Result<PathBuf> {
    let set = |name| env::var_os(name).filter(|path| !path.is_empty());
    let folder = if cfg!(target_os = "windows") {
        set("LOCALAPPDATA").map(|path| PathBuf::from(path).join("TopEmu").join("Cache"))
    } else if cfg!(target_os = "macos") {
        set("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library/Caches")
                .join("org.topemu.tower-of-power")
        })
    } else {
        set("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".cache")))
            .map(|path| path.join("topemu"))
    };
    folder.ok_or_else(|| io::Error::other("no cache directory"))
}

/// The folder where the system keeps the settings of programs, on this
/// machine. Unlike the data folder it is never in a cloud.
pub(crate) fn config_parent() -> io::Result<PathBuf> {
    let path = if cfg!(target_os = "windows") {
        env::var_os("APPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("HOME").map(|home| {
                    PathBuf::from(home).join(if cfg!(target_os = "macos") {
                        "Library/Application Support"
                    } else {
                        ".config"
                    })
                })
            })
    };
    path.ok_or_else(|| io::Error::other("no application configuration directory"))
}

pub(super) fn config_directory() -> io::Result<PathBuf> {
    crate::folders::product_directory(&config_parent()?, "tower-of-power")
}
