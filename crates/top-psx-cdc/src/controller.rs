// SPDX-License-Identifier: MPL-2.0
//! The sub-CPU: it takes commands from the host interface, answers them and
//! keeps the drive settings (crate notes 8 to 16, 19, 25 and 27).

use top_disc::{CdMedia, DiscType, subchannel::bcd_frames};
use top_state::{StateError, pod_struct};

use crate::{
    Cdc, Command, Interrupt, PARAMETER_SIZE, Request,
    drive::{DriveState, FIRST_FRAME, Loaded, Motion, Search, Settings, bcd, msf, period},
    error, mode,
    sectors::SectorMemory,
    sound::DiscSound,
    stat,
};

/// Clocks from a command to its first response, with the motor off and on.
const FIRST_STOPPED: u32 = 0x5cf4;
const FIRST_RUNNING: u32 = 0xc4e1;
/// The same for the initialisation command.
const FIRST_INIT: u32 = 0x1_3cce;
/// Clocks from an acknowledged response to the next one (note 2).
const GAP: u32 = 2_000;
/// Clocks from the first response to the second (note 9). Pairs are for
/// single and double speed.
const SECOND_GET_ID: u32 = 0x4a00;
const SECOND_STOP: [u32; 2] = [0x0d3_8aca, 0x18a_6076];
const SECOND_STOP_IDLE: u32 = 0x1d7b;
const SECOND_PAUSE: [u32; 2] = [0x21_181c, 0x10_bd93];
const SECOND_PAUSE_IDLE: u32 = 0x1df2;
const SECOND_MOTOR_ON: u32 = 3_386_880;
const SECOND_INIT: u32 = 4_100_000;
const SECOND_INIT_IDLE: u32 = 70_000;
const SECOND_READ_TOC: u32 = 30_000_000;
const SECOND_READ_TOC_IDLE: u32 = 26_000;
/// How long the controller looks for a table of contents entry.
const LOOK_UP: u32 = 6 * 33_868_800;
/// Error codes of a session that is not there, without and with others.
const NO_SESSION: [u8; 2] = [0x40, 0x20];
/// The position after power on: the first program frame.
const START: [u8; 3] = [0, 2, 0];
/// Commands of the whole unlock sequence.
const UNLOCKED: u8 = 7;
/// The version whose controllers lack the later commands.
const FIRST_VERSION: u8 = 0xc0;

/// Drive settings after power on and after the initialisation command.
const MODE_INITIAL: u8 = 0x20;

/// The region a controller was made for, as its test command names it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Area {
    /// Firmware `vC0` has no text.
    Unnamed,
    Japan,
    NorthAmerica,
    Europe,
}

impl Area {
    const fn text(self) -> Option<&'static [u8]> {
        match self {
            Self::Unnamed => None,
            Self::Japan => Some(b"for Japan"),
            Self::NorthAmerica => Some(b"for U/C"),
            Self::Europe => Some(b"for Europe"),
        }
    }

    /// The characters in the lead-in of a disc it accepts (note 25).
    const fn licence(self) -> [u8; 4] {
        match self {
            Self::Unnamed | Self::Japan => *b"SCEI",
            Self::NorthAmerica => *b"SCEA",
            Self::Europe => *b"SCEE",
        }
    }

    /// The last words of the unlock sequence, or `None` where it has no
    /// effect (note 32).
    const fn unlock_words(self) -> Option<&'static [u8]> {
        match self {
            Self::Unnamed | Self::Japan => None,
            Self::NorthAmerica => Some(b"of America"),
            Self::Europe => Some(b"(Europe)"),
        }
    }
}

/// What distinguishes one controller from another. It is part of the
/// console, not of its state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    /// Year, month, day and version, as the test command returns them.
    pub version: [u8; 4],
    pub area: Area,
}

impl Identity {
    /// The names of the servo amplifier, the signal processor and the
    /// decoder (note 15). The first version does not know them.
    const fn chips(self) -> Option<[&'static [u8]; 3]> {
        match self.version {
            [_, _, _, FIRST_VERSION] => None,
            [_, _, _, 0xc1] => Some([b"CXD1782BR", b"CXD2510Q", b"CXD1199BQ"]),
            [0x97, 0x08, _, _] => Some([b"CXD1817Q"; 3]),
            [_, _, _, 0xc2] => Some([b"CXD2545Q", b"CXD2545Q", b"CXD1815Q"]),
            _ => Some([b"CXD2940Q"; 3]),
        }
    }
}

/// Every stored value of the sub-CPU.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact of the drive"
)]
pub struct ControllerState {
    lid_open: bool,
    /// Status bit 4, which outlives the open lid.
    lid_seen: bool,
    /// The report of an opened lid waits to be delivered.
    lid_report: bool,
    muted: bool,
    mode: u8,
    filter: [u8; 2],
    /// Minute, second and frame of the last position command, in BCD.
    position: [u8; 3],
    /// A command is in work; `first` counts down to its response.
    working: bool,
    number: u8,
    parameters: [u8; PARAMETER_SIZE],
    parameter_count: u8,
    first: u32,
    /// The command whose second response is due, or zero.
    second_number: u8,
    second: u32,
    /// The position command has not been used yet.
    position_new: bool,
    /// Clocks from an acknowledge to the next response.
    gap: u32,
    /// What the drive wants to tell: response type or zero, and its bytes.
    /// The status is taken when it happens.
    report: u8,
    report_bytes: [u8; 8],
    report_count: u8,
    /// The table of contents entry a second response returns.
    entry: [u8; 11],
    /// The licence was read since the counters were last cleared.
    licence_seen: bool,
    /// Commands of the unlock sequence that came in order; seven unlock the
    /// drive.
    unlocking: u8,
}

pod_struct!(ControllerState {
    1 => lid_open: bool, 2 => lid_seen: bool, 3 => lid_report: bool, 4 => muted: bool,
    5 => mode: u8, 6 => filter: [u8; 2], 7 => position: [u8; 3], 8 => working: bool,
    9 => number: u8, 10 => parameters: [u8; PARAMETER_SIZE], 11 => parameter_count: u8,
    12 => first: u32, 13 => second_number: u8, 14 => second: u32,
    15 => position_new: bool, 16 => gap: u32, 17 => report: u8,
    18 => report_bytes: [u8; 8], 19 => report_count: u8, 20 => entry: [u8; 11],
    21 => licence_seen: bool, 22 => unlocking: u8,
});

impl ControllerState {
    const RESET: Self = Self {
        lid_open: false,
        lid_seen: false,
        lid_report: false,
        muted: false,
        mode: MODE_INITIAL,
        filter: [0; 2],
        position: START,
        working: false,
        number: 0,
        parameters: [0; PARAMETER_SIZE],
        parameter_count: 0,
        first: 0,
        second_number: 0,
        second: 0,
        position_new: true,
        gap: 0,
        report: 0,
        report_bytes: [0; 8],
        report_count: 0,
        entry: [0; 11],
        licence_seen: false,
        unlocking: 0,
    };
}

impl Default for ControllerState {
    fn default() -> Self {
        Self::RESET
    }
}

/// The bytes of one response.
struct Reply {
    kind: Interrupt,
    bytes: [u8; 16],
    count: usize,
}

impl Reply {
    fn new(kind: Interrupt, bytes: &[u8]) -> Self {
        let mut reply = Self {
            kind,
            bytes: [0; 16],
            count: bytes.len().min(16),
        };
        reply.bytes[..reply.count].copy_from_slice(&bytes[..reply.count]);
        reply
    }
}

/// Tracks the controller knows: those of one session.
struct Contents {
    /// Positions in the track list of the disc, inclusive.
    first: u8,
    last: u8,
    lead_out: u32,
}

impl Contents {
    fn of(media: &CdMedia, session: u8) -> Self {
        let found = media.layout().and_then(|layout| layout.session(session));
        found.map_or(
            Self {
                first: 1,
                last: media.tracks().len() as u8,
                lead_out: media.lead_out(),
            },
            |session| Self {
                first: session.first_track,
                last: session.last_track,
                lead_out: session.lead_out,
            },
        )
    }

    /// The entry of the table of contents for a point (note 25).
    fn entry(&self, media: &CdMedia, point: u8) -> Option<[u8; 11]> {
        let control = |track: u8| media.control(usize::from(track) - 1).unwrap_or(0);
        let (track, [m, s, f]) = match point {
            0xa0 => {
                let kind = media.lead_in().disc_type.map_or(0, DiscType::to_byte);
                (self.first, [bcd(self.first), kind, 0])
            }
            0xa1 => (self.last, [bcd(self.last), 0, 0]),
            0xa2 => (self.last, msf(self.lead_out)),
            _ => {
                let track = from_bcd(point).filter(|track| self.has(*track))?;
                let start = media.tracks()[usize::from(track) - 1].index_one;
                (track, msf(start))
            }
        };
        Some([control(track) << 4 | 1, 0, point, 0, 0, 0, 0, m, s, f, 0])
    }

    const fn has(&self, track: u8) -> bool {
        self.first <= track && track <= self.last
    }
}

/// The value of two BCD digits, or `None` for other digits.
const fn from_bcd(value: u8) -> Option<u8> {
    if value & 0xf > 9 || value > 0x99 {
        None
    } else {
        Some((value >> 4) * 10 + (value & 0xf))
    }
}

/// The sub-CPU of the CD-ROM controller, and the drive it runs.
///
/// The disc is the owner's. Every step gets the disc in the drive, with the
/// frame [`Controller::due`] names once that is near.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Controller {
    identity: Identity,
    s: ControllerState,
    drive: DriveState,
}

impl Controller {
    /// A controller after power on, with the lid closed. With a disc in the
    /// drive the motor starts.
    #[must_use]
    pub const fn new(identity: Identity, disc: bool) -> Self {
        let mut drive = DriveState::RESET;
        if disc {
            drive.start();
        }
        Self {
            identity,
            s: ControllerState::RESET,
            drive,
        }
    }

    #[must_use]
    pub const fn state(&self) -> (&ControllerState, &DriveState) {
        (&self.s, &self.drive)
    }

    /// Replaces the stored state.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if a value is outside of what its field can
    /// hold, or if a second response is due for a command that has none. The
    /// live controller is untouched then.
    pub fn restore(
        &mut self,
        state: &ControllerState,
        drive: &DriveState,
    ) -> Result<(), StateError> {
        let second = state.second_number == 0
            || Command::from_number(state.second_number).is_some_and(Command::has_second_response);
        let report = [0, Interrupt::DataReady as u8, Interrupt::DataEnd as u8];
        if usize::from(state.parameter_count) > PARAMETER_SIZE
            || !second
            || bcd_frames(state.position).is_none()
            || state.gap > GAP
            || state.unlocking > UNLOCKED
            || !report.contains(&state.report)
            || usize::from(state.report_count) > state.report_bytes.len()
        {
            return Err(StateError::InvalidScalar);
        }
        drive.validate()?;
        self.s = *state;
        self.drive = *drive;
        Ok(())
    }

    /// The mode register.
    #[must_use]
    pub const fn mode(&self) -> u8 {
        self.s.mode
    }

    /// Whether the disc audio is muted by command.
    #[must_use]
    pub const fn muted(&self) -> bool {
        self.s.muted
    }

    /// What the drive is doing.
    #[must_use]
    pub const fn motion(&self) -> Motion {
        self.drive.motion
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.s.lid_open
    }

    /// Opens or closes the lid over a drive with or without a disc (note 14).
    pub const fn set_lid(&mut self, open: bool, disc: bool) {
        if open && !self.s.lid_open {
            self.s.lid_seen = true;
            self.s.lid_report = true;
            self.s.second_number = 0;
            self.s.report = 0;
            self.drive = DriveState::RESET;
        } else if !open && self.s.lid_open && disc {
            self.drive.start();
        }
        self.s.lid_open = open;
    }

    /// Clocks until the controller next does something by itself. `None`
    /// while it waits for the program.
    #[must_use]
    pub fn wait(&self, host: &Cdc) -> Option<u32> {
        let s = &self.s;
        let due = [
            if s.working { s.first } else { 0 },
            if s.second_number != 0 { s.second } else { 0 },
            if host.pending() { 0 } else { s.gap },
        ];
        due.into_iter()
            .filter(|&clocks| clocks > 0)
            .chain(self.drive.wait())
            .min()
    }

    /// The frame the head reads next and the clocks until then. Zero clocks
    /// stand for a frame that is looked at when a seek starts: the owner hands
    /// it over in a step that ends before the seek does, which takes at least
    /// 20,000 clocks. `None` if no frame is due, and past the last one of the
    /// disc.
    #[must_use]
    pub fn due(&self, media: &CdMedia) -> Option<(u32, u32)> {
        self.drive
            .due()
            .filter(|&(frame, _)| frame < media.lead_out())
    }

    /// Lets time pass. The owner steps at most [`Controller::wait`] at once,
    /// and steps by zero after a write to the interface.
    ///
    /// # Panics
    /// Panics if the head reaches a frame of the disc that `disc` does not
    /// hold: see [`Controller::due`].
    pub fn step(
        &mut self,
        clocks: u32,
        host: &mut Cdc,
        memory: &mut SectorMemory,
        disc: Option<Loaded<'_>>,
    ) {
        self.advance(clocks, host, memory, disc);
        host.set_adpcm_busy(self.drive.sound.decoder_busy());
    }

    fn advance(
        &mut self,
        clocks: u32,
        host: &mut Cdc,
        memory: &mut SectorMemory,
        disc: Option<Loaded<'_>>,
    ) {
        let settings = Settings {
            mode: self.s.mode,
            filter: self.s.filter,
        };
        let disc = disc.filter(|_| !self.s.lid_open);
        let starting = self.drive.spin_up > 0;
        if let Some(event) = self.drive.step(clocks, settings, host, memory, disc) {
            self.s.report = event.kind as u8;
            self.s.report_bytes = event.bytes;
            self.s.report_bytes[0] |= self.lid_status();
            self.s.report_count = event.count;
        }
        let media = disc.map(|disc| disc.media);
        if starting && self.drive.spin_up == 0 && media.is_some() {
            self.s.licence_seen = true;
        }
        self.s.second = self.s.second.saturating_sub(clocks);
        self.s.first = self.s.first.saturating_sub(clocks);
        if host.pending() {
            return;
        }
        self.s.gap = self.s.gap.saturating_sub(clocks);
        if self.s.gap == 0 {
            if self.s.lid_report {
                self.s.lid_report = false;
                let reply = self.failure(stat::ERROR, error::LID_OPENED);
                return self.send(host, &reply);
            }
            if let Some(reply) = self.take_report() {
                return self.send(host, &reply);
            }
            if self.s.working && self.s.first == 0 {
                self.s.working = false;
                self.execute(host, media);
            }
        }
        if host.pending() {
            return;
        }
        // A dropped command leaves the interface free, and the response it
        // held back may be due already (note 12).
        if !self.s.working
            && let Some(request) = host.take_command()
        {
            self.accept(&request);
        }
        let due = !self.s.working && self.s.gap == 0 && self.s.second == 0;
        if due && self.s.second_number != 0 && !self.drive.motion.seeks() {
            let number = core::mem::take(&mut self.s.second_number);
            let reply = self.second(number, media);
            self.send(host, &reply);
        }
    }

    /// The next stereo pair of the disc for the sound unit, at 44.1 kHz.
    pub fn sample(&mut self, host: &mut Cdc, memory: &SectorMemory) -> [i16; 2] {
        let decoded = self.drive.sound.decoder_busy();
        let pair = self.drive.sound.pair(memory);
        host.set_adpcm_busy(self.drive.sound.decoder_busy());
        if self.s.muted || decoded && host.adpcm_muted() {
            return [0; 2];
        }
        let [left, right] = pair.map(i32::from);
        let [ll, lr, rr, rl] = host.volume().map(i32::from);
        let mix = |a: i32, b: i32| ((a >> 7) + (b >> 7)).clamp(-0x8000, 0x7fff) as i16;
        [mix(left * ll, right * rl), mix(left * lr, right * rr)]
    }

    fn send(&mut self, host: &mut Cdc, reply: &Reply) {
        self.s.gap = GAP;
        host.respond(reply.kind, &reply.bytes[..reply.count]);
    }

    fn take_report(&mut self) -> Option<Reply> {
        let kind = match core::mem::take(&mut self.s.report) {
            0 => return None,
            kind if kind == Interrupt::DataReady as u8 => Interrupt::DataReady,
            _ => Interrupt::DataEnd,
        };
        let count = usize::from(self.s.report_count);
        Some(Reply::new(kind, &self.s.report_bytes[..count]))
    }

    const fn lid_status(&self) -> u8 {
        if self.s.lid_open || self.s.lid_seen {
            stat::SHELL_OPEN
        } else {
            0
        }
    }

    /// The status byte that most responses start with.
    const fn status(&self) -> u8 {
        self.lid_status() | self.drive.status()
    }

    fn accept(&mut self, request: &Request) {
        let parameters = request.parameters();
        self.s.working = true;
        self.s.number = request.number;
        self.s.parameters = [0; PARAMETER_SIZE];
        self.s.parameters[..parameters.len()].copy_from_slice(parameters);
        self.s.parameter_count = parameters.len() as u8;
        self.s.first = match Command::from_number(request.number) {
            Some(Command::Init | Command::ReadToc) => FIRST_INIT,
            _ if self.status() & stat::MOTOR_ON != 0 => FIRST_RUNNING,
            _ => FIRST_STOPPED,
        };
    }

    /// Runs the command in work and delivers its first response.
    fn execute(&mut self, host: &mut Cdc, media: Option<&CdMedia>) {
        let command = Command::from_number(self.s.number);
        if command == Some(Command::Init) && self.s.second_number == self.s.number {
            // Note 12.
            host.release();
            return;
        }
        // Note 11.
        self.s.second_number = 0;
        let parameters = self.s.parameters;
        let count = self.s.parameter_count;
        let reply = match command {
            None => self.refuse(error::BAD_COMMAND),
            Some(command) => {
                let (least, most) = command.parameter_counts();
                if (least..=most).contains(&count) {
                    let parameters = &parameters[..usize::from(count)];
                    let media = media.filter(|_| self.drive.spin_up == 0);
                    self.first(command, parameters, host, media)
                } else {
                    self.refuse(error::WRONG_COUNT)
                }
            }
        };
        self.send(host, &reply);
    }

    fn failure(&self, flag: u8, code: u8) -> Reply {
        Reply::new(Interrupt::Error, &[self.status() | flag, code])
    }

    fn refuse(&self, code: u8) -> Reply {
        self.failure(stat::ERROR, code)
    }

    fn accepted(&self) -> Reply {
        Reply::new(Interrupt::Acknowledge, &[self.status()])
    }

    /// Announces that the command answers again after `clocks`.
    const fn later(&mut self, clocks: u32) {
        self.s.second_number = self.s.number;
        self.s.second = clocks;
    }

    /// The clocks of a pair for the speed in use.
    const fn at_speed(&self, [single, double]: [u32; 2]) -> u32 {
        if self.s.mode & mode::DOUBLE_SPEED == 0 {
            single
        } else {
            double
        }
    }

    /// Runs a command with or without a disc that can be used.
    fn first(
        &mut self,
        command: Command,
        parameters: &[u8],
        host: &mut Cdc,
        media: Option<&CdMedia>,
    ) -> Reply {
        let reply = self.accepted();
        match command {
            Command::Nop => self.s.lid_seen = self.s.lid_open,
            Command::Setloc => {
                let mut position = [0; 3];
                position.copy_from_slice(parameters);
                if bcd_frames(position).is_none() {
                    return self.refuse(error::BAD_PARAMETER);
                }
                self.s.position = position;
                self.s.position_new = true;
            }
            Command::Mute | Command::Demute => self.s.muted = command == Command::Mute,
            Command::Setfilter => self.s.filter.copy_from_slice(parameters),
            Command::Setmode => self.s.mode = parameters[0],
            Command::Getparam => {
                let [file, channel] = self.s.filter;
                let bytes = [self.status(), self.s.mode, 0, file, channel];
                return Reply::new(Interrupt::Acknowledge, &bytes);
            }
            Command::Init => self.initialise(host, media),
            Command::ReadToc if self.identity.version[3] == FIRST_VERSION => {
                return self.refuse(error::BAD_COMMAND);
            }
            Command::ReadToc => {
                self.drive.header_valid = false;
                if media.is_some() {
                    let seek = self.drive.seek_clocks(FIRST_FRAME, self.s.mode);
                    self.go_home();
                    self.later(SECOND_READ_TOC + seek);
                } else {
                    self.later(SECOND_READ_TOC_IDLE);
                }
            }
            Command::GetId if !self.s.lid_open && self.drive.spin_up == 0 => {
                self.later(SECOND_GET_ID);
            }
            Command::Reset => {
                self.s = ControllerState {
                    lid_open: self.s.lid_open,
                    // As if the lid had been opened and closed.
                    lid_seen: true,
                    ..ControllerState::RESET
                };
                if media.is_some() || self.drive.spin_up > 0 {
                    self.drive.start();
                }
            }
            Command::Test => return self.test(parameters, media),
            Command::Secret(part) => {
                self.unlock(part, parameters);
                return self.refuse(error::BAD_COMMAND);
            }
            // Without the hardware behind it (note 15).
            Command::VideoCd => return self.refuse(error::BAD_COMMAND),
            _ => {
                return match media {
                    Some(media) => self.with_disc(command, parameters, host, media),
                    None => self.refuse(error::NOT_READY),
                };
            }
        }
        reply
    }

    /// Rests the head at the start of the disc.
    const fn go_home(&mut self) {
        self.s.report = 0;
        self.drive.head = FIRST_FRAME;
        self.drive.by_header = false;
        self.drive.rest(Motion::Paused);
        self.drive.clocks = period(self.s.mode);
    }

    fn initialise(&mut self, host: &mut Cdc, media: Option<&CdMedia>) {
        self.s.mode = MODE_INITIAL;
        self.s.muted = false;
        self.s.position = START;
        if media.is_none() {
            self.drive.failed = 0;
            return self.later(SECOND_INIT_IDLE);
        }
        let drive = &self.drive;
        let on_its_way =
            drive.motion.seeks() && drive.after == Motion::Paused && drive.target == FIRST_FRAME;
        if on_its_way {
            return self.later(0);
        }
        host.withdraw();
        self.s.report = 0;
        self.drive.sound = DiscSound::SILENT;
        let clocks = self.drive.seek_clocks(FIRST_FRAME, self.s.mode);
        let by_header = self.drive.by_header;
        self.drive
            .seek(FIRST_FRAME, by_header, Motion::Paused, clocks);
        self.later(SECOND_INIT);
    }

    /// The commands that need a disc.
    fn with_disc(
        &mut self,
        command: Command,
        parameters: &[u8],
        host: &mut Cdc,
        media: &CdMedia,
    ) -> Reply {
        let reply = self.accepted();
        let contents = Contents::of(media, self.drive.session);
        match command {
            Command::Play => self.play(parameters.first().copied().unwrap_or(0), &contents, media),
            Command::Forward | Command::Backward => {
                if self.drive.motion != Motion::Playing {
                    return self.refuse(error::NOT_READY);
                }
                self.drive.search = if command == Command::Forward {
                    Search::Forward
                } else {
                    Search::Backward
                };
            }
            Command::ReadN | Command::ReadS => {
                let accepted = self.licensed(media) || self.s.unlocking == UNLOCKED;
                if !accepted && self.s.mode & mode::CDDA == 0 {
                    return self.refuse(error::BAD_COMMAND);
                }
                self.read(host);
            }
            Command::MotorOn => {
                if self.drive.motion != Motion::Stopped {
                    return self.refuse(error::WRONG_COUNT);
                }
                self.s.report = 0;
                self.drive.rest(Motion::Standby);
                self.drive.clocks = period(self.s.mode);
                self.later(SECOND_MOTOR_ON);
            }
            Command::Stop if self.drive.motion == Motion::Stopped => self.later(SECOND_STOP_IDLE),
            Command::Stop => {
                self.s.report = 0;
                self.later(self.at_speed(SECOND_STOP));
                self.drive.stop();
            }
            Command::Pause if matches!(self.drive.motion, Motion::Stopped | Motion::Paused) => {
                self.later(SECOND_PAUSE_IDLE);
            }
            Command::Pause => {
                self.s.report = 0;
                self.later(self.at_speed(SECOND_PAUSE));
                // Note 22.
                let back = u32::from(self.drive.read);
                self.drive.head = self.drive.head.saturating_sub(back);
                self.drive.rest(Motion::Paused);
                self.drive.clocks = period(self.s.mode);
            }
            Command::GetlocL if self.drive.header_valid => {
                return Reply::new(Interrupt::Acknowledge, &self.drive.header);
            }
            Command::GetlocP => {
                let q = &self.drive.q;
                let bytes = [q[1], q[2], q[3], q[4], q[5], q[7], q[8], q[9]];
                return Reply::new(Interrupt::Acknowledge, &bytes);
            }
            Command::SetSession => return self.set_session(parameters[0], media),
            Command::GetTn => {
                let bytes = [self.status(), bcd(contents.first), bcd(contents.last)];
                return Reply::new(Interrupt::Acknowledge, &bytes);
            }
            Command::GetTd => {
                let start = match from_bcd(parameters[0]) {
                    Some(0) => contents.lead_out,
                    Some(track) if contents.has(track) => {
                        media.tracks()[usize::from(track) - 1].index_one
                    }
                    _ => return self.refuse(error::BAD_PARAMETER),
                };
                let [minute, second, _] = msf(start);
                return Reply::new(Interrupt::Acknowledge, &[self.status(), minute, second]);
            }
            Command::SeekL | Command::SeekP => {
                let by_header = command == Command::SeekL;
                self.drive.header_valid &= by_header;
                let clocks = self.send_head(self.position(), by_header, Motion::Standby, 0);
                self.later(clocks);
            }
            Command::GetQ if self.identity.version[3] == FIRST_VERSION => {
                return self.refuse(error::BAD_COMMAND);
            }
            Command::GetQ => {
                let entry = match parameters {
                    [1, point] => contents.entry(media, *point),
                    _ => None,
                };
                let seek = self.drive.seek_clocks(FIRST_FRAME, self.s.mode);
                self.later(if entry.is_some() { seek } else { LOOK_UP });
                self.s.entry = entry.unwrap_or_default();
                self.go_home();
            }
            _ => return self.refuse(error::NOT_READY),
        }
        reply
    }

    /// The frame of the last position command.
    fn position(&self) -> u32 {
        bcd_frames(self.s.position).unwrap_or(FIRST_FRAME)
    }

    /// Starts a seek and returns its clocks.
    const fn send_head(&mut self, to: u32, by_header: bool, after: Motion, extra: u32) -> u32 {
        self.s.report = 0;
        let clocks = self.drive.seek_clocks(to, self.s.mode) + extra;
        self.drive.seek(to, by_header, after, clocks);
        clocks
    }

    fn play(&mut self, track: u8, contents: &Contents, media: &CdMedia) {
        self.drive.search = Search::None;
        let (target, track) = if track != 0 {
            // Other digits than decimal ones count as they are.
            let track = (track >> 4) * 10 + (track & 0xf);
            let track = track.clamp(contents.first, contents.last);
            let start = media.tracks()[usize::from(track) - 1].index_one;
            (start, bcd(track))
        } else if self.s.position_new {
            (self.position(), 0)
        } else if self.drive.motion != Motion::Playing {
            (self.drive.head, 0)
        } else {
            return;
        };
        self.s.position_new = false;
        self.drive.track = track;
        self.drive.sound = DiscSound::SILENT;
        self.drive.header_valid = false;
        self.drive.report_tens = 0xff;
        self.send_head(target, false, Motion::Playing, 0);
    }

    fn read(&mut self, host: &mut Cdc) {
        let new = core::mem::replace(&mut self.s.position_new, false);
        let drive = &self.drive;
        let on_its_way = matches!(drive.motion, Motion::SeekingHeader | Motion::CheckingHeader)
            && drive.after == Motion::Reading
            && drive.target == self.position();
        if on_its_way || !new && drive.motion == Motion::Reading {
            return;
        }
        let target = if new {
            self.position()
        } else if drive.motion.rests() {
            // Not where the resting head happens to be.
            drive.target
        } else {
            drive.head
        };
        host.withdraw();
        self.drive.sound = DiscSound::SILENT;
        self.drive.header_valid = false;
        self.send_head(target, true, Motion::Reading, period(self.s.mode));
    }

    fn set_session(&mut self, session: u8, media: &CdMedia) -> Reply {
        if session == 0 {
            return self.refuse(error::BAD_PARAMETER);
        }
        if matches!(self.drive.motion, Motion::Reading | Motion::Playing) {
            return self.refuse(error::NOT_READY);
        }
        let reply = self.accepted();
        let sessions = media.layout().map_or(&[][..], |layout| layout.sessions());
        let count = sessions.len().max(1);
        let number = usize::from(session);
        let (target, doomed) = if number <= count {
            let first = sessions
                .get(number - 1)
                .map_or(1, |found| found.first_track);
            self.drive.session = session;
            (media.tracks()[usize::from(first) - 1].index_one, 0)
        } else if number == count + 1 && count > 1 {
            // The end of the last session.
            (media.lead_out(), 0)
        } else {
            (FIRST_FRAME, NO_SESSION[usize::from(count > 1)])
        };
        let clocks = self.send_head(target, false, Motion::Paused, 0);
        self.drive.doomed = doomed;
        self.later(clocks);
        reply
    }

    /// Whether the controller accepts the disc as one for its console.
    fn licensed(&self, media: &CdMedia) -> bool {
        media.lead_in().wobble == Some(self.identity.area.licence())
    }

    /// One command of the unlock sequence (note 32).
    fn unlock(&mut self, part: u8, parameters: &[u8]) {
        let Some(region) = self.identity.area.unlock_words() else {
            return;
        };
        if self.identity.version[3] == FIRST_VERSION {
            return;
        }
        let words: [&[u8]; UNLOCKED as usize] = [
            b"",
            b"Licensed by",
            b"Sony",
            b"Computer",
            b"Entertainment",
            region,
            b"",
        ];
        let next = part == 0 || part == self.s.unlocking;
        let right = next && words.as_slice().get(usize::from(part)) == Some(&parameters);
        self.s.unlocking = if right { part + 1 } else { 0 };
    }

    /// The test command (note 15).
    fn test(&mut self, parameters: &[u8], media: Option<&CdMedia>) -> Reply {
        let function = parameters[0];
        let acknowledge = |bytes: &[u8]| Reply::new(Interrupt::Acknowledge, bytes);
        match function {
            0x03 if self.drive.spin_up == 0 => {
                self.drive.stop();
                self.accepted()
            }
            0x50 if parameters.len() == 1 => self.refuse(error::WRONG_COUNT),
            0x00..=0x03 | 0x10..=0x1a | 0x50 => self.accepted(),
            0x23..=0x25 => match self.identity.chips() {
                Some(names) => acknowledge(names.as_slice()[usize::from(function - 0x23)]),
                None => self.refuse(error::BAD_PARAMETER),
            },
            0x04 => {
                self.s.licence_seen = false;
                self.accepted()
            }
            0x05 => {
                let seen = self.s.licence_seen;
                let good = seen && media.is_some_and(|media| self.licensed(media));
                acknowledge(&[u8::from(seen), u8::from(good)])
            }
            0x20 => acknowledge(&self.identity.version),
            0x21 => {
                let inside = self.drive.head <= FIRST_FRAME;
                acknowledge(&[u8::from(inside) | u8::from(self.s.lid_open) << 1])
            }
            0x22 => match self.identity.area.text() {
                Some(text) => acknowledge(text),
                None => self.refuse(error::BAD_PARAMETER),
            },
            _ => self.refuse(error::BAD_PARAMETER),
        }
    }

    /// The second response of a command.
    fn second(&mut self, number: u8, media: Option<&CdMedia>) -> Reply {
        let command = Command::from_number(number);
        match command {
            Some(Command::GetId) => return self.identify(media),
            Some(Command::GetQ) if self.s.entry[0] == 0 => {
                return self.failure(stat::SEEK_ERROR, error::SEEK_FAILED);
            }
            Some(Command::GetQ) => return Reply::new(Interrupt::Complete, &self.s.entry),
            Some(Command::ReadToc) => self.s.licence_seen |= media.is_some(),
            Some(Command::SeekL | Command::SeekP | Command::Init | Command::SetSession)
                if self.drive.failed != 0 =>
            {
                let reply = self.failure(stat::SEEK_ERROR, self.drive.failed);
                if command == Some(Command::SetSession) {
                    self.drive.stop();
                }
                return reply;
            }
            _ => {}
        }
        Reply::new(Interrupt::Complete, &[self.status()])
    }

    /// The disc as the identification command describes it (note 25).
    fn identify(&self, media: Option<&CdMedia>) -> Reply {
        let status = self.status();
        let Some(media) = media else {
            // The missing flag, and status bit 3.
            let bytes = [status | stat::ID_ERROR, 0x40, 0, 0, 0, 0, 0, 0];
            return Reply::new(Interrupt::Error, &bytes);
        };
        let kind = media.lead_in().disc_type.map(DiscType::to_byte);
        if self.licensed(media) {
            let [a, b, c, d] = self.identity.area.licence();
            let kind = kind.unwrap_or(DiscType::Xa.to_byte());
            return Reply::new(Interrupt::Complete, &[status, 0, kind, 0, a, b, c, d]);
        }
        let audio = media.tracks().iter().any(|track| !track.data);
        let flags = 0x80 | u8::from(audio) << 4;
        let bytes = [
            status | stat::ID_ERROR,
            flags,
            kind.unwrap_or(0),
            0,
            0,
            0,
            0,
            0,
        ];
        Reply::new(Interrupt::Error, &bytes)
    }
}
