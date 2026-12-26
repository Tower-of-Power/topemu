// SPDX-License-Identifier: MPL-2.0
//! # Tom raster, line buffers, CLUT and PIT
//!
//! **Used in:** Jaguar and Jaguar CD, NTSC and PAL. The register map and
//! numbered hardware claims with references are in [the OP spec](crate::op)
//! notes 8–12 and [the Tom overview](crate).
//!
//! 1. A VCLK edge samples old RAM/registers. Register and OP effects at
//!    that tick follow it. HDB exchanges banks once per compare and issues
//!    a new write token while VDB–VDE is active. The token remains live
//!    until the next HDB, even if HDE has already ended scanout. (ADR-0035)
//! 2. BGEN fills the consumed bank at HDE, a new HDB or end of line,
//!    whichever terminates the segment first. Background fill targets
//!    16-bit modes; the CPU's fixed aliases remain physical. (U-2838)
//! 3. A dot holds the sampled word for PWIDTH+1 ticks. Blanking clips its
//!    visible portion while the word cursor keeps running. HDB restarts
//!    the dot phase and HDE ends active scanout. Disabled timing emits no
//!    dots while parked and makes an interrupted field incomplete. Writes
//!    to HC/VC place the next sample at the written position and invalidate
//!    the open field as digest evidence. (U-2839, ADR-0035)
//! 4. A reload write restarts PIT with the complete programmed interval.
//!    After expiry, the tied MMIO effect sees the reloaded counter. (U-2841)
//!
//! **Known unknowns:** U-2838 (alias/clear order), U-2839 (raster edges),
//! U-2840 (colour), U-2841 (PIT readback/reload), U-3700 (HC/VC reset).
//!
//! **References:** [OP spec](crate::op), references 1, 3, 5 and 6.

use core::num::NonZeroU64;

use top_bus::av::{
    Aperture, FieldCut, FieldInfo, FrameSink, Parity, Span, VideoStandard, jag::JagSample,
};

const WORDS: u16 = 720;
const HC_HALF: u16 = 0x400;
const VC_FIELD: u16 = 0x800;
const HP_MASK: u16 = HC_HALF - 1;
const VP_MASK: u16 = VC_FIELD - 1;
const VMODE: u16 = 0x28;
const HP: u16 = 0x2e;
const VP: u16 = 0x3e;
const PIT0: u16 = 0x50;
const PIT1: u16 = 0x52;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
#[repr(u8)]
pub enum Bank {
    #[default]
    A = 0,
    B = 1,
}

/// Identifies one OP pass, including the physical bank it can write.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
pub struct Pass {
    #[id(1)]
    pub bank: Bank,
    #[id(2)]
    pub start: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, top_state::Pod)]
struct Beam {
    #[id(1)]
    hc: u16,
    #[id(2)]
    vc: u16,
}

impl Beam {
    /// Provisional: HC and VC start at the first tick of the first halfline.
    /// The specification has no reset values for them (U-3700).
    const RESET: Self = Self { hc: 0, vc: 0 };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, top_state::Pod)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "field parity, interlace, digest completeness and cut alignment are independent flags"
)]
struct Field {
    #[id(1)]
    index: u64,
    #[id(2)]
    start: u64,
    #[id(3)]
    end: u64,
    #[id(4)]
    odd: bool,
    #[id(5)]
    interlaced: bool,
    #[id(6)]
    prefix: u16,
    #[id(7)]
    complete: bool,
    #[id(8)]
    aligned: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, top_state::Pod)]
struct Dot {
    #[id(1)]
    start: u64,
    #[id(2)]
    raster: u16,
    #[id(3)]
    code: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, top_state::Pod)]
pub struct Raster {
    #[id(1)]
    regs: [u16; 25],
    #[id(2)]
    clut: [u16; 256],
    #[id(3)]
    buffers: [[u16; WORDS as usize]; 2],
    #[id(4)]
    beam: Beam,
    #[id(5)]
    next: Beam,
    #[id(6)]
    scan_b: bool,
    #[id(7)]
    pass_start: Option<u64>,
    #[id(8)]
    word: Option<u16>,
    #[id(9)]
    clocks_left: u8,
    #[id(10)]
    active_code: u32,
    #[id(11)]
    dot: Option<Dot>,
    #[id(12)]
    field: Option<Field>,
    #[id(13)]
    closed: Option<Field>,
    #[id(14)]
    pit_left: u64,
    #[id(15)]
    previous: Option<Field>,
}

impl Raster {
    #[must_use]
    pub fn new(pal: bool) -> Self {
        let mut raster = Self {
            regs: [0; 25],
            clut: [0; 256],
            buffers: [[0; WORDS as usize]; 2],
            beam: Beam::RESET,
            next: Beam::RESET,
            scan_b: false,
            pass_start: None,
            word: None,
            clocks_left: 0,
            active_code: JagSample::Blank.encode().0,
            dot: None,
            field: None,
            closed: None,
            pit_left: 0,
            previous: None,
        };
        raster.set_reg(HP, if pal { 850 } else { 844 });
        raster.set_reg(VP, if pal { 623 } else { 523 });
        raster
    }

    fn reg(&self, offset: u16) -> u16 {
        self.regs[usize::from((offset - VMODE) / 2)]
    }

    fn set_reg(&mut self, offset: u16, value: u16) {
        self.regs[usize::from((offset - VMODE) / 2)] = value;
    }

    fn write_bank(&self) -> Bank {
        if self.scan_b { Bank::A } else { Bank::B }
    }

    #[must_use]
    pub fn pass(&self) -> Option<Pass> {
        self.pass_start.map(|start| Pass {
            bank: self.write_bank(),
            start,
        })
    }

    /// Read the destination of a CRY read-modify-write using a live pass.
    #[must_use]
    pub(crate) fn read_pass(&self, pass: Pass, at: u64, word: usize) -> Option<u16> {
        if self.pass() != Some(pass) || at < pass.start {
            return None;
        }
        self.buffers[pass.bank as usize].get(word).copied()
    }

    /// The palette and the line buffer that `pass` draws into, for several
    /// writes at one edge. [`Self::write_pass`] has the rules for the token.
    pub(crate) fn pass_line(&mut self, pass: Pass, at: u64) -> Option<(&[u16; 256], &mut [u16])> {
        if self.pass() != Some(pass) || at < pass.start {
            return None;
        }
        Some((&self.clut, &mut self.buffers[pass.bank as usize]))
    }

    /// Commit an OP write at its effect edge after calling `tick` for every
    /// due VCLK edge. The next HDB revokes the old token before tied effects.
    /// The caller can supply one native word or an RGB24 pair. A pair that
    /// does not fit is rejected as a unit.
    pub fn write_pass(&mut self, pass: Pass, at: u64, word: usize, data: &[u16]) -> bool {
        if self.pass() != Some(pass) || at < pass.start {
            return false;
        }
        let Some(dst) =
            self.buffers[pass.bank as usize].get_mut(word..word.saturating_add(data.len()))
        else {
            return false;
        };
        dst.copy_from_slice(data);
        true
    }

    /// A programmed video register from VMODE to BG by MMIO offset, including
    /// the ones the CPU cannot read back. For read-only observation.
    #[must_use]
    pub fn register(&self, offset: u16) -> Option<u16> {
        (matches!(offset, VMODE..=0x58) && offset != 0x56 && offset & 1 == 0)
            .then(|| self.reg(offset))
    }

    /// One physical line buffer.
    #[must_use]
    pub fn line_buffer(&self, bank: Bank) -> &[u16] {
        &self.buffers[bank as usize]
    }

    /// Raster index at the start of a single, visible 16-bit segment.
    /// Two reachable display starts or a blanked first word leave no
    /// unambiguous mapping from the first visible dot to word zero.
    #[must_use]
    pub fn single_segment(&self) -> Option<u16> {
        let mode = self.reg(VMODE);
        let a = self.reg(0x38);
        let b = self.reg(0x3a);
        let reachable = |h| h & HP_MASK <= self.reg(HP);
        let dot = self.dot?;
        (self.word == Some(1)
            && matches!(mode & 0x86, 0x80 | 0x86)
            && (a == b || !reachable(a) || !reachable(b))
            && !self.blank(self.beam.hc, self.beam.vc & VP_MASK))
        .then_some(dot.raster)
    }

    /// The bank video is scanning out.
    #[must_use]
    pub fn scan_bank(&self) -> Bank {
        if self.scan_b { Bank::B } else { Bank::A }
    }

    #[must_use]
    pub fn clut(&self, index: u8) -> u16 {
        self.clut[usize::from(index)]
    }

    fn buffer_word(&self, offset: u16) -> Option<(usize, usize)> {
        let (bank, base) = match offset {
            0x800..=0xd9e => (Bank::A, 0x800),
            0x1000..=0x159e => (Bank::B, 0x1000),
            0x1800..=0x1d9e => (self.write_bank(), 0x1800),
            _ => return None,
        };
        Some((bank as usize, usize::from((offset - base) / 2)))
    }

    #[must_use]
    pub fn read(&self, offset: u16) -> Option<u16> {
        Some(match offset {
            4 => self.beam.hc,
            6 => self.beam.vc,
            8 | 10 => 0, // No light-pen input producer.
            PIT0 | PIT1 => {
                let left = self.pit_left.saturating_sub(1);
                let scale = u64::from(self.reg(PIT0)) + 1;
                let part = if offset == PIT0 {
                    left % scale
                } else {
                    left / scale
                };
                u16::try_from(part).unwrap_or_default()
            }
            0x400..=0x7fe => self.clut[usize::from((offset >> 1) & 0xff)],
            _ => {
                let (bank, word) = self.buffer_word(offset)?;
                self.buffers[bank][word]
            }
        })
    }

    /// Merge a big-endian MMIO word using the current byte enables.
    pub fn write(&mut self, offset: u16, value: u16, mask: u16) {
        if mask == 0 {
            return;
        }
        let merge = |old| old & !mask | value & mask;
        match offset {
            4 | 6 => {
                if offset == 4 {
                    self.beam.hc = merge(self.beam.hc) & VP_MASK;
                    self.next.hc = self.beam.hc;
                } else {
                    self.beam.vc = merge(self.beam.vc) & (VC_FIELD | VP_MASK);
                    self.next.vc = self.beam.vc;
                }
                if let Some(field) = &mut self.field {
                    field.complete = false;
                }
            }
            VMODE..=0x58 if offset != 0x56 => {
                let bits = match offset {
                    HP => HP_MASK,
                    0x30..=0x4e | 0x54 => VP_MASK,
                    _ => u16::MAX,
                };
                self.set_reg(offset, merge(self.reg(offset)) & bits);
                if matches!(offset, PIT0 | PIT1) {
                    self.pit_left = self.pit_reload();
                }
            }
            0x400..=0x7fe => {
                let entry = &mut self.clut[usize::from((offset >> 1) & 0xff)];
                *entry = merge(*entry);
            }
            _ => {
                if let Some((bank, word)) = self.buffer_word(offset & !0x8000) {
                    let entry = &mut self.buffers[bank][word];
                    *entry = merge(*entry);
                }
            }
        }
    }

    fn pit_reload(&self) -> u64 {
        let prescale = u64::from(self.reg(PIT0));
        if prescale == 0 {
            0
        } else {
            (prescale + 1) * (u64::from(self.reg(PIT1)) + 1)
        }
    }

    /// Advance the system timer before tied MMIO. True raises CPU PIT and
    /// GPU IRQ2. The full reload fits in 33 bits.
    pub fn tick_pit(&mut self) -> bool {
        if self.pit_left == 0 {
            return false;
        }
        self.pit_left -= 1;
        if self.pit_left == 0 {
            self.pit_left = self.pit_reload();
            return true;
        }
        false
    }

    /// Clock the raster up to, but excluding, a PIT expiry or a video
    /// transition. The caller bounds the interval at any possible register
    /// or RAM access. Return the number of edges without a span or IRQ.
    pub fn advance_quiet_clocks(&mut self, limit: u64) -> u64 {
        let limit = if self.pit_left == 0 {
            limit
        } else {
            limit.min(self.pit_left - 1)
        };
        let mode = self.reg(VMODE);
        let clocks = if mode & 1 == 0 {
            if self.dot.is_some() || self.field.is_some_and(|field| field.complete) {
                return 0;
            }
            limit
        } else {
            let clocks = self.held_dot_clocks(mode, limit);
            if clocks != 0 {
                self.beam = Beam {
                    hc: self.next.hc + u16::from(clocks) - 1,
                    vc: self.next.vc,
                };
                self.next.hc += u16::from(clocks);
                self.clocks_left -= clocks;
            }
            u64::from(clocks)
        };
        self.pit_left = self.pit_left.saturating_sub(clocks);
        clocks
    }

    /// Advance a scanout span with stable registers and line-buffer contents.
    /// Leave PIT expiry, half-lines, blanking transitions and buffer handoffs
    /// to the ordinary board edge. Pixel sinks receive the original spans.
    pub fn advance_scanout(
        &mut self,
        at: u64,
        period: u64,
        limit: u64,
        video: &mut impl FrameSink,
    ) -> u64 {
        let mode = self.reg(VMODE);
        if mode & 1 == 0 || mode & 6 == 4 {
            return self.advance_quiet_clocks(limit);
        }
        let h = self.next.hc;
        let v = self.next.vc & VP_MASK;
        let Some((dot, field)) = self.dot.zip(self.field) else {
            return 0;
        };
        let line = if field.prefix == 0 {
            v / 2
        } else {
            v.div_ceil(2)
        };
        let blank = self.blank(h, v);
        if h & HP_MASK == 0
            || (self.clocks_left != 0 && (dot.raster != line || dot.code != self.dot_code(blank)))
        {
            return 0;
        }
        let clocks = self.scanout_limit(limit);
        let hold = u16::from(self.clocks_left);
        if clocks > hold {
            let width = ((mode >> 9) & 7) + 1;
            let dots = (clocks - hold).div_ceil(width);
            let last = hold + (dots - 1) * width;
            if video.wants_pixels() {
                for offset in (hold..=last).step_by(usize::from(width)) {
                    let start = at.saturating_add(u64::from(offset).saturating_mul(period));
                    self.finish_dot(start, video);
                    self.open_dot(start, line, blank, mode);
                }
            } else {
                if let Some(word) = &mut self.word {
                    let stride = if mode & 6 == 2 { 2 } else { 1 };
                    *word = (*word + (dots - 1) * stride).min(WORDS);
                }
                let start = at.saturating_add(u64::from(last).saturating_mul(period));
                self.open_dot(start, line, blank, mode);
            }
            self.clocks_left = (width - (clocks - last)).to_le_bytes()[0];
        } else {
            self.clocks_left -= clocks.to_le_bytes()[0];
        }
        if clocks != 0 {
            self.beam = Beam {
                hc: h + clocks - 1,
                vc: self.next.vc,
            };
            self.next.hc += clocks;
            self.pit_left = self.pit_left.saturating_sub(u64::from(clocks));
        }
        u64::from(clocks)
    }

    /// Clocks before a PIT expiry, half-line edge or line-buffer handoff.
    /// The caller must fence register writes.
    #[must_use]
    pub fn board_fence(&self) -> u64 {
        let pit = if self.pit_left == 0 {
            u64::MAX
        } else {
            self.pit_left - 1
        };
        if self.reg(VMODE) & 1 == 0 {
            return pit;
        }
        let h = self.next.hc;
        let half = h & HP_MASK;
        if half == 0 {
            return 0;
        }
        let mut clocks = self.reg(HP).saturating_sub(half);
        for offset in [0x38, 0x3a, 0x3c] {
            let compare = self.reg(offset);
            if compare >= h {
                clocks = clocks.min(compare - h);
            }
        }
        pit.min(u64::from(clocks))
    }

    /// Distance from the sampled edge to the next HDB with these registers.
    /// A later video register write can move the handoff.
    #[must_use]
    pub fn clocks_to_next_hdb(&self) -> Option<u64> {
        let hp = self.reg(HP);
        if self.reg(VMODE) & 1 == 0 || self.next.hc & HP_MASK > hp {
            return None;
        }
        let line = 2 * (hp + 1);
        let next = self.linear_h(self.next.hc);
        [self.reg(0x38), self.reg(0x3a)]
            .into_iter()
            .filter(|&compare| compare & HP_MASK <= hp)
            .map(|compare| 1 + (self.linear_h(compare) + line - next) % line)
            .min()
            .map(u64::from)
    }

    fn scanout_limit(&self, limit: u64) -> u16 {
        let h = self.next.hc;
        let pit = if self.pit_left == 0 {
            limit
        } else {
            self.pit_left - 1
        };
        let clocks = self.reg(HP).saturating_sub(h & HP_MASK);
        let compares = [0x38, 0x3a, 0x3c]
            .into_iter()
            .map(|offset| self.reg(offset))
            .filter(|&compare| compare >= h);
        let linear = self.linear_h(h);
        let blanking = [0x30, 0x32]
            .into_iter()
            .map(|offset| self.linear_h(self.reg(offset)))
            .filter(|&compare| compare > linear)
            .map(|compare| h + (compare - linear));
        compares.chain(blanking).fold(
            clocks.min(u16::try_from(limit.min(pit)).unwrap_or(u16::MAX)),
            |left, compare| left.min(compare - h),
        )
    }

    fn pixel_code(&mut self, mode: u16) -> u32 {
        if self.word.is_some() {
            self.active_pixel(mode).encode().0
        } else {
            let [green, red] = self.reg(0x2a).to_be_bytes();
            let blue = self.reg(0x2c).to_be_bytes()[1];
            JagSample::Rgb([red, green, blue]).encode().0
        }
    }

    fn dot_code(&self, blank: bool) -> u32 {
        if blank {
            JagSample::Blank.encode().0
        } else {
            self.active_code
        }
    }

    fn open_dot(&mut self, start: u64, raster: u16, blank: bool, mode: u16) {
        self.active_code = self.pixel_code(mode);
        self.dot = Some(Dot {
            start,
            raster,
            code: self.dot_code(blank),
        });
    }

    fn held_dot_clocks(&self, mode: u16, limit: u64) -> u8 {
        let h = self.next.hc;
        let h_in_half = h & HP_MASK;
        let Some((dot, field)) = self.dot.zip(self.field) else {
            return 0;
        };
        // The first edge of the half can assert VI. Its last edge can
        // finish the field or a line and close the dot.
        if h_in_half == 0 || self.clocks_left == 0 {
            return 0;
        }
        let v = self.next.vc & VP_MASK;
        let raster = if field.prefix == 0 {
            v / 2
        } else {
            v.div_ceil(2)
        };
        let unsupported = mode & 6 == 4;
        let code = if unsupported || self.blank(h, v) {
            JagSample::Blank.encode().0
        } else {
            self.active_code
        };
        if dot.code != code || dot.raster != raster || unsupported && field.complete {
            return 0;
        }
        let mut clocks = u16::from(self.clocks_left).min(self.reg(HP).saturating_sub(h_in_half));
        for offset in [0x38, 0x3a, 0x3c] {
            let compare = self.reg(offset);
            if compare >= h {
                clocks = clocks.min(compare - h);
            }
        }
        let linear = self.linear_h(h);
        for offset in [0x30, 0x32] {
            let compare = self.linear_h(self.reg(offset));
            if compare > linear {
                clocks = clocks.min(compare - linear);
            }
        }
        clocks.to_le_bytes()[0].min(u8::try_from(limit).unwrap_or(u8::MAX))
    }

    fn linear_h(&self, h: u16) -> u16 {
        (h & HP_MASK)
            + if h & HC_HALF == 0 {
                0
            } else {
                self.reg(HP) + 1
            }
    }

    fn finish_dot(&mut self, at: u64, video: &mut impl FrameSink) {
        if let Some(dot) = self
            .dot
            .take()
            .filter(|dot| dot.start < at && video.wants_pixels())
        {
            video.span(
                Span {
                    raster: dot.raster,
                    start: dot.start,
                    period: at - dot.start,
                },
                &[top_bus::av::PixelCode(dot.code)],
            );
        }
    }

    fn end_segment(&mut self) {
        let mode = self.reg(VMODE);
        if self.word.take().is_some() && mode & 0x80 != 0 && matches!(mode & 6, 0 | 6) {
            let bg = self.reg(0x58);
            self.buffers[usize::from(self.scan_b)].fill(bg);
        }
    }

    fn active_pixel(&mut self, mode: u16) -> JagSample {
        let Some(word) = &mut self.word else {
            return JagSample::Blank;
        };
        let row = &self.buffers[usize::from(self.scan_b)];
        let index = usize::from(*word);
        let mode_number = (mode >> 1) & 3;
        let paired = matches!(mode_number, 1 | 2);
        *word = (*word + if paired { 2 } else { 1 }).min(WORDS);
        let Some(&first) = row.get(index) else {
            return JagSample::Blank;
        };
        match mode_number {
            1 => {
                let [g, r] = first.to_be_bytes();
                let b = row
                    .get(index + 1)
                    .copied()
                    .unwrap_or_default()
                    .to_be_bytes()[1];
                JagSample::Rgb([r, g, b])
            }
            2 => JagSample::Blank,
            _ if mode & 0x106 == 0x100 => JagSample::Mixed(first),
            0 => JagSample::Cry16(first),
            _ => JagSample::Rgb16(first),
        }
    }

    fn blank(&self, h: u16, v: u16) -> bool {
        wrapped(
            self.linear_h(h),
            self.linear_h(self.reg(0x30)),
            self.linear_h(self.reg(0x32)),
        ) || wrapped(v, self.reg(0x40), self.reg(0x42))
    }

    fn open_field(&self, at: u64, v: u16, second_half: bool) -> Field {
        let aligned = v == 0 && self.beam.hc & HP_MASK == 0;
        Field {
            index: self.closed.map_or(0, |f| f.index.saturating_add(1)),
            start: at,
            odd: self.beam.vc & VC_FIELD != 0,
            interlaced: self.reg(VP) & 1 == 0,
            prefix: if second_half { self.reg(HP) + 1 } else { 0 },
            complete: aligned,
            aligned,
            ..Field::default()
        }
    }

    /// Sample and advance one VCLK edge. True raises the Tom video IRQ.
    /// An emitted dot can begin before the latest host cut when that cut
    /// bisected its hold interval. Its stored value survives a save/restore.
    pub fn tick(&mut self, at: u64, period: u64, video: &mut impl FrameSink) -> bool {
        let mode = self.reg(VMODE);
        if mode & 1 == 0 {
            self.finish_dot(at, video);
            if let Some(field) = &mut self.field {
                field.complete = false;
            }
            return false;
        }
        self.beam = self.next;
        let h = self.beam.hc;
        let v = self.beam.vc & VP_MASK;
        let second = h & HC_HALF != 0;
        let phase = self.field.unwrap_or_else(|| self.open_field(at, v, second));
        let raster = if phase.prefix == 0 {
            v / 2
        } else {
            v.div_ceil(2)
        };

        let hdb = h == self.reg(0x38) || h == self.reg(0x3a);
        let hde = h == self.reg(0x3c);
        if hdb || hde {
            self.end_segment();
        }
        if hdb {
            self.scan_b = !self.scan_b;
            let visible = wrapped(v, self.reg(0x46), self.reg(0x48));
            self.pass_start = visible.then_some(at);
            self.word = visible.then_some(0);
        }

        let new_dot = self.clocks_left == 0 || hdb || hde;
        if new_dot {
            self.active_code = self.pixel_code(mode);
            self.clocks_left = ((mode >> 9) & 7).to_le_bytes()[0] + 1;
        }
        let unsupported = mode & 6 == 4;
        let code = if unsupported || self.blank(h, v) {
            JagSample::Blank.encode().0
        } else {
            self.active_code
        };
        if new_dot
            || self
                .dot
                .is_none_or(|dot| dot.code != code || dot.raster != raster)
        {
            self.finish_dot(at, video);
            self.dot = Some(Dot {
                start: at,
                raster,
                code,
            });
        }
        self.clocks_left -= 1;
        let mut field = Field {
            complete: phase.complete && !unsupported,
            ..phase
        };
        let at_half_end = h & HP_MASK >= self.reg(HP);
        let at_field_end = at_half_end && v >= self.reg(VP);
        if at_half_end {
            self.next.hc = (h ^ HC_HALF) & HC_HALF;
            self.next.vc = if at_field_end {
                (self.beam.vc & VC_FIELD) ^ if self.reg(VP) & 1 == 0 { VC_FIELD } else { 0 }
            } else {
                self.beam.vc + 1
            };
            if second || at_field_end {
                self.finish_dot(at.saturating_add(period), video);
            }
            if second {
                self.clocks_left = 0;
                self.end_segment();
            }
        } else {
            self.next.hc += 1;
        }
        if at_field_end {
            field.end = at.saturating_add(period);
            self.previous = self.closed.replace(field);
            self.field = None;
        } else {
            self.field = Some(field);
        }
        h & HP_MASK == 0 && v == self.reg(0x4e)
    }

    /// Field boundaries from the raster tick just sampled.
    #[must_use]
    pub fn field_edges(&self, at: u64, next: u64) -> (bool, bool) {
        let closed = self.closed.filter(|field| field.end == next);
        (
            self.field.or(closed).is_some_and(|field| field.start == at),
            closed.is_some(),
        )
    }

    /// Metadata for the most recently closed field. The closing cut is
    /// exclusive. The caller must also have captured all its spans.
    #[must_use]
    pub fn field_info(&self, cut: u64, pal: bool, period: u64) -> Option<FieldInfo> {
        let field = self.closed_at(cut)?;
        Some(FieldInfo {
            index: field.index,
            complete: field.complete,
            aperture: Aperture::FullRaster,
            standard: if pal {
                VideoStandard::Pal
            } else {
                VideoStandard::Ntsc
            },
            start: field.start,
            end: field.end,
            parity: if !field.interlaced {
                Parity::Progressive
            } else if field.odd {
                Parity::Odd
            } else {
                Parity::Even
            },
            aligned: field.aligned,
            start_cut: (field.prefix != 0).then(|| FieldCut {
                raster: 0,
                offset: u64::from(field.prefix).saturating_mul(period),
                line_ticks: (2 * u64::from(field.prefix)).saturating_mul(period),
            }),
        })
    }

    pub fn reset(&mut self, pal: bool, at: u64) {
        let closed = self.closed_at(at);
        *self = Self::new(pal);
        self.closed = closed;
    }

    fn closed_at(&self, cut: u64) -> Option<Field> {
        self.closed
            .filter(|field| field.end <= cut)
            .or(self.previous)
    }

    /// Predict the next exclusive field cut with the current timing registers.
    #[must_use]
    pub fn field_timing(&self, cut: u64, period: NonZeroU64) -> Option<(u64, u64)> {
        let completed = self.closed_at(cut).map_or(0, |f| f.index.saturating_add(1));
        if let Some(field) = self.closed.filter(|f| f.end > cut) {
            return Some((field.end, completed));
        }
        if self.reg(VMODE) & 1 == 0 {
            return None;
        }
        let period = period.get();
        let next_edge = cut.div_ceil(period).checked_mul(period)?;
        let hp = self.reg(HP);
        let vc = self.next.vc & VP_MASK;
        let in_half = u64::from(hp.saturating_sub(self.next.hc & HP_MASK)) + 1;
        let remaining_halves = u64::from(self.reg(VP).saturating_sub(vc));
        let ticks = in_half + remaining_halves * (u64::from(hp) + 1);
        let end = next_edge.checked_add(ticks.checked_mul(period)?)?;
        (end < u64::MAX).then_some((end, completed))
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        [self.beam, self.next]
            .iter()
            .all(|b| b.hc <= VP_MASK && b.vc <= (VC_FIELD | VP_MASK))
            && self.reg(HP) <= HP_MASK
            && self.reg(VP) <= VP_MASK
            && self.clocks_left < 8
            && self.word.is_none_or(|word| word <= WORDS)
            && self.pit_left <= self.pit_reload()
    }
}

fn wrapped(at: u16, start: u16, end: u16) -> bool {
    if start <= end {
        (start..end).contains(&at)
    } else {
        at >= start || at < end
    }
}

#[cfg(test)]
mod tests;
