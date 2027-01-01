// SPDX-License-Identifier: MPL-2.0
//! Desktop catalog management, picker modal, settings edits and runtime state
//! for hosted libretro cores (Tier H1, ADR-0006).

use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};

use top_content::Source;
use top_host_api::{OptionCategory, OptionDef, OptionSet};
use top_libretro_host::{CoreCatalog, CoreDescriptor, SerializationQuirks};
use top_platform_sdl::Window;
use top_runtime::{config::LibretroConfig, input, libretro::HostedCoreSnapshot};
use top_ui::{
    libretro_picker::{LibretroPickerAnswer, LibretroPickerWindow},
    settings::{
        LibretroCoreRow, LibretroExtensionAssoc, LibretroSettingsEdit, LibretroSettingsPage,
    },
};

use super::{Desktop, FileChoice};
use crate::launch::libretro as launch_libretro;

/// Active hosted libretro core metadata held on [`super::Running`].
pub(super) struct HostedCoreState {
    pub core_id: String,
    pub core_path: PathBuf,
    pub system_name: String,
    pub no_game: bool,
    pub snapshot: HostedCoreSnapshot,
    pub visible_options: Vec<OptionDef>,
    pub snapshot_rx: Option<Receiver<Option<HostedCoreSnapshot>>>,
    pub serialization_note: Option<String>,
}

impl HostedCoreState {
    #[must_use]
    pub(super) fn new(
        core_id: String,
        core_path: PathBuf,
        system_name: String,
        no_game: bool,
        snapshot: HostedCoreSnapshot,
    ) -> Self {
        let visible_options = filter_visible_options(&snapshot);
        let serialization_note = serialization_note(snapshot.quirks);
        Self {
            core_id,
            core_path,
            system_name,
            no_game,
            snapshot,
            visible_options,
            snapshot_rx: None,
            serialization_note,
        }
    }

    pub(super) fn update_snapshot(&mut self, snapshot: HostedCoreSnapshot) {
        self.visible_options = filter_visible_options(&snapshot);
        self.serialization_note = serialization_note(snapshot.quirks);
        self.snapshot = snapshot;
    }

    #[must_use]
    pub(super) fn disc_titles(&self) -> Vec<String> {
        disc_titles_from_labels(&self.snapshot.disc_labels)
    }
}

impl OptionSet for HostedCoreState {
    fn categories(&self) -> &[OptionCategory] {
        &self.snapshot.categories
    }

    fn schema(&self) -> &[OptionDef] {
        &self.visible_options
    }

    fn value(&self, key: &str) -> Option<&str> {
        self.snapshot.value(key)
    }
}

fn filter_visible_options(snapshot: &HostedCoreSnapshot) -> Vec<OptionDef> {
    snapshot
        .options
        .iter()
        .filter(|option| snapshot.is_visible(&option.key))
        .cloned()
        .collect()
}

pub(super) fn disc_titles_from_labels(labels: &[String]) -> Vec<String> {
    labels
        .iter()
        .enumerate()
        .map(|(index, label)| {
            if label.is_empty() {
                format!("Disc {}", index + 1)
            } else {
                label.clone()
            }
        })
        .collect()
}

/// Human-readable summary of core serialization quirks for the status bar chip.
#[must_use]
pub(crate) fn serialization_note(quirks: SerializationQuirks) -> Option<String> {
    let mut notes = Vec::new();
    if quirks.single_session {
        notes.push("save states disabled (single-session core)");
    } else if quirks.incomplete {
        notes.push("save states may be incomplete");
    }
    if quirks.must_initialize {
        notes.push("save states wait for core initialization");
    }
    if quirks.endian_dependent || quirks.platform_dependent {
        notes.push("save states are platform-dependent");
    }
    (!notes.is_empty()).then(|| notes.join("; "))
}

/// Pending ROM target for the "Browse for core…" file dialog, carrying any
/// unpacked `(game_key, bytes)` from an archive-member ROM.
pub(super) struct BrowseCoreTarget {
    pub source: Source,
    pub preloaded: Option<(String, Vec<u8>)>,
}

/// Data backing an open [`LibretroPickerWindow`] modal.
pub(super) struct PickerContext {
    pub source: Source,
    pub rom_title: String,
    pub extension: String,
    pub cores: Vec<LibretroCoreRow>,
    pub preloaded: Option<(String, Vec<u8>)>,
}

/// Desktop-owned hosted libretro catalog, picker modal and pending file dialogs.
#[derive(Default)]
pub(super) struct DesktopLibretro {
    pub catalog: CoreCatalog,
    pub last_error: Option<String>,
    pub picker: LibretroPickerWindow,
    pub picker_context: Option<PickerContext>,
    pub add_dir_picker: Option<Receiver<FileChoice>>,
    pub browse_core_picker: Option<(BrowseCoreTarget, Receiver<FileChoice>)>,
    pub rom_for_core_picker: Option<(Option<PathBuf>, Receiver<FileChoice>)>,
    pub request_add_dir: bool,
    pub request_browse_core: Option<BrowseCoreTarget>,
    pub request_rom_for_core: Option<PathBuf>,
}

impl DesktopLibretro {
    pub(super) fn close_picker(&mut self) {
        self.picker.close();
        self.picker_context = None;
    }
}

/// Project one [`CoreDescriptor`] into a UI [`LibretroCoreRow`].
#[must_use]
pub(crate) fn descriptor_to_row(desc: &CoreDescriptor) -> LibretroCoreRow {
    let firmware_summary = if desc.firmware.is_empty() {
        None
    } else {
        let required = desc.firmware.iter().filter(|f| !f.optional).count();
        let optional = desc.firmware.len() - required;
        Some(match (required, optional) {
            (r, 0) => format!("{r} required"),
            (0, o) => format!("{o} optional"),
            (r, o) => format!("{r} required, {o} optional"),
        })
    };
    LibretroCoreRow {
        id: desc.id.clone(),
        name: desc.core_name.clone(),
        display_name: desc.display_name.clone(),
        version: desc.version.clone(),
        system_name: desc.system_name.clone(),
        extensions: desc.extensions.clone(),
        supports_no_game: desc.supports_no_game,
        needs_fullpath: desc.needs_fullpath,
        has_info: desc.has_info,
        path: desc.path.clone(),
        firmware_summary,
        status_note: None,
    }
}

/// Project a [`CoreCatalog`] and persisted [`LibretroConfig`] into the settings
/// page view model.
#[must_use]
pub(crate) fn project_settings_page(
    catalog: &CoreCatalog,
    default_cores_dir: &Path,
    config: &LibretroConfig,
    last_error: Option<&str>,
) -> LibretroSettingsPage {
    let cores: Vec<LibretroCoreRow> = catalog.cores().iter().map(descriptor_to_row).collect();
    let mut extensions = BTreeSet::new();
    for ext in catalog.all_extensions() {
        extensions.insert(ext);
    }
    for ext in config.extension_cores.keys() {
        let normalized = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        if !normalized.is_empty() {
            extensions.insert(normalized);
        }
    }
    let associations = extensions
        .into_iter()
        .map(|extension| {
            let core_path = config
                .extension_cores
                .iter()
                .find(|(candidate, _)| {
                    candidate
                        .trim()
                        .trim_start_matches('.')
                        .eq_ignore_ascii_case(&extension)
                })
                .map(|(_, path)| path.clone());
            LibretroExtensionAssoc {
                extension,
                core_path,
            }
        })
        .collect();

    LibretroSettingsPage {
        cores_dirs: config.cores_dirs.clone(),
        default_cores_dir: default_cores_dir.to_path_buf(),
        cores,
        associations,
        scanning: false,
        last_error: last_error.map(str::to_owned),
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn rescan_libretro_cores(&mut self) {
        self.reads.supersede(super::after_first_frame::LIBRETRO);
        self.libretro.catalog = launch_libretro::scan_catalog(&self.folders, &self.config.settings);
        self.libretro.last_error = None;
    }

    pub(super) fn libretro_settings_page(&self) -> LibretroSettingsPage {
        project_settings_page(
            &self.libretro.catalog,
            &self.folders.default_cores(),
            &self.config.settings.libretro,
            self.libretro.last_error.as_deref(),
        )
    }

    pub(super) fn libretro_edit(&mut self, edit: LibretroSettingsEdit) {
        match edit {
            LibretroSettingsEdit::AddCoresFolder => {
                self.libretro.request_add_dir = true;
            }
            LibretroSettingsEdit::RemoveCoresFolder(path) => {
                let before = self.config.settings.libretro.cores_dirs.len();
                self.config
                    .settings
                    .libretro
                    .cores_dirs
                    .retain(|dir| dir != &path);
                if self.config.settings.libretro.cores_dirs.len() != before {
                    self.save_config();
                    self.rescan_libretro_cores();
                }
            }
            LibretroSettingsEdit::RescanCores => {
                self.rescan_libretro_cores();
                let count = self.libretro.catalog.cores().len();
                self.notify(
                    match count {
                        0 => "No libretro cores found.".into(),
                        1 => "Found 1 libretro core.".into(),
                        n => format!("Found {n} libretro cores."),
                    },
                    3.0,
                );
            }
            LibretroSettingsEdit::LaunchCoreNoGame(core_path) => {
                self.request_open_libretro(core_path, None, None);
            }
            LibretroSettingsEdit::OpenRomWithCore(core_path) => {
                self.libretro.request_rom_for_core = Some(core_path);
            }
            LibretroSettingsEdit::SetExtensionCore {
                extension,
                core_path,
            } => {
                let ext = extension
                    .trim()
                    .trim_start_matches('.')
                    .to_ascii_lowercase();
                if ext.is_empty() {
                    return;
                }
                if let Some(path) = core_path {
                    self.config
                        .settings
                        .libretro
                        .extension_cores
                        .insert(ext, path);
                } else {
                    self.config.settings.libretro.extension_cores.remove(&ext);
                }
                self.save_config();
            }
        }
    }

    pub(super) fn open_with_libretro_core(&mut self, window: &Window) -> io::Result<()> {
        let (send, receive) = mpsc::channel();
        top_platform_sdl::choose_firmware(window, move |choice| {
            let _ = send.send(choice);
        })?;
        self.libretro.rom_for_core_picker = Some((None, receive));
        Ok(())
    }

    pub(super) fn open_libretro_picker(
        &mut self,
        source: Source,
        extension: String,
        candidates: &[CoreDescriptor],
        preloaded: Option<(String, Vec<u8>)>,
    ) {
        let cores = candidates.iter().map(descriptor_to_row).collect();
        self.libretro.picker_context = Some(PickerContext {
            rom_title: source.title(),
            source,
            extension,
            cores,
            preloaded,
        });
        self.libretro.picker.open();
    }

    pub(super) fn handle_libretro_picker_answer(&mut self, answer: LibretroPickerAnswer) {
        let Some(context) = self.libretro.picker_context.take() else {
            return;
        };
        match answer {
            LibretroPickerAnswer::Choose {
                core_path,
                remember_for_extension,
            } => {
                if remember_for_extension && !context.extension.is_empty() {
                    let ext = context
                        .extension
                        .trim()
                        .trim_start_matches('.')
                        .to_ascii_lowercase();
                    if !ext.is_empty() {
                        self.config
                            .settings
                            .libretro
                            .extension_cores
                            .insert(ext, core_path.clone());
                        self.save_config();
                    }
                }
                self.request_open_libretro(core_path, Some(context.source), context.preloaded);
            }
            LibretroPickerAnswer::BrowseCore => {
                self.libretro.request_browse_core = Some(BrowseCoreTarget {
                    source: context.source,
                    preloaded: context.preloaded,
                });
            }
            LibretroPickerAnswer::Cancel => {}
        }
    }

    pub(super) fn show_libretro_pickers(&mut self, window: &Window) {
        if std::mem::take(&mut self.libretro.request_add_dir) {
            let (send, receive) = mpsc::channel();
            // `choose_folder` returns `()` and delivers any dialog error
            // asynchronously through `choice`, handled in `poll_libretro`.
            top_platform_sdl::choose_folder(window, move |choice| {
                let _ = send.send(choice);
            });
            self.libretro.add_dir_picker = Some(receive);
        }
        if let Some(target) = self.libretro.request_browse_core.take() {
            let (send, receive) = mpsc::channel();
            if let Err(error) = top_platform_sdl::choose_firmware(window, move |choice| {
                let _ = send.send(choice);
            }) {
                self.report(error);
            } else {
                self.libretro.browse_core_picker = Some((target, receive));
            }
        }
        if let Some(core_path) = self.libretro.request_rom_for_core.take() {
            let (send, receive) = mpsc::channel();
            if let Err(error) = top_platform_sdl::choose_firmware(window, move |choice| {
                let _ = send.send(choice);
            }) {
                self.report(error);
            } else {
                self.libretro.rom_for_core_picker = Some((Some(core_path), receive));
            }
        }
    }

    #[allow(clippy::too_many_lines)] // Polls the three async libretro file/folder pickers.
    pub(super) fn poll_libretro(&mut self) -> bool {
        let mut changed = false;

        if let Some(receiver) = &self.libretro.add_dir_picker {
            match receiver.try_recv() {
                Ok(choice) => {
                    self.libretro.add_dir_picker = None;
                    match choice {
                        Ok(Some(dir)) => {
                            if !self.config.settings.libretro.cores_dirs.contains(&dir) {
                                self.config.settings.libretro.cores_dirs.push(dir);
                                self.save_config();
                                self.rescan_libretro_cores();
                            }
                        }
                        Ok(None) => {}
                        Err(error) => {
                            self.libretro.last_error = Some(error.to_string());
                            self.report(error);
                        }
                    }
                    changed = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.libretro.add_dir_picker = None;
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        if let Some((_, receiver)) = &self.libretro.browse_core_picker {
            match receiver.try_recv() {
                Ok(choice) => {
                    let (target, _) = self.libretro.browse_core_picker.take().unwrap();
                    match choice {
                        Ok(Some(core_path)) => {
                            self.request_open_libretro(
                                core_path,
                                Some(target.source),
                                target.preloaded,
                            );
                        }
                        Ok(None) => {}
                        Err(error) => self.report(error),
                    }
                    changed = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.libretro.browse_core_picker = None;
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        if let Some((_, receiver)) = &self.libretro.rom_for_core_picker {
            match receiver.try_recv() {
                Ok(choice) => {
                    let (core_path, _) = self.libretro.rom_for_core_picker.take().unwrap();
                    match choice {
                        Ok(Some(rom_path)) => {
                            let source = Source::file(rom_path);
                            if let Some(core_path) = core_path {
                                self.request_open_libretro(core_path, Some(source), None);
                            } else {
                                self.rescan_libretro_cores();
                                let ext = launch_libretro::normalized_extension(source.game_path());
                                let matching: Vec<CoreDescriptor> = self
                                    .libretro
                                    .catalog
                                    .cores_for_extension(&ext)
                                    .into_iter()
                                    .cloned()
                                    .collect();
                                let candidates = if matching.is_empty() {
                                    self.libretro.catalog.cores().to_vec()
                                } else {
                                    matching
                                };
                                self.open_libretro_picker(source, ext, &candidates, None);
                            }
                        }
                        Ok(None) => {}
                        Err(error) => self.report(error),
                    }
                    changed = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.libretro.rom_for_core_picker = None;
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use top_libretro_host::CoreCatalog;

    #[test]
    fn projects_catalog_and_associations_into_settings_page() {
        let dir = tempfile::tempdir().unwrap();
        let cores_dir = crate::folders::Folders::legacy(dir.path().to_owned()).default_cores();
        fs::create_dir_all(&cores_dir).unwrap();
        let ext = CoreCatalog::platform_core_extension();
        let core_a = cores_dir.join(format!("alpha_libretro{ext}"));
        let core_b = cores_dir.join(format!("beta_libretro{ext}"));
        fs::write(&core_a, b"").unwrap();
        fs::write(&core_b, b"").unwrap();
        fs::write(
            cores_dir.join("alpha_libretro.info"),
            "display_name = \"Alpha Core\"\n\
             corename = \"Alpha\"\n\
             display_version = \"1.2.0\"\n\
             systemname = \"Example System\"\n\
             supported_extensions = \"foo|bar\"\n\
             supports_no_game = \"true\"\n\
             firmware_count = 2\n\
             firmware0_path = \"bios.rom\"\n\
             firmware0_desc = \"System BIOS\"\n\
             firmware0_opt = \"false\"\n\
             firmware1_path = \"opt.rom\"\n\
             firmware1_desc = \"Optional ROM\"\n\
             firmware1_opt = \"true\"\n",
        )
        .unwrap();

        let catalog = CoreCatalog::scan(std::slice::from_ref(&cores_dir));
        let mut config = LibretroConfig::default();
        config.cores_dirs.push(dir.path().join("extra"));
        config.extension_cores.insert("bar".into(), core_a.clone());
        config
            .extension_cores
            .insert("custom".into(), core_b.clone());

        let page = project_settings_page(&catalog, &cores_dir, &config, Some("warning"));
        assert_eq!(page.default_cores_dir, dir.path().join("Libretro"));
        assert_eq!(page.cores_dirs, vec![dir.path().join("extra")]);
        assert_eq!(page.last_error.as_deref(), Some("warning"));
        assert!(!page.scanning);
        assert_eq!(page.cores.len(), 2);

        let alpha = page
            .cores
            .iter()
            .find(|c| c.id == "alpha_libretro")
            .unwrap();
        assert_eq!(alpha.display_name, "Alpha Core");
        assert_eq!(alpha.name, "Alpha");
        assert_eq!(alpha.version, "1.2.0");
        assert_eq!(alpha.system_name, "Example System");
        assert_eq!(alpha.extensions, vec!["bar", "foo"]);
        assert!(alpha.supports_no_game);
        assert!(alpha.has_info);
        assert_eq!(
            alpha.firmware_summary.as_deref(),
            Some("1 required, 1 optional")
        );

        let beta = page.cores.iter().find(|c| c.id == "beta_libretro").unwrap();
        assert!(!beta.has_info);
        assert_eq!(beta.firmware_summary, None);

        let assoc_exts: Vec<&str> = page
            .associations
            .iter()
            .map(|a| a.extension.as_str())
            .collect();
        assert_eq!(assoc_exts, vec!["bar", "custom", "foo"]);
        assert_eq!(
            page.associations
                .iter()
                .find(|a| a.extension == "bar")
                .and_then(|a| a.core_path.as_ref()),
            Some(&core_a)
        );
        assert_eq!(
            page.associations
                .iter()
                .find(|a| a.extension == "foo")
                .and_then(|a| a.core_path.as_ref()),
            None
        );
        assert_eq!(
            page.associations
                .iter()
                .find(|a| a.extension == "custom")
                .and_then(|a| a.core_path.as_ref()),
            Some(&core_b)
        );
    }

    #[test]
    fn formats_serialization_quirks_note() {
        assert_eq!(serialization_note(SerializationQuirks::default()), None);
        let note = serialization_note(SerializationQuirks {
            single_session: true,
            platform_dependent: true,
            ..SerializationQuirks::default()
        })
        .unwrap();
        assert!(note.contains("single-session"));
        assert!(note.contains("platform-dependent"));
    }
}
