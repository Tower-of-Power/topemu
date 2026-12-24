// SPDX-License-Identifier: MPL-2.0
//! The Odyssey² family outside a session: which of the four consoles, its ROMs,
//! The Voice and its cartridge (ADR-0048).
//!
//! A ROM is taken by content. A refusal names the first ROM that is missing by
//! its length and SHA-1 and never names a file, because the file is the
//! player's own choice and the ROM is what they have to find.

use std::{
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use top_content::{
    Family,
    firmware::{
        Folder, Slot, images,
        odyssey2::{self as firmware, VOICE_SLOTS, firmware_slot},
    },
    odyssey2,
};
pub use top_core::odyssey2::Board;
use top_core::odyssey2::{Cartridge, LaunchError, Model};
use top_host_api::{
    AchievementMemory, CoreSession, EnhancementClass, FrameRef, HostEvent, HostEventKind,
    OptionDef, OptionValue, PortSet, StateError, Time,
};
use top_session::{
    FrameDigests, Odyssey2Session,
    odyssey2::{
        ODYSSEY2_SWAP_JOYSTICKS_KEY, Odyssey2Boot, Odyssey2Rom, Odyssey2RomError, option_schema,
    },
};

use super::{FamilyRuntime, PortDecl};
use crate::{
    BoxClock, FrameReceiver, Runtime, RuntimeOptions,
    session::RuntimeSession,
    start::{
        FamilyStart, FirmwareError, FirmwareFault, Image, Medium, StartError, StartFacts,
        StartRequest,
    },
};

/// Which console runs the cartridges.
pub const ODYSSEY2_MODEL_KEY: &str = "odyssey2.model";
/// Whether The Voice is plugged in at power-on: `off` or `on`.
pub const ODYSSEY2_VOICE_KEY: &str = "odyssey2.voice";

const MODELS: [(Model, &str, &str); 4] = [
    (Model::Odyssey2, "odyssey2", "Magnavox Odyssey² (NTSC)"),
    (
        Model::VideopacG7000,
        "g7000",
        "Philips Videopac G7000 (PAL)",
    ),
    (Model::PhilipsC52, "c52", "Philips C52 (PAL, France)"),
    (
        Model::OdysseyBrazil,
        "brazil",
        "Philips Odyssey (NTSC, Brazil)",
    ),
];

pub static RUNTIME: &dyn FamilyRuntime = &Odyssey2;

struct Odyssey2;

impl FamilyRuntime for Odyssey2 {
    fn ports(&self) -> &'static [PortDecl] {
        &[]
    }

    fn options(&self) -> Vec<OptionDef> {
        let mut rows = vec![OptionDef {
            key: ODYSSEY2_MODEL_KEY.into(),
            label: "Console".into(),
            description: "The console that runs the cartridge. The C52 has its own firmware."
                .into(),
            category: None,
            values: MODELS
                .into_iter()
                .map(|(_, key, label)| OptionValue {
                    key: key.into(),
                    label: label.into(),
                })
                .collect(),
            default: "odyssey2".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        }];
        rows.push(OptionDef {
            key: ODYSSEY2_VOICE_KEY.into(),
            label: "The Voice".into(),
            description: "The speech module between the console and the cartridge. A change needs a new power-on. The module needs its two ROMs.".into(),
            category: None,
            values: [("off", "Off"), ("on", "On")]
                .map(|(key, label)| OptionValue {
                    key: key.into(),
                    label: label.into(),
                })
                .into(),
            default: "off".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        });
        rows.extend(option_schema());
        rows
    }

    fn starts(&self) -> bool {
        true
    }

    fn check_medium(&self, _role: &str, Medium::Bytes(dump): &Medium) -> Result<(), StartError> {
        plug_in(dump).map(drop)
    }

    fn prepare(&self, start: &StartRequest<'_>) -> Result<Box<dyn FamilyStart>, StartError> {
        // A dump that fits no board is refused before the ROMs are asked for:
        // they would not help.
        let cartridge = start.content.medium("cartridge");
        let cartridge = cartridge
            .map(|Medium::Bytes(dump)| plug_in(dump))
            .transpose()?;
        let on = |key| start.option(key) == Some("on");
        let mut boot = console(
            start,
            model(start.option(ODYSSEY2_MODEL_KEY)),
            on(ODYSSEY2_VOICE_KEY),
        )?;
        boot.cartridge = cartridge;
        Ok(Box::new(Start {
            boot,
            swap_joysticks: on(ODYSSEY2_SWAP_JOYSTICKS_KEY),
        }))
    }
}

fn plug_in(dump: &[u8]) -> Result<Cartridge, StartError> {
    cartridge(dump).map_err(|error| StartError::Content(Box::new(error)))
}

/// The model an option value names; the Odyssey² without one.
fn model(value: Option<&str>) -> Model {
    MODELS
        .into_iter()
        .find(|&(_, key, _)| value == Some(key))
        .map_or(Model::Odyssey2, |(model, ..)| model)
}

/// The full name of a model.
fn model_name(model: Model) -> &'static str {
    MODELS
        .into_iter()
        .find(|&(other, ..)| other == model)
        .map_or("", |(.., name)| name)
}

/// The cartridge of a dump, with the board that is on record for it or else
/// the one its length suggests.
///
/// # Errors
/// Refuses a length that no board has, and a cartridge that needs a module
/// this emulator does not have.
pub fn cartridge(dump: &[u8]) -> io::Result<Cartridge> {
    with_record(dump, odyssey2::identify(dump))
}

fn with_record(dump: &[u8], record: Option<odyssey2::Cartridge>) -> io::Result<Cartridge> {
    let cartridge = match record {
        None => Cartridge::from_dump(dump.to_vec()),
        Some(odyssey2::Cartridge::Board(board)) => Cartridge::new(board, dump.to_vec()),
        Some(odyssey2::Cartridge::Module(module)) => {
            let name = match module {
                odyssey2::Module::Chess => "C7010 chess module",
                odyssey2::Module::HomeComputer => "C7420 home computer module",
            };
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("This is the {name}. Its own processor is not emulated yet."),
            ));
        }
    };
    cartridge.map_err(|LaunchError::CartridgeLength(len)| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("No Odyssey² or Videopac cartridge has {len} bytes."),
        )
    })
}

/// The console with its ROMs, and with those of The Voice if it is plugged in.
fn console(
    start: &StartRequest<'_>,
    model: Model,
    voice: bool,
) -> Result<Odyssey2Boot, FirmwareError> {
    let folder = Folder::scan(start.firmware).unwrap_or_default();
    let processor = firmware_slot(model);
    let read = |slot| rom(slot, &folder, start.chosen_firmware(slot).as_deref());
    let mut boot = Odyssey2Boot::original(
        model,
        read(processor)?.as_deref(),
        read(Slot::Odyssey2Characters)?.as_deref(),
        None,
    )
    .map_err(|error| firmware_error(processor, &error))?;
    if voice {
        boot = boot
            .with_voice(
                read(Slot::VoiceInternal)?.as_deref(),
                read(Slot::VoiceSpeech)?.as_deref(),
            )
            .map_err(|error| firmware_error(processor, &error))?;
    }
    Ok(boot)
}

fn rom(
    slot: Slot,
    folder: &Folder,
    chosen: Option<&Path>,
) -> Result<Option<Vec<u8>>, FirmwareError> {
    let Some(path) = folder.resolve(slot, chosen, None) else {
        return Ok(None);
    };
    // Eight times the size is enough to identify a wrong image by content.
    match images::read(&path, slot.size() * 8) {
        Ok((bytes, _)) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(refuse(FirmwareFault::Unusable {
            image: image(slot),
            detail: error.kind().to_string(),
        })),
    }
}

fn image(slot: Slot) -> Image {
    Image {
        slot,
        len: slot.size(),
        sha1: firmware::sha1(slot).unwrap_or(""),
    }
}

const fn refuse(fault: FirmwareFault) -> FirmwareError {
    FirmwareError {
        family: Family::Odyssey2,
        fault,
    }
}

fn firmware_error(processor: Slot, error: &Odyssey2RomError) -> FirmwareError {
    let image = image(match error.rom {
        Odyssey2Rom::Firmware => processor,
        Odyssey2Rom::Characters => Slot::Odyssey2Characters,
        Odyssey2Rom::VoiceInternal => Slot::VoiceInternal,
        Odyssey2Rom::VoiceSpeech => Slot::VoiceSpeech,
    });
    refuse(match error.found {
        None => FirmwareFault::Missing(vec![image]),
        Some((found, sha1)) => FirmwareFault::Wrong {
            image,
            found: found as u64,
            sha1: top_content::neogeo::qualify::hex_lower(&sha1),
        },
    })
}

/// A console with its ROMs and its cartridge.
#[derive(Clone)]
struct Start {
    boot: Odyssey2Boot,
    swap_joysticks: bool,
}

impl Start {
    fn boot(&self) -> io::Result<Odyssey2Session> {
        let mut session = Odyssey2Session::boot(self.boot.clone(), NonZeroU64::MIN)
            .map_err(|error| io::Error::other(format!("Odyssey² power-on: {error:?}")))?;
        if self.swap_joysticks {
            session
                .push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::Option {
                        key: ODYSSEY2_SWAP_JOYSTICKS_KEY.into(),
                        value: "on".into(),
                    },
                })
                .map_err(|error| io::Error::other(format!("Odyssey² joysticks: {error:?}")))?;
        }
        Ok(session)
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
        let voice = self.boot.voice.is_some();
        let console = [firmware_slot(self.boot.model), Slot::Odyssey2Characters];
        let module = VOICE_SLOTS.into_iter().filter(|_| voice);
        StartFacts {
            model: Some(model_name(self.boot.model)),
            modules: voice.then_some("The Voice").into_iter().collect(),
            // The ROMs are taken by content, so a log names them the same way.
            firmware: console
                .into_iter()
                .chain(module)
                .map(|slot| (image(slot), None))
                .collect(),
        }
    }
}

impl RuntimeSession for Odyssey2Session {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        Odyssey2Session::cut(self)
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        if self.set_patches(patches).is_ok() {
            top_cheats::Support::FULL
        } else {
            top_cheats::Support::NONE
        }
    }

    fn achievement_memory(&self) -> Option<&dyn AchievementMemory> {
        Some(self)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        Odyssey2Session::ticks_per_second(self)
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        Odyssey2Session::state_hash(self)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        PortSet::device(self, 1)
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        self.retained_picture()
    }

    fn frame_digests(&mut self) -> Option<FrameDigests> {
        self.digests()
    }
}

#[cfg(test)]
mod tests {
    use top_content::Profile;

    use super::*;
    use crate::{attachment::image_medium, config::Config, start::Content};

    /// Why a console with The Voice does not start here.
    fn refused(model: &str, chosen: Option<&Path>, dir: &Path) -> FirmwareError {
        let mut config = Config::default();
        let mut set = |key: &str, value: &str| config.options.insert(key.into(), value.into());
        set(ODYSSEY2_MODEL_KEY, model);
        set(ODYSSEY2_VOICE_KEY, "on");
        if let Some(path) = chosen {
            for slot in [Slot::Odyssey2Firmware, Slot::C52Firmware] {
                let path = path.to_str().unwrap();
                config.bios.insert(slot.key().into(), path.into());
            }
        }
        let dump = [0; 2048];
        let medium = (
            image_medium("cartridge", &dump),
            Medium::Bytes(dump.as_slice().into()),
        );
        let content = Content::new(Profile::from_key("magnavox.odyssey2").unwrap(), [medium]);
        let request = StartRequest {
            config: &config,
            key: "game",
            content: &content,
            firmware: dir,
        };
        let error = Odyssey2.prepare(&request).err();
        let Some(StartError::Firmware(error)) = error else {
            panic!("no console ROM is here");
        };
        error
    }

    #[test]
    fn a_missing_rom_is_named_by_length_and_content() {
        let dir = tempfile::tempdir().unwrap();
        for (key, slot) in [
            ("odyssey2", Slot::Odyssey2Firmware),
            ("brazil", Slot::Odyssey2Firmware),
            ("c52", Slot::C52Firmware),
        ] {
            let error = refused(key, None, dir.path());
            assert_eq!(error.fault, FirmwareFault::Missing(vec![image(slot)]));
            let text = error.to_string();
            let sha1 = model(Some(key)).firmware().sha1();
            assert!(text.contains("1024 bytes") && text.contains(sha1), "{text}");
        }
    }

    #[test]
    fn a_missing_rom_of_the_voice_is_named_by_its_own_slot() {
        for (rom, slot, len) in [
            (Odyssey2Rom::VoiceInternal, Slot::VoiceInternal, 2_048),
            (Odyssey2Rom::VoiceSpeech, Slot::VoiceSpeech, 16_384),
        ] {
            let sha1 = firmware::sha1(slot).unwrap();
            let refusal = Odyssey2RomError {
                rom,
                sha1,
                len,
                found: None,
            };
            assert!(refusal.to_string().starts_with("The Voice needs"));
            let error = firmware_error(Slot::Odyssey2Firmware, &refusal);
            assert_eq!(error.fault, FirmwareFault::Missing(vec![image(slot)]));
            let text = error.to_string();
            assert!(text.contains(&format!("{len} bytes")) && text.contains(sha1));
        }
    }

    #[test]
    fn a_wrong_image_is_named_by_content_and_not_by_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("my-rom.img");
        std::fs::write(&path, [0; 1024]).unwrap();
        let error = refused("g7000", Some(&path), dir.path());
        assert!(matches!(
            error.fault,
            FirmwareFault::Wrong { found: 1024, .. }
        ));
        assert!(!error.to_string().contains("my-rom"));
        // A file that is gone is a missing ROM.
        std::fs::remove_file(&path).unwrap();
        let error = refused("g7000", Some(&path), dir.path());
        assert!(matches!(error.fault, FirmwareFault::Missing(_)));
    }

    #[test]
    fn the_options_name_the_models_and_the_voice() {
        assert_eq!(model(None), Model::Odyssey2);
        assert_eq!(model(Some("newer")), Model::Odyssey2);
        let rows = Odyssey2.options();
        for value in &rows[0].values {
            assert_eq!(model_name(model(Some(&value.key))), value.label);
        }
        assert_eq!(
            (rows[1].key.as_str(), rows[1].default.as_str()),
            (ODYSSEY2_VOICE_KEY, "off")
        );
        assert!(rows[1].takes_effect_on_load);
        assert_eq!(rows[2].key, ODYSSEY2_SWAP_JOYSTICKS_KEY);
    }

    #[test]
    fn a_dump_needs_the_length_of_a_board() {
        assert!(cartridge(&[0; 2048]).is_ok());
        assert!(cartridge(&[0; 2049]).is_err());
    }

    #[test]
    fn a_record_goes_before_the_length() {
        let board = |dump: &[u8], record| with_record(dump, record).unwrap().board();
        let dump = [0; 0x1000];
        let record = odyssey2::Cartridge::Board(Board::DataReadable);
        assert_eq!(board(&dump, None), Board::Standard);
        assert_eq!(board(&dump, Some(record)), Board::DataReadable);
        for module in [odyssey2::Module::Chess, odyssey2::Module::HomeComputer] {
            let record = odyssey2::Cartridge::Module(module);
            let error = with_record(&dump, Some(record)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        }
    }
}
