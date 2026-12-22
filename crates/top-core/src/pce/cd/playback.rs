// SPDX-License-Identifier: MPL-2.0
//! CD-DA, directory and subcode position, specified in CD notes 4–6.

use top_state::Pod;
use top_time::PceTimebase as Grid;

use super::transport::service_edge;
use crate::{CdMedia, Frame};

pub(super) const BIAS: u32 = 150;
const FRAMES: u16 = 588;
const SYMBOLS: usize = 98;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum PlayState {
    Playing = 0,
    #[default]
    Inactive = 1,
    Paused = 2,
    Stopped = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(in crate::pce) struct AudioState {
    #[id(1)]
    next_pair: u64,
    #[id(2)]
    seek_until: Option<u64>,
    #[id(3)]
    mode: PlayState,
    #[id(4)]
    end_mode: u8,
    #[id(5)]
    start: u32,
    #[id(6)]
    end: u32,
    #[id(7)]
    lba: u32,
    #[id(8)]
    frame: u16,
    #[id(9)]
    live: [i16; 2],
    #[id(10)]
    meter: i16,
    #[id(11)]
    meter_right: bool,
    #[id(12)]
    meter_at: Option<u64>,
    #[id(13)]
    subclock: u8,
    #[id(14)]
    symbol: u8,
    #[id(15)]
    current_q: [u8; SYMBOLS],
    #[id(16)]
    pending_q: [u8; SYMBOLS],
}

impl Default for AudioState {
    fn default() -> Self {
        Self::at(0)
    }
}

impl AudioState {
    pub fn at(at: u64) -> Self {
        Self {
            next_pair: at + Grid::CDDA_PAIR,
            seek_until: None,
            mode: PlayState::Inactive,
            end_mode: 0,
            start: 0,
            end: 0,
            lba: 0,
            frame: 0,
            live: [0; 2],
            meter: 0,
            meter_right: false,
            meter_at: None,
            subclock: 0,
            symbol: 0,
            current_q: [0; SYMBOLS],
            pending_q: [0; SYMBOLS],
        }
    }

    pub fn clear_media(&mut self) {
        let clock = (self.next_pair, self.subclock, self.symbol);
        *self = Self::default();
        (self.next_pair, self.subclock, self.symbol) = clock;
    }

    pub const fn next_edge(&self) -> u64 {
        service_edge(self.next_pair)
    }

    pub fn valid(&self, cut: u64) -> bool {
        self.next_pair < Grid::HORIZON + Grid::TICKS_PER_SECOND
            && self.next_edge() >= cut
            && self.next_pair <= cut + Grid::CDDA_PAIR
            && self.frame < FRAMES
            && self.end_mode <= 3
            && self.lba < 450_000
            && self.start < 450_000
            && self.end < 450_000
            && self.subclock < 6
            && usize::from(self.symbol) < SYMBOLS
            && self.meter_at.is_none_or(|at| at < cut)
    }

    pub const fn position(&self, data_lba: u32) -> u32 {
        if matches!(self.mode, PlayState::Inactive) {
            data_lba
        } else {
            self.lba
        }
    }

    pub const fn sample(&self) -> [i16; 2] {
        self.live
    }

    pub const fn meter(&self) -> i16 {
        self.meter
    }

    pub fn meter_channel(&self) -> u8 {
        u8::from(!self.meter_right) << 1
    }

    pub fn latch_meter(&mut self, at: u64) {
        if self
            .meter_at
            .is_none_or(|last| at - last >= 700 * Grid::MASTER)
        {
            self.meter_right = !self.meter_right;
            self.meter = self.live[usize::from(self.meter_right)];
            self.meter_at = Some(at);
        }
    }

    pub const fn symbol_index(&self) -> u8 {
        self.symbol
    }

    pub const fn symbol(&self) -> u8 {
        self.current_q[self.symbol as usize]
    }

    /// The sector whose first sample pair the last tick consumed.
    pub fn sector_started(&self) -> Option<u32> {
        (self.mode == PlayState::Playing && self.seek_until.is_none() && self.frame == 1)
            .then_some(self.lba)
    }

    pub fn start(&mut self, at: u64, lba: u32, end: u32, play: bool, seek: u64) {
        self.next_pair = at + Grid::CDDA_PAIR;
        self.seek_until = Some(at.saturating_add(seek));
        self.mode = if play {
            PlayState::Playing
        } else {
            PlayState::Paused
        };
        self.end_mode = 3;
        self.start = lba;
        self.end = end;
        self.lba = lba;
        self.frame = 0;
        self.live = [0; 2];
    }

    pub fn set_end(&mut self, end: u32, mode: u8) {
        match mode {
            0 => self.stop(),
            1..=3 => {
                self.end = end;
                self.end_mode = mode;
                self.mode = PlayState::Playing;
            }
            _ => {}
        }
    }

    pub fn set_pac_mode(&mut self, play: bool) {
        self.seek_until = None;
        self.mode = if play {
            PlayState::Playing
        } else {
            PlayState::Paused
        };
    }

    pub fn pause(&mut self) {
        self.seek_until = None;
        self.mode = PlayState::Paused;
    }

    pub fn stop(&mut self) {
        self.seek_until = None;
        self.mode = PlayState::Stopped;
    }

    pub fn deactivate(&mut self) {
        self.seek_until = None;
        self.mode = PlayState::Inactive;
    }

    pub const fn view(&self, data_lba: u32) -> (PlayState, u32, u16) {
        (self.mode, self.position(data_lba), self.frame)
    }
}

#[derive(Default)]
pub(super) struct Playback {
    // A derived read cache. The immutable source and saved cursor are
    // sufficient to reconstruct it after every restore.
    cached_lba: Option<u32>,
    frame: Frame,
}

pub(super) struct Tick {
    pub subcode: bool,
    pub complete: bool,
}

impl Playback {
    pub fn invalidate(&mut self) {
        self.cached_lba = None;
    }

    fn sector(&mut self, media: &CdMedia, lba: u32) -> &Frame {
        if self.cached_lba != Some(lba) {
            if media.read_normalized(lba + BIAS, &mut self.frame).is_err() {
                self.frame = Frame::default();
                self.cached_lba = None;
            } else {
                self.cached_lba = Some(lba);
            }
        }
        &self.frame
    }

    pub fn tick_pac(
        &mut self,
        state: &mut AudioState,
        media: Option<&CdMedia>,
        lba: u32,
        sample: [i16; 2],
        complete: bool,
    ) -> Tick {
        let mode = state.mode;
        state.mode = PlayState::Inactive;
        let mut result = self.tick(state, media, lba);
        state.mode = mode;
        state.live = sample;
        result.complete = complete;
        result
    }

    pub fn tick(&mut self, s: &mut AudioState, media: Option<&CdMedia>, data_lba: u32) -> Tick {
        let pair = s.next_pair;
        s.next_pair += Grid::CDDA_PAIR;
        let seeking = s.seek_until.is_some();
        let mut complete = false;
        s.subclock = (s.subclock + 1) % 6;
        if s.subclock == 0 {
            s.symbol = (s.symbol + 1) % u8::try_from(SYMBOLS).expect("subcode cursor fits");
            if s.symbol == 0 && !seeking {
                s.current_q = s.pending_q;
                s.pending_q.fill(0);
                if let Some(media) = media.filter(|media| s.position(data_lba) < lead_out(media)) {
                    let subcode = self.sector(media, s.position(data_lba)).subcode;
                    if self.cached_lba.is_some() {
                        s.pending_q[1] = 0x80;
                        s.pending_q[2..].copy_from_slice(&subcode);
                    }
                }
            }
        }
        s.live = [0; 2];
        if let Some(until) = s.seek_until {
            if pair >= until {
                s.seek_until = None;
                complete = true;
            }
        } else if let Some(media) = media.filter(|_| s.mode == PlayState::Playing) {
            let at = usize::from(s.frame) * 4;
            let raw = &self.sector(media, s.lba).raw;
            s.live = [
                i16::from_le_bytes([raw[at], raw[at + 1]]),
                i16::from_le_bytes([raw[at + 2], raw[at + 3]]),
            ];
            s.frame += 1;
            if s.frame == FRAMES {
                s.frame = 0;
                s.lba += 1;
                if s.lba > s.end {
                    if s.end_mode == 1 {
                        s.lba = s.start;
                    } else {
                        s.lba = s.lba.min(lead_out(media) - 1);
                        s.stop();
                        complete = s.end_mode == 2;
                    }
                }
            }
        }
        Tick {
            subcode: s.subclock == 0,
            complete,
        }
    }
}

pub(super) const fn lead_out(media: &CdMedia) -> u32 {
    media.lead_out().saturating_sub(BIAS)
}

fn track_at(media: &CdMedia, lba: u32) -> Option<(usize, u32)> {
    let absolute = lba.checked_add(BIAS)?;
    let tracks = media.tracks();
    let index = tracks
        .partition_point(|track| track.index_one <= absolute)
        .checked_sub(1)?;
    let end = media.layout().map_or_else(
        || {
            tracks
                .get(index + 1)
                .map_or(media.lead_out(), |next| next.start)
        },
        |layout| layout.tracks()[index].end,
    );
    (absolute < end).then_some((index, end - BIAS))
}

pub(super) fn track_end(media: &CdMedia, lba: u32) -> Option<u32> {
    track_at(media, lba).map(|(_, end)| end - 1)
}

fn decimal(bcd: u8) -> u32 {
    u32::from(bcd >> 4) * 10 + u32::from(bcd & 0x0f)
}

fn bcd(n: u32) -> u8 {
    u8::try_from((((n / 10) % 10) << 4) | (n % 10)).expect("packed BCD fits")
}

fn msf(frames: u32) -> [u8; 3] {
    [bcd(frames / 4500), bcd(frames / 75 % 60), bcd(frames % 75)]
}

pub(super) fn command_position(media: &CdMedia, cdb: [u8; 10]) -> u32 {
    match cdb[9] & 0xc0 {
        0 => u32::from_be_bytes([0, cdb[3], cdb[4], cdb[5]]),
        0x40 => {
            (decimal(cdb[2]) * 4500 + decimal(cdb[3]) * 75 + decimal(cdb[4])).wrapping_sub(BIAS)
        }
        0x80 => {
            let track = decimal(cdb[2]) as usize;
            if track == media.tracks().len() + 1 {
                lead_out(media) - 1
            } else {
                track
                    .checked_sub(1)
                    .and_then(|i| media.tracks().get(i))
                    .map_or(0, |track| track.index_one.saturating_sub(BIAS))
            }
        }
        _ => 0,
    }
}

pub(super) fn toc(media: &CdMedia, mode: u8, track: u8) -> Option<[u8; 4]> {
    let (position, control) = match mode {
        0 => {
            return Some([
                1,
                bcd(u32::try_from(media.tracks().len()).expect("validated track count")),
                0,
                0,
            ]);
        }
        1 => (media.lead_out(), 0),
        2 => media
            .tracks()
            .get(decimal(track).saturating_sub(1) as usize)
            .map_or((media.lead_out(), 0), |track| {
                (track.index_one, u8::from(track.data) << 2)
            }),
        _ => return None,
    };
    let [m, s, f] = msf(position);
    Some([m, s, f, control])
}

pub(super) fn sub_q(media: &CdMedia, s: &AudioState, data_lba: u32, head: Option<u32>) -> [u8; 10] {
    let lba = head.unwrap_or_else(|| s.position(data_lba));
    let (control, track, relative) = track_at(media, lba).map_or((1, 0, 0), |(index, _)| {
        let t = &media.tracks()[index];
        (
            1 | (u8::from(t.data) << 6),
            bcd(u32::try_from(index).expect("validated track index") + 1),
            lba + BIAS - t.index_one,
        )
    });
    let [rm, rs, rf] = msf(relative);
    let [m, sec, f] = msf(lba);
    [s.mode as u8, control, track, 1, rm, rs, rf, m, sec, f]
}

const BANDS: [(u32, u32); 14] = [
    (12_572, 13_347),
    (30_244, 14_682),
    (49_523, 16_017),
    (70_408, 17_351),
    (92_900, 18_686),
    (116_998, 20_021),
    (142_703, 21_356),
    (170_014, 22_690),
    (198_932, 24_025),
    (229_456, 25_360),
    (261_587, 26_695),
    (295_324, 28_029),
    (330_668, 29_364),
    (333_012, 30_699),
];

fn band(lba: u32) -> usize {
    BANDS.iter().position(|&(last, _)| lba <= last).unwrap_or(0)
}

pub(super) const fn millis(ms: u64) -> u64 {
    ms * Grid::MILLISECOND / Grid::MASTER * Grid::MASTER
}

pub(super) fn seek_ticks(from: u32, to: u32) -> u64 {
    let distance = from.abs_diff(to);
    let half_turn = u64::from(BANDS[band(to)].1) * 100 / 2;
    if distance < 2 {
        return millis(150);
    }
    if distance < 5 {
        return millis(150 + half_turn / 10_000);
    }

    let low = from.min(to);
    let high = from.max(to);
    let start = band(low);
    let end = band(high);
    let sectors_per_turn = |i: usize| u32::try_from(i).expect("seek band index") + 10;
    // Keep hundredths of a turn so the 1606.48 full-band contribution
    // survives the fit. Partial-band turn counts truncate first.
    let turns = if start < end {
        let partial_low = (BANDS[start].0 - low) / sectors_per_turn(start);
        let partial_high = high.saturating_sub(BANDS[end - 1].0 + 1) / sectors_per_turn(end);
        u64::from(partial_low + partial_high) * 100 + (end - start - 1) as u64 * 160_648
    } else {
        u64::from(distance / sectors_per_turn(start)) * 100
    };
    // Units below are ten-thousandths of a millisecond.
    let time = match turns {
        ..=8_000 => 3_000_000 + half_turn,
        8_001..=16_000 => 3_660_000 + half_turn,
        16_001..=64_400 => (3_660_000 + half_turn).saturating_add_signed(
            (i64::try_from(turns).expect("bounded turn count") - 16_100) * 1666 / 80,
        ),
        _ => 8_000_000 + (turns - 64_400) * 1666 / 195,
    };
    millis(time / 10_000)
}
