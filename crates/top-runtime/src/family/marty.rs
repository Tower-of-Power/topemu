// SPDX-License-Identifier: MPL-2.0
//! FM Towns Marty host resources (ADR-0055, ADR-0069, ADR-0070).
//!
//! A console keeps two memories across titles. The settings file has the
//! clock beside it. Only this runtime reads host time and opens save files.
//! The caller supplies the firmware and the disk for the fixed drive.

use std::{io, num::NonZeroU64};

use top_core::marty::{
    BACKUP_RAM_SIZE, Battery, Buttons, Disk, FillProfile, KeptClock, Launch, PowerOn, Roms,
    SERIAL_ROM_SIZE, SETTINGS_RAM_SIZE, Start, Unit,
};
use top_host_api::{
    CoreSession, DevicePath, FrameRef, PortSet, SaveDecl, SaveId, StateError, Time,
    clock::{
        CivilTime, ClockBase, ClockChoice, ClockDecl, ClockKind, ClockOrigin, ClockReading,
        ClockSource, ClockValue, full_year, resolve,
    },
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::{
    FrameDigests, MartySession,
    marty::{
        BACKUP, EMPTY, MOUSE, MOUSE_CONTROLS, PAD, PAD_CONTROLS, SETTINGS, SIX_BUTTON, SIX_CONTROLS,
    },
    save_set::{DetachReason, SaveSet},
};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::{
    RuntimeSession,
    config::Config,
    save_media::{Attached, FileSize, SaveFolder, SaveStore, utc},
    save_names::{Holder, SaveFiles, save_files},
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

const CONSOLE: &str = "console";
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
];

impl FamilyRuntime for Marty {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }

    fn console(&self, _config: &Config, _key: &str) -> &'static str {
        CONSOLE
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

fn names(id: SaveId) -> io::Result<SaveFiles> {
    save_files(
        "marty",
        SAVES,
        usize::from(id.decl),
        Holder::Console(CONSOLE),
    )
    .map_err(|why| io::Error::other(format!("Marty save name: {why:?}")))
}

fn attach(files: &mut Option<SaveStore>, id: SaveId, size: u32) -> io::Result<Attached> {
    match files {
        None => Ok(Attached::default()),
        Some(store) => store.attach(id, &names(id)?, FileSize::Exactly(u64::from(size))),
    }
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
    /// Switch on with the firmware parts of a console, its serial ROM and an
    /// optional mounted floppy. A missing folder gives a fresh console.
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
        let leave_unfit = folder.as_ref().is_some_and(|folder| folder.leave_unfit);
        let mut files = folder.map(SaveStore::open).transpose()?;
        let mut settings = attach(&mut files, SETTINGS, SETTINGS_RAM_SIZE)?;
        let backup = attach(&mut files, BACKUP, BACKUP_RAM_SIZE)?;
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
        let launch = Launch {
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
        };
        let mut session =
            MartySession::boot(launch, origin.source, NonZeroU64::MIN, SaveSet::new())
                .map_err(|error| io::Error::other(format!("Marty power-on: {error:?}")))?;
        for (id, detached) in [(SETTINGS, settings.detached), (BACKUP, backup.detached)] {
            if let Some(why) = detached {
                session.saves().detach(id, why);
            }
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

#[cfg(test)]
#[path = "marty/tests.rs"]
mod tests;
