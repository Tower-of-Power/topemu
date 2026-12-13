// SPDX-License-Identifier: MPL-2.0
//! PD6103A bridge per pac-bridge.md §§1–5 (single-source, ares).
use top_bus::CycleReq;
use top_state::pod_struct;
use top_time::Time;

use super::audio::Sound;
use super::transport::{
    Picture, bcd, decimal, landing_track, msf, picture, reported_picture, video_aba,
};
use super::{LdFormat, LdSide, Transport};

#[derive(Clone, Copy)]
pub(crate) struct Access<'a> {
    pub side: Option<&'a LdSide>,
    pub edge: u64,
    pub when: Time,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct VideoInput {
    picture: Option<Picture>,
    control: u8,
    mode: u8,
    weights: [u8; 2],
    paused: bool,
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent bridge latches.
pub(crate) struct Bridge {
    pub(super) input: [u8; 32],
    pub(crate) sound: Sound,
    staged: [u8; 32],
    frozen: [u8; 32],
    echo: [u8; 32],
    echo_left: [u8; 32],
    output_bits: [u8; 7],
    staging: bool,
    snapshot: bool,
    paused: bool,
    mechanism: u8,
    reported: u8,
    busy_left: u8,
    error: u8,
    pub(crate) word_switch: bool,
    pub(crate) transport: Transport,
    side_status: u8,
}

pod_struct!(Bridge {
    1 => input: [u8; 32], 2 => staged: [u8; 32], 3 => frozen: [u8; 32],
    4 => echo: [u8; 32], 5 => echo_left: [u8; 32], 6 => output_bits: [u8; 7],
    7 => staging: bool, 8 => snapshot: bool, 9 => paused: bool,
    10 => mechanism: u8 => 1..6, 11 => reported: u8 => 0..6, 12 => busy_left: u8 => 0..11,
    13 => error: u8, 14 => word_switch: bool, 15 => transport: Transport, 16 => side_status: u8, 17 => sound: Sound,
});

impl Default for Bridge {
    fn default() -> Self {
        Self::COLD
    }
}

impl Bridge {
    pub(crate) const TAG: [u8; 4] = *b"MLD ";
    pub(crate) const VERSION: u16 = 3;

    const COLD: Self = Self {
        input: {
            let mut input = [0; 32];
            input[0x1a] = 0xff;
            input[0x1b] = 0xff;
            input[0x1c] = 0xff;
            input[0x1d] = 0xff;
            input
        },
        sound: Sound::COLD,
        staged: [0; 32],
        frozen: [0; 32],
        echo: [0; 32],
        echo_left: [0; 32],
        output_bits: [0; 7],
        staging: false,
        snapshot: false,
        paused: false,
        mechanism: 2,
        reported: 0,
        busy_left: 0,
        error: 0,
        word_switch: false,
        transport: Transport::COLD,
        side_status: 0,
    };

    pub(crate) fn gate_reset(&mut self) {
        let old = *self;
        *self = Self::COLD;
        self.input[0x0c..].copy_from_slice(&old.input[0x0c..]);
        self.sound = old.sound;
        self.word_switch = old.word_switch;
        self.transport.media_events = old.transport.media_events;
        self.transport.picture = old.transport.picture;
        self.transport.picture_at = old.transport.picture_at;
        self.transport.displayed = old.transport.displayed;
        self.transport.field_b = old.transport.field_b;
        self.transport.raster_blank = old.transport.raster_blank;
        self.transport.raster_at = old.transport.raster_at;
    }

    pub(crate) fn tray_open(&self) -> bool {
        self.mechanism == 1
    }

    pub(crate) fn valid(&self, sides: &[LdSide], selected: Option<u32>) -> bool {
        matches!(self.mechanism, 1..=5)
            && self.reported <= 5
            && (self.side_status == 0 || !self.tray_open())
            && matches!(self.side_status, 0 | 0x48 | 0x88)
            && self.transport.valid(sides, selected, self.mechanism)
            && self.busy_left <= 10
            && self.echo_left.iter().all(|&count| count <= 5)
            && matches!(self.error, 0 | 0x10..=0x12)
            && self.output_bits[0] & !0x3e == 0
            && (!self.snapshot || self.frozen[0] & 0x80 != 0)
            && (!self.staging || self.staged[0] & 0x80 == 0)
    }

    /// The caller supplies incoming bus data in physical lanes. A word with
    /// both lanes asserted exposes the reference's zero-extended byte.
    #[cfg(test)]
    pub(crate) fn access(&mut self, req: &CycleReq, incoming: u16) -> u16 {
        self.access_at(
            req,
            incoming,
            Access {
                side: None,
                edge: 0,
                when: Time::drive(0),
            },
        )
    }

    pub(crate) fn access_at(&mut self, req: &CycleReq, incoming: u16, at: Access<'_>) -> u16 {
        if !req.strobes().1 {
            return incoming;
        }
        let index = ((req.addr >> 1) & 31) as usize;
        let output = req.addr & 0x80 != 0;
        if req.kind.is_write() {
            let byte = req.data.to_be_bytes()[3];
            if output {
                self.write_output(index, byte);
            } else {
                self.write_input(index, byte, at);
            }
            return incoming;
        }
        u16::from(if output {
            self.read_output(index, at.side)
        } else if self.staging {
            self.staged[index]
        } else {
            self.input[index]
        })
    }

    fn write_input(&mut self, index: usize, byte: u8, at: Access<'_>) {
        if index == 0 {
            self.write_control(byte, at);
        } else if self.staging && index < 0x19 {
            self.staged[index] = byte;
        } else {
            if self.staging {
                self.staged[index] = byte;
            }
            self.apply_input(index, byte, at);
        }
    }

    fn write_control(&mut self, byte: u8, at: Access<'_>) {
        let freeze = byte & 0x40 != 0;
        if freeze && !self.snapshot {
            for index in 0..32 {
                self.frozen[index] = self.live_output(index, at.side);
            }
        }
        self.snapshot = freeze;

        if byte & 0x80 == 0 {
            if !self.staging {
                self.staged = self.input;
                self.staging = true;
            }
            self.staged[0] = byte;
            return;
        }

        if self.staging {
            self.staged[0] = byte;
            self.staging = false;

            // Publish the target bank before mechanism and mode changes.
            // Relative and absolute targets require media in the old mechanism.
            let previous_target: [u8; 6] = self.input[6..=0x0b].try_into().unwrap();
            self.input[6..=0x0b].copy_from_slice(&self.staged[6..=0x0b]);
            if matches!(self.input[6] & 3, 1 | 2) {
                self.latch_target(at.side, self.staged[2]);
            }
            self.apply_input(2, self.staged[2], at);
            self.apply_input(3, self.staged[3], at);
            // I02/I03 are inert repeats. I00 observes the target bank before
            // individual parameters apply their post-commit effects.
            for index in 0..32 {
                let byte = self.staged[index];
                if (6..=0x0b).contains(&index) {
                    self.apply_input_change(index, previous_target[index - 6], byte, at, true);
                } else {
                    self.apply_input(index, byte, at);
                }
            }
        }
        self.apply_input(0, byte, at);
    }

    fn apply_input(&mut self, index: usize, byte: u8, at: Access<'_>) {
        let old = self.input[index];
        // The live selector arms a seek before the new selector is stored.
        if index == 6 && (old ^ byte) & 7 != 0 && matches!(byte & 7, 2 | 5 | 6) {
            self.seek_if_armed(at);
        }
        self.input[index] = byte;
        // I1E is itself a level write, even on an unchanged selector.
        if matches!(index, 0x1e | 0x1f) {
            self.sound.write(self.input[0x1e], index, byte);
        }
        self.apply_input_change(index, old, byte, at, false);
    }

    fn apply_input_change(
        &mut self,
        index: usize,
        old: u8,
        byte: u8,
        at: Access<'_>,
        staged: bool,
    ) {
        if old == byte {
            return;
        }
        match index {
            0 if (old ^ byte) & 1 != 0 => {
                self.error = 0;
                self.transport.stopped = 0;
                if self.input[3] & 0xf7 == 0x21 {
                    self.transport.change_mode(self.input[3]);
                }
                self.transport.reset_skip();
                self.seek_if_armed(at);
                self.transport.set_running(self.playing(), at.edge);
            }
            2 if (old ^ byte) & 0x3f != 0 => self.mechanism_request(old, byte, at),
            3 if byte >> 4 <= 3 => {
                self.error = 0;
                self.transport.change_mode(byte);
                self.transport.set_running(self.playing(), at.edge);
            }
            3 => self.error = 0x10,
            6..=0x0b if self.input[6] & 3 == 3 => {
                if index != 6 || (old ^ byte) & 7 != 0 {
                    self.program_stop(at);
                }
            }
            7..=0x0b if !staged && matches!(self.input[6] & 7, 2 | 5 | 6) => {
                self.seek_if_armed(at);
            }
            _ => {}
        }
    }

    fn mechanism_request(&mut self, old: u8, byte: u8, at: Access<'_>) {
        self.error = 0;
        let request = byte & 15;
        if (old ^ byte) & 0x10 != 0 && matches!(request, 0 | 5 | 7) {
            self.paused = byte & 0x10 != 0;
        }
        match request {
            1..=3 => self.set_tray_state(request),
            4 | 5 if at.side.is_some() => {
                if request == 4 && self.mechanism >= 4 {
                    self.error = 0x10;
                    return;
                }
                let loading = self.mechanism < 4;
                self.mechanism = request;
                let side = at.side.unwrap();
                self.side_status = if side.side <= 1 { 0x48 } else { 0x88 };
                self.paused = request == 4 || byte & 0x10 != 0;
                if loading {
                    self.transport.stopped = 0;
                    self.transport.target = None;
                    self.transport.seek(
                        side,
                        i32::try_from(side.digital.tracks()[0].index_one).unwrap(),
                        at.edge,
                    );
                    if request == 5 {
                        self.seek_if_armed(at);
                    }
                }
            }
            0 => {}
            7 if at.side.is_some() && self.mechanism != 1 => {}
            _ if at.side.is_none() || self.mechanism == 1 => self.error = 0x12,
            _ => self.error = 0x10,
        }
        self.transport.set_running(self.playing(), at.edge);
    }

    fn set_tray_state(&mut self, mechanism: u8) {
        self.mechanism = mechanism;
        self.paused = false;
        self.transport.detach(self.hold());
        if mechanism == 1 {
            self.side_status = 0;
        }
    }

    pub(crate) fn host_tray(&mut self, open: bool) {
        self.set_tray_state(if open { 1 } else { 2 });
        self.transport.media_events = self.transport.media_events.wrapping_add(1);
    }

    fn seek_if_armed(&mut self, at: Access<'_>) {
        if self.input[2] & 0x20 == 0 || self.mechanism != 5 {
            return;
        }
        if self.latch_target(at.side, self.input[2])
            && let Some(side) = at.side
        {
            self.seek_saved(side, at.edge);
        }
    }

    fn seek_saved(&mut self, side: &LdSide, at: u64) {
        let target = self
            .transport
            .target
            .unwrap_or(i32::try_from(side.digital.tracks()[0].index_one).unwrap());
        self.transport.seek(side, target, at);
    }

    fn latch_target(&mut self, side: Option<&LdSide>, request: u8) -> bool {
        let Some(side) = side.filter(|_| self.mechanism == 5 && request & 15 == 5) else {
            self.error = 0x11;
            return false;
        };
        let [m, s, f] = [9, 10, 11].map(|i| decimal(self.input[i]));
        let offset = m * 4500 + s * 75 + f;
        let target = match self.input[6] & 7 {
            1 | 5 => {
                let track = usize::try_from(decimal(self.input[7])).unwrap();
                let Some(track) = track
                    .checked_sub(1)
                    .and_then(|i| side.digital.tracks().get(i))
                else {
                    self.error = 0x11;
                    return false;
                };
                i32::try_from(track.index_one).unwrap()
                    + if self.input[6] & 7 == 1 { offset } else { 0 }
            }
            2 => offset,
            6 => video_aba(side.format, &self.input, false),
            _ => return true,
        };
        if !(0..450_000).contains(&target) {
            self.error = 0x11;
            return false;
        }
        self.transport.target = Some(target);
        true
    }

    fn program_stop(&mut self, at: Access<'_>) {
        let stop = &mut self.output_bits[1..];
        stop[5] = 1;
        if self.input[7] == 0xff {
            self.transport.programmed = None;
            stop[..5].fill(0xff);
            return;
        }
        let Some(side) = at.side else { return };
        stop[0] = if self.input[7] == 0 {
            0xff
        } else {
            self.input[7]
        };
        stop[1] = if side.format == LdFormat::Cav {
            0
        } else {
            self.input[11]
        };
        stop[2] = self.input[10];
        stop[3] = self.input[9];
        stop[4] = self.input[8] & 15;
        self.transport.programmed = Some(video_aba(side.format, &self.input, true));
        if self.transport.stopped != 0 {
            self.check_programmed(side, at.edge);
        }
    }

    pub(crate) fn deadline(&self) -> Option<u64> {
        self.transport
            .service
            .into_iter()
            .chain(self.transport.next_pair)
            .chain(self.transport.stationary)
            .min()
    }

    pub(crate) fn service(&mut self, clock: bool, edge: u64) {
        self.transport.service(clock, self.playing(), edge);
    }

    fn playing(&self) -> bool {
        self.mechanism == 5 && !self.paused && self.transport.stopped == 0
    }

    pub(crate) fn loaded(&self) -> bool {
        self.mechanism >= 4
    }

    pub(crate) fn hold(&self) -> bool {
        self.input[0x0c] & 0x20 != 0
    }

    pub(crate) fn video(&self) -> VideoInput {
        VideoInput {
            picture: self.transport.picture,
            control: self.input[0x0c],
            mode: self.input[1] >> 6,
            weights: [self.input[0x1a] >> 2, self.input[0x1b] >> 2],
            paused: self.paused,
        }
    }

    pub(crate) fn mix(&self, video: VideoInput, sides: &[LdSide]) -> super::LdMix {
        let p = &self.transport;
        super::LdMix {
            picture: p.displayed.map(|image| image.key(sides)),
            second: p
                .displayed
                .and_then(|image| image.field)
                .unwrap_or(p.field_b),
            mode: video.mode,
            graphics: video.weights[0],
            backdrop: video.weights[1],
            blank: p.raster_blank,
            hold: video.control & 0x20 != 0,
        }
    }

    pub(crate) fn prefetch_pictures(
        &self,
        sides: &[LdSide],
        selected: Option<u32>,
    ) -> [Option<super::PictureKey>; 3] {
        let mut keys = [None; 3];
        // I01[7:6] selects the picture mode and I0C.2 disables LD video
        // (overlay-audio.md §§1–2). Neither case needs a disc picture.
        if self.input[1] >> 6 == 0 || self.input[0x0c] & 4 != 0 {
            return keys;
        }
        let mut transport = self.transport;
        keys[0] = transport.picture.map(|picture| picture.key(sides));
        let Some(index) = selected.filter(|_| !self.hold() || transport.picture.is_none()) else {
            return keys;
        };
        let side = &sides[index as usize];
        if transport.next_pair.is_none() {
            return keys;
        }
        // An NTSC field spans fewer than two sector periods. Reuse the
        // transport's stride and skip rules on a copy, including its phase.
        for slot in 1..keys.len() {
            if !core::mem::take(&mut transport.period_start) {
                transport.aba += transport.stride();
            }
            if landing_track(side, transport.aba).is_none() {
                break;
            }
            if let Some(candidate) = picture(side, transport.aba) {
                let key = Picture {
                    side: index,
                    index: candidate,
                    field: None,
                }
                .key(sides);
                if !keys[..slot].contains(&Some(key)) && transport.qualifies(candidate) {
                    keys[slot] = Some(key);
                }
            }
        }
        keys
    }

    pub(crate) fn latch_raster(&mut self, at: u64, video: VideoInput) {
        let p = &mut self.transport;
        p.raster_at = Some(at);
        if p.displayed != video.picture {
            p.displayed = video.picture;
            p.field_b = false;
        } else if video.control & 0x2a == 0 {
            p.field_b = !p.field_b;
        }
        p.raster_blank = video.control & 4 != 0 || video.paused && video.control & 0x20 == 0;
    }

    pub(crate) fn pair(&mut self, edge: u64, index: u32, side: &LdSide) -> bool {
        let first = self.transport.period_start;
        if !self.transport.tick_pair(edge) {
            return false;
        }
        if !first {
            let previous = picture(side, self.transport.aba);
            let proposed = self.transport.aba + self.transport.stride();
            let Some(track) = landing_track(side, proposed) else {
                self.transport.track = if proposed < 150 { 0xa0 } else { 0xaa };
                self.transport.next_pair = None;
                return false;
            };
            self.transport.aba = proposed;
            self.transport.track = track;
            self.transport.just_sought = false;
            if self.transport.mode & 0xf7 == 0x21 && picture(side, proposed) != previous {
                self.transport.mode = 0x20;
            }
        }
        self.qualify_picture(side, index, edge);
        self.check_programmed(side, edge);
        self.transport.next_pair.is_some()
    }

    fn qualify_picture(&mut self, side: &LdSide, index: u32, edge: u64) {
        if self.hold() && self.transport.picture.is_some() {
            return;
        }
        if self.input[0x0c] & 4 != 0 {
            self.transport.picture = None;
            self.transport.picture_at = None;
            return;
        }
        let Some(candidate) = picture(side, self.transport.aba) else {
            return;
        };
        let changed = self
            .transport
            .picture
            .is_none_or(|p| p.side != index || p.index != candidate);
        let still = self.transport.mode == 0x20;
        if !(changed || still) || changed && !self.transport.qualifies(candidate) {
            return;
        }
        let explicit = self.input[1] >> 6 >= 2 && self.input[0x0c] & 0x0a != 0;
        let next = Picture {
            side: index,
            index: candidate,
            field: explicit.then(|| self.input[0x0c] & 1 != 0),
        };
        if self.transport.picture != Some(next) {
            self.transport.picture_at = Some(edge);
            self.transport.picture = Some(next);
        }
        if changed
            && self.stops_enabled()
            && side.format == LdFormat::Cav
            && self.input[0x0c] & 0x80 == 0
        {
            let vbi = side.vbi.pictures()[candidate as usize];
            if [vbi.field_a, vbi.field_b]
                .iter()
                .any(|entry| entry.valid && entry.stop)
            {
                self.reach_stop(1);
            }
        }
    }

    fn stops_enabled(&self) -> bool {
        self.transport.stopped == 0 && !matches!(self.transport.mode & 0xf7, 0x20 | 0x21)
    }

    fn check_programmed(&mut self, side: &LdSide, edge: u64) {
        if (self.stops_enabled() || self.transport.stopped != 0)
            && self.transport.programmed == Some(self.transport.aba)
        {
            if self.input[6] & 0x80 != 0 {
                self.transport.stopped = 0;
                self.seek_saved(side, edge);
            } else {
                self.reach_stop(3);
                self.output_bits[1..6].fill(0xff);
                self.output_bits[6] = 0;
            }
        }
    }

    fn reach_stop(&mut self, reason: u8) {
        self.transport.stopped = reason;
        self.transport.period_start = true;
        self.transport.next_pair = None;
        self.transport.programmed = None;
    }

    fn read_output(&mut self, index: usize, side: Option<&LdSide>) -> u8 {
        if self.echo_left[index] != 0 {
            self.echo_left[index] -= 1;
            return self.echo[index];
        }
        if self.snapshot {
            return self.frozen[index];
        }
        self.live_output(index, side)
    }

    fn write_output(&mut self, index: usize, byte: u8) {
        if self.snapshot {
            self.frozen[index] = if index == 0 {
                (self.frozen[0] & 0x80) | (byte & 0x7f)
            } else {
                byte
            };
        } else {
            self.echo[index] = byte;
            self.echo_left[index] = 5;
        }
        match index {
            0 => self.output_bits[0] = byte & 0x3e,
            0x1a..=0x1f => self.output_bits[index - 0x19] = byte,
            _ => {}
        }
    }

    fn live_output(&mut self, index: usize, side: Option<&LdSide>) -> u8 {
        let present = side.filter(|_| !self.tray_open());
        let loaded = self.loaded() && present.is_some();
        let running = self.mechanism == 5 && loaded;
        match index {
            0 => 0x80 | self.output_bits[0] | (self.input[0] & 1),
            1 => 0x80,
            2 if self.tray_open() => 0,
            2 => present.map_or(0x10, |side| {
                if loaded {
                    if side.format == LdFormat::Cav {
                        0xc5
                    } else {
                        0xc6
                    }
                } else {
                    0x80
                }
            }),
            3 => self.side_status,
            4 => {
                let digital = (self.input[0x0d] & 0x10) << 3;
                digital
                    | if loaded {
                        if present.and_then(|s| self.track(s)).is_some_and(|t| t.data) {
                            0x0e
                        } else {
                            0x0c
                        }
                    } else {
                        0x20
                    }
            }
            5 => 0x7f,
            6 => self.mechanism_status(),
            7 => {
                if running {
                    self.transport.rate()
                } else {
                    0x20
                }
            }
            8 => (if running { 0x80 } else { 0 }) | (if loaded { 0x41 } else { 0 }),
            9 => self.error | self.transport.stopped,
            0x0a..=0x0f => self.input[index - 4],
            0x10 => self.input[5],
            0x11..=0x14 => self.toc(present)[index - 0x11],
            0x15 if running => {
                if self.transport.track > 99 {
                    self.transport.track
                } else {
                    bcd(u32::from(self.transport.track))
                }
            }
            0x15 => u8::from(present.is_some()),
            0x16..=0x19 if running => self.position(present.unwrap().format)[index - 0x16],
            0x1a..=0x1f => self.output_bits[index - 0x19],
            _ => 0,
        }
    }

    pub(crate) fn track<'a>(&self, side: &'a LdSide) -> Option<&'a crate::CdTrack> {
        usize::from(self.transport.track)
            .checked_sub(1)
            .and_then(|i| side.digital.tracks().get(i))
    }

    fn toc(&self, side: Option<&LdSide>) -> [u8; 4] {
        let raw = self.input[5];
        let query = if raw <= 0x99 {
            decimal(raw)
        } else {
            i32::from(raw)
        };
        let pos = u32::try_from(self.transport.aba.max(0)).unwrap();
        let Some(side) = side else {
            return match raw {
                0 => [0xf1, 0, 0, 0],
                0xa0 | 0xa1 | 0xb0 | 0xb1 => [0; 4],
                _ => [0, 0xff, 0xff, 0xff],
            };
        };
        let tracks = side.digital.tracks();
        let reply = |track: Option<&crate::CdTrack>, aba| {
            let [m, s, f] = msf(aba);
            [
                track.map_or(0xf1, |t| if t.data { 0x41 } else { 1 }),
                m,
                s,
                f,
            ]
        };
        if query == 0 {
            reply(self.track(side), pos)
        } else if let Some(track) = tracks.get(usize::try_from(query - 1).unwrap()) {
            reply(Some(track), track.index_one)
        } else {
            match raw {
                0xa0 | 0xb0 => [0, 1, bcd(u32::try_from(tracks.len()).unwrap()), 0],
                0xa1 | 0xb1 | 0xff => {
                    let [m, s, f] = msf(if raw == 0xff {
                        pos
                    } else {
                        side.digital.lead_out()
                    });
                    [0, m, s, f]
                }
                _ => [0, 0xff, 0xff, 0xff],
            }
        }
    }

    fn position(&self, format: LdFormat) -> [u8; 4] {
        let p = reported_picture(self.transport.aba);
        match format {
            LdFormat::Cav => [bcd(p / 10_000), bcd(p / 100), bcd(p), 0],
            LdFormat::Clv => [
                bcd(p / 108_000),
                bcd(p / 1800 % 60),
                bcd(p / 30 % 60),
                bcd(p % 30),
            ],
        }
    }

    fn mechanism_status(&mut self) -> u8 {
        let pause = u8::from(self.paused) << 4;
        if self.busy_left != 0 {
            self.busy_left -= 1;
            if self.busy_left == 0 {
                self.reported = self.mechanism;
            }
        } else if self.reported != self.mechanism {
            self.busy_left = 10;
        }
        let seeking = self.reported == 5
            && (self.transport.seek_left != 0 || self.playing() && self.transport.just_sought);
        self.reported
            | pause
            | (if seeking { 0xa0 } else { 0 })
            | (if self.busy_left != 0 { 0x80 } else { 0 })
    }
}
