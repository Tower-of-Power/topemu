// SPDX-License-Identifier: MPL-2.0
//! Explicit MD+ pairing, independent of the physical MSU-MD companion disc.
use super::Desktop;
use crate::{launch::Staged, load_error::Problem};
use std::{
    io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};
use top_runtime::{input::InputProvider, megasd::MegaSdMedia};
use top_session::MegaSdFirmware;
use top_ui::notice::MdPlusAnswer;

pub(super) const OPTION: &str = "mdplus_cue";
pub(super) const FIRMWARE: &str = "mdplus_firmware";
pub(super) struct Mounted {
    pub reading: top_ui::shell::DiscReading,
    pub warning: bool,
    pub slot_dir: String,
}
impl Mounted {
    pub fn new(media: &MegaSdMedia, firmware: MegaSdFirmware) -> Self {
        let fingerprint = sha2::digest::Output::<sha2::Sha256>::from(media.pack.fingerprint());
        let mut detail = format!(
            "MD+ music · MegaSD {}\nPack {fingerprint:x}",
            firmware.label()
        );
        let warnings = &media.pack.manifest().provenance.warnings;
        for warning in warnings {
            detail.push('\n');
            detail.push_str(warning);
        }
        Self {
            reading: top_ui::shell::DiscReading {
                kind: top_ui::shell::DiscKind::MegaCd,
                video_fault: false,
                tray: None,
                titles: Vec::new(),
                short: format!(
                    "MD+ · MegaSD {}{}",
                    firmware.label(),
                    if warnings.is_empty() {
                        ""
                    } else {
                        " · check pack"
                    }
                ),
                detail,
            },
            warning: !warnings.is_empty(),
            slot_dir: format!("mdplus-{}-{fingerprint:x}", firmware.label()),
        }
    }
}
pub(super) struct Prompt {
    pub staged: Staged,
    pub cue: PathBuf,
}
pub(super) struct Import {
    staged: Staged,
    pub cue: PathBuf,
    firmware: MegaSdFirmware,
    _cancel: Cancel,
    result: mpsc::Receiver<Result<MegaSdMedia, top_content::DiscError>>,
}
pub(super) struct Pick {
    pub source: top_content::Source,
    pub launch: bool,
}
pub(super) type Choice = (Pick, io::Result<Option<PathBuf>>);
pub(super) struct Failure {
    staged: Staged,
    pub title: String,
    pub lines: Vec<String>,
    pub detail: String,
}
impl Mounted {
    pub fn off(sentence: &str) -> Self {
        Self {
            reading: top_ui::shell::DiscReading {
                kind: top_ui::shell::DiscKind::MegaCd,
                video_fault: false,
                tray: None,
                titles: Vec::new(),
                short: "MD+ off".into(),
                detail: format!("MD+ music was not loaded: {sentence}"),
            },
            warning: true,
            slot_dir: String::new(),
        }
    }
}
fn import_sentence(cue: &std::path::Path, error: &top_content::DiscError) -> String {
    use top_content::ErrorKind;
    let name = cue.file_name().unwrap_or_default().to_string_lossy();
    match error.kind() {
        ErrorKind::MissingMember => {
            let member = error.missing_member().unwrap_or("a track file");
            format!(
                "The MD+ pack {name} needs {member}, which is not in its folder. Put {member} next to {name}, or choose a different pack."
            )
        }
        ErrorKind::UnsupportedFormat => format!(
            "{name} uses compressed audio (MP3, FLAC or OGG). MD+ music needs WAV or BIN tracks. Convert the tracks, or choose a different pack."
        ),
        ErrorKind::UnsupportedLayout | ErrorKind::CueSyntax => format!(
            "{name} is not an MD+ music pack this version can play. Choose a different pack, or play without MD+ music."
        ),
        ErrorKind::ResidentLimit => {
            "This MD+ pack is too large to load. Choose a smaller pack.".into()
        }
        _ => format!(
            "The MD+ pack {name} could not be read. Choose a different pack, or play without MD+ music."
        ),
    }
}
struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub(super) fn option<'a>(
    config: &'a top_runtime::config::Config,
    key: &str,
    name: &str,
) -> Option<&'a str> {
    config.game_options.get(key)?.get(name).map(String::as_str)
}
impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn start_mdplus_pairing(&mut self, staged: Staged) -> io::Result<()> {
        self.mdplus_failure = None;
        let Some(source) = staged.locator.file().cloned() else {
            return self.switch(staged, None, None);
        };
        if staged.sega_cd().is_some() || staged.ngcd_titles().is_some() || staged.mld().is_some() {
            return self.switch(staged, None, None);
        }
        if staged.family != top_content::Family::MegaDrive
            || staged.is_pbc()
            || crate::pairing::saved(&self.config.settings, &staged.key).is_some_and(|s| s != "off")
        {
            return self.start_pairing(staged);
        }
        let saved = option(&self.config.settings, &staged.key, OPTION);
        if saved == Some("off") {
            return self.start_pairing(staged);
        }
        if let Some(path) = saved {
            let cue = source
                .path
                .parent()
                .unwrap_or(std::path::Path::new("."))
                .join(path);
            self.import_mdplus(staged, cue);
            return Ok(());
        }
        if source.member.is_some() {
            return self.switch(staged, None, None);
        }
        let candidate = staged.discovery.as_ref().map_or_else(
            || top_runtime::megasd::companion_cue(&source.path),
            |discovery| Ok(discovery.mdplus.clone()),
        );
        match candidate {
            Ok(Some(cue))
                if staged.discovery.is_some()
                    || top_runtime::megasd::audio_only_candidate(&cue) =>
            {
                self.mdplus_prompt = Some(Prompt { staged, cue });
                Ok(())
            }
            _ => self.start_pairing(staged),
        }
    }
    pub(super) fn answer_mdplus(&mut self, answer: MdPlusAnswer) -> io::Result<()> {
        let Some(mut prompt) = self.mdplus_prompt.take() else {
            return Ok(());
        };
        // A player can leave this prompt open while companion files change.
        // Restore the pre-worker behavior at answer time instead of using the
        // discovery snapshot captured before the prompt appeared.
        prompt.staged.discovery = None;
        match answer {
            MdPlusAnswer::Yes => {
                self.import_mdplus(prompt.staged, prompt.cue);
                Ok(())
            }
            MdPlusAnswer::No => {
                self.save_mdplus_choice(&prompt.staged.key, Some("off"))?;
                self.start_pairing(prompt.staged)
            }
            MdPlusAnswer::Cancel => Ok(()),
            MdPlusAnswer::Choose => {
                self.mdplus_browse = prompt.staged.locator.file().map(|source| Pick {
                    source: source.clone(),
                    launch: true,
                });
                Ok(())
            }
        }
    }
    pub(super) fn save_mdplus_choice(&mut self, key: &str, value: Option<&str>) -> io::Result<()> {
        self.save_mdplus_option(key, OPTION, value)
    }
    pub(super) fn save_mdplus_option(
        &mut self,
        key: &str,
        name: &str,
        value: Option<&str>,
    ) -> io::Result<()> {
        let previous = self.config.settings.game_options.get(key).cloned();
        let options = self
            .config
            .settings
            .game_options
            .entry(key.into())
            .or_default();
        if let Some(value) = value {
            options.insert(name.into(), value.into());
            if name == OPTION && value != "off" {
                options.remove(crate::pairing::OPTION);
                options.remove(crate::pairing::PREFIX);
            }
        } else {
            options.remove(name);
        }
        if let Err(error) = self.config.save() {
            if let Some(previous) = previous {
                self.config
                    .settings
                    .game_options
                    .insert(key.into(), previous);
            } else {
                self.config.settings.game_options.remove(key);
            }
            return Err(error);
        }
        self.cartridge_page = None;
        Ok(())
    }
    /// Import the pack on a worker. A firmware setting it cannot use, or a
    /// worker that cannot start, is the launch's failure dialog.
    pub(super) fn import_mdplus(&mut self, staged: Staged, cue: PathBuf) {
        self.begin_launch();
        self.load_trace = staged.trace.clone();
        let firmware =
            match crate::mdplus_firmware(option(&self.config.settings, &staged.key, FIRMWARE)) {
                Ok(firmware) => firmware,
                Err(error) => {
                    let problem =
                        Problem::launch_setup(crate::load_error::SetupStep::MegaSdFirmware, &error);
                    self.refuse(&staged.locator, None, problem);
                    return;
                }
            };
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let path = cue.clone();
        let (sender, result) = mpsc::channel();
        let trace = staged.trace.clone();
        let spawned = thread::Builder::new()
            .name("MD+ pack import".into())
            .spawn(move || {
                let _import = trace.step("mdplus_pack_import");
                let cancelled = || stop.load(Ordering::Relaxed);
                let result =
                    MegaSdMedia::import(&path, &top_content::ImportOptions::cancelling(&cancelled));
                // A closed receiver is a cancelled or superseded import.
                let _ = sender.send(result);
            });
        if let Err(error) = spawned {
            self.refuse(&staged.locator, None, Problem::queue_failed(&error));
            return;
        }
        self.mdplus_import = Some(Import {
            staged,
            cue,
            firmware,
            _cancel: Cancel(cancel),
            result,
        });
    }
    fn failed_mdplus(&mut self, staged: Staged, sentence: String, detail: String) {
        self.log_launch(format_args!(
            "Launch failed: {} kind=mdplus: {sentence} ({detail})",
            staged.locator
        ));
        self.mdplus_failure = Some(Failure {
            title: top_i18n::t!("error-launch-title", game = self.title_of(&staged.locator)),
            staged,
            lines: vec![sentence],
            detail,
        });
    }
    pub(super) fn answer_mdplus_failure(&mut self, answer: MdPlusAnswer) -> io::Result<()> {
        let Some(mut failure) = self.mdplus_failure.take() else {
            return Ok(());
        };
        match answer {
            MdPlusAnswer::No => {
                self.save_mdplus_choice(&failure.staged.key, Some("off"))?;
                failure.staged.mdplus_off = Some(failure.lines.remove(0));
                self.switch(failure.staged, None, None)
            }
            MdPlusAnswer::Choose => {
                self.mdplus_browse = failure.staged.locator.file().map(|source| Pick {
                    source: source.clone(),
                    launch: true,
                });
                Ok(())
            }
            MdPlusAnswer::Cancel | MdPlusAnswer::Yes => Ok(()),
        }
    }
    fn save_mdplus_path(
        &mut self,
        source: &top_content::Source,
        key: &str,
        cue: &std::path::Path,
    ) -> io::Result<()> {
        let portable = crate::pairing::portable_cue(&source.path, cue)?;
        let value = portable
            .to_str()
            .ok_or_else(|| io::Error::other("This CUE path cannot be saved as text."))?;
        self.save_mdplus_choice(key, Some(value))
    }
    pub(super) fn poll_mdplus(&mut self) -> bool {
        if let Ok((pick, selection)) = self.mdplus_picker.1.try_recv() {
            let result = selection.and_then(|path| {
                path.map_or(Ok(()), |cue| {
                    if pick.launch {
                        self.begin_launch();
                        self.load_trace = crate::load_trace::Trace::start();
                        let staged = match self.stage(&pick.source) {
                            Ok(staged) => staged,
                            Err(refusal) => {
                                self.refused(refusal);
                                return Ok(());
                            }
                        };
                        self.import_mdplus(staged, cue);
                        Ok(())
                    } else {
                        let (bytes, _) = crate::launch::read(&pick.source)?;
                        self.save_mdplus_path(&pick.source, &crate::game_key(&bytes), &cue)
                    }
                })
            });
            if let Err(error) = result {
                self.report(error);
            }
            return true;
        }
        let Some(import) = &self.mdplus_import else {
            return false;
        };
        let result = match import.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                let Import { staged, .. } = self.mdplus_import.take().unwrap();
                self.failed_mdplus(staged, "The MD+ pack could not be read. Choose a different pack, or play without MD+ music.".into(), "MD+ import worker stopped.".into());
                return true;
            }
        };
        let Import {
            mut staged,
            cue,
            firmware,
            ..
        } = self.mdplus_import.take().unwrap();
        match result {
            Err(error) => {
                let sentence = import_sentence(&cue, &error);
                self.failed_mdplus(staged, sentence, error.to_string());
            }
            Ok(media) => {
                if let Some(source) = staged.locator.file()
                    && let Err(error) = self.save_mdplus_path(source, &staged.key, &cue)
                {
                    let problem =
                        Problem::launch_setup(crate::load_error::SetupStep::MdPlusPack, &error);
                    self.refuse(&staged.locator, None, problem);
                    return true;
                }
                staged.mdplus = Some((Arc::new(media), firmware));
                if let Err(error) = self.switch(staged, None, None) {
                    self.report(error);
                }
            }
        }
        true
    }
    pub(super) fn browse_mdplus(&mut self, key: &str) {
        self.mdplus_browse = self.known.get(key).cloned().map(|source| Pick {
            source,
            launch: false,
        });
    }
}
