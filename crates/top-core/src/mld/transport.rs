// SPDX-License-Identifier: MPL-2.0
//! PD6103A transport per ld-drive.md (single-source, ares, with Tower's
//! separate CDC delivery grid). All times are Drive edges.

use top_state::pod_struct;
use top_time::DriveClock;

use super::{LdFormat, LdSide};

// 434 * 384 clocks at 12.5 MHz, converted to the 16.9344 MHz Drive
// domain. Keep the fractional remainder rather than rounding every tick.
const SERVICE_WHOLE: u64 = 225_777;
const SERVICE_FRACTION: u16 = 8_583;
const SERVICE_DENOMINATOR: u16 = 15_625;
pub(crate) const LEAD_IN_LBA: i32 = -7350;
const DIVISORS: [u8; 8] = [1, 1, 2, 4, 8, 16, 30, 90];
const STRIDES: [i32; 8] = [1, 2, 3, 8, 14, 20, 1, 1];

/// A zero-based QON index paired with the side that owns it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Picture {
    pub side: u32,
    pub index: u32,
    pub field: Option<bool>,
}
pod_struct!(Picture { 1 => side: u32, 2 => index: u32, 3 => field: Option<bool> });

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent transport and raster latches.
pub(crate) struct Transport {
    pub aba: i32,
    pub track: u8,
    pub pair: u16,
    pub next_pair: Option<u64>,
    pub stationary: Option<u64>,
    pub service: Option<u64>,
    service_fraction: u16,
    pub seek_left: u8,
    pub just_sought: bool,
    pub stopped: u8,
    pub mode: u8,
    pub target: Option<i32>,
    pub programmed: Option<i32>,
    pub delivery_side: Option<u32>,
    pub media_events: u64,
    pub picture: Option<Picture>,
    pub displayed: Option<Picture>,
    pub picture_at: Option<u64>,
    pub field_b: bool,
    pub raster_blank: bool,
    pub raster_at: Option<u64>,
    skip_base: Option<u32>,
    step_phase: u8,
    reverse_skip: bool,
    pub period_start: bool,
    pub analog_pair: [i16; 2],
    pub digital_pair: [i16; 2],
}
pod_struct!(Transport {
    1 => aba: i32, 2 => track: u8, 3 => pair: u16, 4 => next_pair: Option<u64>,
    5 => service: Option<u64>, 6 => seek_left: u8, 7 => just_sought: bool,
    8 => stopped: u8, 9 => mode: u8, 10 => target: Option<i32>, 11 => programmed: Option<i32>,
    12 => delivery_side: Option<u32>, 13 => media_events: u64, 14 => picture: Option<Picture>,
    15 => displayed: Option<Picture>, 16 => picture_at: Option<u64>, 17 => field_b: bool,
    18 => raster_blank: bool, 19 => skip_base: Option<u32>, 20 => step_phase: u8,
    21 => reverse_skip: bool, 22 => period_start: bool, 23 => analog_pair: [i16; 2], 24 => digital_pair: [i16; 2], 25 => raster_at: Option<u64>, 26 => service_fraction: u16, 27 => stationary: Option<u64>,
});

impl Transport {
    pub const COLD: Self = Self {
        aba: 0,
        track: 0,
        pair: 0,
        next_pair: None,
        stationary: None,
        service: Some(SERVICE_WHOLE + 1),
        service_fraction: SERVICE_FRACTION - 1,
        seek_left: 0,
        just_sought: false,
        stopped: 0,
        mode: 0,
        target: None,
        programmed: None,
        delivery_side: None,
        media_events: 0,
        picture: None,
        displayed: None,
        picture_at: None,
        field_b: false,
        raster_blank: true,
        raster_at: None,
        skip_base: None,
        step_phase: 0,
        reverse_skip: false,
        period_start: true,
        analog_pair: [0; 2],
        digital_pair: [0; 2],
    };

    pub fn valid(&self, sides: &[LdSide], selected: Option<u32>, mechanism: u8) -> bool {
        let side = selected.and_then(|i| sides.get(i as usize));
        let valid_picture = |p: Picture| {
            sides
                .get(p.side as usize)
                .is_some_and(|s| (p.index as usize) < s.vbi.pictures().len())
        };
        (LEAD_IN_LBA + 150..450_000).contains(&self.aba)
            && (self.track <= 99 || matches!(self.track, 0xa0 | 0xaa))
            && self.stationary.is_none_or(|edge| {
                mechanism >= 4 && side.is_some() && edge % DriveClock::SAMPLE_EDGES == 0
            })
            && self.pair < 588
            && self.step_phase < 90
            && self.mode >> 4 <= 3
            && self.target.is_none_or(|aba| (0..450_000).contains(&aba))
            // Even non-decimal nibbles pass through decimal(). Bound the
            // comparator by the largest CLV parameter word it can receive.
            && self.programmed.is_none_or(|aba| (-3..=video_aba(LdFormat::Clv, &[0xff;32], true)).contains(&aba))
            && self.seek_left < 40
            && self.service_fraction < SERVICE_DENOMINATOR
            && matches!(self.stopped, 0 | 1 | 3)
            && (self.seek_left == 0 || self.next_pair.is_none())
            && (self.seek_left == 0 && self.next_pair.is_none() || mechanism >= 4 && side.is_some())
            && (self.next_pair.is_none() || self.seek_left == 0 && self.stopped == 0)
            && (self.delivery_side.is_none() || self.delivery_side == selected && mechanism >= 4)
            && self.picture.is_none_or(valid_picture)
            && self.displayed.is_none_or(valid_picture)
            && (self.picture_at.is_none() || self.picture.is_some())
    }

    pub fn detach(&mut self, hold: bool) {
        self.aba = 0;
        self.track = 0;
        self.target = None;
        self.programmed = None;
        self.seek_left = 0;
        self.just_sought = false;
        self.stopped = 0;
        self.next_pair = None;
        self.delivery_side = None;
        self.period_start = true;
        self.pair = 0;
        self.stationary = None;
        self.analog_pair = [0; 2];
        self.digital_pair = [0; 2];
        self.reset_skip();
        if !hold {
            self.picture = None;
            self.picture_at = None;
        }
    }

    pub fn change_mode(&mut self, mode: u8) {
        self.mode = mode;
        self.stopped = 0;
        self.step_phase = 0;
        self.reverse_skip = false;
        self.reset_skip();
    }

    pub fn reset_skip(&mut self) {
        self.skip_base = None;
    }

    pub fn rate(&self) -> u8 {
        if self.stopped != 0 {
            return 0x20;
        }
        let rate = self.mode & 7;
        match self.mode >> 4 {
            0 => 0,
            1 => (self.mode & !8) | (u8::from(self.reverse_skip) << 3),
            2 if rate == 0 => 0x20,
            3 if rate >= 6 => (self.mode & !7) | 6,
            _ => self.mode,
        }
    }

    pub fn set_running(&mut self, running: bool, at: u64) {
        if running
            && self.seek_left == 0
            && self.stopped == 0
            && self.track <= 99
            && self.track != 0
        {
            if self.next_pair.is_none() {
                self.next_pair = at.checked_next_multiple_of(DriveClock::SAMPLE_EDGES);
            }
        } else {
            self.next_pair = None;
        }
    }

    pub fn seek(&mut self, side: &LdSide, aba: i32, at: u64) {
        self.seek_left = seek_ticks(self.aba, aba);
        self.aba = aba;
        self.track = landing_track(side, aba).unwrap_or(if aba < 150 { 0xa0 } else { 0xaa });
        self.restart_service(at);
        self.just_sought = true;
        // A seek moves the analog pickup even if playback stays paused.
        self.stationary = at.checked_next_multiple_of(DriveClock::SAMPLE_EDGES);
        self.digital_pair = [0; 2];
        self.next_pair = None;
        self.delivery_side = None;
        self.pair = 0;
        self.period_start = true;
        self.step_phase = 0;
        self.reset_skip();
    }

    pub fn restart_service(&mut self, edge: u64) {
        self.service_fraction = SERVICE_DENOMINATOR - 1;
        self.schedule_service(edge);
    }

    fn schedule_service(&mut self, edge: u64) {
        let phase = self.service_fraction + SERVICE_FRACTION;
        self.service_fraction = phase % SERVICE_DENOMINATOR;
        self.service = edge.checked_add(SERVICE_WHOLE + u64::from(phase / SERVICE_DENOMINATOR));
    }

    pub fn service(&mut self, enabled: bool, playing: bool, edge: u64) {
        self.schedule_service(edge);
        if enabled && self.seek_left != 0 {
            self.seek_left -= 1;
            if self.seek_left == 0 {
                // Starting on the next pair edge keeps this service tick free of data.
                self.set_running(playing, edge.saturating_add(DriveClock::SAMPLE_EDGES));
            }
        }
    }

    /// Returns true at pair zero of each playing sector, after resolving landing.
    pub fn tick_pair(&mut self, edge: u64) -> bool {
        self.next_pair = edge.checked_add(DriveClock::SAMPLE_EDGES);
        if core::mem::take(&mut self.period_start) {
            return true;
        }
        self.pair += 1;
        if self.pair < 588 {
            return false;
        }
        self.pair = 0;
        true
    }

    pub fn stride(&mut self) -> i32 {
        let rate = usize::from(self.mode & 7);
        let direction = if self.mode & 8 == 0 { 1 } else { -1 };
        match self.mode >> 4 {
            2 if rate == 0 => 0,
            2 if rate == 1 => direction,
            2 => {
                self.step_phase += 1;
                if self.step_phase < DIVISORS[rate] {
                    0
                } else {
                    self.step_phase = 0;
                    direction
                }
            }
            3 => direction * STRIDES[rate],
            _ => 1,
        }
    }

    pub fn qualifies(&mut self, index: u32) -> bool {
        if self.mode >> 4 != 1 {
            return true;
        }
        let rate = usize::from(self.mode & 7);
        let base = self.skip_base.filter(|base| *base != 0);
        if rate == 1 {
            self.reverse_skip = !self.reverse_skip;
        }
        self.skip_base = Some(base.unwrap_or(index));
        base.is_none_or(|base| base.abs_diff(index) % u32::from(DIVISORS[rate]) == 0)
    }
}

pub(crate) fn landing_track(side: &LdSide, aba: i32) -> Option<u8> {
    let aba = u32::try_from(aba)
        .ok()
        .filter(|&aba| aba < side.digital.lead_out())?;
    let track = side.digital.tracks().partition_point(|t| t.start <= aba);
    (track != 0).then(|| u8::try_from(track).expect("admitted TOC"))
}

pub(crate) fn reported_picture(aba: i32) -> u32 {
    u32::try_from(nearest(i64::from(aba.max(0)) * 400, 1001)).unwrap() + 1
}

pub(crate) fn picture(side: &LdSide, aba: i32) -> Option<u32> {
    let index = nearest(i64::from(aba) * 400, 1001);
    let regions = side.regions;
    if aba < 0 {
        let local = u32::try_from(-index - 1).ok()?;
        return Some(local.min(regions.lead_in.checked_sub(1)?));
    }
    let index = u32::try_from(index).ok()?;
    let boundary = regions.lead_in + regions.active;
    if index < regions.active {
        Some(regions.lead_in + index)
    } else {
        Some(boundary + (index - regions.active).min(regions.lead_out.checked_sub(1)?))
    }
}

fn nearest(num: i64, den: i64) -> i64 {
    num.signum() * ((num.abs() + den / 2) / den)
}

pub(crate) fn video_aba(format: LdFormat, input: &[u8; 32], stop: bool) -> i32 {
    let frame = match format {
        LdFormat::Cav => {
            let high = if stop { input[8] & 15 } else { input[8] };
            let value = decimal(high) * 10_000 + decimal(input[9]) * 100 + decimal(input[10]);
            if stop { value - 1 } else { value.max(1) - 1 }
        }
        LdFormat::Clv => {
            ((decimal(input[8] & 15) * 60 + decimal(input[9])) * 60 + decimal(input[10])) * 30
                + decimal(input[11])
        }
    };
    i32::try_from(nearest(i64::from(frame) * 1001, 400)).unwrap()
}

pub(crate) fn decimal(bcd: u8) -> i32 {
    i32::from((bcd >> 4) * 10 + (bcd & 15))
}

pub(crate) fn bcd(value: u32) -> u8 {
    let value = value % 100;
    u8::try_from((value / 10) * 16 + value % 10).unwrap()
}

pub(crate) fn msf(aba: u32) -> [u8; 3] {
    [bcd(aba / 4500), bcd(aba / 75 % 60), bcd(aba % 75)]
}

fn seek_ticks(old_aba: i32, target_aba: i32) -> u8 {
    // Fixed point floor(sqrt(radial square)) at 32 fractional bits.
    // The admitted ABI uses a normalized lead-in LBA of -7350 (§2).
    let radius = |aba: i32| {
        let square = 576 * 344_250 + (3364 - 576) * i64::from(aba - 150 + LEAD_IN_LBA);
        ((u128::try_from(square).unwrap() << 64) / 344_250).isqrt()
    };
    let delta = radius(old_aba).abs_diff(radius(target_aba));
    20 + u8::try_from(delta * 10 / (34 << 32_u32)).unwrap()
}
