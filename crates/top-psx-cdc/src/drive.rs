// SPDX-License-Identifier: MPL-2.0
//! The drive: motor, head, and what happens to each sector that passes under
//! it (crate notes 17 to 24).

use top_disc::{
    CdMedia, Frame, SectorKind,
    mode2::{self, Form, SECTOR_BYTES},
    subchannel::{CHANNEL_BYTES, SubQ, bcd_frames},
};
use top_state::{StateError, pod_enum, pod_struct};

use crate::{
    Cdc, Interrupt, error, mode,
    sectors::{PIPE_LEN, SectorMemory},
    sound::DiscSound,
    stat,
};

/// System clocks in a second.
const SECOND: u32 = 33_868_800;
/// System clocks in a sector at single speed.
const SECTOR: u32 = SECOND / 75;
/// From a closed lid to the first command that can use the disc (note 18).
const SPIN_UP: u32 = SECOND;
/// The first program frame of a disc.
pub(crate) const FIRST_FRAME: u32 = 150;
/// Frames past the start of the lead-out at which the head gives up, and the
/// frame before which it never does.
const LEAD_OUT_FRAMES: u32 = 300;
const GIVE_UP_FRAME: u32 = 75 * 60 * 75;
/// Position reports wait this long after a seek.
const REPORT_DELAY: u32 = 24_000_000;
/// Sectors a seek in data mode looks at after the first.
const RETRIES: u8 = 128;
/// How far the resting head falls back.
const HOVER: u32 = 9;
/// Frames between two sectors of a fast search.
const SEARCH: u32 = 12;
/// Track number of the lead-out in the subchannel.
const LEAD_OUT_TRACK: u8 = 0xaa;
/// No frame number is this large.
const FRAME_END: u32 = 460_000;
/// No countdown of the drive is this long.
const LONGEST: u32 = 12 * SECOND;

/// What the drive is doing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Motion {
    /// The motor is off, or still starting.
    #[default]
    Stopped = 0,
    /// The head moves to a place found by the subchannel.
    Seeking = 1,
    /// The head moves to a place that a sector header will confirm.
    SeekingHeader = 2,
    /// The head has arrived and looks for that header.
    CheckingHeader = 3,
    Paused = 4,
    Standby = 5,
    Reading = 6,
    Playing = 7,
}

pod_enum!(Motion: u8 {
    Stopped = 0, Seeking = 1, SeekingHeader = 2, CheckingHeader = 3, Paused = 4,
    Standby = 5, Reading = 6, Playing = 7,
});

impl Motion {
    pub(crate) const fn seeks(self) -> bool {
        matches!(
            self,
            Self::Seeking | Self::SeekingHeader | Self::CheckingHeader
        )
    }

    pub(crate) const fn rests(self) -> bool {
        matches!(self, Self::Paused | Self::Standby)
    }
}

/// How audio is played.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Search {
    #[default]
    None = 0,
    Forward = 1,
    Backward = 2,
}

pod_enum!(Search: u8 { None = 0, Forward = 1, Backward = 2 });

/// Every stored value of the drive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact of the drive"
)]
pub struct DriveState {
    pub(crate) motion: Motion,
    /// What follows a seek.
    pub(crate) after: Motion,
    /// The next frame under the head. Frames are absolute.
    pub(crate) head: u32,
    pub(crate) target: u32,
    /// Clocks to the next sector or to the end of the seek; zero if neither
    /// is due.
    pub(crate) clocks: u32,
    pub(crate) spin_up: u32,
    /// The resting place was found by a header.
    pub(crate) by_header: bool,
    /// Error code the seek in progress will end with, and that of the last
    /// one; zero for none.
    pub(crate) doomed: u8,
    pub(crate) failed: u8,
    pub(crate) retries: u8,
    /// Sectors read since the last seek, up to four.
    pub(crate) read: u8,
    pub(crate) pipe_count: u8,
    pub(crate) pipe_next: u8,
    /// Whether each sector of the pipe is data.
    pub(crate) pipe_data: [bool; PIPE_LEN],
    /// Header and subheader of the newest data sector.
    pub(crate) header: [u8; 8],
    pub(crate) header_valid: bool,
    /// The last good position in the subchannel, and whether the newest
    /// sector had a good one.
    pub(crate) q: [u8; CHANNEL_BYTES],
    pub(crate) q_good: bool,
    /// The subchannel of the target is to be read ahead of the seek.
    pub(crate) preview: bool,
    pub(crate) search: Search,
    /// Track that plays, in BCD, for the pause at its end; zero if unknown.
    pub(crate) track: u8,
    /// Tens digit of the last frame number seen while playing.
    pub(crate) report_tens: u8,
    pub(crate) report_delay: u32,
    /// The session whose contents the controller knows.
    pub(crate) session: u8,
    pub(crate) sound: DiscSound,
}

pod_struct!(DriveState {
    1 => motion: Motion, 2 => after: Motion, 3 => head: u32, 4 => target: u32,
    5 => clocks: u32, 6 => spin_up: u32, 7 => by_header: bool, 8 => doomed: u8,
    9 => failed: u8, 10 => retries: u8, 11 => read: u8, 12 => pipe_count: u8,
    13 => pipe_next: u8, 14 => pipe_data: [bool; PIPE_LEN], 15 => header: [u8; 8],
    16 => header_valid: bool, 17 => q: [u8; CHANNEL_BYTES], 18 => q_good: bool,
    19 => preview: bool, 20 => search: Search, 21 => track: u8, 22 => report_tens: u8,
    23 => report_delay: u32, 26 => session: u8, 27 => sound: DiscSound,
});

impl DriveState {
    pub(crate) const RESET: Self = Self {
        motion: Motion::Stopped,
        after: Motion::Stopped,
        head: FIRST_FRAME,
        target: FIRST_FRAME,
        clocks: 0,
        spin_up: 0,
        by_header: false,
        doomed: 0,
        failed: 0,
        retries: 0,
        read: 0,
        pipe_count: 0,
        pipe_next: 0,
        pipe_data: [false; PIPE_LEN],
        header: [0; 8],
        header_valid: false,
        q: [0; CHANNEL_BYTES],
        q_good: false,
        preview: false,
        search: Search::None,
        track: 0,
        report_tens: 0xff,
        report_delay: 0,
        session: 1,
        sound: DiscSound::SILENT,
    };
}

impl Default for DriveState {
    fn default() -> Self {
        Self::RESET
    }
}

/// The disc in the drive as one step sees it.
#[derive(Clone, Copy)]
pub struct Loaded<'a> {
    pub media: &'a CdMedia,
    /// The frame [`Controller::due`](crate::Controller::due) asked for, with
    /// its number.
    pub frame: Option<(u32, &'a Frame)>,
}

/// One sector as the head reads it. The lead-out has no main channel.
struct Sector<'a> {
    raw: Option<&'a [u8; SECTOR_BYTES]>,
    q: SubQ,
    data: bool,
}

/// Something the drive tells the program without a command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Event {
    pub kind: Interrupt,
    /// Status and, in a position report, seven bytes more.
    pub bytes: [u8; 8],
    pub count: u8,
}

const fn to_bcd(value: u32) -> u8 {
    (((value / 10 % 10) << 4) | (value % 10)) as u8
}

/// Minute, second and frame in BCD.
pub(crate) const fn msf(frame: u32) -> [u8; 3] {
    [
        to_bcd(frame / 75 / 60),
        to_bcd(frame / 75 % 60),
        to_bcd(frame % 75),
    ]
}

/// The number in BCD.
pub(crate) const fn bcd(value: u8) -> u8 {
    to_bcd(value as u32)
}

/// Clocks of one sector.
pub(crate) const fn period(mode: u8) -> u32 {
    if mode & mode::DOUBLE_SPEED == 0 {
        SECTOR
    } else {
        SECTOR / 2
    }
}

impl<'a> Loaded<'a> {
    /// Reads a frame.
    fn read(&self, at: u32) -> Sector<'a> {
        let media = self.media;
        if at >= media.lead_out() {
            let last = media.tracks().len() - 1;
            let control = media.control(last).unwrap_or(0);
            let [m, s, f] = msf(at - media.lead_out());
            let [am, asec, af] = msf(at);
            return Sector {
                raw: None,
                q: SubQ::sealed([
                    control << 4 | 1,
                    LEAD_OUT_TRACK,
                    1,
                    m,
                    s,
                    f,
                    0,
                    am,
                    asec,
                    af,
                ]),
                data: media.tracks()[last].data,
            };
        }
        match self.frame {
            Some((number, frame)) if number == at => Sector {
                raw: Some(&frame.raw),
                q: SubQ::unpack(&frame.subcode),
                data: frame.kind == SectorKind::Mode1,
            },
            _ => panic!("the owner hands over the frame that is due"),
        }
    }
}

impl DriveState {
    /// Borrow a raw data sector still in flight, newest first. Empty slots
    /// and audio have no data sector, even when old bytes remain in memory.
    #[must_use]
    pub fn buffered_data<'a>(
        &self,
        memory: &'a SectorMemory,
        age: usize,
    ) -> Option<&'a [u8; SECTOR_BYTES]> {
        if age >= usize::from(self.pipe_count).min(PIPE_LEN) {
            return None;
        }
        let slot = (usize::from(self.pipe_next) + PIPE_LEN - 1 - age) % PIPE_LEN;
        self.pipe_data[slot].then(|| memory.peek_raw(slot))?
    }

    /// Refuses values no drive reaches.
    pub(crate) fn validate(&self) -> Result<(), StateError> {
        let valid = self.head < FRAME_END
            && self.target < FRAME_END
            && self.clocks < LONGEST
            && self.spin_up <= SPIN_UP
            && usize::from(self.pipe_count) <= PIPE_LEN
            && usize::from(self.pipe_next) < PIPE_LEN
            && self.report_delay <= REPORT_DELAY
            && self.session != 0
            && !self.after.seeks();
        valid.then_some(()).ok_or(StateError::InvalidScalar)?;
        self.sound.validate()
    }

    /// The motion bits of the status byte.
    pub(crate) const fn status(&self) -> u8 {
        match self.motion {
            Motion::Stopped => 0,
            Motion::Playing => stat::MOTOR_ON | stat::PLAY,
            Motion::Reading if self.header_valid => stat::MOTOR_ON | stat::READ,
            Motion::Paused | Motion::Standby => stat::MOTOR_ON,
            _ => stat::MOTOR_ON | stat::SEEK,
        }
    }

    /// Clocks until the drive next does something.
    pub(crate) fn wait(&self) -> Option<u32> {
        [self.spin_up, self.clocks]
            .into_iter()
            .filter(|&clocks| clocks > 0)
            .min()
    }

    /// The frame the head reads next, and the clocks until then.
    pub(crate) const fn due(&self) -> Option<(u32, u32)> {
        if self.preview {
            Some((self.target, 0))
        } else if self.clocks > 0 {
            Some((self.next_frame(), self.clocks))
        } else {
            None
        }
    }

    const fn next_frame(&self) -> u32 {
        match self.motion {
            Motion::Seeking if self.after.rests() => self.target.saturating_sub(HOVER),
            Motion::Seeking | Motion::SeekingHeader => self.target,
            _ => self.head,
        }
    }

    /// Starts the motor over a disc that was just closed in.
    pub(crate) const fn start(&mut self) {
        *self = Self {
            spin_up: SPIN_UP,
            ..Self::RESET
        };
    }

    /// Forgets the sectors on their way to the host.
    pub(crate) const fn flush(&mut self) {
        self.pipe_count = 0;
        self.pipe_next = 0;
        self.read = 0;
    }

    /// Switches the motor off. The head goes home.
    pub(crate) const fn stop(&mut self) {
        self.flush();
        self.sound = DiscSound::SILENT;
        self.motion = Motion::Stopped;
        self.head = FIRST_FRAME;
        self.clocks = 0;
        self.preview = false;
        self.header_valid = false;
        self.by_header = false;
    }

    /// Keeps the head where it is.
    pub(crate) const fn rest(&mut self, motion: Motion) {
        self.flush();
        self.target = self.head;
        self.motion = motion;
        self.preview = false;
    }

    /// Clocks of a seek (note 20).
    pub(crate) const fn seek_clocks(&self, target: u32, mode: u8) -> u32 {
        /// Frames across which the head takes a second.
        const PER_SECOND: u64 = 72 * 60 * 75;
        const LEAST: u64 = 20_000;
        const LONG: u32 = 2_250;
        const RESUME: u32 = 1_237_952;
        let stopped = matches!(self.motion, Motion::Stopped);
        let from = if stopped { FIRST_FRAME } else { self.head };
        let distance = from.abs_diff(target);
        let travel = distance as u64 * SECOND as u64 / PER_SECOND;
        let travel = if travel < LEAST { LEAST } else { travel } as u32;
        let start = if stopped { SECOND } else { 0 };
        let settle = if distance >= LONG {
            SECOND / 10 * 3
        } else if matches!(self.motion, Motion::Paused) {
            RESUME * (period(mode) / (SECTOR / 2))
        } else if distance >= 3 && distance < 12 {
            period(mode) * 4
        } else {
            0
        };
        start + travel + settle
    }

    /// Sends the head to a frame. `by_header` looks for its sector header
    /// at the end.
    pub(crate) const fn seek(&mut self, target: u32, by_header: bool, after: Motion, clocks: u32) {
        self.flush();
        self.clocks = clocks;
        self.target = target;
        self.head = target;
        self.preview = true;
        self.retries = RETRIES;
        self.doomed = 0;
        self.failed = 0;
        self.motion = if by_header {
            Motion::SeekingHeader
        } else {
            Motion::Seeking
        };
        self.after = after;
    }

    const fn land(&mut self) {
        self.motion = self.after;
        self.failed = self.doomed;
        self.report_delay = REPORT_DELAY;
    }

    /// One more sector without the header that is looked for.
    const fn miss(&mut self) {
        if self.retries == 0 {
            self.by_header = false;
            self.motion = Motion::Standby;
            self.failed = error::SEEK_FAILED;
        } else {
            self.retries -= 1;
        }
    }

    fn take_q(&mut self, q: SubQ) {
        if q.mode() == 1 {
            self.q_good = q.is_valid();
            if self.q_good {
                self.q = q.0;
            }
        }
    }

    /// Lets time pass, at most [`DriveState::wait`] at once.
    pub(crate) fn step(
        &mut self,
        clocks: u32,
        settings: Settings,
        host: &mut Cdc,
        memory: &mut SectorMemory,
        disc: Option<Loaded<'_>>,
    ) -> Option<Event> {
        let Some(disc) = disc else {
            self.stop();
            self.spin_up = 0;
            return None;
        };
        if self.spin_up > 0 {
            self.spin_up = self.spin_up.saturating_sub(clocks);
            if self.spin_up == 0 {
                self.rest(Motion::Paused);
                self.clocks = period(settings.mode);
            }
            return None;
        }
        self.report_delay = self.report_delay.saturating_sub(clocks);
        let at_hand = disc.frame.is_some_and(|(number, _)| number == self.target);
        if self.preview && (at_hand || self.target >= disc.media.lead_out()) {
            self.preview = false;
            self.take_q(disc.read(self.target).q);
        }
        if self.clocks == 0 {
            return None;
        }
        self.clocks = self.clocks.saturating_sub(clocks);
        if self.clocks > 0 {
            return None;
        }
        self.preview = false;
        self.head = self.next_frame();
        match self.motion {
            Motion::Stopped => return None,
            Motion::Seeking => {
                self.by_header = false;
                self.land();
            }
            Motion::SeekingHeader => {
                self.by_header = true;
                self.motion = Motion::CheckingHeader;
            }
            _ => {}
        }
        self.pass_sector(settings, host, memory, disc)
    }

    /// The head reads one sector (note 21).
    fn pass_sector(
        &mut self,
        settings: Settings,
        host: &mut Cdc,
        memory: &mut SectorMemory,
        disc: Loaded<'_>,
    ) -> Option<Event> {
        if self.head >= (disc.media.lead_out() + LEAD_OUT_FRAMES).max(GIVE_UP_FRAME) {
            self.stop();
            self.failed = error::SEEK_FAILED;
            return None;
        }
        let slot = usize::from(self.pipe_next) % PIPE_LEN;
        let mut event = None;
        if usize::from(self.pipe_count) == PIPE_LEN {
            self.pipe_count -= 1;
            event = self.use_sector(slot, settings, host, memory);
        }

        let sector = disc.read(self.head);
        memory.put_raw(slot, sector.raw.unwrap_or(&[0; SECTOR_BYTES]));
        self.pipe_data[slot] = sector.data;
        self.take_q(sector.q);

        let allowed = settings.mode & mode::CDDA != 0;
        let listens = self.motion == Motion::Playing
            || self.motion == Motion::Reading && !sector.data && allowed;
        if listens && self.q[1] == LEAD_OUT_TRACK {
            self.rest(Motion::Paused);
            self.header_valid = false;
            return Some(self.report(Interrupt::DataEnd));
        }
        if self.motion == Motion::Playing {
            if settings.mode & mode::AUTO_PAUSE != 0 {
                if self.track == 0 && self.q_good {
                    self.track = self.q[1];
                }
                if self.track != 0 && self.track != self.q[1] {
                    let end = self.report(Interrupt::DataEnd);
                    self.rest(Motion::Paused);
                    return Some(end);
                }
            }
            event = self.position_report(settings.mode, &sector).or(event);
        }

        self.pipe_next = (self.pipe_next + 1) % PIPE_LEN as u8;
        self.pipe_count += 1;
        self.clocks = period(settings.mode);
        self.advance();
        event
    }

    /// Moves the head on.
    const fn advance(&mut self) {
        match (self.motion, self.search) {
            (Motion::Playing, Search::Forward) => self.head += SEARCH,
            (Motion::Playing, Search::Backward) if self.head < FIRST_FRAME + SEARCH => {
                self.head = FIRST_FRAME;
                self.search = Search::None;
            }
            (Motion::Playing, Search::Backward) => self.head -= SEARCH,
            _ => self.head += 1,
        }
        if self.motion.rests() {
            // Note 22.
            let ahead = if self.by_header { 2 } else { 0 };
            if self.head >= self.target + ahead {
                self.head = self.head.saturating_sub(HOVER);
            }
        } else if self.read < 4 {
            self.read += 1;
        }
    }

    const fn report(&self, kind: Interrupt) -> Event {
        Event {
            kind,
            bytes: [self.status(), 0, 0, 0, 0, 0, 0, 0],
            count: 1,
        }
    }

    /// The report of the playing position, if one is due (note 24).
    fn position_report(&mut self, mode: u8, sector: &Sector<'_>) -> Option<Event> {
        let q = self.q;
        let tens = q[9] >> 4;
        let due = mode & mode::REPORT != 0
            && self.report_delay == 0
            && self.q_good
            && (tens != self.report_tens || self.search != Search::None);
        self.report_tens = tens;
        if !due {
            return None;
        }
        let right = usize::from(q[8] & 1);
        let raw = sector.raw.filter(|_| !sector.data);
        let peak = raw.map_or(0, |raw| {
            raw.chunks_exact(4)
                .map(|pair| i16::from_le_bytes([pair[right * 2], pair[right * 2 + 1]]))
                .map(|sample| sample.unsigned_abs().min(0x7fff))
                .max()
                .unwrap_or(0)
        });
        let [low, high] = (peak | (right as u16) << 15).to_le_bytes();
        let [minute, second, frame] = if tens & 1 == 0 {
            [q[7], q[8], q[9]]
        } else {
            [q[3], q[4] | 0x80, q[5]]
        };
        Some(Event {
            kind: Interrupt::DataReady,
            bytes: [self.status(), q[1], q[2], minute, second, frame, low, high],
            count: 8,
        })
    }

    /// Uses the oldest sector of the pipe.
    fn use_sector(
        &mut self,
        slot: usize,
        settings: Settings,
        host: &mut Cdc,
        memory: &mut SectorMemory,
    ) -> Option<Event> {
        let raw = memory.raw(slot);
        if self.pipe_data[slot] {
            self.use_data(raw, settings, host, memory)
        } else {
            self.use_audio(&raw, settings.mode, memory);
            None
        }
    }

    fn use_audio(&mut self, raw: &[u8; SECTOR_BYTES], mode: u8, memory: &mut SectorMemory) {
        let allowed = mode & mode::CDDA != 0;
        if self.motion == Motion::CheckingHeader {
            if allowed {
                self.land();
            } else {
                self.miss();
            }
        }
        let listens = self.motion == Motion::Playing || self.motion == Motion::Reading && allowed;
        if listens {
            let double = mode & mode::DOUBLE_SPEED != 0;
            self.sound.plain(raw, double, memory);
        }
    }

    fn use_data(
        &mut self,
        mut raw: [u8; SECTOR_BYTES],
        settings: Settings,
        host: &mut Cdc,
        memory: &mut SectorMemory,
    ) -> Option<Event> {
        let checking = self.motion == Motion::CheckingHeader;
        let holds = self.by_header && self.motion.rests();
        if checking || holds || self.motion == Motion::Reading {
            self.header.copy_from_slice(&raw[12..20]);
            self.header_valid = true;
        }
        if checking {
            if bcd_frames([raw[12], raw[13], raw[14]]) == Some(self.target) {
                self.land();
            } else {
                self.miss();
            }
        }
        if self.motion != Motion::Reading {
            return None;
        }
        let [subheader, _] = mode2::subheaders(&raw);
        let xa = mode2::Header::of(&raw).mode == mode2::MODE;
        if settings.mode & mode::XA_ADPCM != 0 && xa && subheader.submode & XA_AUDIO == XA_AUDIO {
            // Note 28: the program never sees it.
            let wanted = [subheader.file, subheader.channel];
            if settings.mode & mode::XA_FILTER == 0 || settings.filter == wanted {
                self.sound.decode(&raw, subheader.coding, memory);
            }
            return None;
        }
        if xa && subheader.form() == Form::One {
            // A sector that cannot be repaired is delivered as it is.
            let _ = mode2::correct_form1(&mut raw);
        }
        let bytes = if settings.mode & mode::IGNORE != 0 {
            &raw[mode2::DATA_OFFSET..]
        } else if settings.mode & mode::WHOLE_SECTOR != 0 {
            &raw[mode2::HEADER_OFFSET..]
        } else {
            &raw[mode2::DATA_OFFSET..mode2::FORM1_EDC_OFFSET]
        };
        memory.put_data(host.incoming(), bytes);
        host.offer(bytes.len() as u16);
        Some(self.report(Interrupt::DataReady))
    }
}

/// Submode bits of a real-time audio sector.
const XA_AUDIO: u8 = 0x44;

/// The settings of the controller that the drive obeys.
#[derive(Clone, Copy)]
pub(crate) struct Settings {
    pub mode: u8,
    /// File and channel of the wanted compressed audio.
    pub filter: [u8; 2],
}
