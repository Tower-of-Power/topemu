// SPDX-License-Identifier: MPL-2.0
use top_state::Pod;

/// Savestate chunk identifier for the Mikey LCD controller (`LXLC`).
pub const LCD_CHUNK: [u8; 4] = *b"LXLC";
/// Savestate chunk version for `LXLC`.
pub const LCD_VERSION: u16 = 1;

/// Canonical Atari Lynx LCD width in pixels.
pub const LCD_WIDTH: u8 = 160;
/// Canonical Atari Lynx LCD height in visible lines.
pub const LCD_HEIGHT: u8 = 102;
/// Master ticks (16 MHz) per pixel transfer on the LCD data bus.
pub const PIXEL_TICKS: u32 = 12;
/// Fixed active LCD transfer duration per visible line (`160 * 12` ticks = `120 us`).
pub const ACTIVE_LINE_TICKS: u32 = 1_920;
/// Number of 16-pixel DMA groups per visible line (`G0..G9`).
pub const DMA_GROUPS: u8 = 10;
/// Master ticks between consecutive regular LCD DMA bursts (`16 * 12`).
pub const DMA_GROUP_TICKS: u32 = 192;
/// Master ticks after group start before the next regular DMA burst fires.
pub const DMA_BURST_OFFSET: u32 = 12;
/// Bus occupation in master ticks for each enabled 8-byte LCD DMA burst.
pub const DMA_BURST_TICKS: u8 = 28;
/// Bus occupation in master ticks for a standalone DRAM refresh stall.
pub const REFRESH_TICKS: u8 = 4;
/// Master ticks per `PBKUP` `P4/H` quantization step (`3.75 us`).
pub const PBKUP_STEP_TICKS: u32 = 60;
/// Fixed lead-in offset for the `P4/H` pulse formula (`8 + (PBKUP + 1) * 60`).
pub const PBKUP_BASE_TICKS: u32 = 8;

const DISPCTL_DMA_ENABLE: u8 = 1 << 0;
const DISPCTL_FLIP: u8 = 1 << 1;
const DISPCTL_MASK: u8 = 0x0f;

/// One canonical timed pixel emitted by Mikey's LCD shift-out in Phase 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LcdPixel {
    /// Visible raster row (`0..=101`).
    pub raster: u8,
    /// Horizontal pixel column (`0..=159`).
    pub x: u8,
    /// Resolved 12-bit `$GBR` colour code (`bits 11..8 = G`, `7..4 = B`, `3..0 = R`),
    /// or `0` when `blank` is true.
    pub gbr: u16,
    /// True when Lynx I forced-low `REST` blanks the panel (`SOURCE_BLANK`).
    pub blank: bool,
}

/// Bus mastership claim produced in Phase 5 by LCD DMA or standalone DRAM refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusClaim {
    /// Master ticks claimed on DRAM (`0`, `4`, or `28`).
    pub ticks: u8,
    /// True when this claim is an enabled 28-tick LCD DMA burst (stolen from Suzy).
    pub lcd_dma: bool,
}

impl BusClaim {
    /// No DRAM bus claim on this master tick.
    pub const NONE: Self = Self {
        ticks: 0,
        lcd_dma: false,
    };
    /// Enabled 8-byte LCD DMA burst claiming 28 master ticks.
    pub const LCD_DMA: Self = Self {
        ticks: DMA_BURST_TICKS,
        lcd_dma: true,
    };
    /// Standalone 256-tick DRAM refresh claiming 4 master ticks.
    pub const REFRESH: Self = Self {
        ticks: REFRESH_TICKS,
        lcd_dma: false,
    };
}

/// Mikey LCD DMA, palette, and scanout continuation persisted under chunk `LXLC` v1.
#[derive(Clone, Copy, Pod)]
#[allow(clippy::struct_excessive_bools)] // Independent LCD timing and REST latches.
pub struct Lcd {
    #[id(1)]
    control: u8,
    #[id(2)]
    pbkup: u8,
    #[id(3)]
    base: u16,
    #[id(4)]
    latched: u16,
    #[id(5)]
    address: u16,
    #[id(6)]
    green: [u8; 16],
    #[id(7)]
    bluered: [u8; 16],
    #[id(8)]
    pens: [u8; 32],
    #[id(9)]
    write_half: u8,
    #[id(10)]
    read_half: u8,
    #[id(11)]
    elapsed: u32,
    #[id(12)]
    visible: bool,
    #[id(13)]
    raster: u8,
    #[id(14)]
    visible_lines: u8,
    #[id(15)]
    initial: bool,
    #[id(16)]
    group: u8,
    #[id(17)]
    pixel: u8,
    #[id(18)]
    rest: bool,
    #[id(19)]
    released_rest: bool,
    #[id(20)]
    blanked: bool,
}

impl Lcd {
    /// Cold power-on LCD state (provisional `$FFF` palette, DMA disabled).
    pub const COLD: Self = Self {
        control: 0,
        pbkup: 0,
        base: 0,
        latched: 0,
        address: 0,
        green: [0x0f; 16],
        bluered: [0xff; 16],
        pens: [0; 32],
        write_half: 0,
        read_half: 0,
        elapsed: 0,
        visible: false,
        raster: 0,
        visible_lines: 0,
        initial: false,
        group: 0,
        pixel: 0,
        rest: false,
        released_rest: false,
        blanked: false,
    };

    /// Construct a cold power-on LCD controller.
    #[must_use]
    pub const fn power_on() -> Self {
        Self::COLD
    }

    /// Leading non-active horizontal gap before the fixed 1,920-tick active window.
    #[must_use]
    pub const fn rendering_offset(line_ticks: u32) -> u32 {
        line_ticks.saturating_sub(ACTIVE_LINE_TICKS)
    }

    #[must_use]
    pub const fn control(&self) -> u8 {
        self.control
    }

    #[must_use]
    pub const fn pbkup(&self) -> u8 {
        self.pbkup
    }

    #[must_use]
    pub const fn dispadr(&self) -> u16 {
        self.base
    }

    #[must_use]
    pub const fn latched_dispadr(&self) -> u16 {
        self.latched
    }

    #[must_use]
    pub const fn dma_address(&self) -> u16 {
        self.address
    }

    #[must_use]
    pub const fn green(&self) -> &[u8; 16] {
        &self.green
    }

    #[must_use]
    pub const fn bluered(&self) -> &[u8; 16] {
        &self.bluered
    }

    #[must_use]
    pub fn palette_gbr(&self, pen: u8) -> u16 {
        let index = usize::from(pen & 0x0f);
        (u16::from(self.green[index] & 0x0f) << 8) | u16::from(self.bluered[index])
    }

    #[must_use]
    pub const fn pens(&self) -> &[u8; 32] {
        &self.pens
    }

    #[must_use]
    pub const fn write_half(&self) -> u8 {
        self.write_half
    }

    #[must_use]
    pub const fn read_half(&self) -> u8 {
        self.read_half
    }

    #[must_use]
    pub const fn elapsed(&self) -> u32 {
        self.elapsed
    }

    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }

    #[must_use]
    pub const fn raster(&self) -> u8 {
        self.raster
    }

    #[must_use]
    pub const fn visible_lines(&self) -> u8 {
        self.visible_lines
    }

    #[must_use]
    pub const fn initial_fetch_pending(&self) -> bool {
        self.initial
    }

    #[must_use]
    pub const fn burst_group(&self) -> u8 {
        self.group
    }

    #[must_use]
    pub const fn pixel(&self) -> u8 {
        self.pixel
    }

    #[must_use]
    pub const fn rest(&self) -> bool {
        self.rest
    }

    #[must_use]
    pub const fn blanked(&self) -> bool {
        self.blanked
    }

    #[must_use]
    pub const fn dma_enabled(&self) -> bool {
        self.control & DISPCTL_DMA_ENABLE != 0
    }

    #[must_use]
    pub const fn flipped(&self) -> bool {
        self.control & DISPCTL_FLIP != 0
    }

    /// Active visible lines with `DISPCTL.0 = 1` coalesce 256-tick DRAM refresh
    /// into their 192-tick LCD DMA bursts.
    #[must_use]
    pub const fn coalesces_refresh(&self) -> bool {
        self.visible && self.dma_enabled()
    }

    /// Horizontal sync `P4/H` position on the 60-tick grid (`8 + (PBKUP + 1) * 60`).
    #[must_use]
    pub fn p4h_tick(&self) -> u32 {
        PBKUP_BASE_TICKS + (u32::from(self.pbkup) + 1) * PBKUP_STEP_TICKS
    }

    /// Visible line fragment at an exclusive cut: `(raster, elapsed, line_ticks)`.
    #[must_use]
    pub const fn visible_cut(&self, line_ticks: u32) -> Option<(u8, u32, u32)> {
        if self.visible && self.elapsed < line_ticks {
            Some((self.raster, self.elapsed, line_ticks))
        } else {
            None
        }
    }

    pub(crate) const fn write_control(&mut self, data: u8) {
        self.control = data & DISPCTL_MASK;
    }

    pub(crate) const fn write_pbkup(&mut self, data: u8) {
        self.pbkup = data;
    }

    pub(crate) fn write_dispadr_lo(&mut self, data: u8) {
        self.base = (self.base & 0xff00) | u16::from(data);
    }

    pub(crate) fn write_dispadr_hi(&mut self, data: u8) {
        self.base = (self.base & 0x00ff) | (u16::from(data) << 8);
    }

    #[must_use]
    pub(crate) fn read_green(&self, pen: u8) -> u8 {
        self.green[usize::from(pen & 0x0f)]
    }

    pub(crate) fn write_green(&mut self, pen: u8, data: u8) {
        self.green[usize::from(pen & 0x0f)] = data & 0x0f;
    }

    #[must_use]
    pub(crate) fn read_bluered(&self, pen: u8) -> u8 {
        self.bluered[usize::from(pen & 0x0f)]
    }

    pub(crate) fn write_bluered(&mut self, pen: u8, data: u8) {
        self.bluered[usize::from(pen & 0x0f)] = data;
    }

    pub(crate) const fn note_rest_released(&mut self, released: bool) {
        self.released_rest |= released;
    }

    /// Phase 3 horizontal-blank / vertical-phase transition executed at Timer 0
    /// terminal borrow using pre-decrement `TIM2CNT`. Returns `true` on `VBlank`
    /// line 0 entry (the canonical field edge).
    pub(crate) fn on_line_start(
        &mut self,
        tim2_backup: u8,
        tim2_count: u8,
        forced_rest: bool,
        lynx_ii: bool,
    ) -> bool {
        self.elapsed = 0;
        self.group = 0;
        self.pixel = 0;
        let first = tim2_backup.saturating_sub(2).min(LCD_HEIGHT);
        self.visible_lines = first;
        self.visible = (1..=first).contains(&tim2_count);
        self.initial = self.visible && tim2_count == first;
        self.raster = first.saturating_sub(tim2_count);
        if self.initial {
            self.address = self.latched | if self.flipped() { 3 } else { 0 };
            self.write_half = 0;
            self.read_half = 0;
        } else if self.visible {
            self.read_half = self.write_half ^ 1;
        }
        if tim2_count == 0 {
            self.rest = true;
            self.blanked = !lynx_ii && !self.released_rest && forced_rest;
            self.released_rest = !forced_rest;
            true
        } else {
            if tim2_count == tim2_backup {
                self.rest = false;
            } else if tim2_backup.checked_sub(1) == Some(tim2_count) {
                self.latched = self.base & !3;
            } else if self.visible && tim2_count == first - 1 {
                self.rest = true;
            }
            false
        }
    }

    /// Phase 2 pixel shift-out on the 12-tick grid. Reads the already-buffered
    /// 4-bit pen from the active FIFO half and resolves it through the live
    /// `GREEN0–F`/`BLUERED0–F` palette before same-tick DMA refills or CPU
    /// palette writes.
    pub(crate) fn tick_pixel(&mut self, line_ticks: u32) -> Option<LcdPixel> {
        if !self.visible || self.initial || self.pixel >= LCD_WIDTH {
            return None;
        }
        let due =
            Self::rendering_offset(line_ticks).saturating_add(u32::from(self.pixel) * PIXEL_TICKS);
        if self.elapsed < due {
            return None;
        }
        let x = self.pixel;
        let index = usize::from(self.read_half) * 16 + usize::from(x & 15);
        let pen = self.pens[index] & 0x0f;
        self.pixel += 1;
        if self.pixel.trailing_zeros() >= 4 {
            self.read_half ^= 1;
        }
        let gbr = if self.blanked {
            0
        } else {
            self.palette_gbr(pen)
        };
        Some(LcdPixel {
            raster: self.raster,
            x,
            gbr,
            blank: self.blanked,
        })
    }

    fn burst(&mut self, mut read: impl FnMut(u16) -> u8) -> BusClaim {
        let start = usize::from(self.write_half) * 16;
        self.write_half ^= 1;
        if !self.dma_enabled() {
            self.pens[start..start + 16].fill(0);
            return BusClaim::NONE;
        }
        let flip = self.flipped();
        for pair in self.pens[start..start + 16].chunks_exact_mut(2) {
            let byte = read(self.address);
            if flip {
                self.address = self.address.wrapping_sub(1);
                pair.copy_from_slice(&[byte & 0x0f, byte >> 4]);
            } else {
                self.address = self.address.wrapping_add(1);
                pair.copy_from_slice(&[byte >> 4, byte & 0x0f]);
            }
        }
        BusClaim::LCD_DMA
    }

    /// Ticks until the next LCD pixel emission or DMA burst (`0` if due now,
    /// `u64::MAX` if no further LCD event occurs on this line).
    #[must_use]
    pub(crate) fn next_event_ticks(&self, line_ticks: u32) -> u64 {
        if self.initial {
            return 0;
        }
        if !self.visible {
            return u64::MAX;
        }
        let offset = Self::rendering_offset(line_ticks);
        let pixel_dt = if self.pixel < LCD_WIDTH {
            offset
                .saturating_add(u32::from(self.pixel) * PIXEL_TICKS)
                .saturating_sub(self.elapsed)
        } else {
            u32::MAX
        };
        let dma_dt = if self.group < DMA_GROUPS {
            offset
                .saturating_add(DMA_BURST_OFFSET)
                .saturating_add(DMA_GROUP_TICKS * u32::from(self.group))
                .saturating_sub(self.elapsed)
        } else {
            u32::MAX
        };
        if pixel_dt == u32::MAX && dma_dt == u32::MAX {
            u64::MAX
        } else {
            u64::from(pixel_dt.min(dma_dt))
        }
    }

    pub(crate) const fn fast_forward(&mut self, ticks: u32) {
        self.elapsed = self.elapsed.wrapping_add(ticks);
    }

    /// Phase 5 LCD DMA burst check (line-0 initial fetch and ten 192-tick
    /// regular bursts, where burst `k = 9` prefetches `G0` of the next visible
    /// line) plus per-line elapsed tick advancement.
    pub(crate) fn tick_dma(&mut self, line_ticks: u32, read: impl FnMut(u16) -> u8) -> BusClaim {
        let offset = Self::rendering_offset(line_ticks);
        let initial = core::mem::take(&mut self.initial);
        let regular = self.visible
            && self.group < DMA_GROUPS
            && self.elapsed
                >= offset
                    .saturating_add(DMA_BURST_OFFSET)
                    .saturating_add(DMA_GROUP_TICKS * u32::from(self.group));
        self.group += u8::from(regular);
        self.elapsed = self.elapsed.wrapping_add(1);
        if initial || regular {
            self.burst(read)
        } else {
            BusClaim::NONE
        }
    }

    /// Validate all `LXLC` v1 scalar invariants before committing a loaded state.
    #[must_use]
    pub fn valid(&self, lynx_ii: bool) -> bool {
        self.control <= DISPCTL_MASK
            && self.latched.trailing_zeros() >= 2
            && self.write_half <= 1
            && self.read_half <= 1
            && self.raster <= LCD_HEIGHT
            && self.visible_lines <= LCD_HEIGHT
            && (!self.visible || self.raster < self.visible_lines)
            && (!self.initial
                || (self.visible
                    && self.raster == 0
                    && self.group == 0
                    && self.pixel == 0
                    && self.elapsed == 0
                    && self.write_half == 0
                    && self.read_half == 0))
            && self.group <= DMA_GROUPS
            && self.pixel <= LCD_WIDTH
            && (!lynx_ii || !self.blanked)
            && self.pens.iter().all(|&pen| pen < 16)
            && self.green.iter().all(|&g| g < 16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE_60HZ: u32 = 2_544;

    #[test]
    fn line_zero_fetch_ten_groups_prefetch_and_pixel_cadence() {
        let mut lcd = Lcd::power_on();
        lcd.write_control(0x0d);
        lcd.write_pbkup(41);
        lcd.write_dispadr_lo(0x03); // Low 2 bits must be masked on VBlank line 2 latch.
        lcd.write_dispadr_hi(0x20);
        for pen in 0..16u8 {
            lcd.write_green(pen, pen);
            lcd.write_bluered(pen, (pen << 4) | (15 - pen));
        }

        assert!(lcd.on_line_start(104, 0, false, true)); // VBlank 0
        assert!(!lcd.on_line_start(104, 104, false, true)); // VBlank 1
        assert!(!lcd.rest());
        assert!(!lcd.on_line_start(104, 103, false, true)); // VBlank 2 -> latch
        assert_eq!(lcd.latched_dispadr(), 0x2000);

        // Visible line 0 start.
        assert!(!lcd.on_line_start(104, 102, false, true));
        assert!(lcd.initial_fetch_pending());
        assert_eq!(lcd.dma_address(), 0x2000);

        let mut bursts = [0u32; 11];
        let mut burst_count = 0usize;
        let mut pixel_ticks = [0u32; 160];
        let mut pixels = [0u16; 160];
        let mut pixel_count = 0usize;

        for tick in 0..LINE_60HZ {
            if let Some(px) = lcd.tick_pixel(LINE_60HZ) {
                assert_eq!(px.raster, 0);
                assert_eq!(usize::from(px.x), pixel_count);
                assert!(!px.blank);
                pixel_ticks[pixel_count] = tick;
                pixels[pixel_count] = px.gbr;
                pixel_count += 1;
            }
            let claim = lcd.tick_dma(LINE_60HZ, |addr| {
                let off = addr.wrapping_sub(0x2000);
                let hi = (off & 0x0f).to_le_bytes()[0];
                let lo = ((off + 1) & 0x0f).to_le_bytes()[0];
                (hi << 4) | lo
            });
            if claim.ticks != 0 {
                assert_eq!(claim, BusClaim::LCD_DMA);
                bursts[burst_count] = tick;
                burst_count += 1;
            }
        }

        assert_eq!(burst_count, 11);
        assert_eq!(
            bursts,
            [
                0, 636, 828, 1_020, 1_212, 1_404, 1_596, 1_788, 1_980, 2_172, 2_364
            ]
        );
        assert_eq!(pixel_count, 160);
        assert_eq!(pixel_ticks[0], 624);
        assert_eq!(pixel_ticks[1], 636);
        assert_eq!(pixel_ticks[159], 2_532);
        for i in 1..160 {
            assert_eq!(pixel_ticks[i] - pixel_ticks[i - 1], PIXEL_TICKS);
        }
        // Line 0 consumed 80 bytes (G0..G9) plus 8 prefetched bytes for Line 1 G0 = 88.
        assert_eq!(lcd.dma_address(), 0x2000 + 88);
        assert_eq!(pixels[0], lcd.palette_gbr(0));
        assert_eq!(pixels[1], lcd.palette_gbr(1));
        assert_eq!(pixels[158], lcd.palette_gbr(0x4f & 0x0f));
        assert_eq!(pixels[159], lcd.palette_gbr(0x50 & 0x0f));
        assert_eq!(lcd.p4h_tick(), 2_528);

        // Visible line 1 starts with NO initial fetch; G0 already came from line 0 burst k=9.
        assert!(!lcd.on_line_start(104, 101, false, true));
        assert!(lcd.rest());
        assert!(!lcd.initial_fetch_pending());
        for tick in 0..=624 {
            if let Some(px) = lcd.tick_pixel(LINE_60HZ) {
                assert_eq!(tick, 624);
                assert_eq!(px.raster, 1);
                assert_eq!(px.x, 0);
                // Byte 80 = 0x2050 -> hi nibble = 80 & 0xf = 0.
                assert_eq!(px.gbr, lcd.palette_gbr(0));
            }
            // Memory changed AFTER line 0 burst k=9 must not affect prefetched line 1 G0.
            let claim = lcd.tick_dma(LINE_60HZ, |_| 0xff);
            assert_eq!(claim, BusClaim::NONE);
        }
    }

    #[test]
    fn dispctl_flip_and_dma_disable_semantics() {
        let mut lcd = Lcd::power_on();
        lcd.write_control(0x0f); // DMA_ENABLE | FLIP | FOURBIT | COLOR
        lcd.write_dispadr_lo(0xbc);
        lcd.write_dispadr_hi(0x3f);
        lcd.write_green(0x03, 0x0a);
        lcd.write_bluered(0x03, 0xbc);
        lcd.write_green(0x0c, 0x05);
        lcd.write_bluered(0x0c, 0x67);

        assert!(!lcd.on_line_start(104, 103, false, true));
        assert_eq!(lcd.latched_dispadr(), 0x3fbc);
        assert!(!lcd.on_line_start(104, 102, false, true));
        assert_eq!(lcd.dma_address(), 0x3fbf);

        // Initial flipped fetch reads $3FBF downward and emits low nibble first.
        let claim = lcd.tick_dma(LINE_60HZ, |addr| if addr == 0x3fbf { 0xc3 } else { 0x00 });
        assert_eq!(claim, BusClaim::LCD_DMA);
        assert_eq!(lcd.dma_address(), 0x3fb7);
        assert_eq!(lcd.pens()[0], 0x03);
        assert_eq!(lcd.pens()[1], 0x0c);

        // Disabling DMA clears pen buffer to pen 0 with zero bus cost and no refresh coalescing.
        lcd.write_control(0x0c);
        assert!(!lcd.coalesces_refresh());
        let mut saw_burst = false;
        for _ in 1..LINE_60HZ {
            let claim = lcd.tick_dma(LINE_60HZ, |_| panic!("DMA must not read DRAM when off"));
            if claim.ticks != 0 {
                saw_burst = true;
            }
        }
        assert!(!saw_burst);
        assert!(lcd.pens().iter().all(|&p| p == 0));
    }

    #[test]
    fn tim2bkup_visible_lines_and_lynx_i_rest_blanking() {
        let mut lcd = Lcd::power_on();
        // TIM2BKUP <= 2 yields zero visible lines.
        assert!(!lcd.on_line_start(2, 1, false, false));
        assert!(!lcd.visible());
        assert_eq!(lcd.visible_lines(), 0);

        // TIM2BKUP = 52 yields 50 visible lines (counters 50..=1).
        assert!(!lcd.on_line_start(52, 50, false, false));
        assert!(lcd.visible());
        assert_eq!(lcd.visible_lines(), 50);
        assert_eq!(lcd.raster(), 0);

        // Forced-low REST blanks Lynx I but not Lynx II.
        let mut l1 = Lcd::power_on();
        assert!(l1.on_line_start(104, 0, true, false));
        assert!(l1.blanked());
        assert!(l1.valid(false));
        assert!(!l1.valid(true));

        let mut l2 = Lcd::power_on();
        assert!(l2.on_line_start(104, 0, true, true));
        assert!(!l2.blanked());
        assert!(l2.valid(true));
    }

    #[test]
    fn pbkup_grid_for_50_60_75hz() {
        let mut lcd = Lcd::power_on();
        for (pbkup, expected) in [(49, 3_008), (41, 2_528), (32, 1_988)] {
            lcd.write_pbkup(pbkup);
            assert_eq!(lcd.p4h_tick(), expected);
        }
    }
}
