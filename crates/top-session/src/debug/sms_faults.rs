// SPDX-License-Identifier: MPL-2.0
//! Guest-fault detector of the Master System and Game Gear.
//!
//! Used by the debugger of the boards with a Sega VDP. The collector is host-only
//! metadata fed by the session's observer. It reads machine state only between runs,
//! changes none, and is never serialized. While it is off no run takes the observed path
//! on its behalf.
//!
//! # Rule: data-port spacing in active video
//!
//! 1. Sega gives 29 Z80 T-states as the programming limit between VDP accesses in active
//!    video on the Master System, and 28 between VRAM accesses on the Game Gear
//!    (`crates/top-vdp/src/sms/raster.rs`, "VRAM and CRAM service time", `official`). An
//!    `OTIR` or a run of `OUTI` is faster than that.
//! 2. The limit does not apply on the Game Gear in vertical blank or with the display off
//!    (`official`). Sega gives 16 T-states for the Master System in vertical blank and
//!    says nothing about a display turned off, so this rule covers neither.
//! 3. Only the data port ($BE and its mirrors) is measured, from one access to the next.
//!    Sega's Master System text also counts command and register writes. The command port
//!    moves no memory byte except through the read prefetch, and reporting every pair of
//!    command bytes would hide the transfers that lose data.
//! 4. The interval is measured between the bus strobes of the two accesses. What an
//!    overrun does to the pending access is U-0400, so a finding is a risk, not a proof
//!    of lost data.
//!
//! The line comes from the field origin and the display enable from the last value written
//! to R1. Both are read from the machine before each run and R1 is followed inside it.

use alloc::vec::Vec;
use top_core::{CycleKind, ProbeEvent, sms::LINE_TICKS};
use top_host_api::{SmsFaultKind, SmsFaultsView, SmsFinding, Time};
use top_probe::Z80Access;

/// A line is 228 T-states (`crates/top-vdp/src/sms/raster.rs`).
const T_STATE: u64 = LINE_TICKS as u64 / 228;
const SMS_MINIMUM: u64 = 29;
const GG_MINIMUM: u64 = 28;
const DISPLAY_ENABLE: u8 = 0x40;

/// What the collector takes from the machine before a run.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Anchor {
    pub(crate) field_origin: u64,
    pub(crate) field_ticks: u64,
    /// Lines of the picture.
    pub(crate) height: u16,
    pub(crate) r1: u8,
    /// The first byte of a command the VDP is still waiting to complete.
    pub(crate) command: Option<u8>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Spacing {
    minimum: u64,
    anchor: Option<Anchor>,
    /// The latest data-port access.
    last: Option<u64>,
    pc: Option<u16>,
    found: Option<SmsFinding>,
}

impl Spacing {
    pub(crate) const fn new(game_gear: bool) -> Self {
        Self {
            minimum: if game_gear { GG_MINIMUM } else { SMS_MINIMUM },
            anchor: None,
            last: None,
            pc: None,
            found: None,
        }
    }

    pub(crate) const fn anchor(&mut self, anchor: Anchor) {
        self.anchor = Some(anchor);
    }

    /// The timeline changed: the previous access is no longer the previous one.
    pub(crate) const fn gap(&mut self) {
        self.anchor = None;
        self.last = None;
        self.pc = None;
    }

    pub(crate) const fn clear(&mut self) {
        self.found = None;
    }

    pub(crate) fn view(&self) -> SmsFaultsView {
        SmsFaultsView {
            found: self.found.into_iter().collect::<Vec<_>>(),
        }
    }

    pub(crate) fn event(&mut self, event: &ProbeEvent) {
        if let ProbeEvent::Insn { pc, .. } = *event {
            self.pc = u16::try_from(pc).ok();
            return;
        }
        let ProbeEvent::After { at, .. } = *event else {
            return;
        };
        let Some(access) = Z80Access::from_event(*event) else {
            return;
        };
        // $80–$BF: even is the data port, odd is the command and status port.
        if !access.port || !(0x80..=0xbf).contains(&access.address) {
            return;
        }
        if access.address & 1 == 0 {
            self.data(at);
        } else {
            self.control(
                (access.kind == CycleKind::IoWrite)
                    .then_some(access.value)
                    .flatten(),
            );
        }
    }

    /// A command byte, or `None` for a status read, which ends a partial command.
    fn control(&mut self, byte: Option<u8>) {
        let Some(anchor) = &mut self.anchor else {
            return;
        };
        match (anchor.command.take(), byte) {
            (Some(low), Some(high)) if high & 0xcf == 0x81 => anchor.r1 = low,
            (None, Some(low)) => anchor.command = Some(low),
            _ => {}
        }
    }

    fn data(&mut self, at: u64) {
        // Kept outside the picture too: the last access of vertical blank can be too close
        // to the first one of the picture.
        let previous = self.last.replace(at);
        let Some(anchor) = &mut self.anchor else {
            return;
        };
        // Any data access ends a partial command.
        anchor.command = None;
        let since_origin = at.saturating_sub(anchor.field_origin) % anchor.field_ticks.max(1);
        let line = since_origin / u64::from(LINE_TICKS);
        if anchor.r1 & DISPLAY_ENABLE == 0 || line >= u64::from(anchor.height) {
            return;
        }
        // An access the observer hears twice after a resumed stop is one access.
        let Some(interval) = previous.and_then(|then| at.checked_sub(then)) else {
            return;
        };
        let cycles = interval / T_STATE;
        if interval == 0 || cycles >= self.minimum {
            return;
        }
        let found = self.found.get_or_insert(SmsFinding {
            kind: SmsFaultKind::VdpSpacing,
            first: Time::md(at),
            last: Time::md(at),
            count: 0,
            pc: self.pc,
            line: u16::try_from(line).unwrap_or(u16::MAX),
            measured: cycles,
            bound: self.minimum,
            worst: cycles,
        });
        found.last = Time::md(at);
        found.count = found.count.saturating_add(1);
        found.worst = found.worst.min(cycles);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::Size;

    fn spacing(game_gear: bool, r1: u8) -> Spacing {
        let mut spacing = Spacing::new(game_gear);
        spacing.anchor(Anchor {
            field_origin: 0,
            field_ticks: 262 * u64::from(LINE_TICKS),
            height: 192,
            r1,
            command: None,
        });
        spacing
    }

    fn port(spacing: &mut Spacing, port: u32, kind: CycleKind, data: u32, t: u64) {
        spacing.event(&ProbeEvent::After {
            master: 0,
            addr: port,
            size: Size::Byte,
            pc: None,
            kind,
            data,
            at: t * T_STATE,
        });
    }

    fn write(spacing: &mut Spacing, t: u64) {
        port(spacing, 0xbe, CycleKind::IoWrite, 0, t);
    }

    #[test]
    fn a_fast_transfer_in_the_picture_is_reported_and_a_slow_one_is_not() {
        let mut s = spacing(false, 0x40);
        write(&mut s, 100);
        write(&mut s, 129);
        assert!(s.view().found.is_empty(), "29 T-states meet the limit");
        s.event(&ProbeEvent::Insn {
            master: 0,
            pc: 0x1234,
            at: 140 * T_STATE,
        });
        write(&mut s, 157);
        write(&mut s, 173);
        write(&mut s, 173);
        let found = s.view().found[0];
        assert_eq!((found.measured, found.bound, found.worst), (28, 29, 16));
        assert_eq!((found.count, found.line, found.pc), (2, 0, Some(0x1234)));
        s.clear();
        assert!(s.view().found.is_empty());
    }

    #[test]
    fn the_game_gear_minimum_is_one_t_state_shorter() {
        let mut s = spacing(true, 0x40);
        write(&mut s, 0);
        write(&mut s, 28);
        assert!(s.view().found.is_empty());
        write(&mut s, 55);
        assert_eq!(s.view().found[0].bound, 28);
    }

    #[test]
    fn vertical_blank_and_a_display_turned_off_are_not_reported() {
        let mut s = spacing(false, 0x40);
        let blank = 192 * 228;
        write(&mut s, blank);
        write(&mut s, blank + 16);
        // R1 with the display off, then a fast transfer on a picture line.
        let next = 262 * 228 + 10;
        port(&mut s, 0xbf, CycleKind::IoWrite, 0x20, next);
        port(&mut s, 0xbf, CycleKind::IoWrite, 0x81, next + 11);
        write(&mut s, next + 40);
        write(&mut s, next + 56);
        assert!(s.view().found.is_empty());
        // The display on again. A status read first ends a partial command.
        port(&mut s, 0xbf, CycleKind::IoWrite, 0x00, next + 70);
        port(&mut s, 0xbf, CycleKind::IoRead, 0, next + 81);
        port(&mut s, 0xbf, CycleKind::IoWrite, 0x60, next + 92);
        port(&mut s, 0xbf, CycleKind::IoWrite, 0x81, next + 103);
        write(&mut s, next + 140);
        write(&mut s, next + 156);
        assert_eq!(s.view().found[0].measured, 16);
    }

    #[test]
    fn a_gap_forgets_the_previous_access() {
        let mut s = spacing(false, 0x40);
        write(&mut s, 100);
        s.gap();
        s.anchor(Anchor {
            field_origin: 0,
            field_ticks: 262 * u64::from(LINE_TICKS),
            height: 192,
            r1: 0x40,
            command: None,
        });
        write(&mut s, 116);
        assert!(s.view().found.is_empty());
    }
}
