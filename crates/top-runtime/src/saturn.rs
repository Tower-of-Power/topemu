// SPDX-License-Identifier: MPL-2.0
//! Saturn no-disc console for a host supplying its model and boot ROM.
//! The SMPC area selects one pair of files, shared by every title and
//! licensed model in that area (ADR-0070 §3.1). No desktop start yet.
//!
//! The .sav file is exactly the 32 KiB of odd-address bytes. The .rtc
//! file is SAT1, the clock-set flag (0 or 1), seven SMPC date bytes,
//! four SETSMEM bytes and an optional big-endian u64 stamp (ADR-0069 K6).
//! Only the session's confirmed snapshots cross the write boundary.

use std::{io, num::NonZeroU64};

use top_core::saturn::{Area, BACKUP_RAM_BYTES, Battery, Launch, Model, Profile, Saturn, Start};
use top_host_api::{
    CoreSession, DevicePath, PortSet, SaveDecl, SaveId, StateContext, StateError, StateSource,
    Time,
    clock::{
        CivilTime, ClockChoice, ClockDecl, ClockKind, ClockOrigin, ClockReading, ClockSource,
        ClockValue, resolve,
    },
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::{
    GuardError, guarded_load,
    saturn::{BACKUP, SaturnSession},
    save_set::{DetachReason, SaveSet},
};

use crate::{
    RuntimeSession,
    save_media::{Attached, FileSize, SaveFolder, SaveStore, utc},
    save_names::{Holder, SaveFiles, save_files},
};

pub const SAVES: &[SaveDecl] = &[SaveDecl {
    key: "backup",
    label: "Internal backup RAM",
    owner: SaveOwner::Console,
    size: SaveSize::Fixed(BACKUP_RAM_BYTES),
    form: SaveForm::Raw,
    clock: ClockPart::Beside,
    extension: "sav",
    first: FirstImage::Generated,
}];

pub const CLOCKS: &[ClockDecl] = &[ClockDecl {
    path: DevicePath::CONSOLE,
    role: SAVES[0].key,
    kind: ClockKind::Date {
        fixed: CivilTime::Y2000,
    },
}];

fn names(area: Area) -> io::Result<SaveFiles> {
    let console = match area {
        Area::Japan => "jp",
        Area::AsiaNtsc => "asia-ntsc",
        Area::NorthAmerica => "us",
        Area::CentralSouthAmericaNtsc => "latin-ntsc",
        Area::Korea => "kr",
        Area::AsiaPal => "asia-pal",
        Area::EuropePal => "eu-pal",
        Area::CentralSouthAmericaPal => "latin-pal",
    };
    save_files(
        "saturn",
        SAVES,
        usize::from(BACKUP.decl),
        Holder::Console(console),
    )
    .map_err(|why| io::Error::other(format!("Saturn save name: {why:?}")))
}

const MAGIC: &[u8; 4] = b"SAT1";

fn encode((battery, stamp): (Battery, u64)) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.push(u8::from(battery.clock_set));
    bytes.extend(battery.clock);
    bytes.extend(battery.memory);
    bytes.extend(stamp.to_be_bytes());
    bytes
}

fn decode(bytes: &[u8]) -> Option<(Battery, Option<u64>)> {
    let (body, stamp) = bytes.strip_prefix(MAGIC)?.split_at_checked(12)?;
    let battery = Battery {
        clock_set: match body[0] {
            0 => false,
            1 => true,
            _ => return None,
        },
        clock: body[1..8].try_into().ok()?,
        memory: body[8..].try_into().ok()?,
    };
    let stamp = if stamp.is_empty() {
        None
    } else {
        Some(u64::from_be_bytes(stamp.try_into().ok()?))
    };
    battery.valid().then_some((battery, stamp))
}

/// An open console and the save files that the driver takes at start.
pub struct Console {
    session: SaturnSession,
    files: Option<SaveStore>,
    origin: ClockOrigin,
}

impl Console {
    /// Switch on with verified firmware and an optional folder of console saves.
    ///
    /// # Errors
    /// Refuses unsuitable firmware, unreadable or malformed saves and invalid
    /// machine parameters. A folder may request a detached start on unfit data.
    pub fn open(
        model: Model,
        boot_rom: Option<&[u8]>,
        choice: ClockChoice,
        folder: Option<SaveFolder>,
    ) -> io::Result<Self> {
        let firmware = model
            .firmware()
            .verify(boot_rom)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        Self::start(model.profile(), firmware, choice, folder)
    }

    fn start(
        profile: Profile,
        boot_rom: &[u8],
        choice: ClockChoice,
        folder: Option<SaveFolder>,
    ) -> io::Result<Self> {
        let leave_unfit = folder.as_ref().is_some_and(|folder| folder.leave_unfit);
        let mut files = folder.map(SaveStore::open).transpose()?;
        let mut found = match &mut files {
            None => Attached::default(),
            Some(store) => store.attach(
                BACKUP,
                &names(profile.area)?,
                FileSize::Exactly(u64::from(BACKUP_RAM_BYTES)),
            )?,
        };
        let saved = found.clock.as_deref().and_then(decode);
        if found.clock.is_some() && saved.is_none() {
            if !leave_unfit {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Invalid Saturn SMPC battery file",
                ));
            }
            found.memory = None;
            found.detached = Some(DetachReason::Unfit);
        }

        let role = BACKUP.role(SAVES);
        let kept = saved.map(|(_, stamp)| (role.as_str(), stamp));
        let (start, notices) = resolve(choice, kept.as_slice())
            .map_err(|_| io::Error::other("Repeated clock role"))?;
        let origin = ClockOrigin::of(&start, &notices, &role);
        let launch = Launch {
            profile,
            boot_rom,
            start: Start {
                now: start.now,
                away: origin.away.filter(|_| origin.source == ClockSource::Host),
                kept: saved.map(|(battery, _)| battery),
            },
            backup: found.memory.as_deref(),
        };
        let system = Saturn::power_on(launch, NonZeroU64::MIN).map_err(io::Error::other)?;
        let mut session = SaturnSession::from_system(system, origin.source, SaveSet::new());
        if let Some(reason) = found.detached {
            session.saves().detach(BACKUP, reason);
        }
        match choice {
            ClockChoice::Host(host) => session.follow_clock(host.utc),
            ClockChoice::Entered(_) => session.follow_clock(utc()),
            ClockChoice::Fixed(_) => {}
        }
        Ok(Self {
            session,
            files,
            origin,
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
        self.session.ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn port_one_device(&self) -> Option<u32> {
        self.session.device(0)
    }

    fn port_two_device(&self) -> Option<u32> {
        self.session.device(1)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), GuardError> {
        guarded_load(
            &mut self.session,
            StateContext::File,
            StateSource::Bytes(bytes),
        )?;
        self.finish_field();
        Ok(())
    }

    fn saves(&mut self) -> Option<&mut SaveSet> {
        Some(self.session.saves())
    }

    fn take_save_store(&mut self) -> Option<SaveStore> {
        self.files.take()
    }

    fn finish_field(&mut self) {
        if self.origin.source != ClockSource::Fixed {
            self.session.follow_clock(utc());
        }
    }

    fn save_clock(&mut self, id: SaveId, utc: u64) -> Option<Vec<u8>> {
        if id != BACKUP {
            return None;
        }
        self.session.save_clock(utc).map(encode)
    }

    fn save_clock_revision(
        &mut self,
        id: SaveId,
        revision: u64,
        sidecar: &[u8],
        utc: u64,
    ) -> Option<Vec<u8>> {
        if id != BACKUP {
            return None;
        }
        self.session
            .save_clock_revision(revision, sidecar, utc)
            .map(encode)
    }

    fn save_kept(&mut self, id: SaveId, revision: u64) {
        if id == BACKUP {
            self.session.save_kept(revision);
        }
    }

    fn clock_readings(&self) -> Vec<ClockReading> {
        let [century, year, mixed, day, hour, minute, second] = self.session.battery().clock;
        let bcd = |byte: u8| (byte >> 4) * 10 + (byte & 15);
        vec![ClockReading {
            path: DevicePath::CONSOLE,
            origin: Some(self.origin),
            value: ClockValue::date(
                u16::from(bcd(century)) * 100 + u16::from(bcd(year)),
                mixed & 15,
                bcd(day),
                [bcd(hour), bcd(minute), bcd(second)],
            ),
        }]
    }
}

#[cfg(test)]
mod tests;
