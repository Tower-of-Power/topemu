// SPDX-License-Identifier: MPL-2.0
pub(super) mod search;
mod seeks_x32;

use super::{Desktop, Dialog};
use crate::{
    launch::Staged,
    pairing::{self, Mode1, Pair},
};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
};
use top_content::Source;
use top_runtime::{input::InputProvider, mdcd::MdCdMedia};
use top_ui::game_list::{DiscBadge, DiscChoice, GameId};

pub(super) const UNAVAILABLE: &str = "Rewind, run-ahead and debugger unavailable.";

#[derive(Clone)]
pub(super) struct Attachment {
    pub cue: PathBuf,
    pub explicit: bool,
    pub media: Arc<MdCdMedia>,
}

pub(super) struct Mounted {
    pub reading: top_ui::shell::DiscReading,
    pub slot_dir: String,
    pub warnings: bool,
    pub targets: Vec<crate::disc_target::Member>,
    pub x32cd: bool,
}

impl Mounted {
    pub fn badge(&self) -> DiscBadge {
        DiscBadge {
            label: if self.warnings { "CD !" } else { "CD" },
            detail: self.reading.detail.clone(),
            mega_cd_pairing: false,
        }
    }

    pub fn new(cd: &Attachment, id: top_session::MountedMedia, key: &str) -> Self {
        let hex = |bytes| format!("{:x}", sha2::digest::Output::<Sha256>::from(bytes));
        let bios = hex(id.bios.sha256);
        let fingerprint = hex(id.fingerprint);
        let profile = id.profile.unwrap_or("strict");
        let name = cd.cue.file_name().unwrap_or_default().to_string_lossy();
        let (slot, _) =
            crate::bios::slot_label(top_runtime::firmware::Slot::for_cd(id.bios.region));
        let short = format!("CD {name} · {slot} {}", &bios[..8]);
        let mut detail = format!(
            "{}\nDisc {fingerprint}\n{slot} · {:?} · {bios}\n{profile}",
            cd.cue.display(),
            id.bios.status
        );
        if cd
            .media
            .manifest
            .provenance
            .files
            .iter()
            .any(|file| file.audio.is_some_and(|a| a.trim.is_mp3()))
        {
            detail.push_str("\nMP3 cross-platform normalization is unqualified.");
        }
        if !cd.media.manifest.provenance.source_status.is_empty() {
            detail.push('\n');
            detail.push_str(cd.media.manifest.provenance.source_status);
        }
        for warning in &cd.media.manifest.provenance.warnings {
            detail.push('\n');
            detail.push_str(warning);
        }
        Self {
            reading: top_ui::shell::DiscReading {
                kind: top_ui::shell::DiscKind::MegaCd,
                video_fault: false,
                tray: None,
                titles: Vec::new(),
                short,
                detail,
            },
            warnings: !cd.media.manifest.provenance.warnings.is_empty(),
            targets: Vec::new(),
            x32cd: false,
            slot_dir: slot_directory(id, key, profile),
        }
    }
}

fn slot_directory(id: top_session::MountedMedia, key: &str, profile: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(key);
    digest.update(id.machine_fingerprint);
    digest.update(id.fingerprint);
    digest.update(id.media_digest);
    digest.update(id.bios.sha256);
    digest.update([id.bios.region as u8]);
    digest.update(profile);
    format!("cd-{:x}", digest.finalize())
}

pub(super) type Choice = (Source, DiscChoice, io::Result<Option<PathBuf>>);

pub(super) struct Import {
    staged: Staged,
    pub cue: PathBuf,
    explicit: bool,
    _cancel: CancelOnDrop,
    result: mpsc::Receiver<io::Result<MdCdMedia>>,
    preload: Option<top_content::GamePreload>,
    progress: Arc<AtomicU64>,
}

impl Import {
    pub fn label(&self) -> String {
        let progress = self.progress.load(Ordering::Relaxed);
        let completed = progress & u64::from(u32::MAX);
        let total = progress >> 32;
        let name = self.cue.file_name().unwrap_or_default().to_string_lossy();
        if let Some(percent) = (completed * 100).checked_div(total) {
            format!("{name} · {percent}%")
        } else {
            name.into_owned()
        }
    }
}

// A superseded or cancelled launch cannot publish its result.
struct CancelOnDrop(Arc<AtomicBool>);
impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn remember_mode1_source(&mut self, staged: &Staged) -> io::Result<()> {
        if staged.mode1_slot_dir().is_none() {
            return Ok(());
        }
        let Some(pair) = Mode1::saved(&self.config.settings, &staged.key)? else {
            return Ok(());
        };
        let Some(source) = staged.locator.file() else {
            return Ok(());
        };
        if pair.matches(source) {
            return Ok(());
        }
        let pair = pair.relocated(source)?;
        self.save_mode1_pair(source, &staged.key, Some(&pair))?;
        Ok(())
    }

    pub(super) fn apply_mode1_edit(&mut self, edit: &crate::launch::mode1::Edit) -> io::Result<()> {
        let changed = self.save_mode1_pair(&edit.source, &edit.key, edit.pair.as_ref())?;
        if !changed && edit.pair.is_none() {
            self.notify("This cartridge has no Mega CD pairing.".into(), 5.);
            return Ok(());
        }
        self.disc_reports.remove(&edit.source);
        self.publish_library();
        self.notify(
            if edit.pair.is_some() {
                "Mega CD pairing saved."
            } else {
                "Mega CD pairing removed."
            }
            .into(),
            5.,
        );
        Ok(())
    }

    fn save_mode1_pair(
        &mut self,
        source: &Source,
        key: &str,
        pair: Option<&Mode1>,
    ) -> io::Result<bool> {
        let current = &self.config.settings;
        let mut next = current.clone();
        if pair.is_some()
            && let Some((old_key, mut previous)) = Mode1::entries(current)
                .find(|(old_key, previous)| *old_key != key && previous.matches(source))
        {
            previous.forget_location();
            Mode1::write(&mut next, old_key, Some(&previous))?;
        }
        Mode1::write(&mut next, key, pair)?;
        if next.game_options == current.game_options {
            return Ok(false);
        }
        let previous = std::mem::replace(&mut self.config.settings, next);
        if let Err(error) = self.config.save() {
            self.config.settings = previous;
            return Err(error);
        }
        Ok(true)
    }

    pub(super) fn choose_disc(
        &mut self,
        id: Option<GameId>,
        choice: DiscChoice,
        window: &top_platform_sdl::Window,
    ) -> io::Result<()> {
        let source = match id {
            Some(id) => self.library.source_of(id),
            None => self.game.as_ref().and_then(|g| g.locator.file()),
        };
        let mode1 = matches!(choice, DiscChoice::Pair32x | DiscChoice::Unpair32x);
        let Some(source) = source.filter(|s| mode1 || s.member.is_none()).cloned() else {
            return Ok(());
        };
        match choice {
            DiscChoice::File | DiscChoice::Pair32x => {
                let sender = self.disc_picker.0.clone();
                let selected = move |result| {
                    let _ = sender.send((source, choice, result));
                };
                if mode1 {
                    top_platform_sdl::choose_disc_set(window, selected)
                } else {
                    top_platform_sdl::choose_disc(window, selected)
                }
            }
            DiscChoice::Unpair32x => {
                self.request_mode1_edit(source, None);
                Ok(())
            }
            DiscChoice::Auto | DiscChoice::Off => {
                self.set_disc_choice(&source, (choice == DiscChoice::Off).then_some("off"))?;
                if id.is_none() {
                    self.open_source(&source)?;
                }
                Ok(())
            }
        }
    }

    pub(super) fn set_disc_choice(
        &mut self,
        source: &Source,
        choice: Option<&str>,
    ) -> io::Result<()> {
        let (bytes, _) = source.read(top_content::CartridgeKind::MegaDrive)?;
        let key = crate::game_key(&bytes);
        let previous = self.config.settings.game_options.get(&key).cloned();
        let options = self
            .config
            .settings
            .game_options
            .entry(key.clone())
            .or_default();
        if let Some(value) = choice {
            options.insert(pairing::OPTION.into(), value.into());
            options.insert(
                pairing::PREFIX.into(),
                crate::game_key(&bytes[..bytes.len().min(top_content::HEAD)]),
            );
        } else {
            options.remove(pairing::OPTION);
            options.remove(pairing::PREFIX);
        }
        if let Err(error) = self.config.save() {
            if let Some(previous) = previous {
                self.config.settings.game_options.insert(key, previous);
            } else {
                self.config.settings.game_options.remove(&key);
            }
            return Err(error);
        }
        self.disc_reports.remove(source);
        self.library
            .update_cartridge(source, &bytes, &self.config.settings);
        self.library_scan_finished();
        self.invalidate_library_details();
        self.publish_library();
        Ok(())
    }

    /// Attach a chosen disc and start the cartridge with it. A choice that
    /// cannot be saved, or a cartridge that cannot be read, is the launch's
    /// failure dialog.
    pub(super) fn attach_disc(&mut self, source: &Source, cue: &Path) {
        if let Err(error) = self.attach_choice(source, cue) {
            let problem = crate::load_error::Problem::launch_setup(
                crate::load_error::SetupStep::AttachDisc(cue.to_owned()),
                &error,
            );
            self.refuse(source, None, problem);
        }
    }

    pub(super) fn attach_choice(&mut self, source: &Source, cue: &Path) -> io::Result<()> {
        let cue = pairing::portable_cue(&source.path, cue)?;
        let value = cue
            .to_str()
            .ok_or_else(|| io::Error::other("This CUE path cannot be saved as text."))?;
        self.set_disc_choice(source, Some(value))?;
        self.open_source(source)
    }

    pub(super) fn start_pairing(&mut self, staged: Staged) -> io::Result<()> {
        let Some(source) = staged.locator.file().cloned() else {
            return self.switch(staged, None, None);
        };
        self.disc_reports.remove(&source);
        let Some(md) = staged.md() else {
            return self.switch(staged, None, None);
        };
        if staged.family == top_content::Family::S32x || source.member.is_some() {
            return self.switch(staged, None, None);
        }
        let path = &source.path;
        let pair = Pair::resolve(
            path,
            pairing::saved(&self.config.settings, &staged.key),
            || {
                staged.discovery.as_ref().map_or_else(
                    || top_runtime::companion_cue(path),
                    |discovery| discovery.cd.clone().map_err(io::Error::other),
                )
            },
        );
        let (cue, explicit) = match pair {
            Pair::Candidate { cue, explicit } => (cue, explicit),
            Pair::Error(message) => return self.failed_disc(staged, false, message),
            Pair::Off | Pair::None => return self.switch(staged, None, None),
        };
        let mut settings = md.settings.clone();
        md.firmware.fit_attached_cd(&mut settings);
        let bios = md.firmware.cd_path(&settings);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let file = cue.clone();
        let (send, result) = mpsc::channel();
        let trace = staged.trace.clone();
        let progress = Arc::new(AtomicU64::new(0));
        let reported = progress.clone();
        let streaming = crate::launch::ngcd::launch_options(&self.folders, &self.config.settings);
        let preload = streaming.preload.clone();
        let config = self.config.settings.clone();
        let worker = thread::Builder::new()
            .name("companion disc import".into())
            .spawn(move || {
                let _import = trace.step("msu_disc_import");
                let cancelled = || stop.load(Ordering::Relaxed);
                let report = |done, total| {
                    reported.store(u64::from(total) << 32 | u64::from(done), Ordering::Relaxed);
                };
                let options =
                    top_content::ImportOptions::cancelling(&cancelled).with_progress(&report);
                let media = bios.and_then(|bios| {
                    let path = fs::canonicalize(&file)?;
                    MdCdMedia::import_checked(
                        &settings,
                        &file,
                        &bios,
                        &options,
                        &streaming,
                        |disc| {
                            let evidence =
                                top_content::identify_disc(Some(disc)).map_err(io::Error::other)?;
                            let member =
                                crate::disc_target::Member::new(&path, evidence.sega_target_hint);
                            if member.is_32x_cd(&config) {
                                return Err(io::Error::other(
                                    "Open this 32X CD disc directly to start it.",
                                ));
                            }
                            Ok(())
                        },
                    )
                });
                let _ = send.send(media);
            });
        if let Err(error) = worker {
            return self.failed_disc(staged, explicit, error.to_string());
        }
        self.import = Some(Import {
            preload,
            staged,
            cue,
            explicit,
            _cancel: CancelOnDrop(cancelled),
            result,
            progress,
        });
        Ok(())
    }

    pub(super) fn disc_error(&mut self, staged: &Staged, message: &str) {
        if let Some(source) = staged.locator.file() {
            self.disc_reports.insert(
                source.clone(),
                DiscBadge {
                    label: "CD !",
                    detail: message.into(),
                    mega_cd_pairing: false,
                },
            );
        }
        self.publish_library();
    }

    pub(super) fn disc_refusal(&mut self, staged: &Staged, message: String) {
        self.log_launch(format_args!(
            "Launch failed: {} kind=companion-disc: {message}",
            staged.locator
        ));
        self.dialog = Some(Dialog::plain(
            &format!("Could not attach CD to {}", self.title_of(&staged.locator)),
            vec![message],
        ));
    }

    fn failed_disc(&mut self, staged: Staged, explicit: bool, message: String) -> io::Result<()> {
        self.disc_error(&staged, &message);
        if explicit {
            self.disc_refusal(&staged, message);
            Ok(())
        } else {
            self.switch(staged, None, Some(message))
        }
    }

    pub(super) fn poll_disc(&mut self) -> bool {
        if let Ok((source, choice, selection)) = self.disc_picker.1.try_recv() {
            let result = selection.and_then(|path| {
                path.map_or(Ok(()), |path| {
                    if choice == DiscChoice::Pair32x {
                        self.request_mode1_edit(source.clone(), Some(path));
                    } else {
                        self.attach_disc(&source, &path);
                    }
                    Ok(())
                })
            });
            if let Err(e) = result {
                self.report(e);
            }
            return true;
        }
        let Some(import) = &self.import else {
            return false;
        };
        let result = match import.result.try_recv() {
            Ok(media) => media,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(io::Error::other("Disc import worker stopped."))
            }
        };
        let mut import = self.import.take().unwrap();
        let result = match result {
            Ok(media) => {
                crate::launch::preload_notice(&mut import.staged.files, import.preload.as_ref());
                import.staged.fit_attached_cd();
                self.switch(
                    import.staged,
                    Some(Attachment {
                        cue: import.cue,
                        explicit: import.explicit,
                        media: Arc::new(media),
                    }),
                    None,
                )
            }
            Err(error) => self.failed_disc(
                import.staged,
                import.explicit,
                format!(
                    "{}: {error}",
                    import.cue.file_name().unwrap_or_default().to_string_lossy()
                ),
            ),
        };
        if let Err(e) = result {
            self.report(e);
        }
        true
    }
}

#[cfg(test)]
mod slot_tests {
    use super::*;

    #[test]
    fn catalog_metadata_does_not_move_disc_slots() {
        let mut id = top_session::MountedMedia {
            machine_fingerprint: [1; 16],
            fingerprint: [2; 32],
            media_digest: [3; 32],
            no_disc: false,
            bios: top_core::CdBiosIdentity {
                region: top_core::CdRegion::Usa,
                model: top_core::CdModel::Model1,
                status: top_core::CdBiosStatus::Candidate,
                sha256: [4; 32],
            },
            profile: Some("profile"),
        };
        let original = slot_directory(id, "cartridge", "profile");
        // SHA-256 of the parts in order, from a separate program.
        assert_eq!(
            original,
            "cd-6220fc7eb60c2e53c878b00bf0e5b84c5056acd1ee2c173874d9eb4b852b16fd"
        );
        id.bios.model = top_core::CdModel::Model2;
        id.bios.status = top_core::CdBiosStatus::Verified;
        assert_eq!(slot_directory(id, "cartridge", "profile"), original);
        id.bios.sha256[0] ^= 1;
        assert_ne!(slot_directory(id, "cartridge", "profile"), original);
    }
}
