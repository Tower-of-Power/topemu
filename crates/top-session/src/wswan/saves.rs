// SPDX-License-Identifier: MPL-2.0
//! Console and cartridge media (ADR-0070) and the clock beside the cartridge
//! (ADR-0069). A save offer sees the last confirmed cut, even while the
//! machine is predicting the next frame.

use alloc::{vec, vec::Vec};

use top_core::wswan::{Machine, RTC_HZ, S3511a, default_owner, new_clock};
use top_host_api::{
    DevicePath, SaveDecl, SaveId, Time,
    clock::{ClockBase, ClockChoice, ClockOrigin, ClockReading, ClockSource, ClockValue, resolve},
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_state::{Pod, Put};

use super::{BootError, Model, WswanSession};
use crate::save_set::{Lineage, SaveSet};

pub const EEPROM: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};
pub const CARTRIDGE: SaveId = SaveId { decl: 1, ..EEPROM };

pub const SAVES: &[SaveDecl] = &[
    SaveDecl {
        key: "eeprom",
        label: "Console EEPROM",
        owner: SaveOwner::Console,
        size: SaveSize::ByContent { most: 2048 },
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "eep",
        first: FirstImage::Generated,
    },
    SaveDecl {
        key: "cartridge",
        label: "Cartridge memory",
        owner: SaveOwner::Content { role: "cartridge" },
        size: SaveSize::ByContent { most: 512 * 1024 },
        form: SaveForm::Raw,
        clock: ClockPart::Beside,
        extension: "sav",
        first: FirstImage::Fill(0),
    },
];

/// The console before the boot ROM remembers the first cartridge.
#[must_use]
pub fn first_image(model: Model) -> Vec<u8> {
    let mut image = vec![0; model.internal_eeprom_bytes() as usize];
    default_owner(model, &mut image);
    image
}

/// The raw images of one start. A missing image uses the hardware default.
#[derive(Clone, Copy, Default)]
pub struct Images<'a> {
    pub eeprom: Option<&'a [u8]>,
    pub cartridge: Option<&'a [u8]>,
    pub clock: Option<&'a [u8]>,
}

// WSR1: the canonical S-3511A image with chip select down (WSRT v2),
// followed by the optional eight-byte big-endian stamp. No mapper transfer
// resumes after power off. A state file, in contrast, keeps the transfer.
const MAGIC: &[u8; 4] = b"WSR1";

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn disconnected(mut chip: S3511a) -> S3511a {
    chip.set_pins(false, true, true);
    chip
}

fn read(bytes: &[u8]) -> Option<(S3511a, Option<u64>)> {
    let mut input = bytes.strip_prefix(MAGIC)?;
    let mut chip = new_clock();
    chip.get(&mut input).ok()?;
    if !chip.valid()
        || chip.ticks_per_second() != u64::from(RTC_HZ.get())
        || disconnected(chip) != chip
    {
        return None;
    }
    let stamp = if input.is_empty() {
        None
    } else {
        Some(u64::from_be_bytes(input.try_into().ok()?))
    };
    Some((chip, stamp))
}

#[derive(Clone, Copy)]
struct Confirmed {
    chip: S3511a,
    cut: Time,
    base: Option<ClockBase>,
}

impl Confirmed {
    fn follow(&mut self, utc: u64) {
        let writes = self.chip.date_writes();
        self.base
            .get_or_insert_with(|| ClockBase::new(utc, self.cut, writes))
            .follow(utc, self.cut, writes);
    }

    fn encode(&mut self, utc: u64) -> Vec<u8> {
        self.follow(utc);
        let mut bytes = Bytes(MAGIC.to_vec());
        self.chip.put(&mut bytes);
        if let Some(base) = self.base {
            base.stamp(utc, self.cut, WswanSession::ticks_per_second())
                .put(&mut bytes);
        }
        bytes.0
    }
}

pub(super) struct Clock {
    origin: ClockOrigin,
    confirmed: Confirmed,
    // Any pending write from before a foreign load still belongs to the
    // old timeline. Keep its clock until the player keeps the new saves.
    before_load: Option<Confirmed>,
}

impl Clock {
    pub(super) fn start(
        choice: ClockChoice,
        bytes: Option<&[u8]>,
        chip: &mut S3511a,
    ) -> Result<Self, BootError> {
        let role = CARTRIDGE.role(SAVES);
        let saved = bytes.map(|b| read(b).ok_or(BootError::Clock)).transpose()?;
        let kept = saved.map(|(_, stamp)| (role.as_str(), stamp));
        let (start, notices) = resolve(choice, kept.as_slice()).map_err(|_| BootError::Clock)?;
        let origin = ClockOrigin::of(&start, &notices, &role);
        if let Some((saved, _)) = saved {
            *chip = saved;
        }
        if let (ClockSource::Host, Some(away)) = (origin.source, origin.away) {
            chip.advance_seconds(away);
        } else {
            chip.set_date(start.now);
            chip.clear_phase();
        }
        if saved.is_none() {
            // A date supplied by the session represents a running battery,
            // with neither the POWER latch nor the calibration output set.
            let mut seed = chip.seed();
            seed.status = 0;
            *chip = S3511a::from_seed(RTC_HZ, seed).ok_or(BootError::Clock)?;
        }
        let cut = Time::ngp(0);
        let base = match choice {
            ClockChoice::Host(host) => Some(ClockBase::new(host.utc, cut, chip.date_writes())),
            _ => None,
        };
        Ok(Self {
            origin,
            confirmed: Confirmed {
                chip: disconnected(*chip),
                cut,
                base,
            },
            before_load: None,
        })
    }

    fn writes(&self) -> bool {
        self.origin.source != ClockSource::Fixed
    }

    pub(super) const fn source(&self) -> &'static str {
        match self.origin.source {
            ClockSource::Host => "host",
            ClockSource::Fixed => "fixed",
            ClockSource::Entered => "entered",
        }
    }

    fn confirm(&mut self, chip: S3511a, cut: Time, saves: &mut SaveSet) {
        let last = self.confirmed.chip;
        if self.writes()
            && (last.date_writes() != chip.date_writes()
                || last.status() != chip.status()
                || last.int_register() != chip.int_register())
        {
            saves.touch(CARTRIDGE);
        }
        self.confirmed.chip = disconnected(chip);
        self.confirmed.cut = cut;
    }
}

fn cartridge(machine: &Machine) -> Option<&[u8]> {
    let cart = &machine.board.cartridge;
    let bytes = cart.battery();
    (!bytes.is_empty() || cart.rtc.clock.is_some()).then_some(bytes)
}

impl WswanSession {
    #[must_use]
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
    }

    #[must_use]
    pub fn console_eeprom(&self) -> &[u8] {
        self.system.machine().board.eeprom.memory.bytes()
    }

    #[must_use]
    pub fn cartridge_save(&self) -> &[u8] {
        self.system.machine().board.cartridge.battery()
    }

    pub(super) fn confirm(&mut self) {
        let machine = self.system.machine();
        self.saves
            .confirm(EEPROM, machine.board.eeprom.memory.bytes());
        if let Some(bytes) = cartridge(machine) {
            self.saves.confirm(CARTRIDGE, bytes);
        }
        if let (Some(clock), Some(chip)) = (&mut self.clock, machine.board.cartridge.rtc.clock) {
            clock.confirm(chip, self.system.cut(), &mut self.saves);
        }
    }

    pub(super) fn restored(&mut self, lineage: Lineage) {
        if lineage == Lineage::Retained {
            return;
        }
        let machine = self.system.machine();
        self.saves
            .restored(EEPROM, machine.board.eeprom.memory.bytes(), lineage);
        let Some(bytes) = cartridge(machine) else {
            return;
        };
        let mut changed = false;
        if let (Some(clock), Some(chip)) = (&mut self.clock, machine.board.cartridge.rtc.clock) {
            changed = clock.writes() && clock.confirmed.chip != disconnected(chip);
            clock.before_load.get_or_insert(clock.confirmed);
            clock.confirmed = Confirmed {
                chip: disconnected(chip),
                cut: self.system.cut(),
                base: None,
            };
        }
        self.saves
            .restored_with_clock(CARTRIDGE, bytes, lineage, changed);
        if self.saves.detached(CARTRIDGE).is_none()
            && let Some(clock) = &mut self.clock
        {
            clock.before_load = None;
        }
    }

    pub(super) fn adjusted(&mut self, set: bool) {
        if let Some(clock) = &mut self.clock {
            if set {
                clock.confirmed.base = None;
            }
            if clock.writes() {
                self.saves.touch(CARTRIDGE);
            }
        }
        self.confirm();
    }

    /// The runtime supplies the host instant at a confirmed cut (ADR-0069 K3).
    pub fn follow_clock(&mut self, utc: u64) {
        if let Some(clock) = &mut self.clock {
            clock.confirmed.follow(utc);
            if self.saves.detached(CARTRIDGE).is_none() {
                clock.before_load = None;
            }
        }
    }

    /// A fixed date never replaces the player's clock.
    #[must_use]
    pub fn save_clock(&mut self, utc: u64) -> Option<Vec<u8>> {
        let clock = self.clock.as_mut().filter(|clock| clock.writes())?;
        let image = if self.saves.detached(CARTRIDGE).is_some() {
            clock.before_load.as_mut()?
        } else {
            clock.before_load = None;
            &mut clock.confirmed
        };
        Some(image.encode(utc))
    }

    #[must_use]
    pub fn clock_reading(&self) -> Option<ClockReading> {
        let chip = self.system.machine().board.cartridge.rtc.clock?;
        let date = chip.seed();
        Some(ClockReading {
            path: DevicePath::CONSOLE,
            origin: Some(self.clock.as_ref()?.origin),
            value: ClockValue::date(
                2000 + u16::from(date.year),
                date.month,
                date.day,
                [date.hour, date.minute, date.second],
            ),
        })
    }
}
