// SPDX-License-Identifier: MPL-2.0
//! Read-only access to the Pocket's hardware state for the debugger's viewers (F-NGP-DBG3).
//!
//! Every accessor borrows or copies state at the current cut. None of them reads through the
//! bus, applies a read strobe or advances a deadline, so taking a view never perturbs
//! emulation. The values keep the encoding the program wrote. The host decodes them into
//! names and fields.

use super::{Model, Ngp};
use crate::System;
use alloc::{boxed::Box, vec::Vec};
use top_audio::ngp::dac_q24;
pub use top_cart::ngp::{Busy, ChipView, CommandPhase};
use top_cart::ngp::{Chip, normalize};
use top_k2ge::RasterView;
use top_psg::t6w28::{LEVELS_Q24, Port};
use top_state::MemBlock;
use top_tlcs900::Dma;

use super::mcu::view::McuView;

/// The graphics chip's raw `$8000..=$BFFF` aperture and its raster scalars.
#[derive(Clone, Copy, Debug)]
pub struct VideoView<'a> {
    /// The 16 KiB aperture, registers, palettes, sprites, maps and patterns, as stored.
    pub aperture: &'a [u8],
    pub raster: RasterView,
}

/// The T6W28 and the board mixer, as plain numbers.
///
/// Voices are ordered tone 0, tone 1, tone 2 and noise. Sides are ordered left then right.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SoundSnapshot {
    /// The register selection shared by both ports, 0..=7.
    pub selection: u8,
    pub tone_periods: [u16; 3],
    pub tone_countdowns: [u16; 3],
    pub noise_period: u16,
    pub noise_countdown: u16,
    pub noise_control: u8,
    pub lfsr: u16,
    pub gates: [bool; 4],
    /// Attenuation codes by side then voice.
    pub attenuation: [[u8; 4]; 2],
    /// Gated amplitudes by side then voice, Q24 (`1 << 24` is a fully open voice).
    pub level_q24: [[u32; 4]; 2],
    /// The held DAC codes, left then right.
    pub dac: [u8; 2],
    pub dac_q24: [u32; 2],
    /// The mixer routes the PSG rather than the DACs.
    pub psg_selected: bool,
}

/// One erase block of a flash chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlashBlock {
    pub index: u8,
    /// Chip-relative start and length in bytes.
    pub start: u32,
    pub len: u32,
    pub protected: bool,
    /// The block's bytes differ from the image the cartridge was loaded with.
    pub dirty: bool,
}

/// One fitted flash chip.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlashChip {
    /// 0 for chip select 0 (`$200000`), 1 for chip select 1 (`$800000`).
    pub select: usize,
    pub megabits: u8,
    pub manufacturer: u8,
    pub device: u8,
    pub writable: bool,
    pub state: ChipView,
    pub blocks: Vec<FlashBlock>,
}

/// The calendar and its alarm.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RtcView {
    /// `$90`.
    pub control: u8,
    /// `$91..=$97`: BCD year, month, day, hour, minute, second, then the weekday byte.
    pub calendar: [u8; 7],
    /// The alarm bytes written to `$98..=$9B`: day, hour, minute, weekday.
    pub alarm: [u8; 4],
    /// Bit `i` is set once alarm byte `i` was written since the last disarm.
    pub alarm_selected: u8,
    /// The latched INT0 level of an alarm match.
    pub alarm_line: bool,
    /// Guest writes to the calendar bytes since power-on. The guest cannot read it.
    pub date_writes: u64,
}

/// Read-only hardware views of a Pocket machine.
pub trait NgpViewExt: Sized {
    /// The console model this machine runs as.
    #[must_use]
    fn ngp_model(&self) -> Model;

    /// The graphics chip.
    #[must_use]
    fn ngp_video(&self) -> VideoView<'_>;

    /// The TMP95C061's interrupt controller, timers, converter, serial channels and watchdog.
    #[must_use]
    fn ngp_mcu_view(&self) -> McuView;

    /// The four micro-DMA channels' control registers as the CPU holds them.
    #[must_use]
    fn ngp_dma_channels(&self) -> [Dma; 4];

    /// The T6W28 and the board mixer.
    #[must_use]
    fn ngp_sound_view(&self) -> SoundSnapshot;

    /// The calendar and alarm.
    #[must_use]
    fn ngp_rtc_view(&self) -> RtcView;

    /// The fitted flash chips with their command state, and which blocks differ from the image
    /// the cartridge was loaded with. A missing chip is `None`.
    #[must_use]
    fn ngp_flash_view(&self) -> [Option<FlashChip>; 2];
}

impl NgpViewExt for System<Ngp> {
    fn ngp_model(&self) -> Model {
        self.machine().config.model
    }

    fn ngp_video(&self) -> VideoView<'_> {
        let m = self.machine();
        VideoView {
            aperture: m.memory.video.bytes(),
            raster: m.board.kge.raster_view(),
        }
    }

    fn ngp_mcu_view(&self) -> McuView {
        self.machine().mcu.view()
    }

    fn ngp_dma_channels(&self) -> [Dma; 4] {
        self.machine().cpu.registers().dma
    }

    fn ngp_sound_view(&self) -> SoundSnapshot {
        let audio = &self.machine().audio;
        let (psg, mixer) = (&audio.psg, &audio.mixer);
        let (tone_countdowns, noise_countdown) = psg.countdowns();
        let gates = psg.gates();
        let attenuation = [Port::Left, Port::Right].map(|port| psg.attenuation(port));
        let level_q24 = attenuation.map(|side| {
            let mut levels = [0; 4];
            for (voice, level) in levels.iter_mut().enumerate() {
                if gates[voice] {
                    *level = LEVELS_Q24
                        .get(usize::from(side[voice]))
                        .copied()
                        .unwrap_or(0);
                }
            }
            levels
        });
        let dac = [mixer.dac(Port::Left), mixer.dac(Port::Right)];
        SoundSnapshot {
            selection: psg.selection(),
            tone_periods: psg.tone_periods(),
            tone_countdowns,
            noise_period: psg.noise_period(),
            noise_countdown,
            noise_control: psg.noise_control(),
            lfsr: psg.lfsr(),
            gates,
            attenuation,
            level_q24,
            dac,
            dac_q24: dac.map(dac_q24),
            psg_selected: mixer.psg_selected(),
        }
    }

    fn ngp_rtc_view(&self) -> RtcView {
        let rtc = &self.machine().rtc;
        let (alarm, alarm_selected) = rtc.alarm();
        RtcView {
            control: rtc.read(0x90),
            calendar: rtc.calendar(),
            alarm,
            alarm_selected,
            alarm_line: rtc.line(),
            date_writes: rtc.date_writes(),
        }
    }

    fn ngp_flash_view(&self) -> [Option<FlashChip>; 2] {
        let m = self.machine();
        let loaded: [Option<Box<[u8]>>; 2] = normalize(&m.config.profile, &m.config.cart);
        [0, 1].map(|select| {
            let chip = m.config.profile.chip(select)?;
            let state = m.flash.chip_view(&m.config.profile, select)?;
            let live = m.memory.flash[select].as_ref().map(MemBlock::bytes);
            let dirty = match (live, loaded[select].as_deref()) {
                (Some(live), Some(base)) => dirty_blocks(chip, live, base),
                _ => 0,
            };
            let blocks = (0..chip.density.blocks())
                .filter_map(|index| {
                    let (start, len) = chip.density.block(index)?;
                    Some(FlashBlock {
                        index,
                        start,
                        len,
                        protected: state.locks >> index & 1 != 0,
                        dirty: dirty >> index & 1 != 0,
                    })
                })
                .collect();
            Some(FlashChip {
                select,
                megabits: u8::try_from(chip.density.bytes() >> 17).unwrap_or(0),
                manufacturer: chip.manufacturer,
                device: chip.device,
                writable: chip.writable,
                state,
                blocks,
            })
        })
    }
}

/// The blocks of `chip` whose bytes differ between `live` and `base`.
fn dirty_blocks(chip: Chip, live: &[u8], base: &[u8]) -> u64 {
    (0..chip.density.blocks()).fold(0, |bits, n| {
        let Some((start, len)) = chip.density.block(n) else {
            return bits;
        };
        let (start, len) = (start as usize, len as usize);
        let same = match (live.get(start..start + len), base.get(start..start + len)) {
            (Some(live), Some(base)) => live == base,
            _ => true,
        };
        if same { bits } else { bits | 1 << n }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use top_cart::ngp::Density;

    #[test]
    fn dirty_blocks_name_the_blocks_whose_bytes_changed() {
        let chip = Chip::toshiba(Density::Mbit4);
        let base = vec![0xff_u8; 0x8_0000];
        assert_eq!(dirty_blocks(chip, &base, &base), 0);

        let mut live = base.clone();
        live[0x10] = 0x00; // block 0
        live[0x7a001] = 0x12; // the 8 KiB boot block at 0x7A000 is block 9
        live[0x7ffff] = 0x34; // the last byte of the 16 KiB boot block, block 10
        assert_eq!(dirty_blocks(chip, &live, &base), 1 | 1 << 9 | 1 << 10);

        // Bytes outside the blocks the chip names cannot make one dirty, and a short image
        // does not read as modified.
        assert_eq!(dirty_blocks(chip, &live[..0x1_0000], &base), 1);
        assert_eq!(dirty_blocks(chip, &[], &base), 0);
    }

    #[test]
    fn block_geometry_matches_the_density() {
        let chip = Chip::toshiba(Density::Mbit4);
        assert_eq!(chip.density.blocks(), 11);
        assert_eq!(chip.density.block(9), Some((0x7_a000, 0x2000)));
        assert_eq!(chip.density.block(10), Some((0x7_c000, 0x4000)));
        assert_eq!(chip.density.block(11), None);
    }
}
