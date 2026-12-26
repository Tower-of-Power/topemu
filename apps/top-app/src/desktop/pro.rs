// SPDX-License-Identifier: MPL-2.0
//! Next-start PRO settings. Validate the entire card off the UI thread before
//! saving its folder. A cancelled or failed selection keeps the previous card.

use std::{
    collections::HashMap,
    fs, io,
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
};

use top_i18n::t;
use top_runtime::input::InputProvider;
use top_ui::settings::{DataFolder, ProBatteryPage, ProEdit, ProPage};

use super::{Desktop, Dialog, FileChoice, Window};
use crate::launch::{self, pro};

#[derive(Default)]
pub(super) struct Picker {
    browse: Option<String>,
    // A newer selection or reset drops the old receiver for just this game.
    pending: HashMap<String, Receiver<FileChoice>>,
}

fn check_folder(path: &Path) -> io::Result<()> {
    if path.to_str().is_none() {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    top_runtime::pro::validate_sd(path)
}

fn check_battery(path: &Path) -> io::Result<()> {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => fs::File::open(path).map(drop),
        Ok(_) => Err(io::Error::from(io::ErrorKind::InvalidInput)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn pro_page(&self, game: &str) -> ProPage {
        let config = &self.config.settings;
        let inherited = pro::folder(config, game).is_none();
        let folder = pro::sd(config, game);
        let mut problems = Vec::new();
        if let Some(path) = &folder
            && let Err(error) = fs::read_dir(path)
        {
            problems.push(format!("{}: {error}", path.display()));
        }
        let battery = launch::x32cd_game_key(game).then(|| {
            let (slot, protected) = pro::battery(config, game);
            if let Some(slot) = slot {
                let saves = self.folders.path(DataFolder::Saves, config);
                let path = pro::battery_path(&saves, slot);
                if let Err(error) = check_battery(&path) {
                    problems.push(format!("{}: {error}", path.display()));
                }
            }
            ProBatteryPage {
                slot: slot.map(top_session::PcbSlot::number),
                protected,
            }
        });
        ProPage {
            battery,
            folder: folder.map(|path| path.display().to_string()),
            inherited,
            problem: (!problems.is_empty()).then(|| problems.join("\n")),
        }
    }

    pub(super) fn edit_pro(&mut self, game: String, edit: ProEdit) {
        let result = match edit {
            ProEdit::Slot(slot) => {
                let Some(slot) = top_session::PcbSlot::new(slot) else {
                    self.report(t!("md-pro-slot-invalid"));
                    return;
                };
                self.save_mdplus_option(&game, pro::SLOT, Some(&slot.number().to_string()))
            }
            ProEdit::Protect(protect) => {
                self.save_mdplus_option(&game, pro::PROTECT, protect.then_some("on"))
            }
            ProEdit::Browse => {
                self.pro_picker.browse = Some(game);
                return;
            }
            ProEdit::Clear => {
                self.pro_picker.pending.remove(&game);
                self.save_mdplus_option(&game, pro::SD, None)
            }
        };
        if let Err(error) = result {
            self.report(error);
        }
    }

    pub(super) fn show_pro_picker(&mut self, window: &Window) {
        let Some(game) = self.pro_picker.browse.take() else {
            return;
        };
        top_platform_sdl::choose_folder(window, self.pro_choice(game));
    }

    pub(super) fn pro_choice(&mut self, game: String) -> impl FnOnce(FileChoice) + Send + 'static {
        let (send, receive) = mpsc::channel();
        self.pro_picker.pending.insert(game, receive);
        let wake = self.frame_wake.clone();
        move |choice| {
            let Ok(Some(path)) = choice else {
                let _ = send.send(choice);
                return;
            };
            let result = send.clone();
            if let Err(error) =
                std::thread::Builder::new()
                    .name("top-pro-sd".into())
                    .spawn(move || {
                        let checked = check_folder(&path).map(|()| Some(path));
                        let _ = result.send(checked);
                        if let Some(wake) = wake {
                            wake();
                        }
                    })
            {
                let _ = send.send(Err(error));
            }
        }
    }

    pub(super) fn poll_pro_picker(&mut self) -> bool {
        let Some((game, result)) = self.pro_picker.pending.iter().find_map(|(game, pending)| {
            let choice = match pending.try_recv() {
                Ok(choice) => choice,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err(io::ErrorKind::BrokenPipe.into()),
            };
            Some((game.clone(), choice))
        }) else {
            return false;
        };
        self.pro_picker.pending.remove(&game);
        self.finish_pro_picker(&game, result);
        true
    }

    fn finish_pro_picker(&mut self, game: &str, choice: FileChoice) {
        let result = choice.and_then(|path| {
            let Some(path) = path else {
                return Ok(());
            };
            let value = path.to_str().ok_or(io::ErrorKind::InvalidInput)?;
            self.save_mdplus_option(game, pro::SD, Some(value))
        });
        if let Err(error) = result {
            self.dialog = Some(Dialog::plain(
                &t!("md-pro-sd-error"),
                vec![error.to_string()],
            ));
        }
    }
}
