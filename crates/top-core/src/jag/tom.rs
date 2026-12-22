// SPDX-License-Identifier: MPL-2.0
//! Tom's raster and PIT sample old state before tied bus and OP writes.
//! Raster has a local video port and does not request the main bus.
use core::num::NonZeroU64;

use top_bus::av::{FieldInfo, FrameSink};
use top_state::Pod;
use top_time::{DomainId, JagStandard, JagTimebase, Time};

use super::{
    Jag,
    bus::Beat,
    device::{Device, Signals},
};
use crate::System;

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JTOM", [3, 0, 0, 0]);
pub(super) const VERSION: u16 = 2;

/// INT1 source bit of Jerry.
const JERRY: u8 = 1 << 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct Tom {
    #[id(1)]
    pending: u8,
    #[id(2)]
    enabled: u8,
    #[id(3)]
    pub video_setup_seen: bool,
    #[id(4)]
    pub raster: top_tom::raster::Raster,
    #[id(5)]
    period: u64,
    #[id(6)]
    pal: bool,
}

impl Device for Tom {
    fn mmio(&mut self, beat: Beat, write: bool, _: u64) -> Option<u64> {
        let offset = beat.addr.to_le_bytes();
        let addr = u16::from_le_bytes([offset[0], offset[1]]);
        let word = addr & !1;
        if !write {
            return self.raster.read(word).map(|data| beat.select_word(data));
        }
        if word == 0x28 {
            self.video_setup_seen = true;
        }
        if beat.len == 4 {
            for (i, pair) in beat.data[..4].chunks_exact(2).enumerate() {
                let (lanes, delta) = if i == 0 {
                    (beat.byte_enable >> 6, 0)
                } else {
                    (beat.byte_enable >> 4, 2)
                };
                let mask = u16::from_be_bytes([
                    if lanes & 2 != 0 { 0xff } else { 0 },
                    if lanes & 1 != 0 { 0xff } else { 0 },
                ]);
                self.raster
                    .write(word + delta, u16::from_be_bytes([pair[0], pair[1]]), mask);
            }
        } else {
            let (data, mask) = beat.word();
            self.raster.write(word, data, mask);
        }
        None
    }

    fn field_timing(&self, cut: Time) -> Option<(Time, u64)> {
        if cut.domain != DomainId::Jag {
            return None;
        }
        self.raster
            .field_timing(cut.edge, NonZeroU64::new(self.period)?)
            .map(|(end, count)| (Time::jag(end), count))
    }
}

impl Tom {
    pub fn new(region: JagStandard, grid: JagTimebase) -> Self {
        let pal = region == JagStandard::Pal;
        Self {
            pending: 0,
            enabled: 0,
            video_setup_seen: false,
            raster: top_tom::raster::Raster::new(pal),
            period: grid.system_period().get(),
            pal,
        }
    }

    pub fn reset_at(&mut self, at: u64) {
        self.raster.reset(self.pal, at);
        self.pending = 0;
        self.enabled = 0;
        self.video_setup_seen = false;
    }

    pub fn sample_video(&mut self, at: u64, signals: &mut Signals, video: &mut impl FrameSink) {
        if self.raster.tick(at, self.period, video) {
            signals.tom |= 1;
        }
        if self.raster.tick_pit() {
            signals.tom |= 1 << 3;
            signals.gpu |= 1 << 2;
        }
    }

    pub fn int1(&self) -> (u8, u8) {
        (self.pending, self.enabled)
    }

    pub fn status(&self) -> u16 {
        u16::from(self.pending)
    }

    pub fn settle(&mut self, raised: u8, write: Option<(u16, u16)>) -> bool {
        let old_enabled = self.enabled;
        // INT1 note 2: Tom ignores a Jerry edge while its enable is clear.
        self.pending |= raised & (old_enabled | !JERRY);
        if let Some((data, mask)) = write {
            if mask & 0x00ff != 0 {
                self.enabled = data.to_le_bytes()[0] & 31;
            }
            self.pending &= !(data.to_be_bytes()[0] & 31);
        }
        (raised & old_enabled | !old_enabled & self.enabled) & self.pending & self.enabled != 0
    }

    pub fn valid(&self, region: JagStandard, grid: JagTimebase) -> bool {
        self.pending & !31 == 0
            && self.enabled & !31 == 0
            && self.period == grid.system_period().get()
            && self.pal == (region == JagStandard::Pal)
            && self.raster.valid()
    }
}

impl System<Jag> {
    /// Metadata for the most recent completed Tom field. A capture only
    /// provides digest evidence when it covered this entire interval.
    #[must_use]
    pub fn jag_last_field_info(&self) -> Option<FieldInfo> {
        let tom = &self.machine.sys.board.tom;
        tom.raster.field_info(self.cut().edge, tom.pal, tom.period)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jerry_edge_latches_only_while_enabled() {
        let grid = JagTimebase::new(JagStandard::Ntsc, Ratio::IDENTITY).unwrap();
        let mut tom = Tom::new(JagStandard::Ntsc, grid);
        assert!(!tom.settle(JERRY | 1, None));
        assert_eq!(tom.status() & 31, 1);
        // Copying the pending bits into the enables must not start Jerry.
        assert!(tom.settle(0, Some((tom.status() & 31 | 1, u16::MAX))));
        assert!(!tom.settle(JERRY, None));
        tom.settle(0, Some((0x11, u16::MAX)));
        assert!(tom.settle(JERRY, None));
        assert_eq!(tom.status() & 16, 16);
    }
    use crate::jag::bus::Target;
    use top_time::Ratio;

    #[test]
    fn tom_effects_see_tied_pit_reload_and_respect_longword_byte_lanes() {
        let grid = JagTimebase::new(JagStandard::Ntsc, Ratio::IDENTITY).unwrap();
        let mut tom = Tom::new(JagStandard::Ntsc, grid);
        let mut beat = Beat {
            target: Target::Asic,
            addr: 0xf0_9800,
            len: 4,
            byte_enable: 0xb0,
            data: [0x12, 0x34, 0x56, 0x78, 0, 0, 0, 0],
            ..Beat::default()
        };
        tom.mmio(beat, true, 0);
        beat.addr = 0xf0_1800;
        beat.len = 2;
        assert_eq!(tom.mmio(beat, false, 0), Some(0x1200));
        beat.addr += 2;
        assert_eq!(tom.mmio(beat, false, 0), Some(0x5678));

        tom.raster.write(0x50, 1, u16::MAX);
        let mut signals = Signals::default();
        let period = grid.system_period().get();
        tom.sample_video(period, &mut signals, &mut ());
        assert_eq!(signals.tom, 0);
        tom.sample_video(2 * period, &mut signals, &mut ());
        beat.addr = 0xf0_0050;
        assert_eq!(tom.mmio(beat, false, 2 * period), Some(1));
        assert_eq!((signals.tom, signals.gpu), (1 << 3, 1 << 2));
        assert!(tom.settle(signals.tom, Some((8, 0x00ff))));
        assert_eq!(tom.status(), 8);
    }
}
