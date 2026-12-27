// SPDX-License-Identifier: MPL-2.0
//! Lisa as one chip: her registers, pipeline delays and the state of her parts.
//!
//! Data that DMA brings has up to 64 bits, by `FMODE`, and comes through
//! [`Lisa::plane_data`] and [`Lisa::sprite_data`]. Every other write has one
//! word and comes through [`Lisa::write`]. Each colour clock runs
//! [`Lisa::step_slot`] (eight calls to [`Lisa::step_pixel`]), applying every
//! delayed register effect from [`super::pipeline`] at its super-high-resolution
//! pixel boundary.
//!
//! # Behaviour and quirks
//!
//! 1. `LISAID` reads `$F8` in the low byte. The high byte comes from the
//!    serial mouse bus, which this console does not use; it is 0 here.
//!    (Official \[2]; single source \[9] `custom.cpp:2339-2351` for the 0.)
//! 2. A write to a data register of a sprite or a plane by the processor or the
//!    Copper repeats its word through the width of the register, quirk 9 of
//!    [`super::shift`] and quirk 8 of [`super::sprite`]. Repetition uses the
//!    active `FMODE` when the write reaches its pipeline stage.
//! 3. Register writes enter [`super::pipeline::Pipeline`] and take effect on
//!    display state after their R-5 delays (`U-4902`). `BPLCON2` and `BPLCON3`
//!    also latch immediately on the bus so a `COLORxx` write or `RDRAM` read in
//!    the next colour clock sees the new bank, `LOCT` and `RDRAM` bits (quirks
//!    8 and 9 of [`super`]).
//! 4. Line strobes (`STREQU`, `STRVBL`, `STRHOR`) schedule a horizontal counter
//!    reset and [`Window::begin_line`] 32 super-high-resolution pixels (4
//!    colour clocks) later using a 33-bit shift mask (`line_reset`), keeping
//!    Lisa's counter aligned with `2c - 6` low-resolution pixels per [`super`]
//!    without dropping overlapping strobes on short programmed lines
//!    (`HTOTAL` 0 to 3). `STRLONG` does not schedule a reset because Alice
//!    already moves the closing strobe from `$E2` to `$E3` on long lines.
//!
//! 5. The output tap samples the colour and active resolution together,
//!    after the writes due on this crystal edge. A selected sprite can
//!    supply a finer grid than the planes. Blanking masks the sprite too,
//!    so blank intervals retain the plane clock.
//!    (Output convention, ADR-0057 §6. See [`super::shift`] and
//!    [`super::sprite`] for the two clocks.)
//! 6. With `ECSENA` and `EXTBLKEN`, the low byte of `HBSTRT` / `HBSTOP`
//!    counts colour clocks and bits 10–8 select the crystal within one.
//!    Otherwise the comparators use $10 and $5D in low-resolution units.
//!    They see the position one low-resolution pixel ahead. A black border
//!    is still driven outside blanking. (Official \[2] for the registers,
//!    single source \[9] for fixed positions and phase. See `U-4996`.)
//!
//! # Known unknowns
//!
//! - `U-4902` covers pipeline delays. `U-4996` covers blanking at the DAC.
//!
//! # References
//!
//! - \[2] AA chip set specification, `BPLCON0`, `BPLCON3`, `HBSTRT`, `HBSTOP`.
//! - \[9] `WinUAE` at the revision in the crate header, `drawing.cpp:3192-3224`,
//!   `3273-3274`, `5198-5294`, `7070-7126`. Identification in `custom.cpp:2339-2351`.

use top_state::pod_struct;

use super::collision::Collision;
use super::color::Look;
use super::pipeline::{
    DELAY_BPL_DATA, DELAY_BPL1_PLANES, DELAY_BPL1_SPRITES, DELAY_BPLAM, DELAY_BPLCON, DELAY_COLOR,
    DELAY_DIW, DELAY_EHB, DELAY_FMODE, DELAY_LINE_RESET, DELAY_SPRITE_ARM, DELAY_SPRITE_BANK,
    DELAY_SPRITE_DATA, DELAY_SPRITE_POS, Pipeline, PipelineEntry, WriteKind,
};
use super::priority::Order;
use super::shift::{self, Shifters};
use super::sprite::{self, Sprites};
use super::window::{Border, Window};
use super::{BPLCON3_RESET, BPLCON4_RESET, DPF, HAM, KILLEHB, Palette, RDRAM, plane_count};
use crate::beam::BeamRegisters;
use crate::joy::JoyCounters;
use crate::regs::Reg;

/// `LISAID` of this chip (quirk 1).
pub const IDENTIFICATION: u16 = 0x00F8;

/// One crystal period at the output, before the board gates vertical blank.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dot {
    /// Colour before blanking, in `0x00RR_GGBB` form.
    pub rgb: u32,
    /// Native dot period in crystals (1, 2 or 4) while driving RGB.
    pub clocks: u8,
    /// Plane period in crystals, including where blanking hides a sprite.
    pub plane_clocks: u8,
    position: u16,
    programmed: bool,
}

impl Dot {
    /// Is the horizontal blank gate closed at this position? See quirk 6.
    #[must_use]
    pub fn hblank(self, beam: &BeamRegisters) -> bool {
        let decode = |value: u16| ((value & 0xFF) << 3) | ((value >> 8) & 7);
        let (start, stop) = if self.programmed {
            (decode(beam.hbstrt), decode(beam.hbstop))
        } else {
            (0x10 * 4, 0x5D * 4)
        };
        let at = (self.position + 4) & 0x07FF;
        if start > stop {
            at >= start || at < stop
        } else {
            (start..stop).contains(&at)
        }
    }
}

/// The state of the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lisa {
    /// The chipset revision, 2 for this chip. Other revisions are not modelled.
    pub revision: u8,
    /// Active display `BPLCON0` to `BPLCON4`.
    pub control: [u16; 5],
    /// Active display `FMODE`.
    pub fmode: u16,
    /// The colour table (bus-side; pending visual updates live in
    /// [`Self::pipeline`]).
    pub palette: Palette,
    /// The bit planes.
    pub shifters: Shifters,
    /// The sprites.
    pub sprites: Sprites,
    /// The collision registers.
    pub collision: Collision,
    /// The display window.
    pub window: Window,
    /// The counters of the controller ports.
    pub joy: JoyCounters,
    /// Bus-side `BPLCON2` used by `COLORxx` writes and `RDRAM` reads.
    pub bus_bplcon2: u16,
    /// Bus-side `BPLCON3` used by `COLORxx` writes and `RDRAM` reads.
    pub bus_bplcon3: u16,
    /// Delayed extra-half-brite condition from `BPLCON0` (six planes, neither
    /// HAM nor dual playfield).
    pub ehb_planes: bool,
    /// Delayed extra-half-brite disable from `BPLCON2` (`KILLEHB`).
    pub ehb_kill: bool,
    /// Horizontal counter in super-high-resolution (35 ns) pixels, 11 bits.
    pub counter: u16,
    /// Shift-register mask of pending line-strobe resets in super-high-
    /// resolution pixels: bit 32 is set on `STREQU`/`STRVBL`/`STRHOR` and
    /// shifts right each pixel; bit 0 resets `counter` and calls
    /// [`Window::begin_line`] before the pixel renders.
    pub line_reset: u64,
    /// Held 24-bit colour for hold-and-modify modes (`0x00RR_GGBB`).
    pub held: u32,
    /// In-flight register writes awaiting their pipeline delays.
    pub pipeline: Pipeline,
}

pod_struct!(Lisa {
    1 => revision: u8 => 2..3,
    2 => control: [u16; 5],
    3 => fmode: u16,
    4 => palette: Palette,
    5 => shifters: Shifters,
    6 => sprites: Sprites,
    7 => collision: Collision,
    8 => window: Window,
    9 => joy: JoyCounters,
    10 => bus_bplcon2: u16,
    11 => bus_bplcon3: u16,
    12 => ehb_planes: bool,
    13 => ehb_kill: bool,
    14 => counter: u16 => 0..0x0800,
    15 => line_reset: u64 => 0..0x0000_0002_0000_0000,
    16 => held: u32 => 0..0x0100_0000,
    17 => pipeline: Pipeline,
});

impl Default for Lisa {
    fn default() -> Self {
        Self::new()
    }
}

impl Lisa {
    /// The chip after reset.
    #[must_use]
    pub fn new() -> Self {
        Self {
            revision: 2,
            control: [0, 0, 0, BPLCON3_RESET, BPLCON4_RESET],
            fmode: 0,
            palette: Palette::black(),
            shifters: Shifters::default(),
            sprites: Sprites::default(),
            collision: Collision::default(),
            window: Window::default(),
            joy: JoyCounters::default(),
            bus_bplcon2: 0,
            bus_bplcon3: BPLCON3_RESET,
            ehb_planes: false,
            ehb_kill: false,
            counter: 0,
            line_reset: 0,
            held: 0,
            pipeline: Pipeline::RESET,
        }
    }

    /// Whether the chip's pipeline invariants hold (for savestate validation).
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.pipeline.is_valid()
    }

    /// Whether extra-half-brite is currently enabled at the colour stage.
    #[must_use]
    pub const fn ehb(&self) -> bool {
        self.ehb_planes && !self.ehb_kill
    }

    /// The 24-bit colour currently visible for palette entry `index`, honoring
    /// any in-flight `COLORxx` writes in FIFO order.
    #[must_use]
    pub fn visible_rgb(&self, index: u8) -> u32 {
        for entry in self.pipeline.active() {
            if entry.kind == WriteKind::Color && entry.index == index {
                return entry.low_rgb();
            }
        }
        self.palette.rgb(index)
    }

    /// Data of `plane` (0 to 7) from DMA, from the highest bit on.
    pub fn plane_data(&mut self, plane: u8, data: u64) {
        self.push_pipeline(PipelineEntry::wide(WriteKind::PlaneDma, plane & 7, data));
    }

    /// Image data of `sprite` from DMA: `SPRxDATA`, or `SPRxDATB` with
    /// `second`.
    pub fn sprite_data(&mut self, sprite: u8, second: bool, data: u64) {
        let kind = if second {
            WriteKind::SpriteDataB
        } else {
            WriteKind::SpriteDataA
        };
        self.push_pipeline(PipelineEntry::wide(kind, sprite & 7, data));
    }

    /// A register read, or `None` when Lisa does not drive the bus.
    pub fn read(&mut self, reg: Reg) -> Option<u16> {
        Some(match reg {
            Reg::JOY0DAT => self.joy.read(0),
            Reg::JOY1DAT => self.joy.read(1),
            Reg::CLXDAT => self.collision.read(),
            Reg::LISAID => IDENTIFICATION,
            _ if (0x180..0x1C0).contains(&reg.offset()) => {
                let [.., low] = reg.rga().to_be_bytes();
                return self
                    .palette
                    .read(self.bus_bplcon2, self.bus_bplcon3, low & 31);
            }
            _ => return None,
        })
    }

    /// A write of one word. Registers of the other chips are ignored.
    pub fn write(&mut self, reg: Reg, value: u16) {
        match reg {
            Reg::BPLCON0 => self.push_pipeline(PipelineEntry::word(WriteKind::BplCon0, 0, value)),
            Reg::BPLCON1 => self.push_pipeline(PipelineEntry::word(WriteKind::BplCon1, 0, value)),
            Reg::BPLCON2 => {
                self.bus_bplcon2 = value;
                self.push_pipeline(PipelineEntry::word(WriteKind::BplCon2, 0, value));
            }
            Reg::BPLCON3 => {
                self.bus_bplcon3 = value;
                self.push_pipeline(PipelineEntry::word(WriteKind::BplCon3, 0, value));
            }
            Reg::BPLCON4 => self.push_pipeline(PipelineEntry::word(WriteKind::BplCon4, 0, value)),
            Reg::FMODE => self.push_pipeline(PipelineEntry::word(WriteKind::Fmode, 0, value)),
            Reg::DIWSTRT => self.push_pipeline(PipelineEntry::word(WriteKind::DiwStrt, 0, value)),
            Reg::DIWSTOP => self.push_pipeline(PipelineEntry::word(WriteKind::DiwStop, 0, value)),
            Reg::DIWHIGH => self.push_pipeline(PipelineEntry::word(WriteKind::DiwHigh, 0, value)),
            Reg::CLXCON => self.collision.write_control(value),
            Reg::CLXCON2 => self.collision.write_control2(value),
            Reg::JOYTEST => self.joy.write_test(value),
            Reg::STREQU | Reg::STRVBL | Reg::STRHOR => {
                self.line_reset |= 1_u64 << DELAY_LINE_RESET;
            }
            _ => self.write_banked(reg, value),
        }
    }

    /// Writes to plane data, sprite registers and colour registers.
    fn write_banked(&mut self, reg: Reg, value: u16) {
        let [.., low] = reg.rga().to_be_bytes();
        match reg.offset() {
            0x110..=0x11E => {
                self.push_pipeline(PipelineEntry::word(WriteKind::PlaneWord, low & 7, value));
            }
            0x140..=0x17E => {
                let sprite = (low >> 2) & 7;
                let kind = match low & 3 {
                    0 => WriteKind::SpritePos,
                    1 => WriteKind::SpriteCtl,
                    2 => WriteKind::SpriteWordA,
                    _ => WriteKind::SpriteWordB,
                };
                self.push_pipeline(PipelineEntry::word(kind, sprite, value));
            }
            0x180..=0x1BE if self.bus_bplcon2 & RDRAM == 0 => {
                let slot = Palette::index(self.bus_bplcon3, low & 31);
                let before = self.palette.rgb(slot);
                self.palette
                    .write(self.bus_bplcon2, self.bus_bplcon3, low & 31, value);
                self.push_pipeline(PipelineEntry::color(slot, before));
            }
            _ => {}
        }
    }

    /// Advances Lisa by one super-high-resolution (35 ns) pixel, applying any
    /// register writes whose pipeline delay completes on this pixel and
    /// returning the resulting 24-bit `0x00RR_GGBB` colour.
    pub fn step_pixel(&mut self) -> u32 {
        self.step_dot().rgb
    }

    /// Advance the same pipeline as [`Self::step_pixel`] and retain the
    /// timing of the sample as well as its colour.
    pub fn step_dot(&mut self) -> Dot {
        if self.line_reset & 1 != 0 {
            self.counter = 0;
            self.window.begin_line();
        }
        if !self.pipeline.is_empty() {
            self.apply_due();
        }

        let [bplcon0, bplcon1, bplcon2, bplcon3, bplcon4] = self.control;
        let fmode = self.fmode;
        let counter = self.counter;

        let view = self.window.step(counter, Border::new(bplcon0, bplcon3));
        let planes = shift::Control::new(bplcon0, bplcon1, fmode);
        let objects = sprite::Control::new(bplcon0, bplcon3, fmode);
        let raw_pixel = self.shifters.step(counter, planes);
        let raw_sprites = self.sprites.step(counter, objects);
        let pixel = view.planes.then_some(raw_pixel);
        let sprites = if view.sprites { raw_sprites } else { 0 };
        self.collision.step(pixel, sprites, bplcon0 & DPF != 0);

        let look = Look::with_ehb(bplcon0, bplcon2, bplcon3, bplcon4, self.ehb());
        let under = if let Some(bits) = pixel {
            let mut held = self.held;
            let color = look.color_with(bits, |entry| self.visible_rgb(entry), &mut held);
            self.held = held;
            color
        } else {
            let rgb0 = self.visible_rgb(0);
            Look::border_with(rgb0, &mut self.held)
        };
        let sprite = Order::new(bplcon0, bplcon2).sprite(
            pixel.unwrap_or(0),
            sprites,
            self.sprites.attached,
            bplcon4,
        );
        let mut clocks = planes.resolution.length();
        let rgb = if let Some(entry) = sprite {
            clocks = clocks.min(objects.resolution.length());
            self.visible_rgb(entry)
        } else if view.black {
            0
        } else {
            under
        };

        self.counter = (counter + 1) & 0x07FF;
        self.line_reset >>= 1;
        if !self.pipeline.is_empty() {
            self.pipeline.tick();
        }
        Dot {
            rgb,
            clocks,
            plane_clocks: planes.resolution.length(),
            position: counter,
            programmed: super::effective_bplcon3(bplcon0, bplcon3) & super::EXTBLKEN != 0,
        }
    }

    /// Advances Lisa by one colour clock (eight super-high-resolution pixels)
    /// and returns their 24-bit `0x00RR_GGBB` colours.
    pub fn step_slot(&mut self) -> [u32; 8] {
        core::array::from_fn(|_| self.step_pixel())
    }

    fn push_pipeline(&mut self, entry: PipelineEntry) {
        if let Some(evicted) = self.pipeline.push(entry) {
            self.apply_remaining(evicted);
        }
    }

    fn apply_remaining(&mut self, entry: PipelineEntry) {
        let max = entry.kind.max_delay();
        let mut elapsed = entry.elapsed;
        while elapsed <= max {
            if self.apply_stage(entry, elapsed) {
                break;
            }
            elapsed += 1;
        }
    }

    fn apply_due(&mut self) {
        let len = usize::from(self.pipeline.len);
        let mut keep = 0_usize;
        for index in 0..len {
            let entry = self.pipeline.entries[index];
            if !self.apply_stage(entry, entry.elapsed) {
                self.pipeline.entries[keep] = entry;
                keep += 1;
            }
        }
        for slot in &mut self.pipeline.entries[keep..len] {
            *slot = PipelineEntry::EMPTY;
        }
        let [.., new_len] = keep.to_be_bytes();
        self.pipeline.len = new_len;
    }

    /// Applies any stage of `entry` that fires at `elapsed`, returning `true`
    /// once `entry` has reached its final delay and should retire.
    fn apply_stage(&mut self, entry: PipelineEntry, elapsed: u8) -> bool {
        match entry.kind {
            WriteKind::BplCon0 => {
                if elapsed == DELAY_BPLCON {
                    self.control[0] = entry.low_word();
                } else if elapsed == DELAY_EHB {
                    let value = entry.low_word();
                    self.ehb_planes = plane_count(value) == 6 && value & (HAM | DPF) == 0;
                    return true;
                }
            }
            WriteKind::BplCon1 if elapsed == DELAY_BPLCON => {
                self.control[1] = entry.low_word();
                return true;
            }
            WriteKind::BplCon2 => {
                if elapsed == DELAY_BPLCON {
                    self.control[2] = entry.low_word();
                } else if elapsed == DELAY_EHB {
                    self.ehb_kill = entry.low_word() & KILLEHB != 0;
                    return true;
                }
            }
            WriteKind::BplCon3 if elapsed == DELAY_BPLCON => {
                self.control[3] = entry.low_word();
                return true;
            }
            WriteKind::BplCon4 => {
                if elapsed == DELAY_SPRITE_BANK {
                    self.control[4] = (self.control[4] & 0xFF00) | (entry.low_word() & 0x00FF);
                } else if elapsed == DELAY_BPLAM {
                    self.control[4] = (self.control[4] & 0x00FF) | (entry.low_word() & 0xFF00);
                    return true;
                }
            }
            WriteKind::Fmode if elapsed == DELAY_FMODE => {
                self.fmode = entry.low_word();
                return true;
            }
            WriteKind::Color if elapsed == DELAY_COLOR => return true,
            WriteKind::DiwStrt if elapsed == DELAY_DIW => {
                self.window.write_start(entry.low_word());
                return true;
            }
            WriteKind::DiwStop if elapsed == DELAY_DIW => {
                self.window.write_stop(entry.low_word());
                return true;
            }
            WriteKind::DiwHigh if elapsed == DELAY_DIW => {
                self.window.write_high(entry.low_word());
                return true;
            }
            WriteKind::PlaneDma
            | WriteKind::PlaneWord
            | WriteKind::SpritePos
            | WriteKind::SpriteCtl
            | WriteKind::SpriteDataA
            | WriteKind::SpriteDataB
            | WriteKind::SpriteWordA
            | WriteKind::SpriteWordB => return self.apply_data_stage(entry, elapsed),
            _ => {}
        }
        false
    }

    /// Applies bit-plane and sprite stages of `entry` at `elapsed`, returning
    /// `true` once `entry` has reached its final delay and should retire.
    fn apply_data_stage(&mut self, entry: PipelineEntry, elapsed: u8) -> bool {
        match entry.kind {
            WriteKind::PlaneDma | WriteKind::PlaneWord => {
                if entry.index == 0 {
                    if elapsed == DELAY_BPL1_SPRITES {
                        self.window.sprites = true;
                    } else if elapsed == DELAY_BPL1_PLANES {
                        self.window.planes = true;
                    }
                }
                if elapsed == DELAY_BPL_DATA {
                    let data = if entry.kind == WriteKind::PlaneDma {
                        entry.data
                    } else {
                        shift::repeated(entry.low_word(), self.fmode)
                    };
                    self.shifters.write(entry.index, data, self.fmode);
                    return true;
                }
            }
            WriteKind::SpritePos if elapsed == DELAY_SPRITE_POS => {
                self.sprites.write_position(entry.index, entry.low_word());
                return true;
            }
            WriteKind::SpriteCtl if elapsed == DELAY_SPRITE_POS => {
                self.sprites.write_control(entry.index, entry.low_word());
                return true;
            }
            WriteKind::SpriteDataA | WriteKind::SpriteWordA => {
                if elapsed == DELAY_SPRITE_DATA {
                    let data = if entry.kind == WriteKind::SpriteDataA {
                        entry.data
                    } else {
                        sprite::repeated(entry.low_word(), self.fmode)
                    };
                    self.sprites.write_data(entry.index, false, data);
                } else if elapsed == DELAY_SPRITE_ARM {
                    self.sprites.arm(entry.index);
                    return true;
                }
            }
            WriteKind::SpriteDataB | WriteKind::SpriteWordB if elapsed == DELAY_SPRITE_DATA => {
                let data = if entry.kind == WriteKind::SpriteDataB {
                    entry.data
                } else {
                    sprite::repeated(entry.low_word(), self.fmode)
                };
                self.sprites.write_data(entry.index, true, data);
                return true;
            }
            _ => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lisa::LOCT;
    use crate::regs::SpriteField;

    fn step_pixels(lisa: &mut Lisa, count: usize) {
        for _ in 0..count {
            lisa.step_pixel();
        }
    }

    #[test]
    fn writes_reach_their_parts() {
        let mut lisa = Lisa::new();
        assert_eq!(lisa.read(Reg::LISAID), Some(0x00F8));
        lisa.write(Reg::BPLCON3, 3 << 13);
        lisa.write(Reg::color(31), 0x0123);
        lisa.write(Reg::BPLCON3, 3 << 13 | LOCT);
        lisa.write(Reg::color(31), 0x0456);
        assert_eq!(lisa.palette.rgb(3 * 32 + 31), 0x0014_2536);
        assert_eq!(lisa.visible_rgb(3 * 32 + 31), 0);
        assert_eq!(lisa.read(Reg::color(31)), None);
        lisa.write(Reg::BPLCON2, RDRAM);
        assert_eq!(lisa.read(Reg::color(31)), Some(0x0456));
        step_pixels(&mut lisa, usize::from(DELAY_COLOR) + 1);
        assert_eq!(lisa.visible_rgb(3 * 32 + 31), 0x0014_2536);

        lisa.write(Reg::FMODE, 0x0001);
        step_pixels(&mut lisa, usize::from(DELAY_FMODE) + 1);
        lisa.write(Reg::bitplane_data(7), 0x8001);
        lisa.write(Reg::bitplane_data(0), 1);
        assert!(!lisa.window.sprites && !lisa.window.planes);
        step_pixels(&mut lisa, usize::from(DELAY_BPL1_SPRITES) + 1);
        assert!(lisa.window.sprites && !lisa.window.planes);
        step_pixels(
            &mut lisa,
            usize::from(DELAY_BPL1_PLANES - DELAY_BPL1_SPRITES),
        );
        assert!(lisa.window.sprites && lisa.window.planes);
        step_pixels(&mut lisa, usize::from(DELAY_BPL_DATA - DELAY_BPL1_PLANES));
        assert_eq!(lisa.shifters.data[7], 0x8001_8001_0000_0000);

        lisa.write(Reg::sprite(5, SpriteField::Position), 0x2C40);
        lisa.write(Reg::sprite(5, SpriteField::Control), 0x3081);
        step_pixels(&mut lisa, usize::from(DELAY_SPRITE_POS) + 1);
        assert_eq!(lisa.sprites.position[5], 0x40 << 3 | 4);
        assert_eq!(lisa.sprites.attached, 1 << 5);
        lisa.write(Reg::sprite(5, SpriteField::DataB), 0xF00F);
        step_pixels(&mut lisa, usize::from(DELAY_SPRITE_DATA) + 1);
        assert_eq!(lisa.sprites.armed, 0);
        assert_eq!(lisa.sprites.data_b[5], 0xF00F << 48);
        lisa.write(Reg::sprite(5, SpriteField::DataA), 0x0FF0);
        step_pixels(&mut lisa, usize::from(DELAY_SPRITE_DATA) + 1);
        assert_eq!(lisa.sprites.armed, 0);
        assert_eq!(lisa.sprites.data_a[5], 0x0FF0 << 48);
        step_pixels(&mut lisa, usize::from(DELAY_SPRITE_ARM - DELAY_SPRITE_DATA));
        assert_eq!(lisa.sprites.armed, 1 << 5);
    }

    #[test]
    fn a_read_of_the_collisions_clears_them() {
        let mut lisa = Lisa::new();
        lisa.collision.data = 3;
        assert_eq!(lisa.read(Reg::CLXDAT), Some(0x8003));
        assert_eq!(lisa.read(Reg::CLXDAT), Some(0x8000));
        assert_eq!(lisa.read(Reg::BPLCON0), None);
    }
}
