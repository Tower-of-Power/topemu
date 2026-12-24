// SPDX-License-Identifier: MPL-2.0
use std::{path::PathBuf, sync::Arc};

use top_content::snes::SnesXbandFingerprints;
use top_session::{Image, MdSettings, XbandSaveImages};

use super::{
    Clock, Config, DebugSession, Format, GameRuntime, Launch, NonZeroU64, Refusal, Runtime,
    RuntimeOptions, Source, Staged, game_key, io, load_error, read_save,
};

pub(super) struct Game {
    mounted: Mounted,
    bytes: Vec<u8>,
    save: Option<PathBuf>,
}

#[derive(Clone)]
pub(crate) struct Mounted {
    pub game: Source,
    pub slot_dir: String,
    pub snes_fingerprints: Option<Arc<SnesXbandFingerprints>>,
}

impl Staged {
    pub(crate) fn is_xband(&self) -> bool {
        (self.md().is_some() && top_content::is_xband(&self.bytes, self.bytes.len() as u64))
            || self
                .snes()
                .is_some_and(super::snes::SnesStart::is_xband_modem)
    }

    pub(crate) fn xband(&self) -> Option<&Mounted> {
        if let Some(md) = self.md() {
            return Some(&md.xband.as_ref()?.mounted);
        }
        Some(&self.snes()?.xband.as_ref()?.mounted)
    }

    pub(crate) fn snes_xband_fingerprints(&self) -> Option<Arc<SnesXbandFingerprints>> {
        let snes = self.snes()?;
        let modem = snes.xband_modem.as_ref()?;
        let sram = read_save(&self.files.save).ok().flatten();
        Some(Arc::new(SnesXbandFingerprints::from_modem(
            &modem.rom,
            sram.as_deref(),
        )))
    }

    /// The caller prepares the composition before releasing the running game.
    pub(crate) fn insert_xband(
        &mut self,
        config: &Config,
        folders: &crate::folders::Folders,
        source: &Source,
    ) -> Result<(), Refusal> {
        let modem = self.locator.file().filter(|_| self.is_xband()).cloned();
        let Some(modem_source) = modem else {
            return Err(self.refusal(&io::Error::other(
                "The modem image must be XBAND (Mega Drive USA or SNES USA v1.0.1 / Japan).",
            )));
        };
        if let Launch::Snes(snes) = &mut self.launch {
            let board = snes.insert_xband(
                config,
                folders,
                &modem_source,
                &self.key,
                &self.files.save,
                source,
            )?;
            self.board = board;
            self.save_enabled = true;
            return Ok(());
        }
        let modem = Image::load(&self.bytes, Format::Auto)
            .map_err(|error| self.refusal(&io::Error::other(format!("{error:?}"))))?;
        let (raw, game_source, game) =
            top_content::read_xband_game(source).map_err(|error| self.refusal(&error))?;
        let slot_dir = format!("xband-{}", game_key(game.bytes()));
        let md = self.md().expect("XBAND has an MD launch");
        let mut settings = md.settings.clone();
        settings.add_xband_hack();
        settings = crate::configure_settings(settings, config, &self.key);
        let modem_save = read_save(&self.files.save).map_err(|error| self.refusal(&error))?;
        let mut session = load_pair(
            &settings,
            &md.firmware,
            modem,
            game,
            XbandSaveImages {
                modem: modem_save.as_deref(),
                game: None,
            },
        )
        .map_err(|error| self.refusal(&error))?;
        let save = if session.xband_game_save().is_some() {
            let path = folders
                .game(config, &game_key(&raw), Some(&game_source.title()))
                .map_err(|error| self.refusal(&error))?
                .save;
            if let Some(bytes) = read_save(&path).map_err(|error| self.refusal(&error))? {
                session
                    .import_xband_game_save(&bytes)
                    .map_err(|error| self.refusal(&io::Error::other(format!("{error:?}"))))?;
            }
            Some(path)
        } else {
            None
        };
        let Launch::Md(md) = &mut self.launch else {
            unreachable!("XBAND has an MD launch")
        };
        md.settings = settings;
        md.xband = Some(Game {
            mounted: Mounted {
                game: game_source,
                slot_dir,
                snes_fingerprints: None,
            },
            bytes: raw,
            save,
        });
        Ok(())
    }

    pub(super) fn spawn_xband(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        game: &Game,
    ) -> Result<GameRuntime, Refusal> {
        let md = self.md().expect("XBAND has an MD launch");
        let settings = md.settings.clone();
        let firmware = md.firmware.clone();
        let decode = |bytes| {
            Image::load(bytes, Format::Auto)
                .map_err(|error| self.refusal(&io::Error::other(format!("{error:?}"))))
        };
        let modem = decode(&self.bytes)?;
        let game_image = decode(&game.bytes)?;
        Runtime::spawn_with_xband(
            clock,
            self.files.save.clone(),
            game.save.clone(),
            options,
            move |modem_save, game_save| {
                load_pair(
                    &settings,
                    &firmware,
                    modem,
                    game_image,
                    XbandSaveImages {
                        modem: modem_save,
                        game: game_save,
                    },
                )
            },
        )
        .map(GameRuntime::new)
        .map_err(|error| self.refusal(&error))
    }
}

fn load_pair(
    settings: &MdSettings,
    firmware: &crate::bios::MdFirmware,
    modem: Image,
    game: Image,
    saves: XbandSaveImages<'_>,
) -> io::Result<DebugSession> {
    let tmss = firmware.tmss(settings)?;
    settings
        .load_xband(modem, game, tmss, NonZeroU64::MIN, saves)
        .map_err(|error| io::Error::other(load_error::Refused(error)))
}
