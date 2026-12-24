// SPDX-License-Identifier: MPL-2.0
//! The Game.com outside a session (ADR-0052).
//!
//! The console runs with its two own ROM images only; a start without them is
//! refused and names what is missing. The model is read when the game starts,
//! the colours apply at once.

use std::{io, num::NonZeroU64, path::PathBuf, sync::Arc};

use top_content::{Family, firmware::gamecom::IMAGES};
use top_host_api::{CoreSession, FrameRef, GunGeometry, OptionDef, PortSet, StateError, Time};
use top_session::{
    GAMECOM_MODEL_KEY, GAMECOM_PALETTE_KEY, GamecomBootError, GamecomFirmware, GamecomPalette,
    GamecomSession, PauseHandle,
    gamecom::{Cartridge, Model},
    gamecom_option_schema,
};

use super::{FamilyRuntime, PortDecl};
use crate::{
    BoxClock, FrameReceiver, Runtime, RuntimeOptions,
    session::{RuntimeRewind, RuntimeSession, no_integrity_gate, runtime_rewind},
    start::{
        FamilyStart, FirmwareError, FirmwareFault, Image, ImageInUse, Medium, StartError,
        StartFacts, StartRequest,
    },
};

pub static RUNTIME: &dyn FamilyRuntime = &Gamecom;

struct Gamecom;

/// The places of the cartridges. The Pocket Pro has the first alone.
const SLOTS: [&str; 2] = ["cartridge", "cartridge.2"];

fn images() -> [Image; 2] {
    IMAGES.map(|(slot, image)| Image {
        slot,
        len: image.len as u64,
        sha1: image.sha1,
    })
}

impl FamilyRuntime for Gamecom {
    fn ports(&self) -> &'static [PortDecl] {
        &[]
    }

    fn options(&self) -> Vec<OptionDef> {
        gamecom_option_schema()
    }

    fn starts(&self) -> bool {
        true
    }

    fn check_medium(&self, _role: &str, Medium::Bytes(image): &Medium) -> Result<(), StartError> {
        match Cartridge::new((**image).into()) {
            Ok(_) => Ok(()),
            Err(error) => Err(StartError::Content(Box::new(GamecomBootError::Cartridge(
                error,
            )))),
        }
    }

    fn prepare(&self, start: &StartRequest<'_>) -> Result<Box<dyn FamilyStart>, StartError> {
        let model = match start.option(GAMECOM_MODEL_KEY) {
            Some("pocket_pro") => Model::PocketPro,
            _ => Model::Original,
        };
        let mut cartridges = [None, None];
        for (index, role) in SLOTS.into_iter().enumerate() {
            let Some(medium @ Medium::Bytes(image)) = start.content.medium(role) else {
                continue;
            };
            if index >= usize::from(model.slots()) {
                return Err(StartError::NoSlot { role: role.into() });
            }
            self.check_medium(role, medium)?;
            cartridges[index] = Some(image.clone());
        }
        let (firmware, paths) = firmware(start)?;
        Ok(Box::new(Start {
            model,
            palette: start
                .option(GAMECOM_PALETTE_KEY)
                .and_then(GamecomPalette::from_key)
                .unwrap_or_default(),
            firmware,
            paths,
            cartridges,
        }))
    }
}

fn firmware(start: &StartRequest<'_>) -> Result<(GamecomFirmware, Vec<ImageInUse>), FirmwareError> {
    let images = images();
    let files = start.read_firmware(Family::Gamecom, &images)?;
    let (bytes, paths): (Vec<_>, Vec<_>) = files.into_iter().unzip();
    // Each slot has verified its image, so both are there.
    GamecomFirmware::find(bytes.into_iter().map(Vec::into_boxed_slice))
        .map(|firmware| {
            let paths = paths.into_iter().map(Some);
            (firmware, images.into_iter().zip(paths).collect())
        })
        .map_err(|_| FirmwareError {
            family: Family::Gamecom,
            fault: FirmwareFault::Missing(images.to_vec()),
        })
}

/// Everything a start needs.
#[derive(Clone)]
struct Start {
    model: Model,
    palette: GamecomPalette,
    firmware: GamecomFirmware,
    /// The files of the internal ROM and the system ROM.
    paths: Vec<ImageInUse>,
    cartridges: [Option<Arc<[u8]>>; 2],
}

impl Start {
    fn boot(&self) -> io::Result<GamecomSession> {
        GamecomSession::boot(
            self.model,
            self.firmware.clone(),
            self.cartridges
                .each_ref()
                .map(|image| image.as_deref().map(Into::into)),
            self.palette,
            NonZeroU64::MIN,
        )
        .map_err(|error| io::Error::other(error.to_string()))
    }
}

impl FamilyStart for Start {
    fn session(&self) -> io::Result<Box<dyn CoreSession>> {
        Ok(Box::new(self.boot()?))
    }

    fn spawn(
        &self,
        clock: BoxClock,
        save: Option<PathBuf>,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, save, options, move |_| start.boot())
    }

    fn facts(&self) -> StartFacts {
        StartFacts {
            model: Some(match self.model {
                Model::Original => "Game.com",
                Model::PocketPro => "Game.com Pocket Pro",
            }),
            modules: Vec::new(),
            firmware: self.paths.clone(),
        }
    }
}

runtime_rewind!(GamecomSession, no_integrity_gate);

impl RuntimeSession for GamecomSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        GamecomSession::cut(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        GamecomSession::ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        GamecomSession::slot_ready(self)
    }

    fn pause_handle(&mut self) -> Option<PauseHandle> {
        Some(GamecomSession::pause_handle(self))
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        PortSet::device(self, 0)
    }

    fn software_gun_geometry(&self) -> Option<GunGeometry> {
        Some(GamecomSession::gun_geometry())
    }

    fn contact_pointer(&self) -> bool {
        true
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        Some(self.retained_picture())
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use top_content::{
        Profile,
        firmware::{Slot, gamecom::SYSTEM_LEN},
    };

    use super::*;
    use crate::{attachment::image_medium, config::Config, start::Content};

    static IMAGE: [u8; 0x8000] = [0xa1; 0x8000];

    fn content(roles: &[&str]) -> Content {
        let media = roles
            .iter()
            .map(|role| (image_medium(role, &IMAGE), Medium::Bytes(IMAGE.into())));
        Content::new(Profile::from_key("tiger.gamecom").unwrap(), media)
    }

    fn refused(config: &Config, content: &Content, firmware: &Path) -> StartError {
        let request = StartRequest {
            config,
            key: "game",
            content,
            firmware,
        };
        Gamecom
            .prepare(&request)
            .err()
            .expect("no firmware is here")
    }

    fn fault(error: StartError) -> FirmwareFault {
        let StartError::Firmware(error) = error else {
            panic!("{error}");
        };
        error.fault
    }

    #[test]
    fn a_refusal_names_images_by_length_and_digest() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        let content = content(&SLOTS[..1]);
        let missing = FirmwareFault::Missing(images().to_vec());
        let error = refused(&config, &content, dir.path());
        for (_, image) in IMAGES {
            assert!(error.to_string().contains(image.sha1), "{error}");
            assert!(error.to_string().contains(&image.len.to_string()));
        }
        assert_eq!(fault(error), missing);

        // The right size with the wrong contents is no image of the console,
        // whether it was found or chosen.
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, vec![0; usize::try_from(SYSTEM_LEN).unwrap()]).unwrap();
        assert_eq!(fault(refused(&config, &content, dir.path())), missing);
        let system = Slot::GamecomSystem;
        let chosen = path.to_str().unwrap().into();
        config.bios.insert(system.key().into(), chosen);
        let error = refused(&config, &content, dir.path());
        assert!(!error.to_string().contains("private-name"), "{error}");
        assert!(matches!(
            fault(error),
            FirmwareFault::Unusable { image, .. } if image.slot == system
        ));
    }

    /// The cartridges are looked at before the firmware, which is not here.
    #[test]
    fn a_games_own_model_wins_over_the_general_one() {
        let mut config = Config::default();
        let content = content(&SLOTS);
        let nowhere = Path::new("");
        let one_slot = |config: &Config| match refused(config, &content, nowhere) {
            StartError::NoSlot { role } => {
                assert_eq!(role, SLOTS[1]);
                true
            }
            StartError::Firmware(_) => false,
            error => panic!("{error}"),
        };
        let key = GAMECOM_MODEL_KEY.to_owned();
        assert!(!one_slot(&config), "the first console has two slots");
        config.options.insert(key.clone(), "pocket_pro".into());
        assert!(one_slot(&config));
        let own = config.game_options.entry("game".into()).or_default();
        own.insert(key, "original".into());
        assert!(!one_slot(&config));
    }
}
