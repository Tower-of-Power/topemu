// SPDX-License-Identifier: MPL-2.0
//! 315-5313 raster, ports, DMA and stable-width Mode 5 rendering.
//! [`Ports::render_until`] outputs timestamped spans to a session-owned sink.
//! [`Ports::step_video`] exposes the same path one DAC sample at a time.
//! [`VideoHacks::default`] selects the registered timing and picture hypotheses.
//! Strict mode reports each disabled [`HackId`] required by the next dot.
//! Unsettled cases include mid-line clock corruption,
//! bus leakage at display transitions, debug-port glitches
//! and the U-0112 control-write collision. See the VDP spec and reference 151.
//! Undefined DMA destinations stop in [`DmaPhase::Unsupported`].
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod field;
mod legacy_picture;
mod mode4;
mod mode4_planes;
#[cfg(feature = "span-coverage")]
pub mod span_coverage;
pub use field::{FieldInterval, VideoCursor};
pub use mode4::{Mode4Access, Mode4Run};
mod ports;
mod slots;
pub mod sms;
pub mod ti;
pub use ports::{
    DebugView, DmaPhase, DotSink, HackId, PortRead, PortScalars, PortView, Ports, RenderError,
    VideoDot, VideoHacks,
};
pub use slots::{Access, Line, Width};
pub use ti::TiVdp;
use top_state::{MemBlock, StateError, Stateful, pod_struct};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    Ntsc,
    Pal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PalInterlace {
    Fixed313,
    Alternate312And313,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Level4Ack {
    Horizontal,
    VerticalIfBoth,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub region: Region,
    pub pal_interlace: PalInterlace,
    pub level4_ack: Level4Ack,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum BorderGate {
    Waiting,
    Closed224,
    Closed240,
    Open,
}
top_state::pod_enum!(BorderGate:u8 { Waiting=0,Closed224=1,Closed240=2,Open=3 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scalars {
    reg: [u8; 24],
    h: u16,
    v: u16,
    captured: u16,
    reload_counter: u8,
    pending: u8,
    odd: bool,
    vblank: bool,
    border: BorderGate,
    second: bool,
    address: u32,
    code: u8,
}

pod_struct!(Scalars {
    1 => reg: [u8;24],
    2 => h: u16 => 0..512,
    3 => v: u16 => 0..512,
    4 => captured: u16,
    5 => reload_counter: u8,
    6 => pending: u8 => 0..8,
    7 => odd: bool,
    8 => vblank: bool,
    9 => second: bool,
    10 => address: u32 => 0..131_072,
    11 => code: u8 => 0..64,
    12 => border: BorderGate,
});

impl Scalars {
    /// The 68000 interrupt level that pending interrupts and their
    /// enables drive.
    #[must_use]
    pub fn ipl(&self) -> u8 {
        let reg = &self.reg;
        if self.pending & 4 != 0 && reg[1] & 32 != 0 {
            6
        } else if self.pending & 2 != 0 && reg[0] & 16 != 0 {
            4
        } else if self.pending & 1 != 0 && reg[11] & 8 != 0 {
            2
        } else {
            0
        }
    }

    /// Whether the Z80 INT line can stand asserted at this raster position.
    /// The line rises at H=1 of the first blank line and falls at the next
    /// V counter step (`Raster::z80_vint_edge`, `Raster::z80_vint_end`:
    /// the step and the fall use one width, so they share a dot). While it
    /// stands, V therefore still holds the first blank line, 192, 224 or 240,
    /// whatever the mode registers have done since.
    #[must_use]
    pub const fn z80_int_may_stand(&self) -> bool {
        matches!(self.v, 192 | 224 | 240)
    }
}

#[derive(Clone, Copy)]
pub struct Raster {
    config: Config,
    state: Scalars,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Control {
    Register,
    Ignored,
    FirstWord,
    Command {
        address: u32,
        code: u8,
    },
    /// A source-high write followed by a VRAM command without DMA running.
    /// The composition records this observation (reference 151 F3).
    DmaSourceHazard,
    /// Copy command with CD4 clear. Composition records U-0300.
    CopyWithoutCd4,
}

impl Raster {
    /// Deterministic initial phase. Reset counter values are undocumented (U-0010).
    #[must_use]
    pub const fn new(config: Config) -> Self {
        Self {
            config,
            state: Scalars {
                reg: [0; 24],
                h: 0,
                v: 0,
                captured: 0,
                reload_counter: 0,
                pending: 0,
                odd: false,
                vblank: false,
                border: BorderGate::Waiting,
                second: false,
                address: 0,
                code: 0,
            },
        }
    }

    pub(crate) const fn mode4(&self) -> bool {
        self.state.reg[0] & 4 != 0 && self.state.reg[1] & 4 == 0
    }

    fn clock_select(&self) -> u8 {
        if self.mode4() {
            0
        } else {
            self.state.reg[12] & 0x81
        }
    }

    #[inline]
    #[must_use]
    pub fn width(&self) -> Width {
        if self.clock_select() & 1 == 0 {
            Width::H32
        } else {
            Width::H40
        }
    }
    #[inline]
    fn active_lines(&self) -> u16 {
        if self.mode4() {
            ports::pbc::HEIGHT
        } else if self.state.reg[1] & 8 == 0 {
            224
        } else {
            240
        }
    }
    fn interlace(&self) -> u8 {
        if self.mode4() {
            0
        } else {
            (self.state.reg[12] >> 1) & 3
        }
    }
    fn live_hv(&self) -> u16 {
        let v = self.state.v;
        let vertical = match self.interlace() {
            1 => (v & 0xfe) | (v >> 8),
            3 => ((v << 1) & 0xfe) | ((v >> 7) & 1),
            // SPEC-QUESTION: 2 (U-0108), reserved encoding treated as progressive.
            _ => v & 0xff,
        };
        (vertical << 8) | (self.state.h >> 1)
    }
    #[must_use]
    pub fn hv(&self) -> u16 {
        if self.state.reg[0] & 2 != 0 {
            self.state.captured
        } else {
            self.live_hv()
        }
    }
    pub fn hl_falling(&mut self) {
        if self.state.reg[0] & 2 != 0 {
            self.state.captured = self.live_hv();
        }
        if self.state.reg[11] & 8 != 0 {
            self.state.pending |= 1;
        }
    }
    pub fn write_control(&mut self, word: u16) -> Control {
        if self.state.second {
            self.state.second = false;
            self.state.address = (self.state.address & 0x3fff) | (u32::from(word & 7) << 14);
            let mask = if self.state.reg[1] & 16 != 0 {
                0x3c
            } else {
                0x1c
            };
            self.state.code = (self.state.code & !mask) | ((word.to_le_bytes()[0] >> 2) & mask);
            return Control::Command {
                address: self.state.address,
                code: self.state.code,
            };
        }
        if word >> 14 != 2 {
            self.state.second = true;
            self.state.address = (self.state.address & 0x1c000) | u32::from(word & 0x3fff);
            self.state.code = (self.state.code & 0x3c) | word.to_be_bytes()[0] >> 6;
            return Control::FirstWord;
        }
        let [high, data] = word.to_be_bytes();
        let index = usize::from(high & 31);
        if index >= 24 || (index > 10 && self.state.reg[1] & 4 == 0) {
            return Control::Ignored;
        }
        if index == 0 && data & 2 != 0 && self.state.reg[0] & 2 == 0 {
            self.state.captured = self.live_hv();
        }
        if index == 1 && self.config.region == Region::Ntsc {
            if self.state.reg[1] & 8 != 0
                && data & 8 == 0
                && (225..240).contains(&self.state.v)
                && self.state.border == BorderGate::Waiting
            {
                self.state.border = BorderGate::Open;
            }
            if (self.state.v == 224 && data & 8 == 0) || (self.state.v == 240 && data & 8 != 0) {
                self.state.border = if self.state.v == 224 {
                    BorderGate::Closed224
                } else {
                    BorderGate::Closed240
                };
            }
        }
        self.state.reg[index] = data;
        Control::Register
    }

    /// A data-port access cancels any incomplete command.
    pub fn cancel_command(&mut self) {
        self.state.second = false;
    }

    /// Classify the current V counter. Sample at slot zero for a whole table row.
    #[must_use]
    pub fn line(&self) -> Line {
        self.line_at(self.state.v)
    }
    fn line_at(&self, v: u16) -> Line {
        if self.state.reg[1] & 64 == 0 {
            Line::Inactive
        } else if self.picture_active(v) && !self.picture_active(v + 1) && v != 511 {
            Line::LastActive
        } else if self.picture_active(v) || v == 511 {
            Line::Active
        } else if v == 510 {
            Line::BeforePrefetch
        } else if v == self.active_lines() {
            Line::FirstBlank
        } else {
            Line::Inactive
        }
    }

    #[inline]
    fn picture_active(&self, v: u16) -> bool {
        match self.state.border {
            BorderGate::Open => !(232..501).contains(&v),
            BorderGate::Closed224 => v < 224,
            BorderGate::Closed240 => v < 240,
            BorderGate::Waiting => v < self.active_lines(),
        }
    }

    fn advance_line(&mut self) {
        let v = self.state.v;
        let active = self.active_lines();
        // SPEC-QUESTION: 3 (U-0119), reload on non-active rows except prefetch.
        if v >= active && v != 511 && self.state.border != BorderGate::Open {
            self.state.reload_counter = self.state.reg[10];
        } else if self.state.reload_counter == 0 {
            self.state.pending |= 2;
            self.state.reload_counter = self.state.reg[10];
        } else {
            self.state.reload_counter -= 1;
        }
        let (last, first) = self.field_rows(self.parity());
        self.state.v = if v == last {
            first & 511
        } else {
            (v + 1) & 511
        };
        if self.state.v == 0 {
            self.state.border = BorderGate::Waiting;
        }
        if self.state.v == active {
            self.state.border = if active == 192 {
                BorderGate::Waiting
            } else if self.state.v == 224 {
                BorderGate::Closed224
            } else {
                BorderGate::Closed240
            };
            self.state.vblank = true;
        }
        if self.state.v == 511 {
            self.state.vblank = false;
        }
    }
    /// Advance to the next pixel edge; the H40 hole has two single-pixel external counts.
    #[inline]
    pub fn tick_pixel(&mut self) {
        let (jump_from, jump_to, v_step) = match self.width() {
            Width::H32 => (0x127, 0x1d2, 0x10a),
            Width::H40 => (0x16c, 0x1c9, 0x14a),
        };
        let h = if self.state.h == jump_from
            || (self.mode4() && (jump_from..jump_to).contains(&self.state.h))
        {
            jump_to
        } else {
            (self.state.h + 1) & 511
        };
        self.state.h = h;
        // The V step, VINT (0x000→0x001) and the odd toggle (0x001→0x002) are
        // the only per-pixel events; every other pixel only moves H.
        if h == v_step {
            self.advance_line();
        } else if matches!(h, 1 | 2) {
            self.first_blank_events(h);
        }
    }
    fn first_blank_events(&mut self, h: u16) {
        if self.state.v == self.active_lines() {
            if h == 1 {
                self.state.pending |= 4;
            } else if self.interlace() & 1 != 0 {
                self.state.odd = !self.state.odd;
            }
        }
    }
    /// Only these dot transitions can change V, vertical blank or pending IRQs.
    #[must_use]
    pub fn observation_transition_due(&self) -> bool {
        self.state.h == 0
            || self.state.h
                == match self.width() {
                    Width::H32 => 0x109,
                    Width::H40 => 0x149,
                }
    }
    #[must_use]
    pub fn observed_irq(&self) -> top_bus::observe::Irq {
        let s = &self.state;
        top_bus::observe::Irq {
            pending: s.pending,
            enabled: ((s.reg[11] >> 3) & 1) | ((s.reg[0] >> 3) & 2) | ((s.reg[1] >> 3) & 4),
            ipl: s.ipl(),
        }
    }
    #[must_use]
    pub fn observed_position(&self) -> top_bus::observe::RasterPosition {
        let s = &self.state;
        top_bus::observe::RasterPosition {
            v: s.v,
            h: s.h,
            blank: s.vblank,
            odd: s.odd,
            mode: [s.reg[0], s.reg[1], s.reg[12]],
        }
    }
    #[must_use]
    pub fn observed_command(&self) -> top_bus::observe::Command {
        top_bus::observe::Command {
            address: self.state.address,
            code: self.state.code,
            second: self.state.second,
        }
    }
    #[must_use]
    pub fn z80_vint_edge(&self) -> bool {
        self.state.h == 1 && self.state.v == self.active_lines()
    }

    /// The interim Z80 INT profile ends at the next V-counter increment.
    #[must_use]
    pub fn z80_vint_end(&self) -> bool {
        self.state.h
            == if self.width() == Width::H40 {
                0x14a
            } else {
                0x10a
            }
    }

    #[must_use]
    pub fn ipl(&self) -> u8 {
        self.state.ipl()
    }
    pub fn acknowledge(&mut self, level: u8) {
        self.state.pending &= !match level {
            // SPEC-QUESTION: 5 (U-0103), disputed level-4 acknowledge.
            4 if self.state.pending & 6 == 6
                && self.config.level4_ack == Level4Ack::VerticalIfBoth =>
            {
                4
            }
            6 => 4,
            4 => 2,
            2 => 1,
            _ => 0,
        };
    }
    /// Only raster-owned status bits. Composition supplies DMA, FIFO, sprite
    /// flags and bus residue. A status read consumes the command latch.
    pub fn read_raster_status(&mut self, second_half_pixel: bool) -> u16 {
        self.cancel_command();
        let h = self.state.h;
        let hblank = match self.width() {
            Width::H32 => !(0xa..0x126).contains(&h),
            Width::H40 => match h {
                0xb => !second_half_pixel,
                0x166 => second_half_pixel,
                _ => !(0xc..0x166).contains(&h),
            },
        };
        // SPEC-QUESTION: 6 (U-0001), use immediate display enable on status reads.
        let vblank = self.state.vblank || self.state.reg[1] & 64 == 0;
        u16::from(self.config.region == Region::Pal)
            | u16::from(hblank) << 2
            | u16::from(vblank) << 3
            | u16::from(self.state.odd && self.interlace() & 1 != 0) << 4
            | u16::from(self.state.pending & 4 != 0) << 7
    }
}

impl Stateful for Raster {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"VDPR";
    const VERSION: u16 = 2;
    fn config(&self) -> &Config {
        &self.config
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Scalars) {
        self.state = *src;
    }
    fn validate(s: &Scalars, _: &Config) -> Result<(), StateError> {
        if s.h > 511 || s.v > 511 || s.pending > 7 || s.address > 0x1ffff || s.code > 63 {
            Err(StateError::InvalidScalar)
        } else {
            Ok(())
        }
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

/// Master clocks of the pixel at internal H on normal H40: 64 EDCLK ticks
/// in HSYNC, grouped 15/2/15/2/15/2/13, and a 10-clock first back-porch pixel.
pub(crate) const fn h40_clocks(h: u16) -> u8 {
    const fn divisor(i: u16) -> u8 {
        if matches!(i, 15..=16 | 32..=33 | 49..=50) {
            4
        } else {
            5
        }
    }
    if h == 0x1ed {
        return 10;
    }
    if h < 0x1cd || h >= 0x1ed {
        return 8;
    }
    let edge = 2 * (h - 0x1cd);
    divisor(edge) + divisor(edge + 1)
}

impl Raster {
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        self.state
    }
    /// Width of the current pixel on normal MD clock selects and fast H40.
    /// Fast H32's board-dependent EDCLK division is unresolved (U-0118).
    #[must_use]
    pub fn pixel_master_clocks(&self) -> Option<u8> {
        match self.clock_select() {
            0 => Some(10),
            1 => Some(8),
            // SPEC-QUESTION: 10, fast H32 is 2736 or 2795 clocks per line.
            0x80 => None,
            _ => Some(h40_clocks(self.state.h)),
        }
    }
    /// Stable H40 only. Slot 22 begins at display X=-3 (internal H=0x015).
    /// Returns None for H32 and for the second pixel of an H40 slot.
    #[must_use]
    pub fn h40_slot(&self) -> Option<u16> {
        if self.width() != Width::H40 {
            return None;
        }
        let pixel = match self.state.h {
            h @ 0..=0x16c => h,
            h @ 0x1c9..=0x1ff => h - 92,
            _ => return None,
        };
        let offset = (pixel + 23) % 420;
        (offset % 2 == 0).then_some(offset / 2)
    }
}
