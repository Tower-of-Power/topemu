// SPDX-License-Identifier: MPL-2.0
//! FM Towns Marty host resources (ADR-0055, ADR-0069, ADR-0070).
//!
//! A console keeps two memories across titles. The settings file has the
//! clock beside it. Only this runtime reads host time and opens save files.
//! [`Console::open_firmware`] identifies a supplied set for the selected board.
//! [`Console::open`] fits the standard 2 MiB. [`Console::open_with_options`]
//! takes the title's model and memory choices before the console's.
//! Floppy differences follow the SHA-256 of one image across titles and
//! containers (ADR-0066 F2, F5 and ADR-0070 W1–W4).

use std::{io, num::NonZeroU64};

use top_content::floppy;
use top_core::marty::{
    BACKUP_RAM_SIZE, Battery, Buttons, CdSpeed, CpuClock, Disk, Enhancements, FillProfile,
    KeptClock, Launch, Model, PowerOn, RamSize, Roms, SERIAL_ROM_SIZE, SETTINGS_RAM_SIZE, Start,
    Unit,
};
use top_host_api::{
    CoreSession, DebugError, DevicePath, FrameRef, PortSet, SaveDecl, SaveId, StateError, Time,
    clock::{
        CivilTime, ClockBase, ClockChoice, ClockDecl, ClockKind, ClockOrigin, ClockReading,
        ClockSource, ClockValue, full_year, resolve,
    },
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::{
    FrameDigests, IntegrityClaim, MartySession, VerifyGate,
    marty::{
        BACKUP, EMPTY, FLOPPY, MODELS, MOUSE, MOUSE_CONTROLS, PAD, PAD_CONTROLS, RAM_SIZES,
        SETTINGS, SIX_BUTTON, SIX_CONTROLS,
    },
    save_set::{DetachReason, SaveSet},
};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::{
    RuntimeSession,
    attachment::image_medium,
    config::Config,
    save_media::{Attached, FileSize, SaveFolder, SaveStore, utc},
    save_names::{Holder, SaveFiles, save_files},
    start::StartRequest,
};

// FamilyRuntime::options also publishes desktop settings. DESK1 owns that entry.
pub use top_session::marty::{
    CD_SPEED_KEY, CPU_CLOCK_KEY, MODEL_KEY, RAM_KEY, SPRITE_LIMIT_OFF_KEY, option_schema,
};

pub static RUNTIME: &dyn FamilyRuntime = &Marty;

struct Marty;

const DEVICES: &[DeviceDecl] = &[
    DeviceDecl {
        id: PAD,
        label: "Marty pad",
        controls: Some(&PAD_CONTROLS),
        keys: None,
    },
    DeviceDecl {
        id: SIX_BUTTON,
        label: "Six-button pad",
        controls: Some(&SIX_CONTROLS),
        keys: None,
    },
    DeviceDecl {
        id: MOUSE,
        label: "Mouse",
        controls: Some(&MOUSE_CONTROLS),
        keys: None,
    },
    DeviceDecl {
        id: EMPTY,
        label: "Empty",
        controls: None,
        keys: None,
    },
];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Pad port 1",
        devices: DEVICES,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Pad port 2",
        devices: DEVICES,
    },
];

const ROLE: &str = "settings";
const SAVES: &[SaveDecl] = &[
    SaveDecl {
        key: ROLE,
        label: "Settings RAM",
        owner: SaveOwner::Console,
        size: SaveSize::Fixed(SETTINGS_RAM_SIZE),
        form: SaveForm::Raw,
        clock: ClockPart::Beside,
        extension: "sav",
        first: FirstImage::Fill(0),
    },
    SaveDecl {
        key: "backup",
        label: "Backup RAM",
        owner: SaveOwner::Console,
        size: SaveSize::Fixed(BACKUP_RAM_SIZE),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "sav",
        first: FirstImage::Fill(0),
    },
    SaveDecl {
        key: floppy::ROLE,
        label: "Floppy disk",
        owner: SaveOwner::Content { role: floppy::ROLE },
        size: SaveSize::UpTo(Disk::MAX_PATCH),
        form: SaveForm::Family,
        clock: ClockPart::None,
        extension: "sav",
        first: FirstImage::Generated,
    },
];

impl FamilyRuntime for Marty {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }

    fn console(&self, config: &Config, key: &str) -> &'static str {
        model(config, key).unwrap_or_default().id()
    }

    fn clocks(&self) -> &'static [ClockDecl] {
        &[ClockDecl {
            path: DevicePath::CONSOLE,
            role: ROLE,
            kind: ClockKind::Date {
                fixed: CivilTime::Y2000,
            },
        }]
    }
}

fn model(config: &Config, key: &str) -> io::Result<Model> {
    let selected = config
        .game_options
        .get(key)
        .and_then(|game| game.get(MODEL_KEY))
        .or_else(|| config.options.get(MODEL_KEY));
    let Some(name) = selected else {
        return Ok(Model::default());
    };
    MODELS
        .into_iter()
        .find(|model| model.id() == name.as_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Unknown Marty model"))
}

fn names(model: Model, id: SaveId) -> io::Result<SaveFiles> {
    save_files(
        "marty",
        SAVES,
        usize::from(id.decl),
        Holder::Console(model.id()),
    )
    .map_err(|why| io::Error::other(format!("Marty save name: {why:?}")))
}

fn attach(
    files: &mut Option<SaveStore>,
    model: Model,
    id: SaveId,
    size: u32,
) -> io::Result<Attached> {
    match files {
        None => Ok(Attached::default()),
        Some(store) => store.attach(id, &names(model, id)?, FileSize::Exactly(u64::from(size))),
    }
}

fn floppy_files(digest: [u8; 32]) -> io::Result<SaveFiles> {
    save_files(
        "marty",
        SAVES,
        usize::from(FLOPPY.decl),
        Holder::Content(digest),
    )
    .map_err(|why| io::Error::other(format!("Marty floppy save name: {why:?}")))
}

/// Open the disk before power-on. A caller can supply a disk with writes of
/// its own. Never silently replace those with a conflicting file.
fn mount_floppy(
    files: Option<&mut SaveStore>,
    disk: Option<&mut Disk>,
    leave_unfit: bool,
) -> io::Result<(Option<DetachReason>, bool)> {
    let (Some(store), Some(disk)) = (files, disk) else {
        return Ok((None, false));
    };
    let Some(image) = disk.image() else {
        return Ok((None, false));
    };
    let base = image_medium(floppy::ROLE, image.bytes());
    let found = store.attach_switched_overlay(
        FLOPPY,
        &floppy_files(base.digest)?,
        "marty",
        &base,
        Disk::MAX_PATCH,
    )?;
    let Some(bytes) = found.memory else {
        return Ok((found.detached, disk.protected() || disk.has_writes()));
    };
    // Validate before reporting a conflict. An unfit body must follow the
    // same leave-in-place policy as an unfit envelope. Import is atomic.
    let supplied = disk.has_writes().then(|| disk.overlay());
    if disk.load_overlay(&bytes).is_err() {
        if leave_unfit {
            return Ok((Some(DetachReason::Unfit), false));
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid Marty floppy tracks",
        ));
    }
    if supplied.is_some_and(|prior| prior[1..] != bytes[1..]) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Supplied floppy writes conflict with the save file",
        ));
    }
    Ok((found.detached, bytes[0] != u8::from(disk.protected())))
}

fn memory<const N: usize>(bytes: Option<Vec<u8>>) -> io::Result<Option<Box<[u8; N]>>> {
    bytes
        .map(|bytes| {
            bytes.into_boxed_slice().try_into().map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "Wrong Marty memory length")
            })
        })
        .transpose()
}

fn clock_start(choice: ClockChoice, kept: Option<KeptClock>) -> io::Result<(Start, ClockOrigin)> {
    let saved = kept.map(|clock| (ROLE, Some(clock.stamp)));
    let (start, notices) =
        resolve(choice, saved.as_slice()).map_err(|_| io::Error::other("Repeated clock role"))?;
    let origin = ClockOrigin::of(&start, &notices, ROLE);
    let clock = match kept {
        None => Start::Date(start.now),
        Some(clock) if start.source == ClockSource::Host => Start::Kept {
            chip: clock.chip,
            away: origin.away.unwrap_or_default(),
        },
        Some(clock) => clock.with_date(start.now),
    };
    Ok((clock, origin))
}

/// A Marty session with the files of its console, for `Runtime::spawn_with`.
pub struct Console {
    session: MartySession,
    files: Option<SaveStore>,
    origin: ClockOrigin,
    base: ClockBase,
}

impl Console {
    /// Identify files from one set, including the optional serial chip.
    /// A foreign file cannot stand in for a missing or optional part.
    ///
    /// # Errors
    /// Rejects unknown, mixed or incomplete sets before touching saves.
    /// Otherwise returns the same errors as [`Self::open_with_options`].
    pub fn open_firmware<'a>(
        start: &StartRequest<'_>,
        files: impl IntoIterator<Item = &'a [u8]>,
        floppy: Option<Disk>,
        choice: ClockChoice,
        folder: Option<SaveFolder>,
    ) -> io::Result<Self> {
        let board = model(start.config, start.key)?;
        let set = board.manifest().read(files);
        if let Some(unknown) = set.unknown().first() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Unknown firmware for {}: {unknown:?}", board.id()),
            ));
        }
        let roms = set.roms().map_err(|part| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Missing firmware for {}: {part:?}", board.id()),
            )
        })?;
        Self::open_with_options(start, roms, set.serial_rom(), floppy, choice, folder)
    }

    /// Switch on with preidentified firmware parts, their serial ROM and an
    /// optional mounted floppy. A missing folder gives a fresh console.
    /// `Disk::from(image)` restores the saved player switch. `Disk::new`
    /// explicitly sets it for this and subsequent launches.
    ///
    /// # Errors
    /// Refuses unreadable files, invalid saved data or a machine that cannot start.
    pub fn open(
        roms: Roms,
        serial_rom: [u8; SERIAL_ROM_SIZE],
        floppy: Option<Disk>,
        choice: ClockChoice,
        folder: Option<SaveFolder>,
    ) -> io::Result<Self> {
        Self::open_configured(
            RamSize::default(),
            Enhancements::STOCK,
            roms,
            serial_rom,
            floppy,
            choice,
            folder,
        )
    }

    /// As [`Self::open`], checking the selected board, main memory, and opt-in
    /// enhancements.
    ///
    /// # Errors
    /// Rejects a model mismatch or unknown option before accessing console
    /// files. Otherwise returns the same errors as [`Self::open`].
    pub fn open_with_options(
        start: &StartRequest<'_>,
        roms: Roms,
        serial_rom: [u8; SERIAL_ROM_SIZE],
        floppy: Option<Disk>,
        choice: ClockChoice,
        folder: Option<SaveFolder>,
    ) -> io::Result<Self> {
        if model(start.config, start.key)? != roms.model() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Firmware is for a different Marty model",
            ));
        }
        let key = start.option(RAM_KEY).unwrap_or(RAM_SIZES[0].0);
        let ram = RAM_SIZES
            .into_iter()
            .find_map(|(name, ram)| (key == name).then_some(ram))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Unknown Marty RAM size"))?;
        let enhancements = parse_enhancements(start)?;
        Self::open_configured(ram, enhancements, roms, serial_rom, floppy, choice, folder)
    }

    fn open_configured(
        ram: RamSize,
        enhancements: Enhancements,
        roms: Roms,
        serial_rom: [u8; SERIAL_ROM_SIZE],
        mut floppy: Option<Disk>,
        choice: ClockChoice,
        folder: Option<SaveFolder>,
    ) -> io::Result<Self> {
        let board = roms.model();
        Launch::check_devices(board, ram, floppy.as_ref())
            .map_err(|why| io::Error::new(io::ErrorKind::InvalidInput, format!("{why:?}")))?;
        let leave_unfit = folder.as_ref().is_some_and(|folder| folder.leave_unfit);
        let mut files = folder.map(SaveStore::open).transpose()?;
        let mut settings = attach(&mut files, board, SETTINGS, SETTINGS_RAM_SIZE)?;
        let backup = attach(&mut files, board, BACKUP, BACKUP_RAM_SIZE)?;
        let kept = settings.clock.as_deref().and_then(KeptClock::decode);
        if settings.clock.is_some() && kept.is_none() {
            if !leave_unfit {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Invalid Marty clock file",
                ));
            }
            settings.memory = None;
            settings.detached = Some(DetachReason::Unfit);
        }
        let (clock, origin) = clock_start(choice, kept)?;
        let (detached, changed) = mount_floppy(files.as_mut(), floppy.as_mut(), leave_unfit)?;
        let launch = Launch {
            ram,
            roms,
            serial_rom,
            battery: Battery {
                settings: memory(settings.memory)?,
                backup: memory(backup.memory)?,
            },
            clock,
            floppy,
            units: [Unit::Console(Buttons::NONE), Unit::Empty],
            power: PowerOn {
                seed: 0,
                profile: FillProfile::Zeros,
            },
            enhancements,
        };
        let mut session =
            MartySession::boot(launch, origin.source, NonZeroU64::MIN, SaveSet::new())
                .map_err(|error| io::Error::other(format!("Marty power-on: {error:?}")))?;
        for (id, detached) in [
            (SETTINGS, settings.detached),
            (BACKUP, backup.detached),
            (FLOPPY, detached),
        ] {
            if let Some(why) = detached {
                session.saves().detach(id, why);
            }
        }
        if changed {
            session.saves().touch(FLOPPY);
        }
        let now = match choice {
            ClockChoice::Host(host) => host.utc,
            ClockChoice::Entered(_) => utc(),
            ClockChoice::Fixed(_) => 0,
        };
        let base = ClockBase::new(now, session.cut(), 0);
        Ok(Self {
            session,
            files,
            origin,
            base,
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
        MartySession::ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn frame_digests(&mut self) -> Option<FrameDigests> {
        self.session.digests()
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn core_shutdown_requested(&self) -> bool {
        self.session.system().machine().power_off()
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.session.av_info().height)
    }

    fn port_two_device(&self) -> Option<u32> {
        self.session.device(1)
    }

    fn port_one_device(&self) -> Option<u32> {
        self.session.device(0)
    }

    fn saves(&mut self) -> Option<&mut SaveSet> {
        Some(self.session.saves())
    }

    fn take_save_store(&mut self) -> Option<SaveStore> {
        self.files.take()
    }

    fn verify_gate(&mut self) -> Option<&mut dyn VerifyGate> {
        Some(&mut self.session)
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            self.session.enter_integrity_claim(IntegrityClaim::Hardcore)
        } else {
            self.session.leave_integrity_claim();
            Ok(())
        }
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.session.integrity_mode(), false)
    }

    fn finish_field(&mut self) {
        if self.origin.source != ClockSource::Fixed {
            let clock = self.session.confirmed_clock();
            self.base.follow(utc(), clock.cut, clock.revision);
        }
    }

    fn save_clock(&mut self, id: SaveId, utc: u64) -> Option<Vec<u8>> {
        if id != SETTINGS || self.origin.source == ClockSource::Fixed {
            return None;
        }
        let clock = self.session.confirmed_clock();
        self.base.follow(utc, clock.cut, clock.revision);
        let stamp = self.base.stamp(utc, clock.cut, self.ticks_per_second());
        Some(
            KeptClock {
                chip: clock.chip,
                stamp,
            }
            .encode()
            .to_vec(),
        )
    }

    fn clock_readings(&self) -> Vec<ClockReading> {
        let t = self.session.system().machine().clock().time();
        vec![ClockReading {
            path: DevicePath::CONSOLE,
            origin: Some(self.origin),
            value: ClockValue::date(
                full_year(t.year),
                t.month,
                t.day,
                [t.hour, t.minute, t.second],
            ),
        }]
    }
}

fn parse_enhancements(start: &StartRequest<'_>) -> io::Result<Enhancements> {
    let sprite_limit_off = match start.option(SPRITE_LIMIT_OFF_KEY).unwrap_or("off") {
        "off" => false,
        "on" => true,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Unknown Marty sprite limit setting",
            ));
        }
    };
    let cd_speed = match start.option(CD_SPEED_KEY) {
        None => CdSpeed::X1,
        Some(key) => CdSpeed::from_key(key)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Unknown Marty CD speed"))?,
    };
    let cpu_clock = match start.option(CPU_CLOCK_KEY) {
        None => CpuClock::X1,
        Some(key) => CpuClock::from_key(key).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Unknown Marty processor clock")
        })?,
    };
    Ok(Enhancements {
        sprite_limit_off,
        cd_speed,
        cpu_clock,
    })
}

#[cfg(test)]
#[path = "marty/tests.rs"]
mod tests;
