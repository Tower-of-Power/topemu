// SPDX-License-Identifier: MPL-2.0
//! Guest-fault detectors of the Master System and Game Gear.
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
//! # Rule: Game Gear palette write in the picture
//!
//! 1. Sega reports flicker when the program writes CRAM while the beam is in the scanned
//!    area, even with the display off (`crates/top-vdp/src/sms/raster.rs`, "Visible palette
//!    writes", `official` for the Game Gear). The colour itself is stored.
//! 2. The write is reported on a line of the picture, while the beam is in source pixels
//!    0 to 255. Sega's area also has the border, and the exact dot where the write shows is
//!    U-0400, so writes near the edge of horizontal blanking are left out.
//! 3. The Master System is not covered: its manual does not say this.
//!
//! # Rule: read of a port nothing drives
//!
//! 1. A read of a port that no device of the console decodes returns whatever the board
//!    leaves on the bus. That is the last fetched byte on the first Master System and $FF
//!    on the second (`crates/top-sms/src/decode.rs`, port decode, `hw-measured` for
//!    `IN A,(n)` on the first and `single-source` on the second, U-0440).
//! 2. The decode differs between consoles. Export Master Systems answer the pads on all of
//!    $C0 to $FF, while the Japanese model and the Game Gear answer only $C0, $C1, $DC and
//!    $DD, so a program that reads a mirror works on one console only.
//! 3. The machine's own decode says which reads are unclaimed: the core marks their bus
//!    cycle as open.
//! 4. $F2 is left out. Programs read it to look for the FM unit, and an unclaimed answer
//!    is one they expect.
//!
//! The line comes from the field origin and the display enable from the last value written
//! to R1. Both are read from the machine before each run and R1 is followed inside it.

use alloc::vec::Vec;
use top_core::{
    CycleKind, ProbeEvent,
    sms::{DOT_PERIOD, LINE_TICKS},
};
use top_host_api::{SmsFaultKind, SmsFaultsView, SmsFinding, Time};
use top_probe::Z80Access;

/// A line is 228 T-states (`crates/top-vdp/src/sms/raster.rs`).
const T_STATE: u64 = LINE_TICKS as u64 / 228;
const SMS_MINIMUM: u64 = 29;
const GG_MINIMUM: u64 = 28;
const DISPLAY_ENABLE: u8 = 0x40;
/// The command code that sends data writes to CRAM.
pub(crate) const PALETTE_CODE: u8 = 3;
/// The dot of source pixel 0, and the pixels of a line (`raster.rs`, "H counter").
const PICTURE_DOT: u64 = 16;
const PICTURE_WIDTH: u64 = 256;
/// Where programs look for the FM unit.
const FM_DETECT: u8 = 0xf2;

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
    /// Whether data writes go to CRAM.
    pub(crate) palette: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Spacing {
    minimum: u64,
    anchor: Option<Anchor>,
    /// The latest data-port access.
    last: Option<u64>,
    pc: Option<u16>,
    found: Option<SmsFinding>,
    game_gear: bool,
    palette: Option<SmsFinding>,
    port: Option<SmsFinding>,
}

impl Spacing {
    pub(crate) const fn new(game_gear: bool) -> Self {
        Self {
            minimum: if game_gear { GG_MINIMUM } else { SMS_MINIMUM },
            anchor: None,
            last: None,
            pc: None,
            found: None,
            game_gear,
            palette: None,
            port: None,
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
        self.palette = None;
        self.port = None;
    }

    pub(crate) fn view(&self) -> SmsFaultsView {
        SmsFaultsView {
            found: self
                .found
                .into_iter()
                .chain(self.palette)
                .chain(self.port)
                .collect::<Vec<_>>(),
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
            self.data(at, access.kind == CycleKind::IoWrite);
        } else {
            self.control(
                (access.kind == CycleKind::IoWrite)
                    .then_some(access.value)
                    .flatten(),
            );
        }
    }

    /// The program read a port that no device drove.
    pub(crate) fn unclaimed(&mut self, at: u64, port: u8) {
        if port == FM_DETECT {
            return;
        }
        let found = self.port.get_or_insert(SmsFinding {
            kind: SmsFaultKind::UnclaimedPortRead,
            first: Time::md(at),
            last: Time::md(at),
            count: 0,
            pc: self.pc,
            line: 0,
            measured: u64::from(port),
            bound: 0,
            worst: 0,
        });
        // An access the observer hears twice after a resumed stop is one access.
        if found.count == 0 || found.last != Time::md(at) {
            found.last = Time::md(at);
            found.count = found.count.saturating_add(1);
        }
    }

    /// A command byte, or `None` for a status read, which ends a partial command.
    fn control(&mut self, byte: Option<u8>) {
        let Some(anchor) = &mut self.anchor else {
            return;
        };
        match (anchor.command.take(), byte) {
            (Some(low), Some(high)) => {
                anchor.palette = high >> 6 == PALETTE_CODE;
                if high & 0xcf == 0x81 {
                    anchor.r1 = low;
                }
            }
            (None, Some(low)) => anchor.command = Some(low),
            _ => {}
        }
    }

    fn data(&mut self, at: u64, write: bool) {
        // Kept outside the picture too: the last access of vertical blank can be too close
        // to the first one of the picture.
        let previous = self.last.replace(at);
        let Some(mut anchor) = self.anchor else {
            return;
        };
        // Any data access ends a partial command.
        anchor.command = None;
        self.anchor = Some(anchor);
        let since_origin = at.saturating_sub(anchor.field_origin) % anchor.field_ticks.max(1);
        let line = since_origin / u64::from(LINE_TICKS);
        if self.game_gear && write && anchor.palette && line < u64::from(anchor.height) {
            let dot = since_origin % u64::from(LINE_TICKS) / u64::from(DOT_PERIOD);
            self.palette_write(at, line, dot);
        }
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

    fn palette_write(&mut self, at: u64, line: u64, dot: u64) {
        let Some(column) = dot
            .checked_sub(PICTURE_DOT)
            .filter(|column| *column < PICTURE_WIDTH)
        else {
            return;
        };
        let found = self.palette.get_or_insert(SmsFinding {
            kind: SmsFaultKind::PaletteInPicture,
            first: Time::md(at),
            last: Time::md(at),
            count: 0,
            pc: self.pc,
            line: u16::try_from(line).unwrap_or(u16::MAX),
            measured: column,
            bound: 0,
            worst: 0,
        });
        // An access the observer hears twice after a resumed stop is one access.
        if found.count == 0 || found.last != Time::md(at) {
            found.last = Time::md(at);
            found.count = found.count.saturating_add(1);
        }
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
            palette: false,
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
    fn a_game_gear_palette_write_in_the_picture_is_reported() {
        // Line 10: T-state 100 is dot 150, pixel 134. T-state 200 is dot 300, past the picture.
        let line = 10 * 228;
        for (game_gear, code, t, expected) in [
            (true, 0xc0, line + 100, true),
            (true, 0xc0, line + 200, false),
            (true, 0xc0, 200 * 228 + 100, false),
            (true, 0x40, line + 100, false),
            (false, 0xc0, line + 100, false),
        ] {
            // The display off, which does not matter to this rule.
            let mut s = spacing(game_gear, 0);
            port(&mut s, 0xbf, CycleKind::IoWrite, 0, 10);
            port(&mut s, 0xbf, CycleKind::IoWrite, code, 21);
            write(&mut s, t);
            write(&mut s, t);
            let found = s.view().found;
            assert_eq!(found.len(), usize::from(expected));
            if let [found] = found[..] {
                assert_eq!(found.kind, SmsFaultKind::PaletteInPicture);
                assert_eq!((found.count, found.line, found.measured), (1, 10, 134));
            }
        }
    }

    #[test]
    fn an_unclaimed_port_is_reported_once_per_access_and_fm_detection_is_not() {
        let mut s = Spacing::new(true);
        s.unclaimed(50, FM_DETECT);
        assert!(s.view().found.is_empty());
        for (at, port) in [(100, 0xde), (100, 0xde), (200, 0x10)] {
            s.unclaimed(at, port);
        }
        let found = s.view().found[0];
        assert_eq!(found.kind, SmsFaultKind::UnclaimedPortRead);
        assert_eq!((found.measured, found.count), (0xde, 2));
        s.clear();
        assert!(s.view().found.is_empty());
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
            palette: false,
        });
        write(&mut s, 116);
        assert!(s.view().found.is_empty());
    }
}
