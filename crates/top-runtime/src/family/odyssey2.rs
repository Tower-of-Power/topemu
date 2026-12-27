// SPDX-License-Identifier: MPL-2.0
//! The Odyssey² family outside a session: which of the four consoles, its ROMs,
//! The Voice, its cartridge and optional serial speech ROM (ADR-0048).
//!
//! A ROM is taken by content. A refusal names the first ROM that is missing by
//! its length and SHA-1 and never names a file, because the file is the
//! player's own choice and the ROM is what they have to find.

use std::{fmt, io, num::NonZeroU64, path::Path};

use sha1::{Digest as _, Sha1};
use top_content::{
    Family,
    facts::Odyssey2Facts,
    firmware::{
        Folder, Slot, images,
        odyssey2::{self as firmware, firmware_slot},
    },
    odyssey2,
};
pub use top_core::odyssey2::{Board, CARTRIDGE_SPEECH_LEN, CARTRIDGE_SPEECH_MAX_LEN, Model};
use top_core::odyssey2::{Cartridge, ConsoleModel, LaunchError, SpeechRomLength};
use top_host_api::{
    AchievementMemory, CoreSession, DevicePath, EnhancementClass, FrameRef, HostEvent,
    HostEventKind, OptionDef, OptionValue, PortSet, StateError, Time,
};
use top_session::{
    FrameDigests, Odyssey2Session,
    odyssey2::{
        KEYBOARD, MODELS, ODYSSEY2_JOYSTICK, ODYSSEY2_SWAP_JOYSTICKS_KEY, Odyssey2Boot,
        Odyssey2Rom, Odyssey2RomError, model_option, option_schema,
    },
};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::{
    BoxClock, FrameReceiver, Runtime, RuntimeOptions,
    save_media::SaveFolder,
    session::RuntimeSession,
    start::{
        FamilyStart, FirmwareError, FirmwareFault, Image, Medium, StartError, StartFacts,
        StartRequest,
    },
};

pub use top_session::odyssey2::ODYSSEY2_MODEL_KEY;
/// Whether The Voice is plugged in at power-on: `off` or `on`.
pub const ODYSSEY2_VOICE_KEY: &str = "odyssey2.voice";

pub static RUNTIME: &dyn FamilyRuntime = &Odyssey2;

struct Odyssey2;

/// The bytes of a file no Odyssey² cartridge speech ROM can have.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpeechSizeError(pub usize);

impl fmt::Display for SpeechSizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "No Odyssey² cartridge speech ROM has {} bytes.", self.0)
    }
}

impl std::error::Error for SpeechSizeError {}

/// Why a cartridge's serial speech ROM could not be used. Carries no path and
/// no file name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpeechRomError {
    /// ADR-0066 role of the medium (`speech`).
    pub role: &'static str,
    /// Expected length in bytes.
    pub expected_len: usize,
    /// Expected SHA-1 digest in lowercase hexadecimal.
    pub expected_sha1: &'static str,
    /// Length and SHA-1 digest of the bytes given, when wrong bytes were
    /// supplied.
    pub found: Option<(usize, String)>,
}

impl fmt::Display for SpeechRomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} needs {} bytes with SHA-1 {}: ",
            self.role, self.expected_len, self.expected_sha1
        )?;
        match &self.found {
            None => f.write_str("not found"),
            Some((found, sha1)) => {
                write!(f, "the chosen image has {found} bytes, SHA-1 {sha1}")
            }
        }
    }
}

impl std::error::Error for SpeechRomError {}

/// Why a cartridge (and its optional serial speech ROM) could not be built.
#[derive(Debug)]
pub enum Odyssey2CartridgeError {
    /// The cartridge program dump itself (or an unlisted speech ROM length) was
    /// refused.
    Cartridge(io::Error),
    /// The cartridge's serial speech ROM was missing or did not match the
    /// catalogue entry.
    Speech(SpeechRomError),
}

impl fmt::Display for Odyssey2CartridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cartridge(error) => fmt::Display::fmt(error, f),
            Self::Speech(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for Odyssey2CartridgeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Cartridge(error) => Some(error),
            Self::Speech(error) => Some(error),
        }
    }
}

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Keyboard",
        devices: &[DeviceDecl {
            id: 0,
            label: "Odyssey² keyboard",
            controls: None,
            keys: Some(&KEYBOARD),
        }],
    },
    PortDecl {
        path: DevicePath::port(0),
        label: "Left joystick",
        devices: &[DeviceDecl {
            id: ODYSSEY2_JOYSTICK,
            label: "Joystick",
            controls: None,
            keys: None,
        }],
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Right joystick",
        devices: &[DeviceDecl {
            id: ODYSSEY2_JOYSTICK,
            label: "Joystick",
            controls: None,
            keys: None,
        }],
    },
];

impl FamilyRuntime for Odyssey2 {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn keeps_older_controls(&self) -> bool {
        true
    }

    fn options(&self) -> Vec<OptionDef> {
        let mut rows = vec![model_option()];
        rows.push(OptionDef {
            key: ODYSSEY2_VOICE_KEY.into(),
            label: "The Voice".into(),
            description: "The Voice plugs in between the console and the cartridge. Select both module ROMs on the BIOS page. If a cartridge has its own speech ROM, attach it to the game.".into(),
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

    fn check_medium(&self, role: &str, Medium::Bytes(dump): &Medium) -> Result<(), StartError> {
        if role == odyssey2::SPEECH_ROLE {
            if dump.is_empty() || dump.len() > CARTRIDGE_SPEECH_MAX_LEN {
                return Err(StartError::Content(Box::new(SpeechSizeError(dump.len()))));
            }
            return Ok(());
        }
        plug_in(dump).map(drop)
    }

    fn prepare(&self, start: &StartRequest<'_>) -> Result<Box<dyn FamilyStart>, StartError> {
        let on = |key| start.option(key) == Some("on");
        let voice = on(ODYSSEY2_VOICE_KEY);
        let speech = start.content.medium(odyssey2::SPEECH_ROLE);
        if let Some(speech) = speech {
            self.check_medium(odyssey2::SPEECH_ROLE, speech)?;
        }
        let speech = speech.map(|Medium::Bytes(bytes)| bytes.as_ref());
        // A dump that fits no board, or a missing/mismatching speech ROM, is
        // refused before the console ROMs are asked for: they would not help.
        let cartridge = start
            .content
            .medium("cartridge")
            .map(|Medium::Bytes(dump)| {
                cartridge_with_speech(dump, speech, voice)
                    .map_err(|error| StartError::Content(Box::new(error)))
            })
            .transpose()?;
        let mut boot = console(start, model(start.option(ODYSSEY2_MODEL_KEY)), voice)?;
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
#[must_use]
pub fn model(value: Option<&str>) -> Model {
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

/// Build a cartridge together with its optional serial speech ROM for The
/// Voice.
///
/// # Errors
/// Refuses an invalid program dump, a missing required speech ROM, or a
/// mismatching or invalid-length speech ROM.
pub fn cartridge_with_speech(
    dump: &[u8],
    speech: Option<&[u8]>,
    require_speech: bool,
) -> Result<Cartridge, Odyssey2CartridgeError> {
    with_speech_record(dump, &odyssey2::lookup(dump), speech, require_speech)
}

fn with_speech_record(
    dump: &[u8],
    facts: &Odyssey2Facts<'_>,
    speech: Option<&[u8]>,
    require_speech: bool,
) -> Result<Cartridge, Odyssey2CartridgeError> {
    let cartridge = with_record(dump, facts).map_err(Odyssey2CartridgeError::Cartridge)?;
    match (facts.speech_rom.map(|fact| fact.value), speech) {
        (Some(expected), None) if require_speech => {
            Err(Odyssey2CartridgeError::Speech(SpeechRomError {
                role: odyssey2::SPEECH_ROLE,
                expected_len: expected.len,
                expected_sha1: expected.sha1,
                found: None,
            }))
        }
        (Some(expected), Some(bytes)) => {
            let digest: [u8; 20] = Sha1::digest(bytes).into();
            let found_sha1 = top_content::neogeo::qualify::hex_lower(&digest);
            if bytes.len() != expected.len || found_sha1 != expected.sha1 {
                return Err(Odyssey2CartridgeError::Speech(SpeechRomError {
                    role: odyssey2::SPEECH_ROLE,
                    expected_len: expected.len,
                    expected_sha1: expected.sha1,
                    found: Some((bytes.len(), found_sha1)),
                }));
            }
            attach_speech(cartridge, bytes)
        }
        (None, Some(bytes)) => attach_speech(cartridge, bytes),
        (_, None) => Ok(cartridge),
    }
}

fn attach_speech(cartridge: Cartridge, bytes: &[u8]) -> Result<Cartridge, Odyssey2CartridgeError> {
    cartridge
        .with_speech(bytes.to_vec())
        .map_err(|SpeechRomLength(len)| {
            Odyssey2CartridgeError::Cartridge(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("No Odyssey² cartridge speech ROM has {len} bytes."),
            ))
        })
}

/// The cartridge of a dump, with the board that is on record for it or else
/// the one its length suggests.
///
/// # Errors
/// Refuses a length that no board has and a module supplied without its
/// separate processor program.
pub fn cartridge(dump: &[u8]) -> io::Result<Cartridge> {
    with_record(dump, &odyssey2::lookup(dump))
}

fn with_record(dump: &[u8], facts: &Odyssey2Facts<'_>) -> io::Result<Cartridge> {
    let cartridge = match facts.board.map(|fact| fact.value) {
        None => Cartridge::from_dump(dump.to_vec()),
        Some(odyssey2::Cartridge::Board(board)) => Cartridge::new(board, dump.to_vec()),
        Some(odyssey2::Cartridge::Module(module)) => {
            let name = match module {
                odyssey2::Module::Chess => "C7010 chess module",
                odyssey2::Module::HomeComputer => "C7420 home computer module",
            };
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("The {name} cannot start from its console program alone."),
            ));
        }
    };
    let cartridge = cartridge.map_err(|LaunchError::CartridgeLength(len)| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("No Odyssey² or Videopac cartridge has {len} bytes."),
        )
    })?;
    Ok(cartridge.with_pin_b(facts.pin_b.is_some_and(|fact| fact.value)))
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
        Odyssey2Rom::Characters if error.len == firmware::EF_CHARACTER_ROM_LEN => {
            Slot::Ef9341Characters
        }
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
        _saves: Option<SaveFolder>,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| start.boot())
    }

    fn facts(&self) -> StartFacts {
        let voice = self.boot.voice.is_some();
        StartFacts {
            model: Some(model_name(self.boot.model)),
            modules: voice.then_some("The Voice").into_iter().collect(),
            // The ROMs are taken by content, so a log names them the same way.
            firmware: firmware::slots(ConsoleModel::Base(self.boot.model), voice)
                .map(|slot| (image(slot), None))
                .collect(),
            ..StartFacts::default()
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
    use top_content::{
        Profile,
        facts::{Fact, Origin},
    };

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
    fn a_character_rom_refusal_names_the_required_generator() {
        for (slot, len, supplied) in [
            (Slot::Odyssey2Characters, 512, 2560),
            (Slot::Ef9341Characters, 2560, 512),
        ] {
            let mut refusal = Odyssey2RomError {
                rom: Odyssey2Rom::Characters,
                sha1: firmware::sha1(slot).unwrap(),
                len,
                found: None,
            };
            let missing = firmware_error(Slot::G7400Firmware, &refusal);
            assert_eq!(missing.fault, FirmwareFault::Missing(vec![image(slot)]));
            refusal.found = Some((supplied, [0xab; 20]));
            assert_eq!(
                firmware_error(Slot::G7400Firmware, &refusal).fault,
                FirmwareFault::Wrong {
                    image: image(slot),
                    found: supplied as u64,
                    sha1: "ab".repeat(20),
                }
            );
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
    fn brazil_selects_a_distinct_console_with_8244_line_timing() {
        use top_core::odyssey2::{CharacterRom, Machine, Sink, VideoStandard};

        struct Quiet;
        impl Sink for Quiet {
            fn half_dot(&mut self, _: u64, _: u16, _: u16, _: Option<u8>) {}
        }

        // STRT CNT counts falling edges of T1. Copy the count to R6
        // throughout the field, including the long vertical blank.
        let run = |key| {
            let mut firmware = Box::new([0; 1024]);
            firmware[..5].copy_from_slice(&[0x45, 0x42, 0xae, 0x04, 0x01]);
            let mut machine = Machine::new(model(key), firmware, CharacterRom([0; 512]), None);
            machine.run_until(358_995, &mut Quiet);
            machine
        };
        let brazil = run(Some("brazil"));
        let us = run(None);
        assert_eq!(brazil.model(), Model::OdysseyBrazil);
        assert_eq!(brazil.model().video_standard(), VideoStandard::PalM);
        assert_eq!(brazil.timebase().field(), 358_995);
        assert_eq!(brazil.cpu().registers().ram[6], 242);
        // U-4180 shares the board and firmware, but saves keep the model.
        assert_eq!(brazil.scalars(), us.scalars());
        assert_ne!(brazil.identity().fingerprint, us.identity().fingerprint);
    }

    #[test]
    fn a_dump_needs_the_length_of_a_board() {
        for size in [2048, 3072, 4096, 6144, 8192, 12288, 16384] {
            let dump = vec![0; size];
            assert_eq!(
                cartridge(&dump).unwrap(),
                Cartridge::from_dump(dump).unwrap()
            );
        }
        assert!(cartridge(&[0; 2049]).is_err());
    }

    fn synthetic<T>(value: T) -> Fact<'static, T> {
        Fact {
            value,
            origin: Origin::Pcb("synthetic"),
        }
    }

    #[test]
    fn a_record_goes_before_the_length() {
        let dump = [0; 0x1000];
        let mut facts = Odyssey2Facts::default();
        assert_eq!(with_record(&dump, &facts).unwrap().board(), Board::Standard);
        facts.board = Some(synthetic(odyssey2::Cartridge::Board(Board::DataReadable)));
        assert_eq!(
            with_record(&dump, &facts).unwrap().board(),
            Board::DataReadable
        );
        for module in [odyssey2::Module::Chess, odyssey2::Module::HomeComputer] {
            facts.board = Some(synthetic(odyssey2::Cartridge::Module(module)));
            let error = with_record(&dump, &facts).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        }
    }

    #[test]
    fn cartridge_wiring_is_independent_of_plus_and_voice_support() {
        let dump = [0; 0x2000];
        let raw = Cartridge::from_dump(dump.to_vec()).unwrap();
        assert_eq!(cartridge(&dump).unwrap(), raw);
        assert_eq!(cartridge_with_speech(&dump, None, true).unwrap(), raw);
        let mut facts = Odyssey2Facts {
            voice: Some(synthetic(true)),
            plus: Some(synthetic(top_content::facts::VideopacPlus::Enhanced)),
            ..Odyssey2Facts::default()
        };
        assert_eq!(with_record(&dump, &facts).unwrap(), raw);
        facts.pin_b = Some(synthetic(true));
        let wired = raw.with_pin_b(true);
        assert_eq!(with_record(&dump, &facts).unwrap(), wired);
        assert_eq!(
            with_speech_record(&dump, &facts, None, true).unwrap(),
            wired
        );
    }

    const SYNTHETIC_SPEECH: &[u8] = b"synthetic-speech";
    const SYNTHETIC_SPEECH_SHA1: &str = "060423bcda89ed565177ce4c0ec5b1e57bc284ed";
    const WRONG_SPEECH_SAME_LEN: &[u8] = b"wrong-speech-len";
    const WRONG_SPEECH_SAME_LEN_SHA1: &str = "a0af5f645721619f58e4c501b5dfdfca78a884ed";
    const WRONG_SPEECH_SHORT: &[u8] = b"wrong-speech";
    const WRONG_SPEECH_SHORT_SHA1: &str = "4b88cdbbe855c61777b34859e13cdb94dae7610a";

    fn synthetic_expected() -> Odyssey2Facts<'static> {
        Odyssey2Facts {
            speech_rom: Some(synthetic(odyssey2::SpeechRom {
                sha1: SYNTHETIC_SPEECH_SHA1,
                len: SYNTHETIC_SPEECH.len(),
            })),
            ..Odyssey2Facts::default()
        }
    }

    #[test]
    fn voice_off_allows_missing_speech_rom_and_attaches_matching_one() {
        let dump = [0; 0x1000];
        let without = with_speech_record(&dump, &synthetic_expected(), None, false).unwrap();
        assert_eq!(without.speech(), None);

        let with = with_speech_record(&dump, &synthetic_expected(), Some(SYNTHETIC_SPEECH), false)
            .unwrap();
        assert_eq!(with.speech(), Some(SYNTHETIC_SPEECH));
    }

    #[test]
    fn voice_off_refuses_a_mismatching_speech_rom() {
        let dump = [0; 0x1000];
        let error = with_speech_record(
            &dump,
            &synthetic_expected(),
            Some(WRONG_SPEECH_SAME_LEN),
            false,
        )
        .unwrap_err();
        let Odyssey2CartridgeError::Speech(error) = error else {
            panic!("expected speech ROM refusal, got {error:?}");
        };
        assert_eq!(error.role, odyssey2::SPEECH_ROLE);
        assert_eq!(error.expected_len, SYNTHETIC_SPEECH.len());
        assert_eq!(error.expected_sha1, SYNTHETIC_SPEECH_SHA1);
        assert_eq!(
            error.found,
            Some((
                WRONG_SPEECH_SAME_LEN.len(),
                WRONG_SPEECH_SAME_LEN_SHA1.into()
            ))
        );
        let text = error.to_string();
        assert!(text.contains(odyssey2::SPEECH_ROLE));
        assert!(text.contains(SYNTHETIC_SPEECH_SHA1));
        assert!(text.contains(WRONG_SPEECH_SAME_LEN_SHA1));
    }

    #[test]
    fn voice_on_refuses_missing_or_wrong_listed_speech_rom() {
        let dump = [0; 0x1000];
        let missing = with_speech_record(&dump, &synthetic_expected(), None, true).unwrap_err();
        let Odyssey2CartridgeError::Speech(missing) = missing else {
            panic!("expected speech ROM refusal, got {missing:?}");
        };
        assert_eq!(missing.role, odyssey2::SPEECH_ROLE);
        assert_eq!(missing.expected_len, SYNTHETIC_SPEECH.len());
        assert_eq!(missing.expected_sha1, SYNTHETIC_SPEECH_SHA1);
        assert_eq!(missing.found, None);
        let text = missing.to_string();
        assert!(text.contains("speech") && text.contains("16 bytes"));
        assert!(text.contains(SYNTHETIC_SPEECH_SHA1));

        for (wrong, sha1) in [
            (WRONG_SPEECH_SAME_LEN, WRONG_SPEECH_SAME_LEN_SHA1),
            (WRONG_SPEECH_SHORT, WRONG_SPEECH_SHORT_SHA1),
        ] {
            let error =
                with_speech_record(&dump, &synthetic_expected(), Some(wrong), true).unwrap_err();
            let Odyssey2CartridgeError::Speech(error) = error else {
                panic!("expected speech ROM refusal, got {error:?}");
            };
            assert_eq!(error.found, Some((wrong.len(), sha1.into())));
            let text = error.to_string();
            assert!(text.contains(&format!("{} bytes", wrong.len())) && text.contains(sha1));
        }
    }

    #[test]
    fn voice_on_accepts_matching_listed_speech_and_unlisted_cartridge_without_one() {
        let dump = [0; 0x1000];
        let with =
            with_speech_record(&dump, &synthetic_expected(), Some(SYNTHETIC_SPEECH), true).unwrap();
        assert_eq!(with.speech(), Some(SYNTHETIC_SPEECH));

        let unlisted = cartridge_with_speech(&dump, None, true).unwrap();
        assert_eq!(unlisted.speech(), None);
    }

    #[test]
    fn check_speech_rejects_empty_and_oversized_files() {
        let err = |bytes: &[u8]| {
            let StartError::Content(error) = Odyssey2
                .check_medium(odyssey2::SPEECH_ROLE, &Medium::Bytes(bytes.into()))
                .unwrap_err()
            else {
                panic!("expected content error");
            };
            *error.downcast::<SpeechSizeError>().unwrap()
        };
        assert_eq!(err(&[]), SpeechSizeError(0));
        assert_eq!(
            err(&vec![0; CARTRIDGE_SPEECH_MAX_LEN + 1]),
            SpeechSizeError(CARTRIDGE_SPEECH_MAX_LEN + 1)
        );
        assert!(
            Odyssey2
                .check_medium(
                    odyssey2::SPEECH_ROLE,
                    &Medium::Bytes(vec![0; CARTRIDGE_SPEECH_LEN].into()),
                )
                .is_ok()
        );
    }

    fn test_session() -> Odyssey2Session {
        use top_core::odyssey2::{CHARACTER_ROM_LEN, CharacterRom, FIRMWARE_LEN};
        let code = [
            0x1c, // $00: INC R4
            0x23, 0xb7, 0x39, // $01: video chip selected
            0xb8, 0xa3, 0x23, 0x20, 0x90, // $04: background red
            0x23, 0xfb, 0x39, // $09: scanner
            0x23, 0xf2, 0x3a, 0x0a, 0xaf, // $0C: row 2
            0x23, 0xf0, 0x3a, 0x08, 0xae, // $11: left joystick
            0x23, 0xf1, 0x3a, 0x08, 0xad, // $16: right joystick
            0x04, 0x0c, // $1B: JMP $00C
        ];
        let mut firmware = Box::new([0; FIRMWARE_LEN]);
        firmware[..code.len()].copy_from_slice(&code);
        let boot = Odyssey2Boot {
            model: Model::Odyssey2,
            firmware,
            characters: CharacterRom([0; CHARACTER_ROM_LEN]),
            voice: None,
            cartridge: None,
        };
        Odyssey2Session::boot(boot, NonZeroU64::MIN).unwrap()
    }

    #[test]
    fn the_port_list_matches_the_session() {
        let mut session = test_session();
        super::super::check_ports(PORTS, session.ports()).unwrap();
    }

    fn replay_o2_events(events: &[(u64, HostEventKind)]) -> u64 {
        use top_host_api::{
            AudioSink, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, RunControl,
            VideoOut,
            wire::{decode_event, encode_event},
        };
        struct NoAudio;
        impl AudioSink for NoAudio {
            fn push(&mut self, _: PcmBatch<'_>) {}
        }
        struct NoEffects;
        impl EffectSink for NoEffects {
            fn stage(&mut self, _: Effect) {}
        }
        let decoded: Vec<_> = events
            .iter()
            .map(|(field, kind)| {
                let mut bytes = Vec::new();
                encode_event(
                    &HostEvent {
                        at: None,
                        kind: kind.clone(),
                    },
                    &mut bytes,
                );
                let mut slice = bytes.as_slice();
                let ev = decode_event(&mut slice).unwrap();
                assert!(slice.is_empty());
                (*field, ev)
            })
            .collect();
        let mut session = test_session();
        let mut audio = NoAudio;
        let mut effects = NoEffects;
        for field in 0..3 {
            let cut = session.cut();
            for (_, ev) in decoded.iter().filter(|(f, _)| *f == field) {
                session
                    .push_event(HostEvent {
                        at: Some(cut),
                        kind: ev.kind.clone(),
                    })
                    .unwrap();
            }
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut effects,
            };
            let _ = session.run_frame(
                RunControl {
                    video: false,
                    audio: false,
                    audio_never_needed: true,
                    phase: ExecutionPhase::Retained,
                },
                &mut out,
            );
        }
        session.state_hash().unwrap()
    }

    #[test]
    fn old_and_new_recordings_reach_the_same_state() {
        use top_core::odyssey2::Key;
        use top_host_api::KeySet;

        let mut rows = [0u16; 7];
        rows[usize::from(Key::T.row())] |= 1 << Key::T.column();
        rows[usize::from(Key::Digit3.row())] |= 1 << Key::Digit3.column();
        let pad = HostEventKind::Pad {
            port: 0,
            buttons: 1 << 4,
        };
        let old = replay_o2_events(&[
            (0, HostEventKind::ScKeyboard { rows, reset: false }),
            (0, pad.clone()),
            (
                1,
                HostEventKind::ScKeyboard {
                    rows: [0; 7],
                    reset: true,
                },
            ),
            (
                2,
                HostEventKind::ScKeyboard {
                    rows: [0; 7],
                    reset: false,
                },
            ),
        ]);
        let keys_ev = |down| HostEventKind::Keys {
            path: DevicePath::CONSOLE,
            down,
        };
        let new = replay_o2_events(&[
            (
                0,
                keys_ev(KeySet::EMPTY.with(Key::T.code()).with(Key::Digit3.code())),
            ),
            (0, pad),
            (1, keys_ev(KeySet::EMPTY.with(48))),
            (2, keys_ev(KeySet::EMPTY)),
        ]);
        assert_eq!(old, new);
    }

    struct O2Desk {
        script: crate::input::ScriptedInput,
        typing: bool,
    }

    impl crate::input::InputProvider for O2Desk {
        fn poll(&mut self, field: u64, change: &mut dyn FnMut(crate::input::ControlChange)) {
            if !self.typing {
                self.script.poll(field, change);
            }
        }
        fn typing_target(&self) -> Option<DevicePath> {
            self.typing.then_some(DevicePath::CONSOLE)
        }
        fn keyboard(
            &mut self,
            _capacity: usize,
            change: &mut dyn FnMut(crate::input::ControlChange),
        ) {
            if self.typing {
                self.script.poll(0, change);
            }
        }
    }

    #[test]
    fn mixed_latch_handles_quick_digits_typing_legacy_bindings_and_panel_keys() {
        use top_core::odyssey2::Key;
        use top_host_api::KeySet;

        use crate::input::{
            Control, ControlChange, Declares, Input, Layout, ProfileBindings, ScriptedInput,
            declared_devices,
        };

        let make_input = |usages: &[u16], typing: bool, profiles: Option<ProfileBindings>| {
            let mut script = ScriptedInput::default();
            for &usage in usages {
                script.push(
                    0,
                    ControlChange {
                        control: Control::Key(usage),
                        pressed: true,
                    },
                );
            }
            let mut input = Input::for_layout(
                O2Desk { script, typing },
                Layout::Odyssey2.defaults(),
                Layout::Odyssey2,
            )
            .declares(Declares::Mixed);
            if let Some(profiles) = profiles {
                input.set_profiles(profiles);
            }
            input
        };

        // 1. Play mode: quick digit 3 reaches Keys; letter T is ignored; A hits joystick 1.
        let mut session = test_session();
        let mut input = make_input(&[0x20, 0x17, 0x04], false, None);
        input.observe_declared(&declared_devices(session.ports()));
        assert!(input.reads_matrix());
        let mut play_events = Vec::new();
        input
            .latch(0, session.cut(), [Some(ODYSSEY2_JOYSTICK); 2], |ev| {
                play_events.push(ev.kind.clone());
                session.push_event(ev)
            })
            .unwrap();
        assert!(play_events.contains(&HostEventKind::Keys {
            path: DevicePath::CONSOLE,
            down: KeySet::EMPTY.with(Key::Digit3.code()),
        }));
        assert!(play_events.contains(&HostEventKind::Pad {
            port: 0,
            buttons: 1,
        }));

        // 2. Typing mode with legacy binding `input.odyssey2-keyboard.0.20` (Key::T -> `[` = 0x2f).
        let mut profiles = ProfileBindings::default();
        assert!(
            profiles
                .declared
                .read("input.odyssey2-keyboard.0.20", r#"{"Key":47}"#)
        );
        let mut typing_input = make_input(&[0x2f], true, Some(profiles));
        typing_input.observe_declared(&declared_devices(session.ports()));
        let mut typing_events = Vec::new();
        typing_input
            .latch(0, session.cut(), [Some(ODYSSEY2_JOYSTICK); 2], |ev| {
                typing_events.push(ev.kind.clone());
                session.push_event(ev)
            })
            .unwrap();
        assert!(typing_events.contains(&HostEventKind::Keys {
            path: DevicePath::CONSOLE,
            down: KeySet::EMPTY.with(Key::T.code()),
        }));
        assert!(typing_events.contains(&HostEventKind::Pad {
            port: 0,
            buttons: 0,
        }));

        // 3. PanelKeys drives CONSOLE (including RESET = 48).
        typing_input.set_panel_keys(
            DevicePath::CONSOLE,
            KeySet::EMPTY.with(Key::Digit1.code()).with(48),
        );
        let mut panel_events = Vec::new();
        typing_input
            .latch(1, session.cut(), [Some(ODYSSEY2_JOYSTICK); 2], |ev| {
                panel_events.push(ev.kind.clone());
                session.push_event(ev)
            })
            .unwrap();
        assert!(panel_events.iter().any(|kind| matches!(
            kind,
            HostEventKind::Keys { path, down }
                if *path == DevicePath::CONSOLE
                    && down.contains(Key::Digit1.code())
                    && down.contains(48)
        )));
    }
}
