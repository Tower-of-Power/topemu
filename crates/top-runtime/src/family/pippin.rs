// SPDX-License-Identifier: MPL-2.0
//! Apple Pippin firmware, ports and console storage across `Atmark`,
//! `@WORLD` and `KMP 2000`. The caller supplies the imported disc set.
//! Per-game choices of model, ROM and memory module take precedence over the
//! console settings. Each model keeps its own console-owned save files.
//! The expansion slot defaults to the selected model's stock configuration
//! (`none` on `Atmark` and `@WORLD`, `2mib` on `KMP 2000`; U-5022). The ROM
//! has no implicit choice or fallback to a different revision (D6).
//!
//! ADR-0070 raw files hold the chip bytes. The parameter memory's clock file
//! holds the Cuda seconds since 1904 (u32), then the ADR-0069 stamp (u64),
//! both big-endian. A raw clock without a stamp keeps its date (K6).
//! Fixed starts leave that file alone.

use std::{io, num::NonZeroU64};

use top_content::{
    Family,
    firmware::pippin::{CATALOG, LoadError, Revision},
};
use top_core::pippin::{DiscSet, Kept, Model, PippinExt};
use top_host_api::{
    CoreSession, DevicePath, FrameRef, SaveDecl, SaveId, StateError, Time,
    clock::{self, CivilTime, ClockChoice, ClockDecl, ClockKind, ClockOrigin},
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::{
    FrameDigests, PippinSession,
    pippin::{
        ADB_KEYBOARD, ADB_MOUSE, APPLEJACK, CONTROLS, EMPTY, FLASH, KEYBOARD, MODULES, MOUSE,
        PARAMETER_RAM,
    },
    save_set::{DetachReason, SaveSet},
};
use top_workbench::{Console as Row, ReplayLaw};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::{
    CdTrayStatus, RuntimeSession,
    config::Config,
    save_media::{Attached, FileSize, SaveFolder, SaveStore},
    save_names::{Holder, save_files},
    start::{FirmwareError, FirmwareFault, StartError, StartRequest},
};

// Callers of Console::open can query the launch options directly. Publishing
// them through FamilyRuntime::options also adds them to desktop settings (P-2).
pub use top_session::pippin::{EXPANSION_KEY, MODEL_KEY, option_schema};

#[path = "pippin/replay.rs"]
mod replay;

pub static RUNTIME: &dyn FamilyRuntime = &Pippin;

struct Pippin;

/// One of the keys in the Pippin firmware catalogue.
pub const ROM_KEY: &str = "pippin.rom";

/// Resolve the player's choice before opening any console files.
///
/// # Errors
/// Refuses an absent or unknown revision.
pub fn revision(start: &StartRequest<'_>) -> io::Result<Revision> {
    let key = start
        .option(ROM_KEY)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Choose a Pippin ROM revision."))?;
    CATALOG
        .into_iter()
        .find(|row| row.key() == key)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Unknown Pippin ROM revision."))
}

/// Read the ROM of `revision` for `model` from the firmware folder.
///
/// # Errors
/// Names the part the board lacks, or reports a folder or file that cannot
/// be read.
pub fn firmware(
    start: &StartRequest<'_>,
    model: Model,
    revision: Revision,
) -> Result<Box<[u8]>, StartError> {
    revision
        .load_for_model(model, start.firmware)
        .map_err(|error| match error {
            LoadError::Io(error) => StartError::Start(error),
            LoadError::Catalogue(diagnostic) => StartError::Firmware(FirmwareError {
                family: Family::Pippin,
                fault: FirmwareFault::Catalogue(diagnostic),
            }),
        })
}

fn model_from_config(config: &Config, key: &str) -> io::Result<Model> {
    let selected = config
        .game_options
        .get(key)
        .and_then(|game| game.get(MODEL_KEY))
        .or_else(|| config.options.get(MODEL_KEY));
    let Some(name) = selected else {
        return Ok(Model::default());
    };
    Model::from_id(name)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Unknown Pippin model."))
}

fn model(start: &StartRequest<'_>) -> io::Result<Model> {
    let Some(name) = start.option(MODEL_KEY) else {
        return Ok(Model::default());
    };
    Model::from_id(name)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Unknown Pippin model."))
}

fn module_mib(start: &StartRequest<'_>, model: Model) -> io::Result<usize> {
    let Some(key) = start.option(EXPANSION_KEY) else {
        return Ok(model.default_expansion_mib());
    };
    MODULES
        .into_iter()
        .find_map(|(name, mib)| (name == key).then_some(mib))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Unknown Pippin memory module."))
}

const FLASH_BYTES: u32 = 128 * 1024;
const PARAMETER_BYTES: u32 = 256;
const SAVES: &[SaveDecl] = &[
    SaveDecl {
        key: "flash",
        label: "Flash memory",
        owner: SaveOwner::Console,
        size: SaveSize::Fixed(FLASH_BYTES),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "sav",
        first: FirstImage::Fill(0xff),
    },
    SaveDecl {
        key: "parameter-ram",
        label: "Parameter RAM",
        owner: SaveOwner::Console,
        size: SaveSize::Fixed(PARAMETER_BYTES),
        form: SaveForm::Raw,
        clock: ClockPart::Beside,
        extension: "sav",
        first: FirstImage::Fill(0),
    },
];

const CLOCKS: &[ClockDecl] = &[ClockDecl {
    path: DevicePath::CONSOLE,
    role: SAVES[PARAMETER_RAM.decl as usize].key,
    kind: ClockKind::Date {
        fixed: CivilTime::Y2000,
    },
}];

const DEVICES: &[DeviceDecl] = &[
    DeviceDecl {
        id: APPLEJACK,
        label: "AppleJack",
        controls: Some(&CONTROLS),
        keys: None,
    },
    DeviceDecl {
        id: ADB_KEYBOARD,
        label: "ADB keyboard",
        controls: None,
        keys: Some(&KEYBOARD),
    },
    DeviceDecl {
        id: ADB_MOUSE,
        label: "ADB mouse",
        controls: Some(&MOUSE),
        keys: None,
    },
    DeviceDecl {
        id: EMPTY,
        label: "Nothing",
        controls: None,
        keys: None,
    },
];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Controller port 1",
        devices: DEVICES,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Controller port 2",
        devices: DEVICES,
    },
];

impl FamilyRuntime for Pippin {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }

    fn console(&self, config: &Config, key: &str) -> &'static str {
        model_from_config(config, key).unwrap_or_default().id()
    }

    fn clocks(&self) -> &'static [ClockDecl] {
        CLOCKS
    }
}

fn attach(
    store: Option<&mut SaveStore>,
    model: Model,
    id: SaveId,
    bytes: u32,
) -> io::Result<Attached> {
    let Some(store) = store else {
        return Ok(Attached::default());
    };
    let files = save_files(
        "pippin",
        SAVES,
        usize::from(id.decl),
        Holder::Console(model.id()),
    )
    .map_err(|error| io::Error::other(format!("Save file name: {error:?}")))?;
    store.attach(id, &files, FileSize::Exactly(u64::from(bytes)))
}

fn invalid_clock() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid Pippin clock file")
}

fn read_clock(bytes: &[u8]) -> io::Result<(u32, Option<u64>)> {
    let (seconds, stamp) = bytes.split_first_chunk().ok_or_else(invalid_clock)?;
    let stamp = match stamp {
        [] => None,
        bytes => Some(u64::from_be_bytes(
            bytes.try_into().map_err(|_| invalid_clock())?,
        )),
    };
    Ok((u32::from_be_bytes(*seconds), stamp))
}

/// A running Pippin console and its console-owned files.
pub struct Console {
    session: PippinSession,
    start: replay::Start,
    files: Option<SaveStore>,
    origin: ClockOrigin,
    /// Only one RAM offer can be in flight. Its clock and UTC stamp must
    /// survive retries even if the player keeps a different state meanwhile.
    offered_clock: Option<(u64, Vec<u8>)>,
}

impl Console {
    /// Start with the selected model and ROM. Each model's console files
    /// serve every disc launched on that model. No folder starts a new
    /// console without a writer.
    ///
    /// # Errors
    /// Refuses an unknown model or memory module, missing or unknown
    /// firmware, unreadable or damaged saves and invalid launch media. A
    /// [`FirmwareError`] inside the error has the facts of missing firmware.
    pub fn open(
        start: &StartRequest<'_>,
        discs: DiscSet,
        choice: ClockChoice,
        folder: Option<SaveFolder>,
    ) -> io::Result<Self> {
        let model = model(start)?;
        let module = module_mib(start, model)?;
        let revision = revision(start)?;
        let rom = firmware(start, model, revision).map_err(|error| match error {
            StartError::Start(error) => error,
            StartError::Firmware(error) => io::Error::new(io::ErrorKind::NotFound, error),
            error => io::Error::other(error),
        })?;
        Self::open_rom(model, revision, rom, module, discs, choice, folder)
    }

    fn open_rom(
        model: Model,
        revision: Revision,
        rom: Box<[u8]>,
        module_mib: usize,
        discs: DiscSet,
        choice: ClockChoice,
        folder: Option<SaveFolder>,
    ) -> io::Result<Self> {
        let leave_unfit = folder.as_ref().is_some_and(|folder| folder.leave_unfit);
        let mut files = folder.map(SaveStore::open).transpose()?;
        let flash = attach(files.as_mut(), model, FLASH, FLASH_BYTES)?;
        let mut ram = attach(files.as_mut(), model, PARAMETER_RAM, PARAMETER_BYTES)?;
        let clock = match ram.clock.as_deref().map(read_clock).transpose() {
            Ok(clock) => clock,
            Err(_) if leave_unfit => {
                // The two files share one battery and one write authority.
                ram.memory = None;
                ram.detached = Some(DetachReason::Unfit);
                None
            }
            Err(error) => return Err(error),
        };
        let role = PARAMETER_RAM.role(SAVES);
        let stamps = clock.map(|(_, stamp)| (role.as_str(), stamp));
        let (start, notices) =
            clock::resolve(choice, stamps.as_slice()).map_err(|error| io::Error::other(error.0))?;
        let origin = ClockOrigin::of(&start, &notices, &role);
        let mut kept = Kept {
            parameters: [0; PARAMETER_BYTES as usize],
            seconds: clock.map_or(0, |(seconds, _)| seconds),
        };
        if let Some(bytes) = ram.memory {
            kept.parameters.copy_from_slice(&bytes);
        }
        let start = replay::Start {
            model,
            revision,
            clock: start,
            kept,
            flash: flash.memory,
        };
        let utc = match choice {
            ClockChoice::Host(host) => Some(host.utc),
            ClockChoice::Fixed(_) => None,
            ClockChoice::Entered(_) => Some(crate::save_media::utc()),
        };
        let mut session = start.boot(rom, module_mib, discs, SaveSet::new())?;
        for (id, detached) in [(FLASH, flash.detached), (PARAMETER_RAM, ram.detached)] {
            if let Some(why) = detached {
                session.saves().detach(id, why);
            }
        }
        if let Some(utc) = utc {
            session.follow_clock(utc);
        }
        Ok(Self {
            session,
            start,
            files,
            origin,
            offered_clock: None,
        })
    }
}

impl RuntimeSession for Console {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        PippinSession::ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        let system = self.session.system();
        Some(ReplayLaw {
            core: top_content::Family::Pippin.key().into(),
            profile: "exact".into(),
            epoch: system.behaviour_epoch(),
            schema: system.state().schema_digest(),
            // Physical raster end, bounded by the session's no-signal policy.
            field_cut: top_content::Family::Pippin.frame_cut(),
        })
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Row>> {
        Some(vec![self.start.row(&self.session)?])
    }

    fn core_shutdown_requested(&self) -> bool {
        self.session.system().pippin_is_off()
    }

    fn cd_tray(&mut self) -> Option<CdTrayStatus> {
        let media = self.session.media()?;
        CdTrayStatus::new(media.ejected(), media.image_count(), media.image_index())
    }

    fn frame_digests(&mut self) -> Option<FrameDigests> {
        self.session.digests()
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn saves(&mut self) -> Option<&mut SaveSet> {
        Some(self.session.saves())
    }

    fn take_save_store(&mut self) -> Option<SaveStore> {
        self.files.take()
    }

    fn finish_field(&mut self) {
        if self.session.follows_clock() {
            self.session.follow_clock(crate::save_media::utc());
        }
    }

    fn save_clock(&mut self, id: SaveId, utc: u64) -> Option<Vec<u8>> {
        if id != PARAMETER_RAM {
            return None;
        }
        let (seconds, stamp) = self.session.clock_for_save(utc)?;
        let mut bytes = seconds.to_be_bytes().to_vec();
        bytes.extend(stamp.to_be_bytes());
        Some(bytes)
    }

    fn save_clock_revision(
        &mut self,
        id: SaveId,
        revision: u64,
        sidecar: &[u8],
        utc: u64,
    ) -> Option<Vec<u8>> {
        // The Cuda has no non-ticking sidecar bytes. The session keeps the
        // confirmed clock of the target image even after a foreign load.
        if id != PARAMETER_RAM || !sidecar.is_empty() {
            return None;
        }
        if let Some((offered, bytes)) = &self.offered_clock
            && *offered == revision
        {
            return Some(bytes.clone());
        }
        if self.session.saves().revision(id) != Some(revision) {
            return None;
        }
        let bytes = self.save_clock(id, utc)?;
        self.offered_clock = Some((revision, bytes.clone()));
        Some(bytes)
    }

    fn clock_readings(&self) -> Vec<clock::ClockReading> {
        let seconds = u64::from(self.session.system().pippin_kept().seconds);
        let date = seconds.checked_sub(2_082_844_800).and_then(CivilTime::new);
        vec![clock::ClockReading {
            path: DevicePath::CONSOLE,
            origin: Some(self.origin),
            value: clock::ClockValue::Date(date),
        }]
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Duration};

    use super::*;
    use crate::{
        family::{check_ports, check_saves},
        save_media::SaveMedia,
        tests::Scratch,
    };
    use top_core::pippin::{Launch, ROM_BYTES};
    use top_host_api::{StateContext, clock::HostInstant};

    const HOST: ClockChoice = ClockChoice::Host(HostInstant {
        utc: 15,
        offset_seconds: 0,
    });

    #[test]
    fn pippin_defaults_bind_host_mouse_motion_and_both_sides_of_shift_and_control() {
        use crate::input::{AxisSource, Control, HostSource, edit};
        use top_host_api::controls::Axis;

        let device = |id| DEVICES.iter().find(|d| d.id == id).unwrap();
        let mouse = DevicePath::port(0);
        let keys = DevicePath::port(1);
        let plugged = [(mouse, device(ADB_MOUSE)), (keys, device(ADB_KEYBOARD))];
        let sources = edit::default_sources(&plugged, mouse, &[]);
        for (row, axis) in [(1, Axis::X), (2, Axis::Y)] {
            assert!(sources[row].contains(&HostSource::Axis(AxisSource::Mouse(axis).into())));
        }

        let bindings = edit::default_key_sources(&plugged, keys, &[]);
        for (code, usages) in [(0x36, [0xe0, 0xe4]), (0x38, [0xe1, 0xe5])] {
            let row = KEYBOARD
                .keys
                .iter()
                .position(|key| key.code == code)
                .unwrap();
            for usage in usages {
                assert!(bindings[row].contains(&HostSource::Control(Control::Key(usage))));
            }
        }
    }

    #[test]
    fn pippin_rom_choice_is_explicit_and_a_disc_override_wins() {
        let dir = Scratch::new();
        let profile = top_content::Profile::from_key("apple.pippin").unwrap();
        let content = crate::start::Content::new(profile, []);
        let selected = |config: &Config| {
            revision(&StartRequest {
                config,
                key: "disc",
                content: &content,
                firmware: &dir.0,
            })
        };
        let mut config = Config::default();
        assert_eq!(
            selected(&config).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        for row in CATALOG {
            config.options.insert(ROM_KEY.into(), row.key().into());
            assert_eq!(selected(&config).unwrap(), row);
        }
        let own = config.game_options.entry("disc".into()).or_default();
        own.insert(ROM_KEY.into(), "1.0".into());
        assert_eq!(selected(&config).unwrap().key(), "1.0");
        let own = config.game_options.get_mut("disc").unwrap();
        own.insert(ROM_KEY.into(), "unknown".into());
        assert_eq!(
            selected(&config).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn pippin_expansion_choices_match_the_running_console() {
        let dir = Scratch::new();
        let profile = top_content::Profile::from_key("apple.pippin").unwrap();
        let content = crate::start::Content::new(profile, []);
        let selected = |config: &Config| {
            module_mib(
                &StartRequest {
                    config,
                    key: "disc",
                    content: &content,
                    firmware: &dir.0,
                },
                Model::Atmark,
            )
            .unwrap()
        };
        let mut config = Config::default();
        assert_eq!(selected(&config), 0);
        let rows = option_schema();
        let row = rows.iter().find(|row| row.key == EXPANSION_KEY).unwrap();
        assert_eq!(row.default, "none");
        assert!(row.takes_effect_on_load);
        assert!(row.allowed_in_integrity_mode());
        assert_eq!(row.values.len(), 5);
        for (value, mib) in row.values.iter().zip([0, 2, 4, 8, 16]) {
            config.options.insert(row.key.clone(), value.key.clone());
            let module = selected(&config);
            assert_eq!(module, mib);
            let mut console = Console::open_rom(
                Model::Atmark,
                CATALOG[2],
                vec![0; ROM_BYTES].into(),
                module,
                DiscSet::default(),
                HOST,
                None,
            )
            .unwrap();
            let options = console.core().options();
            assert_eq!(options.schema(), rows);
            assert_eq!(options.value(EXPANSION_KEY), Some(value.key.as_str()));
            assert_eq!(options.value("other"), None);
            let memory = console.session.system().machine().board().memory();
            assert_eq!(memory.ram().len(), (5 + mib) << 20);
        }
        let own = config.game_options.entry("disc".into()).or_default();
        own.insert(EXPANSION_KEY.into(), "none".into());
        assert_eq!(selected(&config), 0);
        let own = config.game_options.get_mut("disc").unwrap();
        own.insert(EXPANSION_KEY.into(), "2mib".into());
        assert_eq!(selected(&config), 2);
    }

    #[test]
    fn pippin_invalid_expansion_stops_before_firmware_and_saves() {
        let dir = Scratch::new();
        let saves = dir.0.join("saves");
        let mut config = Config::default();
        config.options.insert(EXPANSION_KEY.into(), "4mib".into());
        let own = config.game_options.entry("disc".into()).or_default();
        own.insert(EXPANSION_KEY.into(), "3mib".into());
        let profile = top_content::Profile::from_key("apple.pippin").unwrap();
        let request = StartRequest {
            config: &config,
            key: "disc",
            content: &crate::start::Content::new(profile, []),
            firmware: &dir.0,
        };
        let error = Console::open(
            &request,
            DiscSet::default(),
            HOST,
            Some(saves.clone().into()),
        )
        .err()
        .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("memory module"));
        assert!(!saves.exists());
    }

    #[test]
    fn pippin_unrecognized_rom_stops_before_opening_console_files() {
        let dir = Scratch::new();
        let saves = dir.0.join("saves");
        fs::write(dir.0.join("1.2.bin"), vec![0; ROM_BYTES]).unwrap();
        let mut config = Config::default();
        config.options.insert(ROM_KEY.into(), "1.2".into());
        let profile = top_content::Profile::from_key("apple.pippin").unwrap();
        let request = StartRequest {
            config: &config,
            key: "disc",
            content: &crate::start::Content::new(profile, []),
            firmware: &dir.0,
        };
        let error = Console::open(
            &request,
            DiscSet::default(),
            HOST,
            Some(saves.clone().into()),
        )
        .err()
        .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(
            error
                .to_string()
                .contains(revision(&request).unwrap().sha1()[0])
        );
        assert!(!saves.exists());
    }

    #[test]
    fn pippin_missing_lane_reports_the_chosen_console_before_opening_saves() {
        use top_content::firmware::catalogue::{Cause, Choice, Class};

        let dir = Scratch::new();
        let saves = dir.0.join("saves");
        let profile = top_content::Profile::from_key("apple.pippin").unwrap();
        let content = crate::start::Content::new(profile, []);
        for (chosen, region) in [
            (Model::Atmark, "japan"),
            (Model::AtWorld, "usa"),
            (Model::Kmp2000, "europe-canada"),
        ] {
            let mut config = Config::default();
            config.options.insert(ROM_KEY.into(), "1.0".into());
            config.options.insert(MODEL_KEY.into(), chosen.id().into());
            let request = StartRequest {
                config: &config,
                key: "disc",
                content: &content,
                firmware: &dir.0,
            };
            let error = Console::open(
                &request,
                DiscSet::default(),
                HOST,
                Some(saves.clone().into()),
            )
            .err()
            .unwrap();
            assert_eq!(error.kind(), io::ErrorKind::NotFound);
            assert!(!error.to_string().contains(dir.0.to_str().unwrap()));
            let refused = error
                .get_ref()
                .unwrap()
                .downcast_ref::<FirmwareError>()
                .unwrap();
            assert_eq!(refused.family, Family::Pippin);
            let FirmwareFault::Catalogue(diagnostic) = &refused.fault else {
                panic!("{refused:?}")
            };
            assert_eq!(diagnostic.target.machine, "pippin");
            assert_eq!(diagnostic.target.model, chosen.id());
            assert_eq!(diagnostic.target.region, region);
            let retail = Choice::Exact {
                class: Class::Stock,
                revision: "1.0",
            };
            assert_eq!(diagnostic.choice, retail);
            assert!(matches!(
                diagnostic.cause,
                Cause::Missing { role: "lane-1", .. }
            ));
            assert!(!saves.exists());

            let typed = firmware(&request, chosen, CATALOG[1]).unwrap_err();
            assert_eq!(typed.to_string(), diagnostic.to_string());
            assert!(matches!(typed, StartError::Firmware(error) if error == *refused));
        }
    }

    fn foreign_state(parameters: [u8; 256], seconds: u32) -> Vec<u8> {
        let kept = Kept {
            parameters,
            seconds,
        };
        let mut launch = Launch::new(Model::Atmark, vec![0; ROM_BYTES].into(), CivilTime::MIN);
        launch.kept = Some(&kept);
        launch.away = Some(0);
        PippinSession::boot(launch, NonZeroU64::MIN, SaveSet::sealed())
            .unwrap()
            .save_bytes(StateContext::File)
            .unwrap()
    }

    fn start(dir: &Scratch, choice: ClockChoice) -> io::Result<Console> {
        Console::open_rom(
            Model::Atmark,
            CATALOG[2],
            vec![0; ROM_BYTES].into(),
            0,
            DiscSet::default(),
            choice,
            Some(dir.0.clone().into()),
        )
    }

    fn close(mut console: Console) {
        let mut writer = SaveMedia::take(&mut console).unwrap().unwrap();
        writer.commit(Duration::ZERO, &mut console).unwrap();
        writer.close(&mut console).unwrap();
    }

    #[test]
    fn pippin_console_files_survive_reopen_and_a_fixed_clock_leaves_no_stamp() {
        let dir = Scratch::new();
        let fixed = ClockChoice::Fixed(CivilTime::Y2000);
        let mut console = start(&dir, fixed).unwrap();
        check_saves("pippin", SAVES).unwrap();
        check_ports(PORTS, &console.session).unwrap();
        for port in 0..2 {
            for device in DEVICES {
                console.set_port_device(port, device.id).unwrap();
                check_ports(PORTS, &console.session).unwrap();
            }
        }
        assert!(console.rewind_session().is_none());
        assert!(console.cd_tray().is_none());
        assert_eq!(console.save_clock(PARAMETER_RAM, 123), None);
        let flash = vec![0x31; FLASH_BYTES as usize];
        let parameters = [0x56; 256];
        console.session.saves().confirm(FLASH, &flash);
        console.session.saves().confirm(PARAMETER_RAM, &parameters);
        close(console);
        let rom = dir.0.join("pippin-flash-atmark.sav");
        let ram = dir.0.join("pippin-parameter-ram-atmark.sav");
        assert_eq!(fs::read(&rom).unwrap(), flash);
        assert_eq!(fs::read(&ram).unwrap(), parameters);
        assert!(!ram.with_extension("rtc").exists());
        let next = start(&dir, fixed).unwrap();
        let system = next.session.system();
        assert_eq!(system.pippin_flash().bytes(), flash);
        assert_eq!(system.pippin_kept().parameters, parameters);
        close(next);
        fs::write(&rom, [0; 8]).unwrap();
        assert_eq!(
            start(&dir, fixed).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(fs::read(rom).unwrap(), [0; 8]);
    }

    #[test]
    fn pippin_power_cycle_keeps_the_clock_base_and_a_file_load_replaces_it() {
        use top_host_api::ResetKind;

        let dir = Scratch::new();
        let mut console = start(&dir, HOST).unwrap();
        let state = console.session.save_bytes(StateContext::File).unwrap();
        let seconds = console.session.system().pippin_kept().seconds;
        let saved = |console: &mut Console, now| {
            let bytes = console.save_clock(PARAMETER_RAM, now).unwrap();
            read_clock(&bytes).unwrap()
        };
        assert_eq!(saved(&mut console, 20), (seconds, Some(15)));
        console.core().reset(ResetKind::PowerOn).unwrap();
        assert_eq!(saved(&mut console, 25), (seconds, Some(15)));
        assert_eq!(saved(&mut console, 30), (seconds, Some(15)));
        assert!(console.session.saves().offer(PARAMETER_RAM).is_none());
        console
            .session
            .load_bytes(StateContext::File, &state)
            .unwrap();
        assert_eq!(saved(&mut console, 35), (seconds, Some(35)));
        assert_eq!(saved(&mut console, 40), (seconds, Some(35)));
    }

    #[test]
    fn pippin_pending_ram_keeps_its_clock_across_loads_until_explicit_keep() {
        let dir = Scratch::new();
        let memory = dir.0.join("pippin-parameter-ram-atmark.sav");
        let clock = memory.with_extension("rtc");
        fs::write(&clock, 100_u32.to_be_bytes()).unwrap();
        let mut console = start(&dir, HOST).unwrap();
        let mut writer = SaveMedia::take(&mut console).unwrap().unwrap();
        console.session.saves().confirm(PARAMETER_RAM, &[1; 256]);
        for seconds in [60, 50] {
            let state = foreign_state([2; 256], seconds);
            console
                .session
                .load_bytes(StateContext::File, &state)
                .unwrap();
            console.session.follow_clock(25);
        }
        let saves = console.session.saves();
        assert_eq!(saves.detached(PARAMETER_RAM), Some(DetachReason::Loaded));
        assert_eq!(saves.take_notice().unwrap().id, PARAMETER_RAM);
        assert_eq!(saves.take_notice(), None);
        writer.commit(Duration::ZERO, &mut console).unwrap();
        assert_eq!(fs::read(&memory).unwrap(), [1; 256]);
        let on_disk = || read_clock(&fs::read(&clock).unwrap()).unwrap();
        assert_eq!(on_disk(), (100, Some(15)));
        let loaded = console.session.system().pippin_kept();
        assert_eq!(loaded.seconds, 50);
        assert_eq!(loaded.parameters, [2; 256]);
        assert!(
            console
                .session
                .saves()
                .keep(PARAMETER_RAM, &loaded.parameters)
        );
        writer.commit(Duration::ZERO, &mut console).unwrap();
        writer.close(&mut console).unwrap();
        assert_eq!(fs::read(&memory).unwrap(), [2; 256]);
        assert_eq!(on_disk(), (50, Some(25)));
    }

    #[test]
    fn pippin_clock_retry_keeps_its_pair_and_commit_drains_the_kept_image() {
        use std::sync::{Arc, Mutex};

        let dir = Scratch::new();
        let memory = dir.0.join("pippin-parameter-ram-atmark.sav");
        let clock = memory.with_extension("rtc");
        fs::write(&clock, 100_u32.to_be_bytes()).unwrap();
        let mut console = start(&dir, HOST).unwrap();
        let pairs = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&pairs);
        let mut fail = true;
        let mut writer = console
            .take_save_store()
            .unwrap()
            .start_with(Box::new(move |path, bytes| {
                if path.extension().unwrap() == "rtc" {
                    if std::mem::take(&mut fail) {
                        return Err(io::Error::other("clock write failed"));
                    }
                    let ram = fs::read(path.with_extension("sav"))?;
                    seen.lock().unwrap().push((ram, read_clock(bytes)?));
                }
                crate::io_worker::atomic_replace(path, bytes)
            }))
            .unwrap();
        let (events, _inbox) = crate::events::channel();
        let now = Duration::from_secs(3);
        console.session.saves().confirm(PARAMETER_RAM, &[1; 256]);
        writer.poll(Duration::ZERO, &mut console, &events).unwrap();
        writer.poll(now, &mut console, &events).unwrap();

        // Load and keep a different battery while the first write still
        // awaits acknowledgement. Commit must retry it before the new one.
        let state = foreign_state([2; 256], 50);
        console
            .session
            .load_bytes(StateContext::File, &state)
            .unwrap();
        console.session.follow_clock(25);
        let saves = console.session.saves();
        assert_eq!(saves.detached(PARAMETER_RAM), Some(DetachReason::Loaded));
        assert!(saves.keep(PARAMETER_RAM, &[2; 256]));
        assert_eq!(saves.pending_revision(PARAMETER_RAM), Some(1));
        let revision = saves.revision(PARAMETER_RAM).unwrap();
        assert_eq!(revision, 2);
        console.save_kept(PARAMETER_RAM, revision);
        writer.commit(now, &mut console).unwrap();
        assert_eq!(console.session.saves().waiting().count(), 0);
        writer.close(&mut console).unwrap();
        let first = (vec![1; 256], (100, Some(15)));
        let second = (vec![2; 256], (50, Some(25)));
        assert_eq!(*pairs.lock().unwrap(), [first, second]);
        assert_eq!(fs::read(memory).unwrap(), [2; 256]);
        let written = read_clock(&fs::read(clock).unwrap()).unwrap();
        assert_eq!(written, (50, Some(25)));
    }

    #[test]
    fn pippin_a_foreign_date_alone_detaches_only_a_persistent_clock() {
        let dir = Scratch::new();
        let clock = dir.0.join("pippin-parameter-ram-atmark.rtc");
        let original = 100_u32.to_be_bytes();
        fs::write(&clock, original).unwrap();
        let state = foreign_state([0; 256], 50);
        for (choice, reason) in [
            (HOST, Some(DetachReason::Loaded)),
            (ClockChoice::Fixed(CivilTime::Y2000), None),
        ] {
            let mut console = start(&dir, choice).unwrap();
            console
                .session
                .load_bytes(StateContext::File, &state)
                .unwrap();
            assert_eq!(console.session.system().pippin_kept().seconds, 50);
            assert_eq!(console.session.saves().detached(PARAMETER_RAM), reason);
            assert_eq!(console.session.saves().detached(FLASH), None);
            close(console);
            assert_eq!(fs::read(&clock).unwrap(), original);
        }
    }

    #[test]
    fn pippin_parameter_clock_resumes_from_its_stamp_and_rejects_bad_files() {
        let dir = Scratch::new();
        let clock = dir.0.join("pippin-parameter-ram-atmark.rtc");
        let bytes = [123_u32.to_be_bytes().as_slice(), &10_u64.to_be_bytes()].concat();
        fs::write(&clock, &bytes).unwrap();
        let mut console = start(&dir, HOST).unwrap();
        assert_eq!(console.session.system().pippin_kept().seconds, 128);
        let encoded = console.save_clock(PARAMETER_RAM, 20).unwrap();
        assert_eq!(read_clock(&encoded).unwrap(), (128, Some(15)));
        drop(console);
        close(start(&dir, ClockChoice::Fixed(CivilTime::Y2000)).unwrap());
        assert_eq!(fs::read(&clock).unwrap(), bytes);
        fs::write(&clock, &bytes[..4]).unwrap();
        let raw = start(&dir, HOST).unwrap();
        assert_eq!(raw.session.system().pippin_kept().seconds, 123);
        assert_eq!(raw.origin.notice, Some(clock::ClockNotice::NoStamp));
        drop(raw);
        fs::write(&clock, [0; 11]).unwrap();
        assert_eq!(
            start(&dir, HOST).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
        let mut detached = Console::open_rom(
            Model::Atmark,
            CATALOG[2],
            vec![0; ROM_BYTES].into(),
            0,
            DiscSet::default(),
            HOST,
            Some(SaveFolder {
                path: dir.0.clone(),
                leave_unfit: true,
            }),
        )
        .unwrap();
        let saves = detached.session.saves();
        assert_eq!(saves.detached(PARAMETER_RAM), Some(DetachReason::Unfit));
        assert_eq!(saves.detached(FLASH), None);
        close(detached);
        assert_eq!(fs::read(clock).unwrap(), [0; 11]);
    }

    #[test]
    fn pippin_model_choice_selects_profile_and_default_expansion() {
        let dir = Scratch::new();
        let profile = top_content::Profile::from_key("apple.pippin").unwrap();
        let content = crate::start::Content::new(profile, []);
        let selected_model = |config: &Config| {
            model(&StartRequest {
                config,
                key: "disc",
                content: &content,
                firmware: &dir.0,
            })
            .unwrap()
        };
        let selected_module = |config: &Config, chosen: Model| {
            module_mib(
                &StartRequest {
                    config,
                    key: "disc",
                    content: &content,
                    firmware: &dir.0,
                },
                chosen,
            )
            .unwrap()
        };

        let rows = option_schema();
        let row = rows.iter().find(|row| row.key == MODEL_KEY).unwrap();
        assert_eq!(row.default, "atmark");
        assert!(row.takes_effect_on_load);
        assert!(row.allowed_in_integrity_mode());
        assert_eq!(
            row.values
                .iter()
                .map(|v| v.key.as_str())
                .collect::<Vec<_>>(),
            ["atmark", "atworld", "kmp2000"]
        );

        let mut config = Config::default();
        assert_eq!(RUNTIME.console(&config, "disc"), "atmark");
        assert_eq!(selected_model(&config), Model::Atmark);
        assert_eq!(selected_module(&config, Model::Atmark), 0);
        assert_eq!(selected_module(&config, Model::AtWorld), 0);
        assert_eq!(selected_module(&config, Model::Kmp2000), 2);

        config.options.insert(MODEL_KEY.into(), "kmp2000".into());
        assert_eq!(RUNTIME.console(&config, "disc"), "kmp2000");
        assert_eq!(selected_model(&config), Model::Kmp2000);
        config
            .game_options
            .entry("disc".into())
            .or_default()
            .insert(MODEL_KEY.into(), "atworld".into());
        assert_eq!(RUNTIME.console(&config, "disc"), "atworld");
        assert_eq!(selected_model(&config), Model::AtWorld);

        // Explicit expansion overrides KMP 2000's stock 2 MiB module.
        config
            .game_options
            .get_mut("disc")
            .unwrap()
            .insert(EXPANSION_KEY.into(), "none".into());
        assert_eq!(selected_module(&config, Model::Kmp2000), 0);
        config
            .game_options
            .get_mut("disc")
            .unwrap()
            .insert(EXPANSION_KEY.into(), "8mib".into());
        assert_eq!(selected_module(&config, Model::Kmp2000), 8);

        // Unknown model falls back to Atmark for console() inspection.
        config
            .game_options
            .get_mut("disc")
            .unwrap()
            .insert(MODEL_KEY.into(), "unknown".into());
        assert_eq!(RUNTIME.console(&config, "disc"), "atmark");
    }

    #[test]
    fn pippin_models_keep_isolated_flash_and_parameter_ram_files() {
        let dir = Scratch::new();
        let fixed = ClockChoice::Fixed(CivilTime::Y2000);
        let cases = [
            (Model::Atmark, 5, "none", 0x11_u8, 0xa1_u8),
            (Model::AtWorld, 5, "none", 0x22_u8, 0xb2_u8),
            (Model::Kmp2000, 7, "2mib", 0x33_u8, 0xc3_u8),
        ];
        for (chosen, ram_mib, exp_key, flash_fill, pram_fill) in cases {
            let mut console = Console::open_rom(
                chosen,
                CATALOG[2],
                vec![0; ROM_BYTES].into(),
                chosen.default_expansion_mib(),
                DiscSet::default(),
                fixed,
                Some(dir.0.clone().into()),
            )
            .unwrap();
            let id = chosen.id();
            assert_eq!(console.session.model(), chosen);
            assert_eq!(console.core().options().value(MODEL_KEY), Some(id));
            assert_eq!(console.core().options().value(EXPANSION_KEY), Some(exp_key));
            assert_eq!(
                console
                    .session
                    .system()
                    .machine()
                    .board()
                    .memory()
                    .ram()
                    .len(),
                ram_mib << 20
            );
            let flash = vec![flash_fill; FLASH_BYTES as usize];
            let pram = [pram_fill; PARAMETER_BYTES as usize];
            console.session.saves().confirm(FLASH, &flash);
            console.session.saves().confirm(PARAMETER_RAM, &pram);
            close(console);
            assert_eq!(
                fs::read(dir.0.join(format!("pippin-flash-{id}.sav"))).unwrap(),
                flash
            );
            assert_eq!(
                fs::read(dir.0.join(format!("pippin-parameter-ram-{id}.sav"))).unwrap(),
                pram
            );
        }
        for (chosen, _, _, flash_fill, pram_fill) in cases {
            let reopened = Console::open_rom(
                chosen,
                CATALOG[2],
                vec![0; ROM_BYTES].into(),
                chosen.default_expansion_mib(),
                DiscSet::default(),
                fixed,
                Some(dir.0.clone().into()),
            )
            .unwrap();
            let system = reopened.session.system();
            assert_eq!(
                system.pippin_flash().bytes(),
                vec![flash_fill; FLASH_BYTES as usize]
            );
            assert_eq!(
                system.pippin_kept().parameters,
                [pram_fill; PARAMETER_BYTES as usize]
            );
            close(reopened);
        }
    }

    #[test]
    fn pippin_invalid_model_stops_before_firmware_and_saves() {
        let dir = Scratch::new();
        let saves = dir.0.join("saves");
        let mut config = Config::default();
        config.options.insert(MODEL_KEY.into(), "kmp3000".into());
        let profile = top_content::Profile::from_key("apple.pippin").unwrap();
        let request = StartRequest {
            config: &config,
            key: "disc",
            content: &crate::start::Content::new(profile, []),
            firmware: &dir.0,
        };
        let error = Console::open(
            &request,
            DiscSet::default(),
            HOST,
            Some(saves.clone().into()),
        )
        .err()
        .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("model"));
        assert!(!saves.exists());
    }
}
