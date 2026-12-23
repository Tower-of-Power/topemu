// SPDX-License-Identifier: MPL-2.0
//! NEC PAC register file and arbitration of the shared LD/CD pickup.

use alloc::boxed::Box;

use top_bus::av::PceLdLine;
use top_state::pod_struct;
use top_time::PceTimebase as Grid;

use crate::{
    CdMedia, CdTrack, Frame, LdFormat, LdSide, SectorKind,
    mld::transport::{
        Picture, Transport, bcd, decimal, landing_track, msf, picture, reported_picture,
        seek_ticks, video_aba,
    },
};

use super::{COMPOSITE_LINE_OFFSET, COMPOSITE_LINES};

pub(in crate::pce) const PATH: [u8; 4] = *b"LD00";
pub(in crate::pce) const TAG: [u8; 4] = *b"PCLD";
pub(in crate::pce) const VERSION: u16 = 1;

#[derive(Clone, Copy, Default)]
struct Seek {
    aba: u32,
    due: u64,
}

pod_struct!(Seek { 1 => aba: u32, 2 => due: u64 });

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent register and pickup latches.
pub(in crate::pce) struct PacState {
    input: [u8; 32],
    staged: Option<[u8; 32]>,
    frozen: Option<[u8; 32]>,
    echo: [u8; 32],
    echo_left: [u8; 32],
    status: [u8; 7],
    mechanism: u8,
    reported: u8,
    busy: u8,
    error: u8,
    side_status: u8,
    paused: bool,
    playing: bool,
    seek: Option<Seek>,
    end: Option<u32>,
    head: Transport,
    analog_sample: [i16; 2],
    attenuation: [u8; 2],
    mute: [bool; 2],
    read_paused: bool,
    audio_start: u32,
    end_mode: u8,
}

pod_struct!(PacState {
    1 => input: [u8; 32], 2 => staged: Option<[u8; 32]>, 3 => frozen: Option<[u8; 32]>,
    4 => echo: [u8; 32], 5 => echo_left: [u8; 32], 6 => status: [u8; 7],
    7 => mechanism: u8 => 1..6, 8 => reported: u8 => 1..6, 9 => busy: u8 => 0..11,
    10 => error: u8, 11 => side_status: u8, 12 => paused: bool, 13 => playing: bool,
    14 => seek: Option<Seek>, 15 => end: Option<u32>, 16 => head: Transport,
    17 => analog_sample: [i16; 2],
    18 => attenuation: [u8; 2], 19 => mute: [bool; 2],
    20 => read_paused: bool, 21 => audio_start: u32, 22 => end_mode: u8 => 0..4,
});

impl Default for PacState {
    fn default() -> Self {
        let mut input = [0; 32];
        input[0x1a..=0x1d].fill(0xff);
        let mut head = Transport::COLD;
        head.service = None;
        Self {
            input,
            staged: None,
            frozen: None,
            echo: [0; 32],
            echo_left: [0; 32],
            status: [0; 7],
            mechanism: 2,
            reported: 2,
            busy: 0,
            error: 0,
            side_status: 0,
            paused: false,
            playing: false,
            seek: None,
            end: None,
            head,
            analog_sample: [0; 2],
            attenuation: [0; 2],
            mute: [false; 2],
            read_paused: false,
            audio_start: 150,
            end_mode: 3,
        }
    }
}

impl PacState {
    pub(in crate::pce) fn valid(&self, cut: u64, pictures: &[u32]) -> bool {
        let picture_in_manifest = |p: Picture| {
            pictures
                .get(p.side as usize)
                .is_some_and(|&len| p.index < len)
        };
        (1..=5).contains(&self.mechanism)
            && (1..=5).contains(&self.reported)
            && self.busy <= 10
            && self.echo_left.iter().all(|&n| n <= 5)
            && self.end_mode <= 3
            && self.audio_start < 450_000
            && self.staged.is_none_or(|input| input[0] & 0x80 == 0)
            && self.frozen.is_none_or(|output| output[0] & 0x80 != 0)
            && self
                .seek
                .is_none_or(|seek| seek.aba < 450_000 && seek.due >= cut)
            && self.end.is_none_or(|end| end < 450_000)
            && self.valid_pictures(cut, picture_in_manifest)
    }

    fn valid_pictures(&self, cut: u64, present: impl Fn(Picture) -> bool) -> bool {
        let mut scalar = *self;
        scalar.head.picture = None;
        scalar.head.displayed = None;
        scalar.head.picture_at = None;
        (self.head.picture.is_some() || self.head.picture_at.is_none())
            && self.head.picture.is_none_or(&present)
            && self.head.displayed.is_none_or(present)
            && self.head.picture_at.is_none_or(|at| at <= cut)
            && scalar.head.valid(&[], None, 2)
    }
}

pub(in crate::pce) struct Pac {
    pub state: PacState,
    pub sides: Box<[LdSide]>,
    pub card: Option<crate::pce::mapper::SlotCard>,
    pub slot: Option<u8>,
    digital: Option<(u32, Frame)>,
    analog: Option<(u32, Frame)>,
}

impl Pac {
    pub fn new(sides: Box<[LdSide]>) -> Self {
        Self {
            state: PacState::default(),
            sides,
            card: None,
            slot: Some(0),
            digital: None,
            analog: None,
        }
    }

    pub fn restore(&mut self, state: &PacState, slot: Option<u8>) {
        self.state = *state;
        self.slot = slot;
        self.digital = None;
        self.analog = None;
    }

    pub fn tray(&mut self, open: bool, slot: Option<u8>) {
        self.slot = slot.filter(|_| !open);
        self.mechanism(if open { 1 } else { 2 });
        self.state.head.detach(self.state.input[12] & 0x20 != 0);
        self.state.seek = None;
        self.state.end = None;
        self.state.playing = false;
        self.state.read_paused = false;
        self.state.analog_sample = [0; 2];
        self.analog = None;
        self.digital = None;
    }

    fn side(&self) -> Option<&LdSide> {
        self.slot.and_then(|slot| self.sides.get(usize::from(slot)))
    }

    fn visible(&self) -> bool {
        self.state.mechanism != 1
    }

    pub fn lba(&self) -> u32 {
        u32::try_from(self.state.head.aba.saturating_sub(150)).unwrap_or_default()
    }

    pub fn tray_open(&self) -> bool {
        !self.visible()
    }

    pub fn data_paused(&self) -> bool {
        self.state.read_paused
    }

    pub fn seeking(&self) -> bool {
        self.state.seek.is_some()
    }

    pub fn seek_due(&self) -> Option<u64> {
        self.state.seek.map(|seek| seek.due)
    }

    pub fn seek(&mut self, aba: u32, at: u64, end: Option<u32>, play: bool) {
        let old = self.state.head.aba;
        let target = i32::try_from(aba).expect("admitted disc address");
        let duration = u64::from(seek_ticks(old, target)) * Grid::CDDA_SECTOR;
        self.state.seek = Some(Seek {
            aba,
            due: at.saturating_add(duration),
        });
        self.state.end = end;
        self.state.audio_start = aba;
        self.state.end_mode = 3;
        self.state.read_paused = false;
        self.state.playing = play;
        self.state.head.reset_skip();
    }

    pub fn stop_audio(&mut self) {
        self.state.playing = false;
    }

    pub fn set_audio_end(&mut self, end: u32, mode: u8) {
        if mode <= 3 {
            self.state.end = Some(end);
            self.state.end_mode = mode;
            self.state.playing = mode != 0;
            self.state.read_paused = false;
        }
    }

    pub fn audio_position(&self) -> (u32, u16) {
        (self.lba(), self.state.head.pair)
    }

    pub fn arrive(&mut self, at: u64, disc: Option<&CdMedia>, reading: bool) -> bool {
        if let Some(Seek { aba, due }) = self.state.seek.filter(|seek| seek.due <= at) {
            self.state.seek = None;
            if !reading {
                self.install_position(aba, due, disc);
            }
            return true;
        }
        false
    }

    pub fn deliver(&mut self, lba: u32, at: u64, disc: Option<&CdMedia>) {
        self.install_position(lba + 150, at, disc);
    }

    fn install_position(&mut self, aba: u32, at: u64, disc: Option<&CdMedia>) {
        let pos = i32::try_from(aba).expect("admitted disc address");
        let previous = core::mem::replace(&mut self.state.head.aba, pos);
        self.state.head.track = self
            .side()
            .and_then(|side| landing_track(side, pos))
            .or_else(|| track_number(disc?, aba))
            .unwrap_or(if aba < 150 { 0xa0 } else { 0xaa });
        self.state.head.pair = 0;
        self.follow_picture(at, previous);
    }

    fn follow_picture(&mut self, at: u64, previous: i32) {
        let Some(slot) = self.slot else { return };
        let Some(side) = self.sides.get(usize::from(slot)) else {
            return;
        };
        let state = &mut self.state;
        let p = &mut state.head;
        if let Some(index) = picture(side, p.aba) {
            let old = p.picture;
            let changed =
                old.is_none_or(|prev| prev.side != u32::from(slot) || prev.index != index);
            let control = state.input[12];
            if (control & 0x20 == 0 || old.is_none()) && (!changed || p.qualifies(index)) {
                let field =
                    (state.input[1] >> 6 >= 2 && control & 0x0a != 0).then_some(control & 1 != 0);
                let next = Picture {
                    side: u32::from(slot),
                    index,
                    field,
                };
                if old != Some(next) {
                    p.picture = Some(next);
                    p.picture_at = Some(at);
                }
            }
            if picture(side, previous) != Some(index)
                && control & 0x80 == 0
                && side.format == LdFormat::Cav
                && !matches!(p.mode & 0xf7, 0x20 | 0x21)
            {
                let vbi = side.vbi.pictures()[index as usize];
                if [vbi.field_a, vbi.field_b]
                    .iter()
                    .any(|entry| entry.valid && entry.stop)
                {
                    p.stopped = 1;
                    state.playing = false;
                    state.read_paused = true;
                }
            }
        }
        if p.programmed == Some(p.aba) {
            if state.input[6] & 0x80 != 0 {
                let target = u32::try_from(p.target.unwrap_or(150)).unwrap_or(150);
                self.seek(target, at, None, true);
            } else {
                p.stopped = 3;
                p.programmed = None;
                state.playing = false;
                state.read_paused = true;
                state.status[1..6].fill(0xff);
                state.status[6] = 0;
            }
        }
    }

    /// The pair clock is PC Engine CD-DA's. READ moves the pickup separately,
    /// when a sector has actually drained through the SCSI data port.
    pub fn pair(&mut self, at: u64, disc: Option<&CdMedia>, reading: bool) -> ([i16; 2], bool) {
        let Some(disc) = disc else {
            return ([0; 2], false);
        };
        let state = &mut self.state;
        let aba = u32::try_from(state.head.aba).unwrap_or_default();
        let cursor = state.head.pair;
        let digital = if !reading && state.playing && state.seek.is_none() {
            cached_pair(&mut self.digital, aba, cursor, |frame| {
                disc.read_normalized(aba, frame).is_ok() && frame.kind == SectorKind::Audio
            })
        } else {
            [0; 2]
        };
        state.analog_sample = self
            .slot
            .and_then(|slot| self.sides.get(usize::from(slot)))
            .map_or([0; 2], |side| {
                cached_pair(&mut self.analog, aba, cursor, |frame| {
                    side.analog.read(aba, frame).is_ok()
                })
            });
        let sector_done = state.head.advance_pair();
        let mut finished = false;
        if !reading && sector_done && state.playing && state.seek.is_none() {
            let stride = if state.end.is_some() {
                1
            } else {
                state.head.stride()
            };
            let next = state.head.aba + stride;
            if next < 0
                || next >= i32::try_from(disc.lead_out()).unwrap_or_default()
                || state.end.is_some_and(|end| aba >= end)
            {
                if state.end.is_some() && state.end_mode == 1 {
                    let restart = state.audio_start;
                    self.install_position(restart, at, Some(disc));
                } else {
                    state.playing = false;
                    finished = state.end_mode == 2;
                }
            } else {
                let still = self
                    .slot
                    .and_then(|slot| self.sides.get(usize::from(slot)))
                    .is_some_and(|side| {
                        state.head.mode & 0xf7 == 0x21
                            && picture(side, next) != picture(side, state.head.aba)
                    });
                if still {
                    state.head.change_mode(0x20);
                }
                self.install_position(u32::try_from(next).unwrap_or_default(), at, Some(disc));
            }
        }
        (digital, finished)
    }

    pub fn audio(&self) -> top_audio::pce::LdAudio {
        let input = self.state.input;
        let mode = input[1] >> 6;
        let d = input[13];
        let a = input[14];
        let step = self.state.head.mode >> 4 == 2;
        let digital_gain = if step || mode != 0 && (d >> 6 == 2 || mode == 1 && d & 16 != 0) {
            0
        } else if mode == 0 || d >> 6 == 3 {
            255
        } else {
            input[15]
        };
        let analog =
            if !step && (mode >= 2 || mode == 1 && d & 16 != 0) && a & 0x80 == 0 && a & 3 != 3 {
                let raw = self.state.analog_sample;
                let routed = match a & 3 {
                    1 => [raw[0]; 2],
                    2 => [raw[1]; 2],
                    _ => raw,
                };
                core::array::from_fn(|i| {
                    let gain = 256 - i32::from(self.state.attenuation[i]);
                    if self.state.mute[i] {
                        0
                    } else {
                        i16::try_from(i32::from(routed[i]) * gain / 256).unwrap_or_default()
                    }
                })
            } else {
                [0; 2]
            };
        top_audio::pce::LdAudio {
            analog,
            digital_gain,
            digital_route: if mode == 0 { 0 } else { d & 3 },
        }
    }

    pub fn line(&mut self, raster: u16) -> PceLdLine {
        let control = self.state.input[12];
        let head = &mut self.state.head;
        if usize::from(raster) == COMPOSITE_LINES - COMPOSITE_LINE_OFFSET {
            head.displayed = head.picture;
            if control & 0x2a == 0 {
                head.field_b = !head.field_b;
            }
        }
        let blank =
            control & 4 != 0 || control & 0x20 == 0 && (self.state.paused || head.stopped != 0);
        let picture = head.displayed.filter(|_| !blank);
        PceLdLine {
            picture: picture.and_then(|p| Some((u8::try_from(p.side).ok()?, p.index))),
            second: picture.and_then(|p| p.field).unwrap_or(head.field_b),
            mode: self.state.input[1] >> 6,
            weights: core::array::from_fn(|i| self.state.input[0x1a + i] >> 2),
        }
    }

    pub fn read(&mut self, output: bool, index: usize, disc: Option<&CdMedia>) -> u8 {
        if output && self.state.echo_left[index] != 0 {
            self.state.echo_left[index] -= 1;
            return self.state.echo[index];
        }
        if output && index == 6 && self.state.frozen.is_none() {
            return self.mechanism_read();
        }
        self.peek(output, index, disc)
    }

    pub fn peek(&self, output: bool, index: usize, disc: Option<&CdMedia>) -> u8 {
        if !output {
            return self.state.staged.as_ref().unwrap_or(&self.state.input)[index];
        }
        if self.state.echo_left[index] != 0 {
            return self.state.echo[index];
        }
        self.state
            .frozen
            .as_ref()
            .map_or_else(|| self.output(index, disc), |bytes| bytes[index])
    }

    /// Returns whether a guest LD operation took over the SCSI data head.
    pub fn write(
        &mut self,
        output: bool,
        index: usize,
        byte: u8,
        at: u64,
        disc: Option<&CdMedia>,
    ) -> bool {
        if output {
            if let Some(frozen) = &mut self.state.frozen {
                frozen[index] = if index == 0 {
                    0x80 | (byte & 0x7f)
                } else {
                    byte
                };
            } else {
                self.state.echo[index] = byte;
                self.state.echo_left[index] = 5;
            }
            match index {
                0 => self.state.status[0] = byte & 0x3e,
                0x1a..=0x1f => self.state.status[index - 0x19] = byte,
                _ => {}
            }
            return false;
        }
        if index != 0 {
            if let Some(staged) = &mut self.state.staged {
                staged[index] = byte;
                if index < 0x19 {
                    return false;
                }
            }
            return self.apply(index, byte, at, disc);
        }
        if byte & 0x40 != 0 {
            if self.state.frozen.is_none() {
                let status = self.mechanism_read();
                self.state.frozen = Some(core::array::from_fn(|i| {
                    if i == 6 { status } else { self.output(i, disc) }
                }));
            }
        } else {
            self.state.frozen = None;
        }
        if byte & 0x80 == 0 {
            self.state.staged.get_or_insert(self.state.input)[0] = byte;
            return false;
        }
        if let Some(mut staged) = self.state.staged.take() {
            staged[0] = byte;
            self.state.input[6..=11].copy_from_slice(&staged[6..=11]);
            self.latch_target(staged[2], disc);
            let mut took_head = self.apply(2, staged[2], at, disc);
            took_head |= self.apply(3, staged[3], at, disc);
            for (i, value) in staged.into_iter().enumerate() {
                took_head |= self.apply(i, value, at, disc);
            }
            if staged[6] & 3 == 3 {
                self.program_stop();
            }
            return took_head;
        }
        self.apply(0, byte, at, disc)
    }

    fn apply(&mut self, index: usize, byte: u8, at: u64, disc: Option<&CdMedia>) -> bool {
        let prev = self.state.input[index];
        let changed = prev ^ byte;
        self.state.input[index] = byte;
        if matches!(index, 0x1e | 0x1f) {
            let control = self.state.input[0x1e];
            if control & 2 != 0 {
                for channel in 0..2 {
                    if control & 4 == 0 || channel == usize::from(control & 1) {
                        if control & 8 == 0 {
                            self.state.attenuation[channel] = byte;
                            self.state.mute[channel] = false;
                        } else if index == 0x1e {
                            self.state.mute[channel] = true;
                        }
                    }
                }
            }
        }
        match index {
            0 if changed & 1 != 0 => {
                self.state.error = 0;
                self.state.head.stopped = 0;
                self.state.read_paused = self.state.paused;
                if self.state.input[3] & 0xf7 == 0x21 {
                    self.state.head.change_mode(self.state.input[3]);
                }
                self.state.head.reset_skip();
                if self.armed_seek(at, disc) {
                    return true;
                }
                if self.state.mechanism == 5 && self.state.end.is_none() {
                    self.state.playing = !self.state.paused;
                }
            }
            2 if changed & 0x3f != 0 => return self.request(prev, byte, at, disc),
            3 if changed != 0 => {
                if byte >> 4 <= 3 {
                    self.state.error = 0;
                    self.state.head.change_mode(byte);
                } else {
                    self.state.error = 0x10;
                }
            }
            6..=11 if changed != 0 && self.state.input[6] & 3 == 3 => self.program_stop(),
            6..=11 if changed != 0 && matches!(self.state.input[6] & 7, 2 | 5 | 6) => {
                return self.armed_seek(at, disc);
            }
            _ => {}
        }
        false
    }

    fn request(&mut self, old: u8, byte: u8, at: u64, disc: Option<&CdMedia>) -> bool {
        self.state.error = 0;
        let request = byte & 15;
        match request {
            1..=3 => {
                self.mechanism(request);
                self.state.paused = false;
                self.state.playing = false;
                self.state.seek = None;
                if request == 1 {
                    self.state.side_status = 0;
                }
                return true;
            }
            4 | 5 if disc.is_some() => {
                if request == 4 && self.state.mechanism >= 4 {
                    self.state.error = 0x10;
                    return false;
                }
                let loading = self.state.mechanism < 4;
                self.mechanism(request);
                self.state.side_status = 8 | self
                    .side()
                    .map_or(0, |s| if s.side <= 1 { 0x40 } else { 0x80 });
                self.state.paused = request == 4 || byte & 0x10 != 0;
                self.state.read_paused = self.state.paused;
                self.state.playing = !self.state.paused;
                if loading {
                    self.state.head.target = None;
                    self.state.head.stopped = 0;
                    if request == 5 && self.armed_seek(at, disc) {
                        return true;
                    }
                    if let Some(first) = disc.and_then(|media| media.tracks().first()) {
                        self.seek(first.index_one, at, None, self.state.playing);
                    }
                    return true;
                }
            }
            0 | 7 if request == 0 || disc.is_some() && self.visible() => {
                if (old ^ byte) & 0x10 != 0 {
                    self.state.paused = byte & 0x10 != 0;
                    self.state.read_paused = self.state.paused;
                    self.state.playing = !self.state.paused;
                }
            }
            _ => {
                self.state.error = if disc.is_none() || !self.visible() {
                    0x12
                } else {
                    0x10
                }
            }
        }
        false
    }

    fn mechanism(&mut self, value: u8) {
        if self.state.mechanism != value {
            self.state.mechanism = value;
            self.state.busy = 10;
        }
    }

    fn mechanism_status(&self) -> u8 {
        self.state.reported
            | (u8::from(self.state.paused) << 4)
            | if self.state.reported == 5 && self.seeking() {
                0xa0
            } else {
                0
            }
            | if self.state.busy != 0 { 0x80 } else { 0 }
    }

    fn mechanism_read(&mut self) -> u8 {
        let output = self.mechanism_status();
        self.state.busy = self.state.busy.saturating_sub(1);
        if self.state.busy == 0 {
            self.state.reported = self.state.mechanism;
        }
        output
    }

    fn latch_target(&mut self, request: u8, disc: Option<&CdMedia>) -> bool {
        let selector = self.state.input[6] & 7;
        if !matches!(selector, 1 | 2 | 5 | 6) {
            return true;
        }
        let [m, s, f] = [9, 10, 11].map(|i| decimal(self.state.input[i]));
        let offset = m * 4500 + s * 75 + f;
        let target = match selector {
            1 | 5 => u8::try_from(decimal(self.state.input[7]))
                .ok()
                .and_then(|track| track_at(disc?, track))
                .map(|t| {
                    i32::try_from(t.index_one).unwrap_or_default()
                        + if selector == 1 { offset } else { 0 }
                }),
            2 => Some(offset),
            6 => self
                .side()
                .map(|side| video_aba(side.format, &self.state.input, false)),
            _ => None,
        };
        if self.state.mechanism == 5
            && request & 15 == 5
            && let Some(target) = target.filter(|target| (0..450_000).contains(target))
        {
            self.state.head.target = Some(target);
            return true;
        }
        self.state.error = 0x11;
        false
    }

    fn armed_seek(&mut self, at: u64, disc: Option<&CdMedia>) -> bool {
        let request = self.state.input[2];
        if request & 0x20 == 0 || self.state.mechanism != 5 || !self.latch_target(request, disc) {
            return false;
        }
        let target = u32::try_from(self.state.head.target.unwrap_or(150)).unwrap_or(150);
        self.seek(target, at, None, !self.state.paused);
        true
    }

    fn program_stop(&mut self) {
        let input = self.state.input;
        self.state.status[6] = 1;
        if input[7] == 0xff {
            self.state.head.programmed = None;
            self.state.status[1..6].fill(0xff);
        } else if let Some(format) = self.side().map(|side| side.format) {
            self.state.status[1..6].copy_from_slice(&[
                if input[7] == 0 { 0xff } else { input[7] },
                if format == LdFormat::Cav {
                    0
                } else {
                    input[11]
                },
                input[10],
                input[9],
                input[8] & 15,
            ]);
            self.state.head.programmed = Some(video_aba(format, &input, true));
        }
    }

    fn output(&self, i: usize, disc: Option<&CdMedia>) -> u8 {
        let state = &self.state;
        let side = self.side();
        let present = disc.filter(|_| self.visible());
        let loaded = state.mechanism >= 4 && present.is_some();
        let running = state.mechanism == 5 && loaded;
        let cd = present.is_some() && side.is_none();
        let track = disc.and_then(|disc| track_at(disc, state.head.track));
        match i {
            0 => 0x80 | state.status[0] | (state.input[0] & 1),
            1 => 0x80,
            2 if !self.visible() => 0,
            2 if present.is_none() => 0x10,
            2 if cd => 0x20,
            2 if !loaded => 0x80,
            2 => {
                if side.is_some_and(|side| side.format == LdFormat::Clv) {
                    0xc6
                } else {
                    0xc5
                }
            }
            3 => state.side_status,
            4 => {
                let route = if cd { 0 } else { (state.input[13] & 0x10) << 3 };
                let unloaded = if loaded && !cd { 0 } else { 0x20 };
                route
                    | unloaded
                    | if cd {
                        if loaded { 2 } else { 0 }
                    } else if track.is_some_and(|track| !track.data) {
                        0x0c
                    } else {
                        0x0e
                    }
            }
            5 => 0x7f,
            6 => self.mechanism_status(),
            7 => state.head.rate(),
            8 => {
                (if running && !cd { 0x80 } else { 0 })
                    | (if loaded || cd { 0x40 } else { 0 })
                    | u8::from(loaded)
            }
            9 => state.error | state.head.stopped,
            0x0a..=0x0f => state.input[i - 4],
            0x10 => state.input[5],
            0x11..=0x14 => self.toc(present)[i - 0x11],
            0x15 if running && state.head.track > 99 => state.head.track,
            0x15 if running => bcd(u32::from(state.head.track)),
            0x15 => u8::from(present.is_some()),
            0x16..=0x19 if running => self.position(side, track)[i - 0x16],
            0x1a..=0x1f => state.status[i - 0x19],
            _ => 0,
        }
    }

    fn position(&self, side: Option<&LdSide>, track: Option<&CdTrack>) -> [u8; 4] {
        let aba = self.state.head.aba;
        let p = reported_picture(aba);
        match side.map(|s| s.format) {
            Some(LdFormat::Cav) => [bcd(p / 10_000), bcd(p / 100), bcd(p), 0],
            Some(LdFormat::Clv) => [
                bcd(p / 108_000),
                bcd(p / 1800 % 60),
                bcd(p / 30 % 60),
                bcd(p % 30),
            ],
            None => {
                let absolute = u32::try_from(aba).unwrap_or_default();
                let [m, s, f] = msf(absolute.abs_diff(track.map_or(150, |t| t.index_one)));
                [1, m, s, f]
            }
        }
    }

    fn toc(&self, disc: Option<&CdMedia>) -> [u8; 4] {
        let query = self.state.input[5];
        let pos = u32::try_from(self.state.head.aba).unwrap_or_default();
        let reply = |track: Option<&CdTrack>, aba| {
            let [m, s, f] = msf(aba);
            [
                track.map_or(0xf1, |t| if t.data { 0x41 } else { 1 }),
                m,
                s,
                f,
            ]
        };
        match query {
            0 => reply(disc.and_then(|d| track_at(d, self.state.head.track)), pos),
            0xa0 | 0xb0 => disc.map_or([0; 4], |d| {
                [
                    0,
                    1,
                    bcd(u32::try_from(d.tracks().len()).unwrap_or_default()),
                    0,
                ]
            }),
            0xa1 | 0xb1 | 0xff if disc.is_some() => {
                let aba = if query == 0xff {
                    pos
                } else {
                    disc.map_or(0, CdMedia::lead_out)
                };
                let [m, s, f] = msf(aba);
                [0, m, s, f]
            }
            0xa1 | 0xb1 => [0; 4],
            1..=0x99 => disc
                .and_then(|d| track_at(d, u8::try_from(decimal(query)).ok()?))
                .map_or([0, 0xff, 0xff, 0xff], |t| reply(Some(t), t.index_one)),
            _ => [0, 0xff, 0xff, 0xff],
        }
    }
}

fn track_at(media: &CdMedia, track: u8) -> Option<&CdTrack> {
    usize::from(track)
        .checked_sub(1)
        .and_then(|i| media.tracks().get(i))
}

fn track_number(media: &CdMedia, aba: u32) -> Option<u8> {
    (aba >= 150 && aba < media.lead_out()).then(|| {
        u8::try_from(media.tracks().partition_point(|t| t.start <= aba)).unwrap_or_default()
    })
}

fn cached_pair(
    cache: &mut Option<(u32, Frame)>,
    aba: u32,
    cursor: u16,
    read: impl FnOnce(&mut Frame) -> bool,
) -> [i16; 2] {
    if cache.as_ref().is_none_or(|(key, _)| *key != aba) {
        let mut frame = Frame::default();
        if !read(&mut frame) {
            frame.raw.fill(0);
        }
        *cache = Some((aba, frame));
    }
    let raw = &cache.as_ref().expect("latched sector").1.raw;
    let i = usize::from(cursor) * 4;
    [
        i16::from_le_bytes([raw[i], raw[i + 1]]),
        i16::from_le_bytes([raw[i + 2], raw[i + 3]]),
    ]
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec};
    use core::num::NonZeroU64;

    use top_huc6280::Read;

    use super::*;
    use crate::{
        CdRegion, CdSector,
        pce::{
            Pce,
            ld::{LdBootMedia, NEC_PAC_BIOS_LEN},
            prelude::*,
            tests::tamper,
        },
    };

    fn disc() -> CdMedia {
        CdMedia::new(
            Box::new([CdTrack {
                start: 0,
                index_one: 150,
                data: true,
            }]),
            180,
        )
        .unwrap()
        .with_sectors(
            vec![
                CdSector {
                    raw: [0; 2352],
                    subcode: [0; 96]
                };
                180
            ]
            .into_boxed_slice(),
        )
        .unwrap()
    }

    #[test]
    fn nec_bank_and_cd_register_aliases_round_trip_through_pcld() {
        let media = LdBootMedia::Cd(Box::new([disc()]));
        let mut system = Pce::power_on_ld_checked(
            &vec![0; NEC_PAC_BIOS_LEN],
            CdRegion::Japan,
            media,
            None,
            crate::pce::PceAccessories::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        tamper(&mut system, |devices| {
            assert_eq!(devices.read(0x1f_f947, 0).value, Read::Driven(0));
            assert_eq!(devices.read(0x1f_f944, 0).value, Read::Driven(0x20));
            devices.write(0x1f_f920, 0, 0);
            devices.write(0x1f_f923, 0x36, 0);
            assert_eq!(devices.read(0x1f_f947, 0).value, Read::Driven(0));
            devices.write(0x1f_f920, 0x80, 0);
            assert_eq!(devices.read(0x1f_f947, 0).value, Read::Driven(0x36));
            devices.write(0x1f_f947, 0x45, 0);
            assert_eq!(
                devices.read(0x1f_f8d0, 0).value,
                devices.read(0x1f_f800, 0).value
            );
        });
        let mut tools = system.pce_file_tools().unwrap();
        let mut bytes = vec![0; tools.bound];
        let count = system.pce_save_file(&mut bytes, &mut tools).unwrap();
        assert!(bytes[..count].windows(4).any(|tag| tag == TAG));
        assert_eq!(top_state::file::layout::<PacState>(), 0xdac6_297b_b89b_51a4);
        tamper(&mut system, |devices| {
            for _ in 0..5 {
                assert_eq!(devices.read(0x1f_f947, 0).value, Read::Driven(0x45));
            }
            assert_eq!(devices.read(0x1f_f947, 0).value, Read::Driven(0x36));
        });
        system.pce_load_file(&bytes[..count], &mut tools).unwrap();
        assert_eq!(
            tamper(&mut system, |dev| dev.read(0x1f_f947, 0).value),
            Read::Driven(0x45)
        );
    }

    #[test]
    fn picture_stop_follows_a_sector_delivered_by_the_cd_port() {
        use crate::{FrameSource, LdRegions, MediaFault, PictureVbi, VbiEntry, VbiField, VbiTable};
        use alloc::sync::Arc;

        struct Analog;
        impl FrameSource for Analog {
            fn identity(&self) -> [u8; 32] {
                [1; 32]
            }
            fn media_digest(&self) -> [u8; 32] {
                [2; 32]
            }
            fn read(&self, _: u32, frame: &mut Frame) -> Result<(), MediaFault> {
                frame.raw.fill(1);
                Ok(())
            }
        }

        let media = Arc::new(disc());
        let mut vbi = vec![
            PictureVbi {
                field_a: VbiEntry {
                    field: VbiField::A,
                    valid: false,
                    code: 0,
                    stop: false
                },
                field_b: VbiEntry {
                    field: VbiField::B,
                    valid: false,
                    code: 0,
                    stop: false
                },
            };
            73
        ];
        // ABA 152 is CAV picture 62. The VBI table has one lead-in picture.
        vbi[62].field_a = VbiEntry {
            field: VbiField::A,
            valid: true,
            code: 0x82_cfff,
            stop: true,
        };
        let mut pac = Pac::new(Box::new([LdSide {
            sequence: 1,
            side: 1,
            format: LdFormat::Cav,
            regions: LdRegions {
                lead_in: 1,
                active: 71,
                lead_out: 1,
            },
            digital: Arc::clone(&media),
            analog: Arc::new(Analog),
            vbi: VbiTable::new(vbi.into_boxed_slice()),
            video_identity: [3; 32],
            identity: [4; 32],
        }]));
        pac.deliver(1, 0, Some(&media));
        assert_eq!(pac.peek(true, 9, Some(&media)), 0);
        pac.deliver(2, 0, Some(&media));
        assert_eq!(pac.peek(true, 9, Some(&media)), 1);
        assert!(pac.data_paused());
        assert_eq!(pac.peek(true, 7, Some(&media)), 0x20);
        assert_eq!(pac.line(260).picture, None);
        pac.write(false, 12, 0x20, 1, Some(&media));
        assert_eq!(pac.line(260).picture, Some((0, 62)));
    }

    #[test]
    fn seeking_preserves_the_old_head_position_until_arrival() {
        let media = disc();
        let mut pac = Pac::new(Box::default());
        pac.deliver(4, 0, Some(&media));
        pac.seek(167, 0, Some(169), true);
        let due = pac.seek_due().unwrap();
        assert!(!pac.arrive(due - 1, Some(&media), false));
        assert_eq!(pac.lba(), 4);
        assert!(pac.arrive(due, Some(&media), false));
        assert_eq!(pac.lba(), 17);
        assert_eq!(pac.peek(true, 6, Some(&media)), 2);
    }
}
