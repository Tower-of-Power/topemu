// SPDX-License-Identifier: MPL-2.0
//! The clock of a cartridge: where it starts and what its save holds
//! (ADR-0069 §3 and §5).
//!
//! 1. A saved clock takes the registers of the file. With the host's time it
//!    goes on by the seconds it was away. With a fixed or an entered date it
//!    keeps its value, except TAMA5: only that chip has a date to set.
//! 2. A cartridge without a saved clock starts as shipped. A game sets it.
//! 3. The clock stands behind the memory in the same file, with the stamp of
//!    [`ClockBase`]. A session with a fixed date leaves that part as the file
//!    had it. It keeps all registers of the clock chip there, so what a game
//!    writes to the alarm or the free cells of `HuC3` or TAMA5 is not saved
//!    either.
//! 4. A clock that only ticks makes no write. It goes into the file with the
//!    next one, and at the end of the session.

use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    System,
    gb::{
        CartError, DurableImport, DurableSnapshot, Gb, GbCart, GbExt,
        cart::{CartInspect as _, CartRtcInspect, RtcWarning},
    },
    snes::{Snes, SnesDebugExt},
};
use top_host_api::{
    DevicePath, Time,
    clock::{
        CivilTime, ClockBase, ClockChoice, ClockNotice, ClockOrigin, ClockReading, ClockSource,
        ClockStart, ClockValue, full_year, resolve,
    },
};

/// The role of the clock in the start record (ADR-0070 M1).
const CLOCK_ROLE: &str = "cartridge";

/// A machine that stands at its first cut with a Game Boy cartridge.
pub trait CartSeat {
    fn cart(&self) -> Option<&GbCart>;
    /// # Errors
    /// Refuses a later cut and a damaged save.
    fn import(&mut self, file: &[u8]) -> Result<DurableImport, CartError>;
    /// # Errors
    /// Refuses a later cut and a cartridge without a clock.
    fn advance(&mut self, seconds: u64) -> Result<(), CartError>;
    /// # Errors
    /// Refuses a later cut.
    fn set_date(&mut self, date: CivilTime) -> Result<(), CartError>;
    fn confirm(&mut self, generation: u64) -> bool;
}

impl CartSeat for System<Gb> {
    fn cart(&self) -> Option<&GbCart> {
        Some(self.gb_cart())
    }
    fn import(&mut self, file: &[u8]) -> Result<DurableImport, CartError> {
        self.gb_import_durable(file)
    }
    fn advance(&mut self, seconds: u64) -> Result<(), CartError> {
        self.gb_advance_rtc_offline(seconds)
    }
    fn set_date(&mut self, date: CivilTime) -> Result<(), CartError> {
        self.gb_set_rtc_date(date)
    }
    fn confirm(&mut self, generation: u64) -> bool {
        self.gb_confirm_saved(generation)
    }
}

impl CartSeat for System<Snes> {
    fn cart(&self) -> Option<&GbCart> {
        self.snes_sgb_cart()
    }
    fn import(&mut self, file: &[u8]) -> Result<DurableImport, CartError> {
        self.snes_sgb_import_durable(file)
    }
    fn advance(&mut self, seconds: u64) -> Result<(), CartError> {
        self.snes_sgb_advance_rtc_offline(seconds)
    }
    fn set_date(&mut self, date: CivilTime) -> Result<(), CartError> {
        self.snes_sgb_set_rtc_date(date)
    }
    fn confirm(&mut self, generation: u64) -> bool {
        self.snes_sgb_confirm_saved(generation)
    }
}

/// How the clock of one cartridge started, and what goes into its save.
#[derive(Clone, Debug, Default)]
pub struct CartClock {
    start: Option<ClockStart>,
    notice: Option<ClockNotice>,
    /// A fixed date: the clock part of the file as it was.
    kept: Option<Box<[u8]>>,
    base: Option<ClockBase>,
    /// The host's time, as last told.
    utc: Option<u64>,
    /// Whether [`Self::open`] or [`Self::reopen`] read the save, and what it
    /// read. A linked session has no other record of the save it started with.
    opened: bool,
    save: Option<Box<[u8]>>,
}

/// What one cartridge of a linked session started with.
#[derive(Clone, Copy, Debug)]
pub struct CartStart<'a> {
    pub save: Option<&'a [u8]>,
    pub clock: Option<&'a ClockStart>,
}

impl CartClock {
    /// Import the save of a cartridge and start its clock. `file` is the whole
    /// save, or `None` for a new cartridge.
    ///
    /// # Errors
    /// Refuses a machine that has run, and a damaged save.
    pub fn open(
        seat: &mut impl CartSeat,
        file: Option<&[u8]>,
        choice: ClockChoice,
    ) -> Result<(Option<DurableImport>, Self), CartError> {
        let mut import = file.map(|file| seat.import(file)).transpose()?;
        let clock = Self::start(seat, file, import.as_mut(), choice)?;
        Ok((import, clock.with_save(file)))
    }

    /// Import a save and start the clock from the record of a movie. The
    /// host's time is not read.
    ///
    /// # Errors
    /// Refuses a machine that has run, a damaged save, and a clock that
    /// rejects the start.
    pub fn reopen(
        seat: &mut impl CartSeat,
        file: Option<&[u8]>,
        start: Option<ClockStart>,
    ) -> Result<Self, CartError> {
        file.map(|file| seat.import(file)).transpose()?;
        let clock = start.map(|start| Self::from_record(seat, start));
        Ok(clock.transpose()?.unwrap_or_default().with_save(file))
    }

    fn with_save(self, file: Option<&[u8]>) -> Self {
        Self {
            opened: true,
            save: file.map(Into::into),
            ..self
        }
    }

    /// What `cart` started with. `None` if nobody knows: its save or its clock
    /// did not come through this type.
    #[must_use]
    pub fn cart_start(&self, cart: &GbCart) -> Option<CartStart<'_>> {
        let config = cart.config();
        let known = (self.opened || !config.battery)
            && (self.start.is_some() || !config.mapper.has_rtc_clock());
        known.then_some(CartStart {
            save: self.save.as_deref(),
            clock: self.start.as_ref(),
        })
    }

    /// Start the clock of a cartridge whose save was imported.
    pub(crate) fn start(
        seat: &mut impl CartSeat,
        file: Option<&[u8]>,
        import: Option<&mut DurableImport>,
        choice: ClockChoice,
    ) -> Result<Self, CartError> {
        let config = seat.cart().ok_or(CartError::InvalidImportCut)?.config();
        if !config.mapper.has_rtc_clock() {
            return Ok(Self::default());
        }
        let stamp = import.as_ref().and_then(|import| import.stamp);
        let kept = stamp.map(|stamp| (CLOCK_ROLE, Some(stamp)));
        let Ok((start, notices)) = resolve(choice, kept.as_slice()) else {
            unreachable!("there is one role")
        };
        let notice = ClockOrigin::of(&start, &notices, CLOCK_ROLE).notice;
        if let Some(import) = import
            && notice == Some(ClockNotice::HostWentBack)
        {
            import.warning = Some(RtcWarning::ClockRegression);
        }
        if start.source != ClockSource::Host {
            seat.set_date(start.now)?;
        } else if let Some(away) = start.away(CLOCK_ROLE) {
            seat.advance(away)?;
        }
        let mut clock = Self {
            start: Some(start),
            notice,
            ..Self::default()
        };
        match choice {
            ClockChoice::Host(host) => clock.utc = Some(host.utc),
            ClockChoice::Entered(_) => {}
            ClockChoice::Fixed(_) => {
                let footer = file.map_or(&[][..], |file| &file[file.len().min(config.ram_bytes)..]);
                clock.kept = Some(footer.into());
                if let Some(generation) = seat.cart().and_then(GbCart::dirty_generation) {
                    seat.confirm(generation);
                }
            }
        }
        Ok(clock)
    }

    /// Start the clock of a cartridge from a recorded [`ClockStart`] without
    /// calling [`resolve`] (playback, ADR-0069 K7).
    ///
    /// # Errors
    /// Refuses a machine that has run or a cartridge whose clock rejects the
    /// start.
    pub(crate) fn from_record(
        seat: &mut impl CartSeat,
        start: ClockStart,
    ) -> Result<Self, CartError> {
        let config = seat.cart().ok_or(CartError::InvalidImportCut)?.config();
        if !config.mapper.has_rtc_clock() {
            return Ok(Self::default());
        }
        if start.source != ClockSource::Host {
            seat.set_date(start.now)?;
            if start.source == ClockSource::Fixed
                && let Some(generation) = seat.cart().and_then(GbCart::dirty_generation)
            {
                seat.confirm(generation);
            }
        } else if let Some(away) = start.away(CLOCK_ROLE) {
            seat.advance(away)?;
        }
        Ok(Self {
            start: Some(start),
            ..Self::default()
        })
    }

    /// The start record. `None` for a cartridge without a clock.
    #[must_use]
    pub const fn record(&self) -> Option<&ClockStart> {
        self.start.as_ref()
    }

    /// The clock of `cart` as it is now, for the player. `None` without one.
    #[must_use]
    pub fn reading(&self, cart: &GbCart, path: DevicePath) -> Option<ClockReading> {
        let value = match cart.rtc_inspect()? {
            CartRtcInspect::Mbc3(clock) => {
                let [second, minute, hour, day, high] = clock.live.map(u64::from);
                let days = (high & 1) << 8 | day;
                ClockValue::Counter(((days * 24 + hour) * 60 + minute) * 60 + second)
            }
            CartRtcInspect::Huc3 {
                live_minutes,
                live_days,
                ..
            } => ClockValue::Counter((u64::from(live_days) * 1440 + u64::from(live_minutes)) * 60),
            CartRtcInspect::Tama5 {
                second,
                minute,
                hour,
                day,
                month,
                year,
                ..
            } => ClockValue::date(full_year(year), month, day, [hour, minute, second]),
        };
        let origin = self.start.as_ref().map(|start| ClockOrigin {
            source: start.source,
            away: start.away(CLOCK_ROLE),
            notice: self.notice,
        });
        Some(ClockReading {
            path,
            origin,
            value,
        })
    }

    /// The player typed the date of this start.
    pub(crate) fn entered(&self) -> bool {
        self.start
            .as_ref()
            .is_some_and(|start| start.source == ClockSource::Entered)
    }

    /// Tell the host's time now, in UTC seconds.
    pub const fn set_host_time(&mut self, utc: u64) {
        self.utc = Some(utc);
    }

    /// A state of another session was loaded, so the base has to start anew.
    pub(crate) const fn replaced(&mut self) {
        self.base = None;
    }

    /// Compare the clock with the host's. Call it at each confirmed cut and
    /// after each restore of a state of this session.
    pub(crate) fn follow(&mut self, cart: &GbCart, cut: Time) {
        let (Some(utc), None) = (self.utc, &self.kept) else {
            return;
        };
        let date_writes = cart.date_writes().into();
        if let Some(base) = &mut self.base {
            base.follow(utc, cut, date_writes);
        } else {
            self.base = Some(ClockBase::new(utc, cut, date_writes));
        }
    }

    /// Whether a session has a clock to write at its end (ADR-0069 K4).
    pub(crate) const fn runs(&self) -> bool {
        self.start.is_some() && self.kept.is_none() && self.utc.is_some()
    }

    /// The save of a cartridge at `cut`. A clock without a known host time is
    /// left out, a typed date too, because nobody could tell later how long it
    /// was away.
    pub(crate) fn encode(
        &self,
        cart: &GbCart,
        snapshot: &DurableSnapshot,
        cut: Time,
        ticks_per_second: NonZeroU64,
    ) -> Result<Vec<u8>, CartError> {
        let stamp = self.utc.filter(|_| self.kept.is_none()).map(|utc| {
            self.base
                .map_or(utc, |base| base.stamp(utc, cut, ticks_per_second))
        });
        let mut bytes = snapshot.encode(stamp.unwrap_or(0))?;
        if stamp.is_none() && cart.config().mapper.has_rtc_clock() {
            bytes.truncate(cart.config().ram_bytes);
            bytes.extend_from_slice(self.kept.as_deref().unwrap_or_default());
        }
        Ok(bytes)
    }
}
